#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Google Play, through its Developer API (androidpublisher v3), for app.littlebrowser.browser.

  play.py upload <bundle.aab> --release <version> --version-code <code> [--track internal]
      Uploads a signed bundle and puts it on <track> (internal: our own testers, within minutes).
      A bundle Play already has (a job run again) isn't uploaded again. Play takes each version
      code once, so when Play's bundle isn't the one given, both commands warn and use Play's.
  play.py promote --release <version> --track <track> --build <code> <bundle.aab>
                  [--build <code> <bundle.aab> ...] [--notes <file>]
      Puts a release's uploaded builds on <track> together: production, or the closed test track
      before Play grants production access. <file> holds its notes ("What's new"), one per line.
      A build Play doesn't have yet (its internal job didn't upload it) is uploaded from its bundle.
  play.py listing <listing dir> [--brand <dir>]
      Sends the store listing: <dir>/<language>/{title,short_description,full_description}.txt
      and <dir>/<language>/images/<type>/*.png (phoneScreenshots, tenInchScreenshots, ...), and
      for en-US the icon and feature graphic from <brand dir> (branding/exports/android, which
      branding/ exports).

Each command is one edit, committed at its end, so a failure changes nothing. A track's release
keeps one build per CPU: a build replaces the one before it of its CPU (the version code's last
digit, version_code.py) and keeps the other CPU's, so an arm64 build uploaded before x64's never
leaves Intel and AMD Chromebooks without one. A release named like the one on the track is the same
release, which a later CPU's build joins. Those Chromebooks run arm64 builds too, and Play gives
each device the highest version code it runs, so an arm64 build above the track's x64 one, or on
a track without one, goes to them until x64's catches up: it warns. A track holding a release that
isn't completed (halted, in a staged rollout or a draft, all of them Play Console's) stops a
command, rather than dropping that release. promote leaves a track that already has exactly the
builds it is given, and nothing newer, as it is, unless that release was halted: the Play job run
again, after its listing failed, goes on to the listing.

Play's API works only on an app with a build in Play Console: the first release's bundle is
uploaded there by hand (android/README.md, "Release"). Until Play publishes the app it takes only
draft releases on every track but the internal one, and says so when the edit is committed: the
release is then committed again as a draft, with a warning, to roll out in Play Console.

The service account's JSON key is the file LB_PLAY_SERVICE_ACCOUNT_FILE names. It signs in with
a JWT signed by openssl, so nothing beyond Python and openssl is needed.
"""

import argparse
import base64
import hashlib
import http.client
import json
import os
import struct
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

PACKAGE = "app.littlebrowser.browser"
API = f"https://androidpublisher.googleapis.com/androidpublisher/v3/applications/{PACKAGE}"
UPLOAD = f"https://androidpublisher.googleapis.com/upload/androidpublisher/v3/applications/{PACKAGE}"
SCOPE = "https://www.googleapis.com/auth/androidpublisher"
NOTES_LANGUAGE = "en-US"
NOTES_LIMIT = 500  # Play's limit on "What's new", per language
LISTING_LIMITS = {"title": 30, "short_description": 80, "full_description": 4000}
DEFAULT_LANGUAGE = "en-US"
# Play's image type -> its file in branding/exports/android, sent for DEFAULT_LANGUAGE.
BRAND_IMAGES = {"icon": "play-store-512.png", "featureGraphic": "play-feature-graphic.png"}
BRAND_DIR = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),
                         "branding", "exports", "android")
# Play's rules for screenshots: at most 8 of a type, each a PNG without alpha (24-bit RGB), with
# sides of 320 to 3840 pixels, the long one at most twice the short one.
SCREENSHOTS_MAX = 8
SCREENSHOT_SIDES = (320, 3840)
IMAGE_TYPES = ("icon", "featureGraphic", "phoneScreenshots", "sevenInchScreenshots",
               "tenInchScreenshots", "tvBanner", "tvScreenshots", "wearScreenshots")


class PlayError(Exception):
    pass


def b64url(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def jwt(account, now):
    """A signed JWT asking <account> (the service account's JSON) for an access token."""
    header = b64url(json.dumps({"alg": "RS256", "typ": "JWT"}).encode())
    claims = b64url(json.dumps({"iss": account["client_email"], "scope": SCOPE,
                                "aud": account["token_uri"], "iat": now,
                                "exp": now + 3600}).encode())
    signing_input = f"{header}.{claims}".encode()
    with tempfile.NamedTemporaryFile("w", suffix=".pem") as key:
        os.chmod(key.name, 0o600)
        key.write(account["private_key"])
        key.flush()
        try:
            signature = subprocess.run(["openssl", "dgst", "-sha256", "-sign", key.name],
                                       input=signing_input, capture_output=True, check=True).stdout
        except (OSError, subprocess.CalledProcessError) as e:
            detail = e.stderr.decode(errors="replace").strip() if hasattr(e, "stderr") else e
            raise PlayError(f"openssl couldn't sign in with the service account's key: {detail}")
    return f"{header}.{claims}.{b64url(signature)}"


class Http:
    """The requests the client makes, one method to replace in tests."""

    def request(self, method, url, headers=None, body=None):
        """(status, headers, body bytes) of the response; <body> is bytes or a file."""
        req = urllib.request.Request(url, data=body, method=method, headers=headers or {})
        try:
            try:
                with urllib.request.urlopen(req, timeout=600) as resp:
                    return resp.status, dict(resp.headers), resp.read()
            except urllib.error.HTTPError as e:
                with e:
                    return e.code, dict(e.headers), e.read()
        # URLError, timeouts and resets; an answer cut short or that isn't HTTP.
        except (OSError, http.client.HTTPException) as e:
            raise PlayError(f"{method} {url.split('?')[0]}: {e}")


class Play:
    def __init__(self, account, http=None, clock=time.time):
        self.http = http or Http()
        token = self.call("POST", account["token_uri"], {
            "Content-Type": "application/x-www-form-urlencoded"},
            urllib.parse.urlencode({
                "grant_type": "urn:ietf:params:oauth:grant-type:jwt-bearer",
                "assertion": jwt(account, int(clock()))}).encode(), auth=False)
        self.token = token["access_token"]
        self.edit = None

    def call(self, method, url, headers=None, body=None, auth=True, missing=False):
        """The response's JSON; with <missing>, None for a 404."""
        headers = dict(headers or {})
        if auth:
            headers["Authorization"] = f"Bearer {self.token}"
        status, resp_headers, data = self.http.request(method, url, headers, body)
        if missing and status == 404:
            return None
        if status >= 300:
            raise PlayError(f"{method} {url.split('?')[0]}: {status} {data.decode(errors='replace')}")
        self.last_headers = resp_headers
        try:
            return json.loads(data) if data.strip() else {}
        except ValueError:
            raise PlayError(f"{method} {url.split('?')[0]}: {status}, but not JSON: {data[:200]!r}")

    def json(self, method, path, body=None, missing=False):
        return self.call(method, f"{API}/edits/{self.edit}{path}",
                         {"Content-Type": "application/json"},
                         None if body is None else json.dumps(body).encode(), missing=missing)

    def begin(self):
        self.edit = self.call("POST", f"{API}/edits", {"Content-Type": "application/json"},
                              b"{}")["id"]

    def commit(self):
        self.call("POST", f"{API}/edits/{self.edit}:commit")

    def bundles(self):
        """{version code: SHA-256 of the file uploaded} of the bundles Play has for the app."""
        return {int(b["versionCode"]): b.get("sha256")
                for b in self.json("GET", "/bundles").get("bundles", [])}

    def upload_bundle(self, path):
        """The uploaded bundle's version code, through a resumable upload (bundles are large)."""
        size = os.path.getsize(path)
        self.call("POST", f"{UPLOAD}/edits/{self.edit}/bundles?uploadType=resumable", {
            "X-Upload-Content-Type": "application/octet-stream",
            "X-Upload-Content-Length": str(size), "Content-Length": "0"}, b"")
        location = {k.lower(): v for k, v in self.last_headers.items()}.get("location")
        if not location:
            raise PlayError("Play gave no upload address for the bundle")
        with open(path, "rb") as f:
            bundle = self.call("PUT", location, {"Content-Type": "application/octet-stream",
                                                 "Content-Length": str(size)}, f)
        return int(bundle["versionCode"])

    def upload_image(self, language, image_type, path):
        with open(path, "rb") as f:
            data = f.read()
        self.call("POST", f"{UPLOAD}/edits/{self.edit}/listings/{language}/{image_type}"
                          "?uploadType=media", {"Content-Type": "image/png"}, data)


def cpu_digit(code):
    return int(code) % 10


# What a person can do in Play Console about a release that isn't completed. A halted one was
# stopped for a reason, and Play offers no discarding of it or of a staged one.
WAY_ON = {"halted": "resume it in Play Console if its build is good; if not, release a fixed one there by hand",
          "inProgress": "finish its rollout in Play Console first, or, if its build is bad, halt it and release "
                        "a fixed one there by hand"}


def release_on(track, release, builds, notes):
    """<track>'s releases with <builds>, <release>'s version codes, on it as <release>: the newest
    completed release's builds, with each of <builds> in place of the one of its CPU."""
    for r in track.get("releases", []):
        if r.get("status") != "completed":
            raise PlayError(f"{track['track']} has a {r.get('status')} release, "
                            f"{r.get('name') or ', '.join(r.get('versionCodes', []))}: "
                            + WAY_ON.get(r.get("status"), "roll it out or discard it in Play Console first"))
    completed = [r for r in track.get("releases", []) if r.get("status") == "completed"]
    current = completed[0] if completed else {}
    codes = [int(c) for c in current.get("versionCodes", [])]
    for build in builds:
        same_cpu = [c for c in codes if cpu_digit(c) == cpu_digit(build)]
        if any(c > build for c in same_cpu):
            raise PlayError(f"{track['track']} already has {max(same_cpu)}, newer than {build}")
    cpus = {cpu_digit(b) for b in builds}
    kept = [c for c in codes if cpu_digit(c) not in cpus]
    codes = sorted(kept + list(builds))
    # A build joins its own release as that is, and never renames a newer one back.
    joins = current.get("name") == release or any(c // 10 > max(builds) // 10 for c in kept)
    new = {"name": current.get("name", release) if joins else release,
           "versionCodes": [str(c) for c in codes], "status": "completed"}
    if joins and current.get("releaseNotes"):
        new["releaseNotes"] = current["releaseNotes"]
    elif notes:
        new["releaseNotes"] = [{"language": NOTES_LANGUAGE, "text": notes}]
    return {"track": track["track"], "releases": [new]}


def notes_text(path):
    """Play's "What's new" from a notes file (one note per line), within its limit: whole notes,
    as many as fit, then a line pointing at the rest."""
    if not path:
        return ""
    with open(path) as f:
        notes = [f"• {line.strip()}" for line in f if line.strip()]
    text = "\n".join(notes)
    if len(text) <= NOTES_LIMIT:
        return text
    more = "• More at littlebrowser.app/releases"
    kept = []
    for note in notes:
        if len("\n".join(kept + [note, more])) > NOTES_LIMIT:
            break
        kept.append(note)
    return "\n".join(kept + [more])


ARM64_DIGIT, X64_DIGIT = 4, 9  # version_code.py's ABI digits


def track_on(play, track):
    """<track> as Play has it; one nothing was ever released on is a 404."""
    return {"track": track, **(play.json("GET", f"/tracks/{track}", missing=True) or {})}


def status_of(track, builds):
    """The status of the release on <track> that holds exactly <builds>, whatever its name, when
    the track has no newer build; None without one."""
    releases = [({int(c) for c in r.get("versionCodes", [])}, r.get("status"))
                for r in track.get("releases", [])]
    if any(c > max(builds) for codes, _ in releases for c in codes):
        return None
    return next((status for codes, status in releases if codes == set(builds)), None)


def commit_on(play, current, release, builds, notes=""):
    """Puts <builds>, <release>'s version codes, on the track <current> as <release>, and commits
    the edit. Returns the release's status there."""
    track = current["track"]
    new = release_on(current, release, builds, notes)
    codes = [int(c) for c in new["releases"][0]["versionCodes"]]
    x64 = [c for c in codes if cpu_digit(c) == X64_DIGIT]
    arm64 = [b for b in builds if cpu_digit(b) == ARM64_DIGIT]
    if arm64 and (not x64 or max(x64) < max(arm64)):
        print(f"warning: Intel and AMD Chromebooks get this arm64 build on {track}, under "
              f"translation, until x64's {release} joins it", file=sys.stderr)
    try:
        play.json("PUT", f"/tracks/{track}", new)
        play.commit()
    except PlayError as e:
        # Never a draft in place of a release people have.
        if "draft app" not in str(e).lower() or current.get("releases"):
            raise
        # A commit Play refuses changes nothing: the edit is still open, with the bundle in it.
        new["releases"][0]["status"] = "draft"
        play.json("PUT", f"/tracks/{track}", new)
        play.commit()
        print(f"warning: Play hasn't published the app yet, so {release} is a draft on {track}: "
              "roll it out in Play Console (android/README.md, \"Release\")", file=sys.stderr)
    return new["releases"][0]["status"]


def add_bundle(play, path, code, release):
    try:
        play_code = play.upload_bundle(path)
    except PlayError as e:
        raise PlayError(f"{path}: {e}")
    if play_code != code:
        raise PlayError(f"{path} has version code {play_code}, not {code}: "
                        f"not release {release}'s build")


def warn_of_another_bundle(path, code, sha256):
    """Says when the bundle Play has as <code>, whose SHA-256 is <sha256>, isn't the file <path>."""
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            digest.update(block)
    if sha256 and sha256.lower() != digest.hexdigest():
        print(f"warning: the {code} Play has isn't {path}, and Play keeps its own. After running "
              "only the package job again they are the same build, signed twice; a tag re-made on "
              "another commit needs a new revision to reach Play", file=sys.stderr)


def upload(play, args):
    play.begin()
    bundles = play.bundles()
    known = args.version_code in bundles
    if known:
        print(f"Play already has {args.version_code}: not uploading {args.bundle} again")
        warn_of_another_bundle(args.bundle, args.version_code, bundles[args.version_code])
    else:
        add_bundle(play, args.bundle, args.version_code, args.release)
    commit_on(play, track_on(play, args.track), args.release, [args.version_code])
    if known:
        print(f"{args.release} ({args.version_code}) is on the {args.track} track")
    else:
        print(f"uploaded {args.bundle} ({args.version_code}) to the {args.track} track as {args.release}")


def promote(play, args):
    play.begin()
    bundles = play.bundles()
    for code, bundle in args.build:
        if code in bundles:
            warn_of_another_bundle(bundle, code, bundles[code])
        else:
            print(f"Play has no build {code} yet: uploading {bundle}", flush=True)
            add_bundle(play, bundle, code, args.release)
    codes = [code for code, _ in args.build]
    named = f"{args.release} ({', '.join(map(str, codes))})"
    track = track_on(play, args.track)
    status = status_of(track, codes)
    if status in ("completed", "inProgress", "draft"):
        # The job run again, for the listing: a person may have edited, staged or rolled out the
        # release since. A halted one stops it below.
        print(f"{named} is already on the {args.track} track: left as it is")
        if status == "draft":
            print(f"warning: {args.release} is still a draft on {args.track}: roll it out in Play "
                  "Console", file=sys.stderr)
        return
    status = commit_on(play, track, args.release, codes, notes_text(args.notes))
    print(f"{named} is {'a draft ' if status == 'draft' else ''}on the {args.track} track")


def check_screenshot(path):
    """Stops on a screenshot Play would turn down: not a 24-bit PNG, or of a size it doesn't take."""
    with open(path, "rb") as f:
        head = f.read(33)
    if head[:8] != b"\x89PNG\r\n\x1a\n" or head[12:16] != b"IHDR":
        raise PlayError(f"{path} isn't a PNG")
    width, height, depth, colour = struct.unpack(">IIBB", head[16:26])
    if (depth, colour) != (8, 2):
        raise PlayError(f"{path} isn't a 24-bit PNG without alpha, which Play takes")
    low, high = SCREENSHOT_SIDES
    if not (low <= min(width, height) and max(width, height) <= high
            and max(width, height) <= 2 * min(width, height)):
        raise PlayError(f"{path} is {width}x{height}: Play takes sides of {low} to {high} pixels, "
                        "the long one at most twice the short one")


def read_listing(root, brand=BRAND_DIR):
    """{language: ({field: text}, {image type: [png paths]})} from a listing folder, with
    <brand>'s icon and feature graphic for DEFAULT_LANGUAGE."""
    listing = {}
    for language in sorted(os.listdir(root)):
        folder = os.path.join(root, language)
        if not os.path.isdir(folder):
            continue
        texts = {}
        for field, limit in LISTING_LIMITS.items():
            path = os.path.join(folder, f"{field}.txt")
            if not os.path.exists(path):
                continue
            with open(path) as f:
                text = f.read().strip()
            if len(text) > limit:
                raise PlayError(f"{path} is {len(text)} characters; Play takes {limit}")
            texts[field] = text
        missing = set(LISTING_LIMITS) - set(texts)
        if missing:
            raise PlayError(f"{folder} has no {', '.join(sorted(missing))}")
        images = {}
        images_dir = os.path.join(folder, "images")
        if os.path.isdir(images_dir):
            for image_type in sorted(os.listdir(images_dir)):
                if image_type not in IMAGE_TYPES:
                    raise PlayError(f"{images_dir}/{image_type} isn't one of Play's image types")
                images[image_type] = sorted(
                    os.path.join(images_dir, image_type, n)
                    for n in os.listdir(os.path.join(images_dir, image_type)) if n.endswith(".png"))
                if image_type.endswith("Screenshots"):
                    if len(images[image_type]) > SCREENSHOTS_MAX:
                        raise PlayError(f"{images_dir}/{image_type} has {len(images[image_type])} "
                                        f"screenshots; Play takes {SCREENSHOTS_MAX}")
                    for path in images[image_type]:
                        check_screenshot(path)
        listing[language] = (texts, images)
    if DEFAULT_LANGUAGE not in listing:
        raise PlayError(f"{root} has no {DEFAULT_LANGUAGE}, Play's default language for the app")
    for image_type, name in BRAND_IMAGES.items():
        path = os.path.join(brand, name)
        if not os.path.exists(path):
            raise PlayError(f"no {path}: export the brand's images (branding/README.md)")
        listing[DEFAULT_LANGUAGE][1][image_type] = [path]
    return listing


def listing(play, args):
    content = read_listing(args.dir, args.brand)
    play.begin()
    for language, (texts, images) in content.items():
        play.json("PUT", f"/listings/{language}", {
            "language": language, "title": texts["title"],
            "shortDescription": texts["short_description"],
            "fullDescription": texts["full_description"]})
        for image_type, paths in images.items():
            play.json("DELETE", f"/listings/{language}/{image_type}")
            for path in paths:
                play.upload_image(language, image_type, path)
    play.commit()
    print(f"sent the listing in {', '.join(content)}")


class Build(argparse.Action):
    """Collects each --build as (version code, bundle), one per CPU."""

    def __call__(self, parser, namespace, values, option_string=None):
        code, bundle = values
        if not code.isdecimal():
            parser.error(f"{option_string}: {code} isn't a version code")
        builds = getattr(namespace, self.dest) or []
        if any(cpu_digit(c) == cpu_digit(code) for c, _ in builds):
            parser.error(f"{option_string}: two builds of one CPU, the second {code}")
        setattr(namespace, self.dest, builds + [(int(code), bundle)])


def parse(argv):
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = p.add_subparsers(dest="command", required=True)
    u = sub.add_parser("upload")
    u.add_argument("bundle")
    u.add_argument("--release", required=True)
    u.add_argument("--version-code", type=int, required=True)
    u.add_argument("--track", default="internal")
    r = sub.add_parser("promote")
    r.add_argument("--release", required=True)
    r.add_argument("--track", required=True)
    r.add_argument("--build", nargs=2, metavar=("CODE", "BUNDLE"), action=Build, required=True)
    r.add_argument("--notes")
    lst = sub.add_parser("listing")
    lst.add_argument("dir")
    lst.add_argument("--brand", default=BRAND_DIR)
    return p.parse_args(argv)


def main(argv, http=None):
    args = parse(argv)
    try:
        if args.command == "listing":
            read_listing(args.dir, args.brand)  # a broken listing stops before signing in
        key = os.environ.get("LB_PLAY_SERVICE_ACCOUNT_FILE")
        if not key:
            raise PlayError("LB_PLAY_SERVICE_ACCOUNT_FILE names no service account key")
        try:
            with open(key) as f:
                account = json.load(f)
            account["client_email"], account["private_key"], account["token_uri"]
        except (OSError, ValueError, KeyError, TypeError) as e:
            raise PlayError(f"{key} isn't a service account's JSON key: {e!r}")
        play = Play(account, http)
        {"upload": upload, "promote": promote, "listing": listing}[args.command](play, args)
    except PlayError as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
