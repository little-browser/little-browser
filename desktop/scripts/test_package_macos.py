# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for package-macos.sh's checks before it signs anything.

The release version: the build it packages has to have been made for that release (LB_RELEASE), so
that its About page shows the version the package is named after. That check runs before any
signing, so a folder standing in for the app, and a stand-in lipo that says it is built for this
machine, are enough.

The signing check: with the Developer ID set up, a throwaway file is signed first, and a Mac that
can't sign stops there with what to look at. Stand-ins for aws, security, codesign and the session
tools play the Mac.

The helpers' signatures: on a tree laid out as the app's bundle is, the helper the Widevine CDM
runs in gets the hardened runtime without library validation, from the repo's own entitlements,
whose keys say so; every other helper is signed as ungoogled-chromium-macos signs Chromium's; and
a build without that helper is refused before the identity is set up or anything is signed."""

import os
import plistlib
import shutil
import stat
import subprocess
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(SCRIPTS))
PINS = "CHROMIUM_VERSION=1.2.3.4\n"
# Where package-macos.sh stops once the version is accepted: this tree has no entitlements.
PAST_THE_CHECK = "no entitlements"


class PackageTree(unittest.TestCase):
    """A repository with package-macos.sh, lib.sh and VERSIONS where they live, and a build."""

    def setUp(self):
        self.repo = tempfile.mkdtemp(prefix="lb-package-macos-")
        self.addCleanup(shutil.rmtree, self.repo)
        for rel in ("desktop/scripts/package-macos.sh", "chromium/scripts/lib.sh"):
            os.makedirs(os.path.dirname(os.path.join(self.repo, rel)), exist_ok=True)
            shutil.copy2(os.path.join(REPO, rel), os.path.join(self.repo, rel))
        with open(os.path.join(self.repo, "chromium/VERSIONS"), "w") as f:
            f.write(PINS)
        self.out = os.path.join(self.repo, "desktop/build/src/out/Default")
        os.makedirs(os.path.join(self.out, "Little Browser.app"))
        # The app's architecture, as lipo names it: this machine's, which out/Default is for.
        self.bin = os.path.join(self.repo, "bin")
        os.makedirs(self.bin)
        lipo = os.path.join(self.bin, "lipo")
        with open(lipo, "w") as f:
            f.write("#!/bin/sh\nuname -m\n")
        os.chmod(lipo, os.stat(lipo).st_mode | stat.S_IXUSR)

    def build(self, revision=None, line=None):
        """args.gn as write_gn_args writes it, for a release when <revision> is given, or with
        <line> as its last line."""
        with open(os.path.join(self.out, "args.gn"), "w") as f:
            f.write('is_official_build = true\ntarget_cpu = "arm64"\n')
            if revision is not None:
                f.write(f"lb_release_revision = {revision}\n")
            if line is not None:
                f.write(line + "\n")

    def package(self, *args):
        env = {k: v for k, v in os.environ.items() if k != "CI"}
        env["LB_USER_SESSION"] = "1"  # never re-run itself in another launchd session
        env["PATH"] = f"{self.bin}:{env['PATH']}"
        return subprocess.run(
            ["bash", os.path.join(self.repo, "desktop/scripts/package-macos.sh"), *args],
            capture_output=True, text=True, env=env)


class ReleaseVersionTest(PackageTree):
    def test_a_release_of_its_build(self):
        self.build(revision=3)
        for args in (["--release", "1.2.3.4-3"], ["1.2.3.4-3"]):
            result = self.package(*args)
            self.assertIn(PAST_THE_CHECK, result.stderr, args)
            self.assertNotIn("the build is for revision", result.stderr, args)

    def test_a_release_stops_on_a_build_for_another_revision(self):
        self.build(revision=2)
        result = self.package("--release", "1.2.3.4-3")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("the build is for revision 2", result.stderr)
        self.assertIn("LB_RELEASE=1.2.3.4-3", result.stderr)
        self.assertNotIn(PAST_THE_CHECK, result.stderr)

    def test_a_release_stops_on_a_build_that_isnt_one(self):
        self.build()
        result = self.package("--release", "1.2.3.4-1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("the build is for revision 0 (0: not a release)", result.stderr)
        self.assertNotIn(PAST_THE_CHECK, result.stderr)

    # A local package with a version, for trying an update, only warns.
    def test_a_local_package_warns(self):
        self.build()
        result = self.package("1.2.3.4-1")
        self.assertIn("warning: the build is for revision 0", result.stderr)
        self.assertIn(PAST_THE_CHECK, result.stderr)

    # No args.gn (a build made some other way) counts as a build that isn't a release.
    def test_a_build_without_args(self):
        result = self.package("--release", "1.2.3.4-1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("the build is for revision 0 (0: not a release)", result.stderr)

    # Any spelling GN reads counts, and the last line wins, as in GN.
    def test_args_as_written_by_hand(self):
        for line in ("lb_release_revision=3", "  lb_release_revision = 3  # by hand",
                     "lb_release_revision = 03"):
            self.build(line=line)
            result = self.package("--release", "1.2.3.4-3")
            self.assertNotIn("the build is for revision", result.stderr, line)
            self.assertIn(PAST_THE_CHECK, result.stderr, line)
        self.build(revision=3, line="lb_release_revision = 2")
        result = self.package("--release", "1.2.3.4-3")
        self.assertIn("the build is for revision 2", result.stderr)

    # Packaging without a version (build.sh --package) gives no updater and the Chromium build
    # number as the bundle version: a release build's About would say otherwise.
    def test_without_a_version_a_release_build_warns(self):
        self.build(revision=2)
        result = self.package()
        self.assertIn("warning: the build is for release 1.2.3.4-2, which its About page shows",
                      result.stderr)
        self.assertIn(PAST_THE_CHECK, result.stderr)

    def test_without_a_version_a_plain_build_is_quiet(self):
        self.build()
        result = self.package()
        self.assertNotIn("the build is for", result.stderr)
        self.assertIn(PAST_THE_CHECK, result.stderr)

    def test_a_version_on_another_chromium_version(self):
        self.build(revision=1)
        result = self.package("--release", "1.2.3.5-1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not on this tree's Chromium version, 1.2.3.4", result.stderr)



PINNED_CA = "f16cd3c54c7f83cea4bf1a3e6a0819c8aaa8e4a1528fd144715f350643d2df3a"
TEAM_ID = "ABCDE12345"
IDENTITY = f"Developer ID Application: Test Dev ({TEAM_ID})"
STUBS = {
    # Only the Developer ID secret has a value; notarisation and the update key have none.
    "aws": """#!/bin/sh
case "$*" in
  *apple-developer-id*) echo '{"p12_base64": "cDEy", "password": "pw"}' ;;
  *) echo '{}' ;;
esac
""",
    "security": f"""#!/bin/sh
case "$1" in
  list-keychains) [ "$2" = -s ] || echo '    "/Users/ci/Library/Keychains/login.keychain-db"' ;;
  find-identity) echo '  1) 0123456789ABCDEF "{IDENTITY}"' ;;
  find-certificate)
    case " $* " in
      *" -a "*) cat "$LB_TEST_CAS" ;;
      *) echo PEM ;;
    esac ;;
  verify-cert) echo "$LB_TEST_TRUST" ;;
esac
""",
    "curl": """#!/bin/sh
while [ $# -gt 0 ]; do [ "$1" = -o ] && : > "$2"; shift; done
""",
    "shasum": f"#!/bin/sh\necho '{PINNED_CA}  '\"$3\"\n",
    "openssl": "#!/bin/sh\necho 0123456789abcdef\n",
    # Logs what it signs (the last argument) and, in LB_TEST_SIGNED_ARGS, each whole command line;
    # shows (-d) a designated requirement pinning the identity's team; fails with
    # LB_TEST_CODESIGN_ERR as its error when that is set.
    "codesign": f"""#!/bin/sh
if [ "$1" = -d ]; then echo 'designated => certificate leaf[subject.OU] = {TEAM_ID}'; exit 0; fi
for last; do :; done
echo "$last" >> "$LB_TEST_SIGNED"
[ -z "$LB_TEST_SIGNED_ARGS" ] || echo "$*" >> "$LB_TEST_SIGNED_ARGS"
[ -z "$LB_TEST_CODESIGN_ERR" ] && exit 0
echo "$LB_TEST_CODESIGN_ERR" >&2
exit 1
""",
    # The bundles' Info.plists are plain text holding the bundle id: no plist tooling on Linux CI.
    "plutil": """#!/bin/sh
case "$1" in -extract) for last; do :; done; cat "$last" ;; esac
""",
    # Clearing attributes, copying the app and making the disk image do nothing to the tree.
    "xattr": "#!/bin/sh\n",
    "ditto": "#!/bin/sh\n",
    "hdiutil": "#!/bin/sh\n",
    "launchctl": '#!/bin/sh\necho "$LB_TEST_SESSION"\n',
    "who": '#!/bin/sh\nprintf "$LB_TEST_WHO"\n',
}


FRAMEWORK = "Contents/Frameworks/Little Browser Framework.framework"
CDM_ENTITLEMENTS = "desktop/entitlements/helper-plugin-entitlements.plist"


class StandIns(PackageTree):
    """A Mac as the stand-ins describe it: the Developer ID found, the user at the screen, the
    tools answering as they would, codesign logging what it signs."""

    def setUp(self):
        super().setUp()
        for name, body in STUBS.items():
            path = os.path.join(self.bin, name)
            with open(path, "w") as f:
                f.write(body)
            os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)
        self.signed = os.path.join(self.repo, "signed.log")
        self.commands = os.path.join(self.repo, "codesign-commands.log")
        self.cas = os.path.join(self.repo, "cas.txt")
        self.me = subprocess.run(["id", "-un"], capture_output=True, text=True).stdout.strip()
        self.listing(PINNED_CA)

    def copy_cdm_entitlements(self):
        """The repo's entitlements for the CDM helper, where package-macos.sh looks for them."""
        self.cdm_ent = os.path.join(self.repo, CDM_ENTITLEMENTS)
        os.makedirs(os.path.dirname(self.cdm_ent))
        shutil.copy2(os.path.join(REPO, CDM_ENTITLEMENTS), self.cdm_ent)

    def listing(self, *hashes):
        """find-certificate's listing of the Developer ID intermediates, one per hash."""
        with open(self.cas, "w") as f:
            for i, h in enumerate(hashes):
                f.write(f'SHA-256 hash: {h.upper()}\nSHA-1 hash: 00\n'
                        f'keychain: "/Library/Keychains/k{i}.keychain-db"\nversion: 512\n')

    def run_package(self, *args, codesign_err="", session="Aqua", who=None,
                    trust="...verification successful."):
        env = {k: v for k, v in os.environ.items() if k != "CI"}
        env.update(LB_USER_SESSION="1", PATH=f"{self.bin}:{env['PATH']}",
                   LB_TEST_SIGNED=self.signed, LB_TEST_SIGNED_ARGS=self.commands,
                   LB_TEST_CAS=self.cas, LB_TEST_TRUST=trust,
                   LB_TEST_CODESIGN_ERR=codesign_err, LB_TEST_SESSION=session,
                   LB_TEST_WHO=f"{self.me if who is None else who}   console  Nov 29 10:00\n")
        return subprocess.run(
            ["bash", os.path.join(self.repo, "desktop/scripts/package-macos.sh"), *args],
            capture_output=True, text=True, env=env)

    def signed_files(self):
        if not os.path.exists(self.signed):
            return []
        with open(self.signed) as f:
            return [os.path.basename(line.strip()) for line in f]

    def signing_of(self, name):
        """The one codesign --sign command line that signed <name>, a bundle's or file's name."""
        commands = []
        if os.path.exists(self.commands):
            with open(self.commands) as f:
                commands = [line.rstrip("\n") for line in f if line.startswith("--sign ")]
        found = [c for c in commands if c.endswith("/" + name)]
        self.assertEqual(len(found), 1, (name, commands))
        return found[0]


class SigningCheckTest(StandIns):
    """A release run with the Developer ID found, on a tree that goes no further than the signing
    check: it has the CDM helper and its entitlements, which are looked for first, but no bundle
    to read an identifier from."""

    def setUp(self):
        super().setUp()
        os.makedirs(os.path.join(self.repo,
                                 "desktop/third_party/ungoogled-chromium-macos/entitlements"))
        os.makedirs(os.path.join(self.out, "Little Browser.app", FRAMEWORK, "Helpers", CDM_HELPER))
        self.copy_cdm_entitlements()
        self.build(revision=3)

    def release(self, **kwargs):
        return self.run_package("--release", "1.2.3.4-3", **kwargs)

    def test_a_mac_that_signs_goes_on_to_the_app(self):
        result = self.release()
        self.assertIn(f"signing as: {IDENTITY}", result.stdout)
        self.assertNotIn("can't sign", result.stderr)
        self.assertIn("no update signing key", result.stderr)  # the step after signing setup
        self.assertEqual(self.signed_files(), ["signing-check"])

    def test_a_mac_that_cant_sign_stops_before_the_app(self):
        result = self.release(codesign_err="errSecInternalComponent")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"error: this Mac can't sign with {IDENTITY}", result.stderr)
        self.assertIn("codesign: errSecInternalComponent", result.stderr)
        self.assertIn("launchd session: Aqua", result.stderr)
        self.assertIn(f"logged in at the screen: {self.me} (the job runs as {self.me})",
                      result.stderr)
        self.assertNotIn("isn't logged in", result.stderr)
        self.assertIn(f"{PINNED_CA} (G2, the one this script adds) in "
                      '"/Library/Keychains/k0.keychain-db"', result.stderr)
        self.assertIn("trust for code signing: ...verification successful.", result.stderr)
        self.assertIn("clock: ", result.stderr)
        self.assertNotIn("no update signing key", result.stderr)
        self.assertEqual(self.signed_files(), ["signing-check"])

    # The job's user not at the screen: nobody, or someone else.
    def test_the_user_not_logged_in(self):
        for who, shown in (("", "nobody"), ("someone", "someone")):
            result = self.release(codesign_err="errSecInternalComponent", session="Background",
                                  who=who)
            self.assertIn("launchd session: Background", result.stderr, who)
            self.assertIn(f"logged in at the screen: {shown} (the job runs as {self.me})",
                          result.stderr, who)
            self.assertIn(f"{self.me} isn't logged in at the screen", result.stderr, who)
            self.assertIn(f"log {self.me} in", result.stderr, who)

    # Another intermediate in the search list shows up unmarked, next to the one added; none at
    # all says so.
    def test_the_intermediates_found(self):
        other = "ab" * 32
        self.listing(other, PINNED_CA)
        result = self.release(codesign_err="x", trust="CSSMERR_TP_NOT_TRUSTED")
        self.assertIn(f'    {other} in "/Library/Keychains/k0.keychain-db"', result.stderr)
        self.assertIn(f"{PINNED_CA} (G2, the one this script adds) in", result.stderr)
        self.assertIn("trust for code signing: CSSMERR_TP_NOT_TRUSTED", result.stderr)
        self.listing()
        result = self.release(codesign_err="x")
        self.assertIn("search list:\n    none\n", result.stderr)


# The helpers chrome/BUILD.gn builds (chrome_mac_helpers, with cdm-helper.patch's), and how each is
# signed: its codesign options and its entitlements file's name, in ungoogled-chromium-macos's
# entitlements folder unless marked as the repo's own.
HARDENED = "restrict,library,runtime,kill"
HARDENED_NO_LIBRARY_CHECK = "restrict,kill,runtime"
HELPERS = {
    "Little Browser Helper": (HARDENED, None),
    "Little Browser Helper (Alerts)": (HARDENED, None),
    "Little Browser Helper (GPU)": (HARDENED_NO_LIBRARY_CHECK, "helper-gpu-entitlements.plist"),
    "Little Browser Helper (Renderer)": (HARDENED_NO_LIBRARY_CHECK,
                                         "helper-renderer-entitlements.plist"),
    "Little Browser Helper (Plugin)": (HARDENED_NO_LIBRARY_CHECK, "repo"),
    "Little Browser Helper (Aperitif)": (HARDENED, None),
    "Little Browser Helper (Aperitif Alerts)": (HARDENED, None),
    "Little Browser Helper (Aperitif GPU)": (HARDENED_NO_LIBRARY_CHECK,
                                             "helper-gpu-entitlements.plist"),
    "Little Browser Helper (Aperitif Renderer)": (HARDENED_NO_LIBRARY_CHECK,
                                                  "helper-renderer-entitlements.plist"),
}
CDM_HELPER = "Little Browser Helper (Plugin).app"


class HelperSigningTest(StandIns):
    """Signing the app's helpers, on a tree laid out as the build's bundle is. The helper the
    Widevine CDM runs in gets the hardened runtime without library validation, from the repo's own
    entitlements (desktop/patches/lb/cdm-helper.patch builds it); every other helper is signed as
    ungoogled-chromium-macos signs Chromium's, library validation on unless its entitlements say
    otherwise."""

    def setUp(self):
        super().setUp()
        self.ent = os.path.join(self.repo,
                                "desktop/third_party/ungoogled-chromium-macos/entitlements")
        os.makedirs(self.ent)
        for name in ("app", "helper-gpu", "helper-renderer"):
            open(os.path.join(self.ent, f"{name}-entitlements.plist"), "w").close()
        self.copy_cdm_entitlements()
        app = os.path.join(self.out, "Little Browser.app")
        self.bundle(app, "app.littlebrowser")
        os.makedirs(os.path.join(app, "Contents/MacOS"))
        open(os.path.join(app, "Contents/MacOS/Little Browser"), "w").close()
        framework = os.path.join(app, FRAMEWORK)
        os.makedirs(os.path.join(framework, "Resources"))
        with open(os.path.join(framework, "Resources/Info.plist"), "w") as f:
            f.write("app.littlebrowser.framework")
        self.helpers = os.path.join(framework, "Helpers")
        for name in HELPERS:
            self.bundle(os.path.join(self.helpers, name + ".app"), "app.littlebrowser.helper")

    def bundle(self, path, bundle_id):
        """A bundle whose Info.plist (plain text, for the plutil stand-in) holds <bundle_id>."""
        os.makedirs(os.path.join(path, "Contents"))
        with open(os.path.join(path, "Contents/Info.plist"), "w") as f:
            f.write(bundle_id)

    def test_a_release_signs_the_cdm_helper_without_library_validation(self):
        self.build(revision=3)
        result = self.run_package("--release", "1.2.3.4-3")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"Packaged ({IDENTITY}): ", result.stdout)
        for name, (options, entitlements) in HELPERS.items():
            signing = self.signing_of(name + ".app")
            if entitlements is None:
                self.assertIn(f"--options {options} --timestamp", signing, name)
                self.assertNotIn("--entitlements", signing, name)
            else:
                path = self.cdm_ent if entitlements == "repo" else f"{self.ent}/{entitlements}"
                self.assertIn(f"--options {options} --entitlements {path} --timestamp", signing,
                              name)
        self.assertIn(f"--options {HARDENED} --entitlements {self.ent}/app-entitlements.plist "
                      "--requirements", self.signing_of("Little Browser.app"))

    # The keys the signature turns on: without the hardened runtime's library validation Google's
    # CDM loads; the module's own memory is executable but unsigned.
    def test_the_cdm_helpers_entitlements_turn_library_validation_off(self):
        with open(os.path.join(REPO, CDM_ENTITLEMENTS), "rb") as f:
            entitlements = plistlib.load(f)
        self.assertEqual(entitlements, {
            "com.apple.security.cs.disable-library-validation": True,
            "com.apple.security.cs.allow-unsigned-executable-memory": True,
        })

    # An ad-hoc signature has no options (no hardened runtime, so no library validation anywhere)
    # and keeps the entitlements.
    def test_an_ad_hoc_package_keeps_the_cdm_helpers_entitlements(self):
        self.build()
        result = self.run_package()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Packaged (ad-hoc signature): ", result.stdout)
        cdm = self.signing_of(CDM_HELPER)
        self.assertNotIn("--options", cdm)
        self.assertIn(f"--entitlements {self.cdm_ent} ", cdm)
        plain = self.signing_of("Little Browser Helper.app")
        self.assertNotIn("--options", plain)
        self.assertNotIn("--entitlements", plain)

    # A build without the helper would be packaged with Widevine unable to load: refused before
    # the Developer ID is set up (no signing check either) and before the build is touched.
    def test_a_build_without_the_cdm_helper_is_refused_before_signing_is_set_up(self):
        shutil.rmtree(os.path.join(self.helpers, CDM_HELPER))
        self.build(revision=3)
        result = self.run_package("--release", "1.2.3.4-3")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"no CDM helper at {os.path.join(self.helpers, CDM_HELPER)}", result.stderr)
        self.assertIn("cdm-helper.patch", result.stderr)
        self.assertNotIn("signing as:", result.stdout)
        self.assertEqual(self.signed_files(), [])
        self.build()
        result = self.run_package()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no CDM helper at", result.stderr)
        self.assertEqual(self.signed_files(), [])

    def test_the_cdm_helpers_entitlements_come_from_the_repo(self):
        os.remove(self.cdm_ent)
        for args in (("--release", "1.2.3.4-3"), ()):
            self.build(revision=3 if args else None)
            result = self.run_package(*args)
            self.assertNotEqual(result.returncode, 0, args)
            self.assertIn(f"no entitlements for the CDM helper at {self.cdm_ent}", result.stderr)
            self.assertNotIn("signing as:", result.stdout)
            self.assertEqual(self.signed_files(), [])


if __name__ == "__main__":
    unittest.main()
