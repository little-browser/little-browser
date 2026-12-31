# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for play.py against a stand-in Google Play: the sign-in, and what each command sends."""

import base64
import contextlib
import hashlib
import http.server
import io
import json
import os
import re
import struct
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import play  # noqa: E402

ARM = 812710724   # 158.0.8127.107-3 arm64
X64 = 812710729   # 158.0.8127.107-3 x64
OLD_ARM = 812710714
OLD_X64 = 812710719


def b64decode(s):
    return base64.urlsafe_b64decode(s + "=" * (-len(s) % 4))


class FakePlay:
    """Google Play's token endpoint and API, with one app whose tracks are <tracks> and whose
    bundles are <bundles> (version codes), as Play answers: a 404 for a track nothing was
    released on, a 400 for a track release naming a build it doesn't have, a 403 for a version code
    uploaded before, and, while the app is a draft (<draft_app>), a 400 for committing a release
    that isn't one to a track other than internal. What an edit changes counts once committed.
    An uploaded bundle has the version code <bundle_code>, or the one that gives for its bytes.
    Each bundle's file has the SHA-256 <sha256>, or the one that gives for its version code; None
    leaves it out."""

    def __init__(self, tracks=None, bundle_code=ARM, bundles=(), draft_app=False, sha256=None):
        self.sha256 = sha256
        self.tracks = tracks or {}
        self.bundle_code = bundle_code
        self.bundles = set(bundles) | {int(c) for t in self.tracks.values()
                                       for r in t.get("releases", []) for c in r["versionCodes"]}
        self.draft_app = draft_app
        self.edited = {}   # the open edit's tracks
        self.calls = []
        self.committed = False
        self.fail = None

    def request(self, method, url, headers, body):
        if hasattr(body, "read"):
            body = body.read()
        self.calls.append((method, url, headers, body))
        path = url.replace(play.UPLOAD, "UPLOAD").replace(play.API, "API")
        if self.fail and self.fail in path:
            return 500, {}, b'{"error": "boom"}'
        if url == "https://oauth2.example/token":
            return 200, {}, b'{"access_token": "tok"}'
        if path == "API/edits":
            return 200, {}, b'{"id": "e1"}'
        if path.startswith("UPLOAD/edits/e1/bundles?uploadType=resumable"):
            return 200, {"Location": "https://upload.example/session"}, b""
        if url == "https://upload.example/session":
            code = self.bundle_code[body] if isinstance(self.bundle_code, dict) else self.bundle_code
            if code in self.bundles:
                return 403, {}, b'{"error": "APK specifies a version code that has already been used."}'
            self.bundles.add(code)
            return 200, {}, json.dumps({"versionCode": code}).encode()
        if path == "API/edits/e1/bundles":
            sha256 = self.sha256 if isinstance(self.sha256, dict) else dict.fromkeys(self.bundles, self.sha256)
            return 200, {}, json.dumps({"bundles": [
                {"versionCode": c, **({"sha256": sha256[c]} if sha256.get(c) else {})}
                for c in sorted(self.bundles)]}).encode()
        if path.startswith("API/edits/e1/tracks/"):
            track = path.rsplit("/", 1)[1]
            if method == "GET":
                if track not in self.tracks:
                    return 404, {}, b'{"error": "Track not found"}'
                return 200, {}, json.dumps(self.tracks[track]).encode()
            new = json.loads(body)
            for r in new["releases"]:
                if any(int(c) not in self.bundles for c in r["versionCodes"]):
                    return 400, {}, b'{"error": "Version code not found"}'
            self.edited[track] = new
            return 200, {}, body
        if path == "API/edits/e1:commit":
            if self.draft_app and any(r["status"] != "draft" for t, new in self.edited.items()
                                      if t != "internal" for r in new["releases"]):
                return 400, {}, b'{"error": "Only releases with status draft may be created on draft app."}'
            self.tracks.update(self.edited)
            self.committed = True
            return 200, {}, b'{"id": "e1"}'
        if path.startswith("API/edits/e1/listings/") or path.startswith("UPLOAD/edits/e1/listings/"):
            return 200, {}, b"{}"
        return 404, {}, b"not found"

    def paths(self):
        return [(m, u.replace(play.UPLOAD, "UPLOAD").replace(play.API, "API").split("?")[0])
                for m, u, _, _ in self.calls]


class PlayTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.mkdtemp(prefix="lb-play-")
        cls.addClassCleanup(shutil.rmtree, cls.tmp)
        pem = os.path.join(cls.tmp, "key.pem")
        subprocess.run(["openssl", "genpkey", "-algorithm", "RSA", "-pkeyopt",
                        "rsa_keygen_bits:2048", "-out", pem], check=True, capture_output=True)
        subprocess.run(["openssl", "pkey", "-in", pem, "-pubout", "-out",
                        os.path.join(cls.tmp, "pub.pem")], check=True, capture_output=True)
        with open(pem) as f:
            cls.account = {"client_email": "ci@example.iam.gserviceaccount.com",
                           "private_key": f.read(), "token_uri": "https://oauth2.example/token"}
        cls.key_file = os.path.join(cls.tmp, "account.json")
        with open(cls.key_file, "w") as f:
            json.dump(cls.account, f)

    def setUp(self):
        os.environ["LB_PLAY_SERVICE_ACCOUNT_FILE"] = self.key_file
        self.addCleanup(os.environ.pop, "LB_PLAY_SERVICE_ACCOUNT_FILE", None)
        self.bundle = os.path.join(self.tmp, "b.aab")
        with open(self.bundle, "wb") as f:
            f.write(b"bundle bytes")

    def x64_bundle(self):
        path = os.path.join(self.tmp, "x64.aab")
        with open(path, "wb") as f:
            f.write(b"x64 bundle bytes")
        return path

    def run_play(self, fake, *argv):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = play.main(list(argv), http=fake)
        return code, out.getvalue(), err.getvalue()

    # ---------------------------------------------------------------- sign-in

    def test_signs_in_with_a_jwt_the_key_signed(self):
        fake = FakePlay()
        self.run_play(fake, "upload", self.bundle, "--release", "158.0.8127.107-3",
                      "--version-code", str(ARM))
        method, url, headers, body = fake.calls[0]
        self.assertEqual((method, url), ("POST", "https://oauth2.example/token"))
        form = dict(p.split("=", 1) for p in body.decode().split("&"))
        self.assertEqual(form["grant_type"], "urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer")
        header, claims, signature = form["assertion"].split(".")
        self.assertEqual(json.loads(b64decode(header)), {"alg": "RS256", "typ": "JWT"})
        c = json.loads(b64decode(claims))
        self.assertEqual(c["iss"], "ci@example.iam.gserviceaccount.com")
        self.assertEqual(c["scope"], "https://www.googleapis.com/auth/androidpublisher")
        self.assertEqual(c["aud"], "https://oauth2.example/token")
        self.assertEqual(c["exp"] - c["iat"], 3600)
        sig = os.path.join(self.tmp, "sig")
        with open(sig, "wb") as f:
            f.write(b64decode(signature))
        verify = subprocess.run(["openssl", "dgst", "-sha256", "-verify",
                                 os.path.join(self.tmp, "pub.pem"), "-signature", sig],
                                input=f"{header}.{claims}".encode(), capture_output=True)
        self.assertEqual(verify.returncode, 0, verify.stderr)
        # Every API call after it carries the token.
        for _, _, h, _ in fake.calls[1:]:
            self.assertEqual(h["Authorization"], "Bearer tok")

    def test_a_key_openssl_cant_read(self):
        bad = os.path.join(self.tmp, "bad.json")
        with open(bad, "w") as f:
            json.dump(dict(self.account, private_key="-----BEGIN PRIVATE KEY-----\nbroken\n"), f)
        os.environ["LB_PLAY_SERVICE_ACCOUNT_FILE"] = bad
        code, _, err = self.run_play(FakePlay(), "promote", "--release", "1.2.3.4-1",
                                     "--build", "1", self.bundle, "--track", "production")
        self.assertEqual(code, 1)
        self.assertIn("openssl couldn't sign in with the service account's key:", err)

    def test_a_file_that_isnt_a_key(self):
        bad = os.path.join(self.tmp, "notakey.json")
        with open(bad, "w") as f:
            f.write("{}")
        os.environ["LB_PLAY_SERVICE_ACCOUNT_FILE"] = bad
        code, _, err = self.run_play(FakePlay(), "promote", "--release", "1.2.3.4-1",
                                     "--build", "1", self.bundle, "--track", "production")
        self.assertEqual(code, 1)
        self.assertIn("isn't a service account's JSON key", err)

    def test_a_network_failure_is_an_error_not_a_traceback(self):
        class Down:
            def request(self, method, url, headers, body):
                return play.Http.request(self, method, "http://127.0.0.1:9/token", headers, body)
        code, _, err = self.run_play(Down(), "promote", "--release", "1.2.3.4-1",
                                     "--build", "1", self.bundle, "--track", "production")
        self.assertEqual(code, 1)
        self.assertIn("error: POST http://127.0.0.1:9/token:", err)

    def test_no_service_account(self):
        os.environ.pop("LB_PLAY_SERVICE_ACCOUNT_FILE")
        code, _, err = self.run_play(FakePlay(), "promote", "--release", "1.2.3.4-1",
                                     "--build", "1", self.bundle, "--track", "production")
        self.assertEqual(code, 1)
        self.assertIn("LB_PLAY_SERVICE_ACCOUNT_FILE names no service account key", err)

    # ---------------------------------------------------------------- upload

    def test_upload_puts_the_bundle_on_the_internal_track(self):
        fake = FakePlay(tracks={"internal": {"track": "internal", "releases": [
            {"name": "158.0.8127.107-2", "versionCodes": [str(OLD_ARM), str(OLD_X64)],
             "status": "completed"}]}})
        code, out, err = self.run_play(fake, "upload", self.bundle, "--release",
                                       "158.0.8127.107-3", "--version-code", str(ARM))
        self.assertEqual(code, 0, err)
        self.assertEqual(fake.paths(), [
            ("POST", "https://oauth2.example/token"), ("POST", "API/edits"),
            ("GET", "API/edits/e1/bundles"),
            ("POST", "UPLOAD/edits/e1/bundles"), ("PUT", "https://upload.example/session"),
            ("GET", "API/edits/e1/tracks/internal"), ("PUT", "API/edits/e1/tracks/internal"),
            ("POST", "API/edits/e1:commit")])
        start = fake.calls[3][2]
        self.assertEqual(start["X-Upload-Content-Length"], str(len(b"bundle bytes")))
        self.assertEqual(fake.calls[4][3], b"bundle bytes")
        self.assertEqual(fake.tracks["internal"], {"track": "internal", "releases": [
            {"name": "158.0.8127.107-3", "versionCodes": [str(OLD_X64), str(ARM)],
             "status": "completed"}]})
        self.assertTrue(fake.committed)
        self.assertIn(f"({ARM}) to the internal track as 158.0.8127.107-3", out)

    def test_upload_again_doesnt_send_the_bundle_twice(self):
        # A package job run again after its upload was committed.
        fake = FakePlay(tracks={"internal": {"track": "internal", "releases": [
            {"name": "158.0.8127.107-3", "versionCodes": [str(ARM)], "status": "completed"}]}})
        code, out, err = self.run_play(fake, "upload", self.bundle, "--release",
                                       "158.0.8127.107-3", "--version-code", str(ARM))
        self.assertEqual(code, 0, err)
        self.assertIn(f"Play already has {ARM}", out)
        self.assertNotIn("uploaded", out)
        self.assertIn(f"158.0.8127.107-3 ({ARM}) is on the internal track", out)
        self.assertNotIn("UPLOAD/edits/e1/bundles", [p for _, p in fake.paths()])
        self.assertTrue(fake.committed)

    # Play takes a version code once: a tag re-made on another commit keeps the first build there.
    def test_another_bundle_under_a_version_code_play_has_warns(self):
        same = hashlib.sha256(b"bundle bytes").hexdigest()
        for sha256, warns in (("0" * 64, True), (same, False), (same.upper(), False), (None, False)):
            for command in (("upload", self.bundle, "--version-code", str(ARM)),
                            ("promote", "--track", "alpha", "--build", str(ARM), self.bundle)):
                fake = FakePlay(bundles=[ARM], sha256=sha256)
                code, _, err = self.run_play(fake, *command, "--release", "158.0.8127.107-3")
                self.assertEqual(code, 0, err)
                self.assertTrue(fake.committed)
                self.assertEqual(f"the {ARM} Play has isn't {self.bundle}" in err, warns, (sha256, command))

    def test_promote_compares_each_build_with_its_own_bundle(self):
        files = {ARM: self.bundle, X64: self.x64_bundle()}
        same = {ARM: hashlib.sha256(b"bundle bytes").hexdigest(),
                X64: hashlib.sha256(b"x64 bundle bytes").hexdigest()}
        for others in ((), (ARM,), (X64,), (ARM, X64)):
            fake = FakePlay(bundles=files, sha256={**same, **dict.fromkeys(others, "0" * 64)})
            code, _, err = self.run_play(fake, "promote", "--track", "alpha", "--release", "158.0.8127.107-3",
                                         "--build", str(ARM), self.bundle, "--build", str(X64), files[X64])
            self.assertEqual(code, 0, err)
            self.assertEqual(re.findall(r"the (\d+) Play has isn't (.+?),", err),
                             [(str(c), files[c]) for c in others], others)

    # Play has never published the app: it refuses the release at the commit, and takes it as a
    # draft from the same edit, whose bundle it still has.
    def test_a_draft_app_gets_a_draft(self):
        for bundles in ([ARM], []):
            fake = FakePlay(draft_app=True, bundles=bundles)
            code, _, err = self.run_play(fake, "promote", "--track", "alpha",
                                         "--release", "158.0.8127.107-3", "--build", str(ARM), self.bundle)
            self.assertEqual(code, 0, err)
            release, = fake.tracks["alpha"]["releases"]
            self.assertEqual((release["status"], release["versionCodes"]), ("draft", [str(ARM)]))
            self.assertIn("is a draft on alpha: roll it out in Play Console", err)
            self.assertEqual(fake.paths().count(("POST", "API/edits")), 1)
            self.assertEqual(fake.paths().count(("POST", "API/edits/e1:commit")), 2)

    def test_a_draft_apps_internal_track_takes_a_release(self):
        fake = FakePlay(draft_app=True)
        code, _, err = self.run_play(fake, "upload", self.bundle, "--release",
                                     "158.0.8127.107-3", "--version-code", str(ARM))
        self.assertEqual(code, 0, err)
        self.assertEqual(fake.tracks["internal"]["releases"][0]["status"], "completed")
        self.assertNotIn("is a draft", err)

    # A release that is out isn't turned into a draft, nor is one refused for another reason.
    def test_only_a_first_release_on_a_draft_app_becomes_a_draft(self):
        out = {"alpha": {"track": "alpha", "releases": [
            {"name": "158.0.8127.107-2", "versionCodes": [str(OLD_ARM)], "status": "completed"}]}}
        for tracks, draft_app, fail in ((out, True, None), ({}, False, ":commit")):
            fake = FakePlay(tracks=json.loads(json.dumps(tracks)), draft_app=draft_app, bundles=[ARM])
            fake.fail = fail
            code, _, err = self.run_play(fake, "promote", "--track", "alpha", "--release",
                                         "158.0.8127.107-3", "--build", str(ARM), self.bundle)
            self.assertEqual(code, 1)
            self.assertIn(":commit: ", err)
            self.assertEqual(fake.tracks, tracks)
            self.assertFalse(fake.committed)

    def test_a_bundle_with_another_version_code_is_not_put_on_a_track(self):
        fake = FakePlay(bundle_code=812710704)
        code, _, err = self.run_play(fake, "upload", self.bundle, "--release",
                                     "158.0.8127.107-3", "--version-code", str(ARM))
        self.assertEqual(code, 1)
        self.assertIn("has version code 812710704, not 812710724", err)
        self.assertFalse(fake.committed)
        self.assertNotIn(("PUT", "API/edits/e1/tracks/internal"), fake.paths())

    def test_a_failure_commits_nothing(self):
        fake = FakePlay()
        fake.fail = "tracks/internal"
        code, _, err = self.run_play(fake, "upload", self.bundle, "--release",
                                     "158.0.8127.107-3", "--version-code", str(ARM))
        self.assertEqual(code, 1)
        self.assertIn("500", err)
        self.assertFalse(fake.committed)

    # ---------------------------------------------------------------- promote

    def test_promote_uploads_a_build_play_doesnt_have(self):
        # Its internal job didn't upload it.
        fake = FakePlay(tracks={"alpha": {"track": "alpha", "releases": [
            {"name": "158.0.8127.107-2", "versionCodes": [str(OLD_ARM)], "status": "completed"}]}})
        code, out, err = self.run_play(fake, "promote", "--release", "158.0.8127.107-3",
                                       "--build", str(ARM), self.bundle, "--track", "alpha")
        self.assertEqual(code, 0, err)
        self.assertIn(f"Play has no build {ARM} yet: uploading", out)
        self.assertEqual(fake.tracks["alpha"]["releases"][0]["versionCodes"], [str(ARM)])
        self.assertTrue(fake.committed)

    # A release's builds go to the track in one edit, so Play reviews them once.
    def test_promote_puts_both_builds_in_one_release(self):
        notes = os.path.join(self.tmp, "both-notes")
        with open(notes, "w") as f:
            f.write("Faster tabs.\n")
        old = {"name": "158.0.8127.107-2", "versionCodes": [str(OLD_ARM), str(OLD_X64)],
               "status": "completed", "releaseNotes": [{"language": "en-US", "text": "old"}]}
        for releases, draft_app, status in (([old], False, "completed"), ([], False, "completed"),
                                            ([], True, "draft")):
            for has in ([ARM, X64], [ARM], []):
                with self.subTest(releases=releases, draft_app=draft_app, has=has):
                    x64 = self.x64_bundle()
                    fake = FakePlay(tracks={"alpha": {"track": "alpha", "releases": releases}} if releases else {},
                                    bundles=has, draft_app=draft_app,
                                    bundle_code={b"bundle bytes": ARM, b"x64 bundle bytes": X64})
                    code, out, err = self.run_play(
                        fake, "promote", "--release", "158.0.8127.107-3", "--track", "alpha", "--notes", notes,
                        "--build", str(ARM), self.bundle, "--build", str(X64), x64)
                    self.assertEqual(code, 0, err)
                    self.assertEqual(fake.tracks["alpha"]["releases"], [
                        {"name": "158.0.8127.107-3", "versionCodes": [str(ARM), str(X64)], "status": status,
                         "releaseNotes": [{"language": "en-US", "text": "• Faster tabs."}]}])
                    self.assertEqual(fake.paths().count(("POST", "API/edits")), 1)
                    self.assertEqual(fake.paths().count(("PUT", "https://upload.example/session")), 2 - len(has))
                    self.assertNotIn("Chromebooks", err)
                    self.assertIn(f"158.0.8127.107-3 ({ARM}, {X64}) is "
                                  f"{'a draft ' if draft_app else ''}on the alpha track\n", out)

    def promote_both(self, fake):
        return self.run_play(fake, "promote", "--release", "158.0.8127.107-3", "--track", "alpha",
                             "--build", str(ARM), self.bundle, "--build", str(X64), self.x64_bundle())

    # The job run again after its listing failed: what it released, or a person made of it in Play
    # Console, stays, and the job goes on to the listing. On an app Play hasn't published, that is
    # its own draft, or that draft rolled out, which Play would refuse from us.
    def test_promote_again_leaves_the_release_as_it_is(self):
        older = {"name": "158.0.8127.107-2", "versionCodes": [str(OLD_ARM), str(OLD_X64)], "status": "completed"}
        for status, draft_app in (("draft", True), ("completed", True), ("completed", False),
                                  ("inProgress", False), ("draft", False)):
            for name in ("158.0.8127.107-3", "Named in Play Console"):
                with self.subTest(status=status, draft_app=draft_app, name=name):
                    release = {"name": name, "versionCodes": [str(X64), str(ARM)], "status": status,
                               "releaseNotes": [{"language": "de-DE", "text": "edited in Play Console"}]}
                    tracks = {"alpha": {"track": "alpha", "releases": [release, older]}}
                    fake = FakePlay(tracks=json.loads(json.dumps(tracks)), draft_app=draft_app)
                    code, out, err = self.promote_both(fake)
                    self.assertEqual(code, 0, err)
                    self.assertEqual(fake.tracks, tracks)
                    self.assertFalse(fake.committed)
                    self.assertIn(f"158.0.8127.107-3 ({ARM}, {X64}) is already on the alpha track", out)
                    self.assertEqual("is still a draft on alpha: roll it out" in err, status == "draft")

    def test_the_draft_the_job_made_is_left_when_it_runs_again(self):
        fake = FakePlay(draft_app=True, bundles=[ARM, X64])
        for says in ("is a draft on the alpha track", "is already on the alpha track"):
            code, out, err = self.promote_both(fake)
            self.assertEqual(code, 0, err)
            self.assertIn(says, out)
            self.assertEqual(fake.tracks["alpha"]["releases"][0]["status"], "draft")

    # Halted by a person, holding one of the builds only, or under a newer release: not left as
    # though it were done.
    def test_promote_again_stops_at_another_release(self):
        ours = {"name": "158.0.8127.107-3", "versionCodes": [str(ARM), str(X64)], "status": "completed"}
        newer = {"name": "158.0.8127.107-4", "versionCodes": [str(ARM + 10), str(X64 + 10)], "status": "completed"}
        for releases, message in (([dict(ours, status="halted")], "alpha has a halted release"),
                                  ([dict(ours, versionCodes=[str(ARM)], status="draft")], "alpha has a draft release"),
                                  ([dict(newer, status="draft"), ours], "alpha has a draft release, 158.0.8127.107-4"),
                                  ([newer, ours], f"alpha already has {ARM + 10}, newer than {ARM}")):
            with self.subTest(releases=releases):
                fake = FakePlay(tracks={"alpha": {"track": "alpha", "releases": releases}},
                                bundles=[ARM, X64])
                code, _, err = self.promote_both(fake)
                self.assertEqual(code, 1)
                self.assertIn(message, err)
                self.assertFalse(fake.committed)

    # One build the track has a newer one of stops the release, whichever CPU's it is.
    def test_promote_both_over_a_newer_build_stops(self):
        for newer, old in ((ARM, OLD_ARM), (X64, OLD_X64)):
            track = {"track": "alpha", "releases": [
                {"name": "158.0.8127.107-3", "versionCodes": [str(newer)], "status": "completed"}]}
            with self.assertRaisesRegex(play.PlayError, f"alpha already has {newer}, newer than {old}"):
                play.release_on(track, "158.0.8127.107-2", [OLD_ARM, OLD_X64], "")

    # The job sends both bundles, so the log says whose Play refused, after the line saying it is sent.
    def test_a_refused_bundle_is_named(self):
        class Refuses(FakePlay):
            def request(self, method, url, headers, body):
                data = body.read() if hasattr(body, "read") else body
                if url == "https://upload.example/session" and data == b"x64 bundle bytes":
                    return 403, {}, b'{"error": "The bundle was not signed."}'
                return super().request(method, url, headers, data)

        # One log, as in CI, where stdout is buffered and stderr isn't.
        log = io.BytesIO()
        out, err = io.TextIOWrapper(log), io.TextIOWrapper(log, write_through=True)
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = play.main(["promote", "--release", "158.0.8127.107-3", "--track", "alpha", "--build", str(ARM),
                              self.bundle, "--build", str(X64), self.x64_bundle()], http=Refuses())
        out.flush()
        self.assertEqual(code, 1)
        self.assertIn("x64.aab: PUT https://upload.example/session: 403",
                      log.getvalue().decode().splitlines()[-1])

    # The second bundle isn't the release's: the first, already in the edit, isn't released alone.
    def test_promote_commits_nothing_when_one_build_fails(self):
        fake = FakePlay(bundle_code={b"bundle bytes": ARM, b"x64 bundle bytes": OLD_X64})
        code, _, err = self.run_play(fake, "promote", "--release", "158.0.8127.107-3", "--track", "alpha",
                                     "--build", str(ARM), self.bundle,
                                     "--build", str(X64), self.x64_bundle())
        self.assertEqual(code, 1)
        self.assertIn(f"has version code {OLD_X64}, not {X64}", err)
        self.assertFalse(fake.committed)
        self.assertEqual(fake.tracks, {})

    def test_builds_promote_doesnt_take(self):
        for builds, message in (((), "--build"), ((str(ARM),), "expected 2 arguments"),
                                (("arm64", self.bundle), "arm64 isn't a version code"),
                                ((str(ARM), self.bundle, "--build", str(OLD_ARM), self.bundle),
                                 f"two builds of one CPU, the second {OLD_ARM}")):
            err = io.StringIO()
            with self.subTest(builds=builds):
                with self.assertRaises(SystemExit), contextlib.redirect_stderr(err):
                    play.parse(["promote", "--release", "158.0.8127.107-3", "--track", "alpha",
                                *(("--build", *builds) if builds else ())])
                self.assertIn(message, err.getvalue())

    def test_promote_a_new_release_with_notes(self):
        notes = os.path.join(self.tmp, "notes")
        with open(notes, "w") as f:
            f.write("Chromium 158.0.8127.107, with security fixes.\n\nFaster tabs.\n")
        fake = FakePlay(tracks={"production": {"track": "production", "releases": [
            {"name": "158.0.8127.107-2", "versionCodes": [str(OLD_ARM), str(OLD_X64)],
             "status": "completed", "releaseNotes": [{"language": "en-US", "text": "old"}]}]}},
            bundles=[ARM])
        code, out, err = self.run_play(fake, "promote", "--release", "158.0.8127.107-3",
                                       "--build", str(ARM), self.bundle, "--track", "production",
                                       "--notes", notes)
        self.assertEqual(code, 0, err)
        self.assertEqual(fake.tracks["production"]["releases"], [
            {"name": "158.0.8127.107-3", "versionCodes": [str(OLD_X64), str(ARM)],
             "status": "completed", "releaseNotes": [{"language": "en-US", "text":
             "• Chromium 158.0.8127.107, with security fixes.\n• Faster tabs."}]}])
        self.assertTrue(fake.committed)
        self.assertNotIn("UPLOAD/edits/e1/bundles", [p for _, p in fake.paths()])

    def test_the_other_cpu_joins_the_release_as_it_is(self):
        fake = FakePlay(tracks={"production": {"track": "production", "releases": [
            {"name": "158.0.8127.107-3", "versionCodes": [str(ARM), str(OLD_X64)],
             "status": "completed", "releaseNotes": [{"language": "en-US", "text": "first"}]}]}},
            bundles=[X64])
        code, _, err = self.run_play(fake, "promote", "--release", "158.0.8127.107-3",
                                     "--build", str(X64), self.bundle, "--track", "production")
        self.assertEqual(code, 0, err)
        self.assertEqual(fake.tracks["production"]["releases"], [
            {"name": "158.0.8127.107-3", "versionCodes": [str(ARM), str(X64)],
             "status": "completed", "releaseNotes": [{"language": "en-US", "text": "first"}]}])

    # An older release's other CPU, promoted late, leaves the newer release its name and notes.
    def test_an_older_build_of_the_other_cpu_joins_the_newer_release(self):
        newer = {"name": "158.0.8127.107-3", "versionCodes": [str(ARM)], "status": "completed",
                 "releaseNotes": [{"language": "en-US", "text": "new"}]}
        got = play.release_on({"track": "alpha", "releases": [newer]}, "158.0.8127.107-2", [OLD_X64], "old")
        self.assertEqual(got["releases"], [dict(newer, versionCodes=[str(OLD_X64), str(ARM)])])

    def test_an_empty_track(self):
        fake = FakePlay(bundles=[ARM])
        code, _, err = self.run_play(fake, "promote", "--release", "158.0.8127.107-3",
                                     "--build", str(ARM), self.bundle, "--track", "alpha")
        self.assertEqual(code, 0, err)
        self.assertEqual(fake.tracks["alpha"], {"track": "alpha", "releases": [
            {"name": "158.0.8127.107-3", "versionCodes": [str(ARM)], "status": "completed"}]})
        self.assertIn("Intel and AMD Chromebooks get this arm64 build on alpha", err)

    def test_an_older_build_than_the_tracks_stops(self):
        fake = FakePlay(tracks={"production": {"track": "production", "releases": [
            {"name": "158.0.8127.107-3", "versionCodes": [str(ARM)], "status": "completed"}]}},
            bundles=[OLD_ARM])
        code, _, err = self.run_play(fake, "promote", "--release", "158.0.8127.107-2",
                                     "--build", str(OLD_ARM), self.bundle, "--track", "production")
        self.assertEqual(code, 1)
        self.assertIn(f"production already has {ARM}, newer than {OLD_ARM}", err)
        self.assertFalse(fake.committed)

    # A release Play Console holds back (halted, a staged rollout, a draft) is a person's
    # decision, which a track update would drop.
    def test_a_release_that_isnt_completed_stops(self):
        for status, way_on in (("halted", "resume it in Play Console if its build is good"),
                               ("inProgress", "finish its rollout in Play Console first"),
                               ("draft", "roll it out or discard it")):
            track = {"track": "production", "releases": [
                {"name": "158.0.8127.107-2", "versionCodes": [str(OLD_X64)], "status": status},
                {"name": "158.0.8127.107-1", "versionCodes": ["812710709"], "status": "completed"}]}
            with self.assertRaisesRegex(play.PlayError, f"production has a {status} release, "
                                        f"158.0.8127.107-2: {way_on}"):
                play.release_on(track, "158.0.8127.107-3", [ARM], "")

    def test_an_arm64_build_above_the_tracks_x64_warns(self):
        fake = FakePlay(tracks={"production": {"track": "production", "releases": [
            {"name": "158.0.8127.107-2", "versionCodes": [str(OLD_ARM), str(OLD_X64)],
             "status": "completed"}]}}, bundles=[ARM, X64])
        code, _, err = self.run_play(fake, "promote", "--release", "158.0.8127.107-3",
                                     "--build", str(ARM), self.bundle, "--track", "production")
        self.assertEqual(code, 0, err)
        self.assertIn("Intel and AMD Chromebooks get this arm64 build on production", err)
        # x64 first: no warning, and none when arm64 then joins below it.
        for cpu_code in (X64, ARM):
            code, _, err = self.run_play(FakePlay(tracks={"production": {
                "track": "production", "releases": [{"name": "158.0.8127.107-2",
                "versionCodes": [str(OLD_ARM), str(X64 if cpu_code == ARM else OLD_X64)],
                "status": "completed"}]}}, bundles=[ARM, X64]), "promote", "--release",
                "158.0.8127.107-3", "--build", str(cpu_code), self.bundle, "--track", "production")
            self.assertEqual(code, 0, err)
            self.assertNotIn("Chromebooks", err)

    def test_notes_within_plays_limit(self):
        notes = os.path.join(self.tmp, "long")
        with open(notes, "w") as f:
            f.write("".join(f"Note number {i} says something about the release.\n"
                            for i in range(30)))
        text = play.notes_text(notes)
        self.assertLessEqual(len(text), play.NOTES_LIMIT)
        self.assertTrue(text.endswith("\n• More at littlebrowser.app/releases"))
        self.assertTrue(text.startswith("• Note number 0 says"))
        self.assertEqual(play.notes_text(None), "")
        # Whole notes only.
        for line in text.split("\n"):
            self.assertRegex(line, r"^• (Note number \d+ says something about the release\.|More at .*)$")

    def test_a_note_longer_than_the_limit(self):
        notes = os.path.join(self.tmp, "one-long")
        with open(notes, "w") as f:
            f.write("A security fix " + "for CVE-2026-0000, " * 30 + "and more.\n")
        self.assertEqual(play.notes_text(notes), "• More at littlebrowser.app/releases")

    def test_a_note_ending_where_the_limit_cuts_is_kept(self):
        notes = os.path.join(self.tmp, "exact")
        more = "• More at littlebrowser.app/releases"
        first = "x" * 200
        second = "y" * (play.NOTES_LIMIT - len(f"• {first}\n• \n{more}"))
        with open(notes, "w") as f:
            f.write(f"{first}\n{second}\nA third note, longer than the line pointing at the rest of them.\n")
        self.assertEqual(play.notes_text(notes), f"• {first}\n• {second}\n{more}")

    # ---------------------------------------------------------------- listing

    def listing_dir(self, title="Little Browser"):
        root = tempfile.mkdtemp(dir=self.tmp)
        self.brand = tempfile.mkdtemp(dir=self.tmp)
        for name in ("play-store-512.png", "play-feature-graphic.png"):
            with open(os.path.join(self.brand, name), "wb") as f:
                f.write(name.encode())
        for language in ("en-US", "de-DE"):
            folder = os.path.join(root, language)
            os.makedirs(os.path.join(folder, "images", "phoneScreenshots"))
            for field, text in (("title", title), ("short_description", "Short."),
                                ("full_description", "Full.")):
                with open(os.path.join(folder, f"{field}.txt"), "w") as f:
                    f.write(text + "\n")
            for n in ("2.png", "1.png"):
                self.png(os.path.join(folder, "images", "phoneScreenshots", n), tag=n.encode())
        return root

    @staticmethod
    def png(path, width=1080, height=1920, colour=2, tag=b""):
        """A PNG's signature and header, all check_screenshot reads, then <tag>."""
        header = struct.pack(">IIBBBBB", width, height, 8, colour, 0, 0, 0)
        with open(path, "wb") as f:
            f.write(b"\x89PNG\r\n\x1a\n" + struct.pack(">I", 13) + b"IHDR" + header + b"\0" * 4 + tag)

    def test_listing(self):
        fake = FakePlay()
        code, out, err = self.run_play(fake, "listing", self.listing_dir(), "--brand", self.brand)
        self.assertEqual(code, 0, err)
        paths = fake.paths()[2:]
        self.assertEqual(paths, [
            ("PUT", "API/edits/e1/listings/de-DE"),
            ("DELETE", "API/edits/e1/listings/de-DE/phoneScreenshots"),
            ("POST", "UPLOAD/edits/e1/listings/de-DE/phoneScreenshots"),
            ("POST", "UPLOAD/edits/e1/listings/de-DE/phoneScreenshots"),
            ("PUT", "API/edits/e1/listings/en-US"),
            ("DELETE", "API/edits/e1/listings/en-US/phoneScreenshots"),
            ("POST", "UPLOAD/edits/e1/listings/en-US/phoneScreenshots"),
            ("POST", "UPLOAD/edits/e1/listings/en-US/phoneScreenshots"),
            ("DELETE", "API/edits/e1/listings/en-US/icon"),
            ("POST", "UPLOAD/edits/e1/listings/en-US/icon"),
            ("DELETE", "API/edits/e1/listings/en-US/featureGraphic"),
            ("POST", "UPLOAD/edits/e1/listings/en-US/featureGraphic"),
            ("POST", "API/edits/e1:commit")])
        self.assertEqual([c[3] for c in fake.calls[-4:-1:2]],
                         [b"play-store-512.png", b"play-feature-graphic.png"])
        self.assertEqual(json.loads(fake.calls[2][3]), {
            "language": "de-DE", "title": "Little Browser", "shortDescription": "Short.",
            "fullDescription": "Full."})
        self.assertEqual([c[3][-5:] for c in fake.calls[4:6]], [b"1.png", b"2.png"])  # in name order
        self.assertIn("sent the listing in de-DE, en-US", out)

    def test_a_listing_over_plays_limits_stops_before_signing_in(self):
        fake = FakePlay()
        code, _, err = self.run_play(fake, "listing", self.listing_dir(title="x" * 31), "--brand",
                                     self.brand)
        self.assertEqual(code, 1)
        self.assertIn("title.txt is 31 characters; Play takes 30", err)
        self.assertEqual(fake.calls, [])

    def test_a_listing_missing_a_field_stops(self):
        root = self.listing_dir()
        os.remove(os.path.join(root, "de-DE", "short_description.txt"))
        code, _, err = self.run_play(FakePlay(), "listing", root, "--brand", self.brand)
        self.assertEqual(code, 1)
        self.assertIn("de-DE has no short_description", err)

    def test_no_default_language_stops(self):
        root = self.listing_dir()
        shutil.rmtree(os.path.join(root, "en-US"))
        code, _, err = self.run_play(FakePlay(), "listing", root, "--brand", self.brand)
        self.assertEqual(code, 1)
        self.assertIn("has no en-US, Play's default language", err)

    def test_no_brand_image_stops(self):
        root = self.listing_dir()
        os.remove(os.path.join(self.brand, "play-feature-graphic.png"))
        code, _, err = self.run_play(FakePlay(), "listing", root, "--brand", self.brand)
        self.assertEqual(code, 1)
        self.assertIn("play-feature-graphic.png: export the brand's images", err)

    # The repository's own listing, its screenshots and brand images are what Play gets: Play takes
    # them as they are, and has phone and tablet screenshots for every language.
    def test_the_repositorys_listing_reads(self):
        listing = play.read_listing(os.path.join(play.BRAND_DIR, "..", "..", "..", "android", "listing"))
        self.assertIn("en-US", listing)
        self.assertEqual(listing["en-US"][0]["title"], "Little Browser")
        images = listing["en-US"][1]
        self.assertGreaterEqual(len(images.get("phoneScreenshots", [])), 2)  # Play's least
        self.assertGreaterEqual(len(images.get("tenInchScreenshots", [])), 1)

    def test_screenshots_play_turns_down_stop(self):
        for name, size, colour, message in (
                ("alpha.png", (1080, 1920), 6, "isn't a 24-bit PNG without alpha"),
                ("tall.png", (1080, 2400), 2, "is 1080x2400: Play takes sides"),
                ("small.png", (300, 600), 2, "is 300x600"),
                ("huge.png", (4000, 2250), 2, "is 4000x2250")):
            root = self.listing_dir()
            self.png(os.path.join(root, "de-DE", "images", "phoneScreenshots", name), *size, colour)
            code, _, err = self.run_play(FakePlay(), "listing", root, "--brand", self.brand)
            self.assertEqual(code, 1, name)
            self.assertIn(message, err, name)
        root = self.listing_dir()
        with open(os.path.join(root, "en-US", "images", "phoneScreenshots", "3.png"), "wb") as f:
            f.write(b"GIF89a")
        code, _, err = self.run_play(FakePlay(), "listing", root, "--brand", self.brand)
        self.assertIn("3.png isn't a PNG", err)

    def test_at_most_eight_screenshots_of_a_type(self):
        root = self.listing_dir()
        for i in range(3, 10):
            self.png(os.path.join(root, "en-US", "images", "phoneScreenshots", f"{i}.png"))
        code, _, err = self.run_play(FakePlay(), "listing", root, "--brand", self.brand)
        self.assertEqual(code, 1)
        self.assertIn("has 9 screenshots; Play takes 8", err)

    def test_an_unknown_image_type_stops(self):
        root = self.listing_dir()
        os.makedirs(os.path.join(root, "en-US", "images", "screenshots"))
        code, _, err = self.run_play(FakePlay(), "listing", root, "--brand", self.brand)
        self.assertEqual(code, 1)
        self.assertIn("screenshots isn't one of Play's image types", err)


class HttpTest(unittest.TestCase):
    """play.py's own requests, against a server on this machine that gives the answer <raw>."""

    def ask(self, raw):
        class Handler(http.server.BaseHTTPRequestHandler):
            def do_POST(self):
                self.rfile.read(int(self.headers["Content-Length"]))
                self.wfile.write(raw)

            def log_message(self, *_):
                pass

        server = http.server.HTTPServer(("127.0.0.1", 0), Handler)
        self.addCleanup(server.server_close)
        thread = threading.Thread(target=server.handle_request, daemon=True)
        thread.start()
        self.addCleanup(thread.join, 10)
        client = play.Play.__new__(play.Play)   # without signing in
        client.http = play.Http()
        return client.call("POST", f"http://127.0.0.1:{server.server_port}/edits?key=1", body=b"{}",
                           auth=False)

    def test_an_answer(self):
        self.assertEqual(self.ask(b'HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{"id": "e"}'),
                         {"id": "e"})

    # The job's log names the request and what came back, not where Python stopped.
    def test_a_broken_answer_is_plays_error(self):
        for raw, message in (
                (b'HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\n{"id":', "IncompleteRead"),
                (b"HTTP/1.1 503 Busy\r\nContent-Length: 500\r\n\r\nbusy", "IncompleteRead"),
                (b"garbage\r\n\r\n", "garbage"),
                (b"", "closed connection"),
                (b"HTTP/1.1 200 OK\r\nContent-Length: 17\r\n\r\n<html>busy</html>",
                 "200, but not JSON: b'<html>busy</html>'")):
            with self.subTest(raw=raw), self.assertRaises(play.PlayError) as stop:
                self.ask(raw)
            self.assertRegex(str(stop.exception), r"^POST http://127\.0\.0\.1:\d+/edits: ")
            self.assertIn(message, str(stop.exception))


if __name__ == "__main__":
    unittest.main()
