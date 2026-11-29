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
tools play the Mac."""

import os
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
IDENTITY = "Developer ID Application: Test Dev (ABCDE12345)"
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
    # Logs what it signs; fails with LB_TEST_CODESIGN_ERR as its error when that is set.
    "codesign": """#!/bin/sh
for last; do :; done
echo "$last" >> "$LB_TEST_SIGNED"
[ -z "$LB_TEST_CODESIGN_ERR" ] && exit 0
echo "$LB_TEST_CODESIGN_ERR" >&2
exit 1
""",
    "launchctl": '#!/bin/sh\necho "$LB_TEST_SESSION"\n',
    "who": '#!/bin/sh\nprintf "$LB_TEST_WHO"\n',
}


class SigningCheckTest(PackageTree):
    """A release run with the Developer ID found, on a Mac the stand-ins describe."""

    def setUp(self):
        super().setUp()
        os.makedirs(os.path.join(self.repo,
                                 "desktop/third_party/ungoogled-chromium-macos/entitlements"))
        for name, body in STUBS.items():
            path = os.path.join(self.bin, name)
            with open(path, "w") as f:
                f.write(body)
            os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)
        self.signed = os.path.join(self.repo, "signed.log")
        self.cas = os.path.join(self.repo, "cas.txt")
        self.me = subprocess.run(["id", "-un"], capture_output=True, text=True).stdout.strip()
        self.listing(PINNED_CA)
        self.build(revision=3)

    def listing(self, *hashes):
        """find-certificate's listing of the Developer ID intermediates, one per hash."""
        with open(self.cas, "w") as f:
            for i, h in enumerate(hashes):
                f.write(f'SHA-256 hash: {h.upper()}\nSHA-1 hash: 00\n'
                        f'keychain: "/Library/Keychains/k{i}.keychain-db"\nversion: 512\n')

    def release(self, codesign_err="", session="Aqua", who=None, trust="...verification successful."):
        env = {k: v for k, v in os.environ.items() if k != "CI"}
        env.update(LB_USER_SESSION="1", PATH=f"{self.bin}:{env['PATH']}",
                   LB_TEST_SIGNED=self.signed, LB_TEST_CAS=self.cas, LB_TEST_TRUST=trust,
                   LB_TEST_CODESIGN_ERR=codesign_err, LB_TEST_SESSION=session,
                   LB_TEST_WHO=f"{self.me if who is None else who}   console  Nov 29 10:00\n")
        return subprocess.run(
            ["bash", os.path.join(self.repo, "desktop/scripts/package-macos.sh"),
             "--release", "1.2.3.4-3"], capture_output=True, text=True, env=env)

    def signed_files(self):
        if not os.path.exists(self.signed):
            return []
        with open(self.signed) as f:
            return [os.path.basename(line.strip()) for line in f]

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


if __name__ == "__main__":
    unittest.main()
