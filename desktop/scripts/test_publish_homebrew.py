# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for publish-homebrew.sh, against a stand-in `aws` (the deploy key), a stand-in `ssh` that
checks how the script connects and then serves a local bare repository as the tap, and
releases.json as a file:// address: python3 -I -m unittest discover -s desktop/scripts. Needs bash
and git."""

import json
import os
import re
import shutil
import stat
import subprocess
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(SCRIPTS))
PUBLISH = os.path.join(SCRIPTS, "publish-homebrew.sh")
CASK = "Casks/little-browser.rb"
with open(os.path.join(REPO, "chromium", "VERSIONS")) as _f:
    CHROMIUM = re.search(r"^CHROMIUM_VERSION=(\S+)", _f.read(), re.M).group(1)
GITHUB_HOST_KEY = ("github.com ssh-ed25519 "
                   "AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl")

# The deploy key, or Secrets Manager's answer while the secret has no value ($STUB/no-key) or
# when the role may not read it ($STUB/denied).
AWS = """#!/bin/sh
case "$*" in
  *"secretsmanager get-secret-value --secret-id little-browser/homebrew/tap-deploy-key"*)
    if [ -f "$STUB/no-key" ]; then
      echo "An error occurred (ResourceNotFoundException) when calling the GetSecretValue" \
           "operation: Secrets Manager can't find the specified secret value for staging" \
           "label: AWSCURRENT" >&2
      exit 254
    fi
    if [ -f "$STUB/denied" ]; then
      echo "An error occurred (AccessDeniedException) when calling the GetSecretValue" \
           "operation: not authorized" >&2
      exit 254
    fi
    printf '%s\\n' "-----BEGIN OPENSSH PRIVATE KEY-----" "c3R1Yg==" \
                   "-----END OPENSSH PRIVATE KEY-----" ;;
  *) echo "unexpected aws $*" >&2; exit 9 ;;
esac
"""

# Stands in for ssh to github.com: refuses unless the script passes the deploy key (a private
# file holding it), the pinned host key and strict host-key checking, then runs git's command on
# the local repository the address names.
SSH = """#!/bin/sh
echo "$*" >> "$STUB/ssh.log"
key= hosts= strict= only= host=
while [ $# -gt 1 ]; do
  case "$1" in
    -i) key="$2"; shift 2 ;;
    -o) case "$2" in
          StrictHostKeyChecking=yes) strict=1 ;;
          IdentitiesOnly=yes) only=1 ;;
          UserKnownHostsFile=*) hosts="${2#UserKnownHostsFile=}" ;;
        esac
        shift 2 ;;
    -p) shift 2 ;;
    *) host="$1"; shift ;;
  esac
done
fail() { echo "fake ssh: $*" >&2; exit 255; }
[ "$host" = git@github.com ] || fail "connects to $host"
[ -n "$strict" ] && [ -n "$only" ] || fail "no StrictHostKeyChecking=yes or IdentitiesOnly=yes"
[ "$(cat "$hosts")" = "$GITHUB_HOST_KEY" ] || fail "known_hosts isn't the pinned GitHub key"
case "$(ls -l "$key")" in -rw-------*) ;; *) fail "the key file isn't private" ;; esac
grep -q "BEGIN OPENSSH PRIVATE KEY" "$key" || fail "the key file holds no key"
exec sh -c "git ${1#git-}"
"""


def version(revision):
    return "%s-%d" % (CHROMIUM, revision)


@unittest.skipUnless(shutil.which("git"), "needs git")
class PublishHomebrewTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="lb-homebrew-")
        self.addCleanup(shutil.rmtree, self.dir)
        self.host = "file://" + os.path.join(self.dir, "downloads")
        os.makedirs(os.path.join(self.dir, "downloads"))
        os.makedirs(os.path.join(self.dir, "bin"))
        for name, text in (("aws", AWS), ("ssh", SSH)):
            path = os.path.join(self.dir, "bin", name)
            with open(path, "w") as f:
                f.write(text)
            os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)
        self.tap = self.bare_tap("main")

    def bare_tap(self, head, name="tap.git"):
        """An empty bare repository whose HEAD names `head`, whatever git's own default."""
        path = os.path.join(self.dir, name)
        self.run_git("init", "--quiet", "--bare", path)
        self.run_git("--git-dir", path, "symbolic-ref", "HEAD", "refs/heads/" + head)
        return path

    def run_git(self, *args):
        env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        return subprocess.run(["git"] + list(args), check=True, capture_output=True, text=True,
                              env=env).stdout

    def listed(self, *releases):
        """releases.json with each (revision, archs[, updater]): a build has the updater unless
        `updater` is False."""
        entries = []
        for revision, archs, *updater in releases:
            v = version(revision)
            files = []
            for a in archs:
                f = {"platform": "macos", "arch": a, "size": 1, "sha256": "sha-%s-%s" % (v, a),
                     "url": "%s/%s/LittleBrowser-%s-macos-%s.dmg" % (self.host, v, v, a)}
                if not updater or updater[0]:
                    f["update"] = {"url": "", "bundle_version": "", "ed_signature": "",
                                   "minimum_system_version": "13.0"}
                files.append(f)
            entries.append({"version": v, "date": "2026-11-28", "channel": "beta", "files": files})
        with open(os.path.join(self.dir, "downloads", "releases.json"), "w") as f:
            json.dump({"releases": entries}, f)

    def publish(self, revision, build, check=True, tap=None, **env):
        run_env = dict(os.environ, PATH="%s/bin:%s" % (self.dir, os.environ["PATH"]),
                       STUB=self.dir, GITHUB_HOST_KEY=GITHUB_HOST_KEY,
                       LB_DOWNLOADS_URL=self.host,
                       LB_HOMEBREW_TAP_URL="ssh://git@github.com" + (tap or self.tap),
                       LB_AWS_REGION="ap-southeast-2", LB_BOT_NAME="Little Browser bot",
                       LB_BOT_EMAIL="bot@example.invalid", LB_RELEASES_WAIT="0",
                       GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        for k in ("LB_DRY_RUN", "CI_SERVER_HOST"):
            run_env.pop(k, None)
        run_env.update(env)
        run_env = {k: v for k, v in run_env.items() if v is not None}
        result = subprocess.run(["bash", PUBLISH, version(revision), build], env=run_env,
                                capture_output=True, text=True)
        if check:
            self.assertEqual(result.returncode, 0, result.stderr)
        return result

    def commits(self, tap=None):
        try:
            return self.run_git("--git-dir", tap or self.tap, "log", "--format=%s",
                                "refs/heads/main").split("\n")[:-1]
        except subprocess.CalledProcessError:
            return []

    def cask(self, tap=None):
        return self.run_git("--git-dir", tap or self.tap, "show", "main:" + CASK)

    def test_first_publish_creates_main_with_the_cask_over_ssh(self):
        self.listed((5, ["arm64"]))
        out = self.publish(5, "macos-arm64").stdout
        self.assertIn("pushed the cask", out)
        self.assertEqual(self.commits(), ["little-browser %s (macos-arm64)" % version(5)])
        self.assertIn('version "%s"' % version(5), self.cask())
        self.assertEqual(self.run_git("--git-dir", self.tap, "log", "-1", "--format=%an <%ae>",
                                      "main").strip(),
                         "Little Browser bot <bot@example.invalid>")
        with open(os.path.join(self.dir, "ssh.log")) as f:
            self.assertIn("git-receive-pack", f.read())

    def test_a_later_build_updates_and_a_rerun_changes_nothing(self):
        self.listed((5, ["arm64"]))
        self.publish(5, "macos-arm64")
        self.listed((5, ["arm64", "x64"]))
        self.publish(5, "macos-x64")
        self.assertIn("on_intel do", self.cask())
        self.assertNotIn("depends_on arch", self.cask())
        out = self.publish(5, "macos-x64").stdout
        self.assertIn("nothing to push", out)
        self.assertEqual(len(self.commits()), 2)

    # The tap's own default branch doesn't matter: the cask goes on main, on top of what is there.
    def test_main_is_updated_whatever_the_taps_default_branch(self):
        tap = self.bare_tap("master", "other.git")
        work = os.path.join(self.dir, "work")
        self.run_git("init", "--quiet", "--initial-branch=main", work)
        with open(os.path.join(work, "LICENSE"), "w") as f:
            f.write("MPL-2.0\n")
        self.run_git("-C", work, "add", "LICENSE")
        self.run_git("-C", work, "-c", "user.name=t", "-c", "user.email=t@example.invalid",
                     "commit", "--quiet", "-m", "Licence")
        self.run_git("-C", work, "push", "--quiet", tap, "main")
        self.listed((5, ["arm64"]))
        self.publish(5, "macos-arm64", tap=tap)
        self.listed((5, ["arm64", "x64"]))
        self.publish(5, "macos-x64", tap=tap)
        self.assertEqual(self.commits(tap)[-1], "Licence")
        self.assertEqual(len(self.commits(tap)), 3)
        self.assertIn("MPL-2.0", self.run_git("--git-dir", tap, "show", "main:LICENSE"))

    # A late or retried job whose releases.json is older than the tap's cask never takes it back.
    def test_a_stale_releases_json_never_takes_the_cask_back(self):
        self.listed((6, ["arm64", "x64"]), (5, ["arm64", "x64"]))
        self.publish(6, "macos-x64")
        before = self.cask()
        self.listed((5, ["arm64", "x64"]))     # a cached copy from before 6 was published
        result = self.publish(5, "macos-arm64", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("older than expected", result.stderr)
        self.assertEqual(self.cask(), before)

    # A build without the updater (packaged without the update key) is never offered.
    def test_a_download_only_build_leaves_the_cask_as_it_is(self):
        self.listed((5, ["arm64"]))
        self.publish(5, "macos-arm64")
        self.listed((6, ["arm64"], False), (5, ["arm64"]))
        out = self.publish(6, "macos-arm64").stdout
        self.assertIn("nothing to push", out)
        self.assertIn('version "%s"' % version(5), self.cask())

    def test_stops_when_releases_json_never_lists_the_build(self):
        self.listed((4, ["arm64"]))
        result = self.publish(5, "macos-arm64", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("doesn't list %s's macos-arm64 build" % version(5), result.stderr)
        self.assertEqual(self.commits(), [])

    def test_no_key_yet_prints_the_cask_and_pushes_nothing(self):
        open(os.path.join(self.dir, "no-key"), "w").close()
        self.listed((5, ["arm64"]))
        result = self.publish(5, "macos-arm64")
        self.assertIn("has no value yet", result.stderr)
        self.assertIn('cask "little-browser"', result.stdout)
        self.assertEqual(self.commits(), [])

    def test_a_key_it_may_not_read_stops(self):
        open(os.path.join(self.dir, "denied"), "w").close()
        self.listed((5, ["arm64"]))
        result = self.publish(5, "macos-arm64", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("AccessDeniedException", result.stderr)
        self.assertEqual(self.commits(), [])

    def test_dry_run_needs_no_key_or_tap(self):
        self.listed((5, ["arm64"]))
        result = self.publish(5, "macos-arm64", LB_DRY_RUN="1", LB_HOMEBREW_TAP_URL=None,
                              LB_AWS_REGION=None, PATH=os.environ["PATH"])
        self.assertIn("dry run", result.stdout)
        self.assertIn('version "%s"' % version(5), result.stdout)
        self.assertEqual(self.commits(), [])

    # Each is checked before anything runs, and the failure is a failure under any bash.
    def test_a_missing_variable_stops(self):
        self.listed((5, ["arm64"]))
        for name in ("LB_DOWNLOADS_URL", "LB_HOMEBREW_TAP_URL", "LB_AWS_REGION"):
            with self.subTest(name):
                result = self.publish(5, "macos-arm64", check=False, **{name: None})
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("%s is not set" % name, result.stderr)
        self.assertEqual(self.commits(), [])

    def test_the_bot_is_the_author_without_its_variables(self):
        self.listed((5, ["arm64"]))
        self.publish(5, "macos-arm64", LB_BOT_NAME=None, LB_BOT_EMAIL=None,
                     CI_SERVER_HOST="gitlab.example")
        self.assertEqual(self.run_git("--git-dir", self.tap, "log", "-1", "--format=%an <%ae>",
                                      "main").strip(),
                         "Little Browser bot <bot@users.noreply.gitlab.example>")

    def test_rejects_other_versions_and_builds(self):
        self.listed((5, ["arm64"]))
        result = subprocess.run(["bash", PUBLISH, "v" + version(5), "macos-arm64"],
                                capture_output=True, text=True,
                                env=dict(os.environ, LB_DOWNLOADS_URL=self.host))
        self.assertNotEqual(result.returncode, 0)
        result = self.publish(5, "android-arm64", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("macos-arm64 or macos-x64", result.stderr)
        self.assertEqual(self.commits(), [])


if __name__ == "__main__":
    unittest.main()
