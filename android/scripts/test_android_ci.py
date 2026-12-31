# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

"""The Android build and release jobs in .gitlab-ci.yml: one per CPU Google Play serves (arm64 for
phones, tablets and Arm Chromebooks, x64 for Intel and AMD Chromebooks), each a CPU build.sh builds,
and android-play, which releases them all on Google Play."""

import os
import re
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from testing import executable  # noqa: E402

ANDROID = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO = os.path.dirname(ANDROID)
BUILD_SH = os.path.join(ANDROID, "scripts", "build.sh")


def jobs(ci):
    """Top-level keys of a GitLab CI file, each with the text of its block."""
    parts = re.split(r"(?m)^([.\w-]+):(?:[ \t]+#.*)?\n", ci)
    return dict(zip(parts[1::2], parts[2::2]))


class AndroidCiTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(os.path.join(REPO, ".gitlab-ci.yml")) as f:
            cls.jobs = jobs(f.read())

    def cpu(self, job):
        block = self.jobs[job]
        self.assertRegex(block, r"(?m)^  extends: \.android$", job)
        return re.search(r"(?m)^    LB_ANDROID_CPU: (\S+)$", block).group(1)

    def test_a_job_per_cpu(self):
        android = sorted(j for j in self.jobs if re.fullmatch(r"android-(arm64|x64)", j))
        self.assertEqual(android, ["android-arm64", "android-x64"])
        self.assertEqual(self.cpu("android-arm64"), "arm64")
        self.assertEqual(self.cpu("android-x64"), "x64")

    def test_every_job_cpu_is_one_build_sh_builds(self):
        with open(BUILD_SH) as f:
            accepted = re.search(r'case "\$CPU" in ([\w|]+)\)', f.read()).group(1).split("|")
        for job in ("android-arm64", "android-x64"):
            self.assertIn(self.cpu(job), accepted, job)

    def test_the_template_builds_and_keeps_the_jobs_cpu(self):
        block = self.jobs[".android"]
        self.assertRegex(block, r"(?m)^  extends: \.linux-chromium$")
        self.assertRegex(block, r'(?m)^    - android/scripts/build\.sh "\$LB_ANDROID_CPU" \|\| build_status=\$\?$')
        # build.sh writes the APK to out/<cpu>/apks/.
        self.assertIn("android/build/src/out/$LB_ANDROID_CPU/apks/ChromePublic.apk", block)

    def test_merge_requests_that_touch_the_browser_build_arm64(self):
        block = self.jobs["android-arm64"]
        rules = block[block.index("  rules:\n"):block.index("  variables:\n")]
        match = re.fullmatch(
            r'  rules:\n'
            r'    - if: \$CI_PIPELINE_SOURCE == "merge_request_event"\n'
            r'      changes: \[([^\]]*)\]\n'
            r'    - !reference \[\.android, rules\]\n', rules)   # automatic first, manual otherwise
        self.assertTrue(match, rules)
        patterns = [p.strip() for p in match.group(1).split(",")]
        for path in ("chromium/**/*", "android/args/**/*", "android/patches/**/*",
                     "android/scripts/**/*", "branding/exports/android/**/*", "core/lb-core/**/*",
                     "desktop/scripts/linux-build-host.sh", ".gitlab-ci.yml"):
            self.assertIn(path, patterns)

    def test_x64_is_manual(self):
        self.assertNotIn("rules:", self.jobs["android-x64"])
        self.assertRegex(self.jobs[".android"],
                         r"(?m)^    - when: manual\n      allow_failure: true\n  script:")

    # ------------------------------------------------------------------ the release chain
    TAG_RULE = re.compile(r"(?m)^    - if: \$CI_COMMIT_TAG =~ (/.*/)$")

    def tag_rule(self, job):
        m = self.TAG_RULE.search(self.jobs[job])
        self.assertIsNotNone(m, job)
        return m.group(1)

    def field(self, job, name):
        m = re.search(rf"(?m)^    {name}: (.+)$", self.jobs[job])
        return m.group(1) if m else None

    # A release tag builds on the release runners, never the merge-request ones, whose cache a
    # merge request can write; every other pipeline on the merge-request ones. The runner comes from
    # the workflow's rules, since a job's tags are expanded from pipeline variables.
    def test_a_release_tag_builds_on_the_release_runners(self):
        rule = self.tag_rule(".android")
        block = self.jobs[".android"]
        self.assertIn("  tags: [$LB_ANDROID_RUNNER]\n", block)
        self.assertRegex(block, r"(?m)^  rules:\n    - if: \$CI_COMMIT_TAG =~ " + re.escape(rule) +
                         r"\n      variables:\n        SCCACHE_S3_KEY_PREFIX: sccache/release/\n"
                         r"      needs: \[\]\n    - when: manual$")
        self.assertIn("SCCACHE_S3_KEY_PREFIX: sccache/release/", self.jobs[".linux-chromium-release"])
        self.assertIn("tags: [lb-linux-release]", self.jobs[".linux-chromium-release"])
        workflow = self.jobs["workflow"]
        runners = re.findall(r"(?m)^    - if: (.+)\n(?:      when: never.*\n)?"
                             r"(?:      variables: \{LB_ANDROID_RUNNER: (\S+)\}\n)?", workflow)
        self.assertEqual(runners, [
            ('$CI_PIPELINE_SOURCE == "merge_request_event"', "lb-linux-build"),
            ('$CI_COMMIT_BRANCH && $CI_OPEN_MERGE_REQUESTS && $CI_PIPELINE_SOURCE == "push"', ""),
            ("$CI_COMMIT_BRANCH == $CI_DEFAULT_BRANCH", "lb-linux-build"),
            ("$CI_COMMIT_BRANCH", "lb-linux-build"),
            ("$CI_COMMIT_TAG =~ " + rule, "lb-linux-release"),
            ("$CI_COMMIT_TAG", "lb-linux-build")])
        self.assertIn("android/build/src/out/$LB_ANDROID_CPU/apks/ChromePublic.aab", block)

    def test_each_cpus_chain(self):
        for cpu in ("arm64", "x64"):
            # The APK's publishing needs only the package job, never Google Play's.
            chain = [(f"android-{cpu}-package", ".android-package", f"android-{cpu}"),
                     (f"android-{cpu}-internal", ".android-internal",
                      f"android-{cpu}-package"),
                     (f"android-{cpu}-publish", ".android-publish", f"android-{cpu}-package"),
                     (f"android-{cpu}-release", ".release", f"android-{cpu}-publish")]
            for job, template, before in chain:
                self.assertIn(f"extends: {template}", self.jobs[job], job)
                self.assertRegex(self.jobs[job], rf"(?m)^  needs: \[{re.escape(before)}\]$", job)
            for job in (f"android-{cpu}-package", f"android-{cpu}-internal", f"android-{cpu}-publish"):
                self.assertEqual(self.field(job, "LB_ANDROID_CPU"), cpu, job)
            self.assertEqual(self.field(f"android-{cpu}-release", "LB_BUILD"), f"android-{cpu}")

    # Google Play gets a release's builds together, once every CPU's APK is out.
    def test_one_job_releases_every_cpu_on_play(self):
        self.assertEqual([j for j in self.jobs if re.search(r"-play$", j)], ["android-play"])
        cpus = re.findall(r"(?m)^android-(\w+)$", "\n".join(self.jobs))
        cpus = [c for c in cpus if f"android-{c}-package" in self.jobs]
        self.assertEqual(cpus, ["arm64", "x64"])
        needs = re.search(r"(?m)^  needs: \[(.*)\]$", self.jobs["android-play"]).group(1).split(", ")
        self.assertEqual(sorted(needs), sorted(f"android-{c}-{step}" for c in cpus
                                               for step in ("publish", "package")))
        with open(os.path.join(ANDROID, "scripts", "play-android.sh")) as f:
            promoted = re.search(r'"promote 2 "\) CPUS=\((.*?)\)', f.read()).group(1).split()
        self.assertEqual(promoted, cpus)

    def section(self, job, key):
        """<key>'s text in <job>, its own or the one it extends, without comments; "" for none."""
        block = re.sub(r"(?m)(^|[ \t]+)#.*$", "", self.jobs[job])
        own = re.search(rf"(?m)^  {key}:(.*(?:\n(?:   .*|  -.*|))*)", block)
        if own:
            return own.group(1)
        parents = re.search(r"(?m)^  extends: (.*)$", block)
        for parent in reversed(re.findall(r"[.\w-]+", parents.group(1)) if parents else []):
            text = self.section(parent, key)
            if text:
                return text
        return ""

    # GitLab gives a job the artifacts of the jobs its `needs` names, not of the jobs those need:
    # a job that reads a signed file, itself or in a script, names the package job that makes it.
    def test_jobs_that_read_a_signed_file_need_the_package_job(self):
        signed = r"LittleBrowser-(?:android|macos)-"
        scripts = {}
        for folder in ("android/scripts", "desktop/scripts"):
            for name in os.listdir(os.path.join(REPO, folder)):
                if name.endswith(".sh"):
                    with open(os.path.join(REPO, folder, name), encoding="utf-8") as f:
                        scripts[f"{folder}/{name}"] = f.read()
        readers = [path for path, text in scripts.items() if re.search(signed, text)]
        checked = []
        for job in self.jobs:
            if re.fullmatch(r"\w+-(arm64|x64)(-package)?", job):   # makes them
                continue
            # A job without a CPU in its name reads every CPU's.
            name = re.match(r"(android|macos)(?:-(arm64|x64))?-", job)
            script = self.section(job, "script")
            if not name or not (re.search(signed, script) or any(r in script for r in readers)):
                continue
            needs = self.section(job, "needs")
            for cpu in [name[2]] if name[2] else ("arm64", "x64"):
                self.assertRegex(needs, rf"(?<![\w-]){name[1]}-{cpu}-package(?![\w-])", job)
            self.assertNotIn("artifacts: false", needs, job)
            # Either would replace the list above.
            self.assertNotIn("needs:", self.section(job, "rules"), job)
            self.assertEqual(self.section(job, "dependencies"), "", job)
            checked.append(job)
        for job in ("android-arm64-internal", "android-arm64-publish", "android-play",
                    "android-x64-internal", "android-x64-publish",
                    "macos-arm64-publish", "macos-x64-publish"):
            self.assertIn(job, checked)
        for cpu in ("arm64", "x64"):
            artifacts = self.section(f"android-{cpu}-package", "artifacts")
            for ext in ("apk", "aab"):
                self.assertIn(f"- android/build/LittleBrowser-android-$LB_ANDROID_CPU.{ext}\n", artifacts)

    def test_package_and_publish(self):
        rule = self.tag_rule(".android")
        package, publish = self.jobs[".android-package"], self.jobs[".android-publish"]
        internal, play = self.jobs[".android-internal"], self.jobs["android-play"]
        for job in (".android-package", ".android-internal", ".android-publish", "android-play"):
            self.assertEqual(self.tag_rule(job), rule, job)
        self.assertNotIn("when: manual", package)               # internal testing starts at once
        self.assertNotIn("when: manual", internal)
        # Play's internal track fails until Play has the app's first build: it stops nothing.
        self.assertRegex(internal, re.escape(rule) + r"\n      allow_failure: true")
        self.assertRegex(publish, re.escape(rule) + r"\n      when: manual")   # a person publishes
        self.assertRegex(play, re.escape(rule) + r"\n      when: manual")
        self.assertIn("resource_group: downloads", publish)      # with macOS's: one releases.json writer
        for block in (internal, play):                           # and one Google Play edit at a time
            self.assertIn("resource_group: downloads", block)
        self.assertNotIn("play", package)                        # signing touches no Play
        self.assertNotIn("play", publish)
        self.assertIn('android/scripts/play-android.sh upload "${CI_COMMIT_TAG#v}" "$LB_ANDROID_CPU"', internal)
        self.assertIn('android/scripts/play-android.sh promote "${CI_COMMIT_TAG#v}"\n', play)
        for job, mode in ((".android-package", "package"), (".android-publish", "publish"),
                          (".android-internal", "play"), ("android-play", "play")):
            self.assertEqual(self.section(job, "tags").strip(), "[lb-linux-protected]", job)
            self.assertIn("aud: sts.amazonaws.com", self.section(job, "id_tokens"), job)
            before = self.section(job, "before_script")
            self.assertIn(f"- android/scripts/release-host.sh {mode}\n", before, job)
            self.assertIn("- !reference [.android-secrets, script]", before, job)
            self.assertIn("- rm -rf /tmp/lb-keys ", self.section(job, "after_script"), job)
        self.assertIn('android/scripts/package-android.sh "${CI_COMMIT_TAG#v}" "$LB_ANDROID_CPU"', package)
        self.assertIn('android/scripts/publish-android.sh "${CI_COMMIT_TAG#v}" "$LB_ANDROID_CPU"', publish)
        self.assertIn("android/build/LittleBrowser-android-$LB_ANDROID_CPU.aab", package)
        self.assertIn("GIT_DEPTH: 0", publish)                    # the release notes read history

    # Each job reads only the secrets its script uses.
    def test_secrets(self):
        self.assertEqual(self.field("android-arm64-package", "LB_ANDROID_SECRETS"),
                         "android-app-signing android-upload")
        self.assertEqual(self.field("android-x64-package", "LB_ANDROID_SECRETS"),
                         "android-app-signing android-upload")
        self.assertEqual(self.field(".android-publish", "LB_ANDROID_SECRETS"), "fdroid-repo")
        for job in (".android-internal", "android-play"):
            self.assertEqual(self.field(job, "LB_ANDROID_SECRETS"), "play-service-account", job)
        secrets = self.jobs[".android-secrets"]
        self.assertIn('AWS_ROLE_ARN="${LB_ANDROID_SIGNING_ROLE_ARN:?}"', secrets)
        # In a subshell, so the job's later steps use the runner's own role.
        self.assertRegex(secrets, r"(?s)\(\n\s+export AWS_ROLE_ARN.*fetch-secrets\.sh.*\n\s+\)")

    # The classpath is the same for every CPU, so one job makes it.
    def test_only_the_arm64_job_makes_the_java_classpath(self):
        line = re.search(r"(?m)^    - (if .*java_classpath\.py.*)$", self.jobs[".android"]).group(1)
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, "log")
            executable(os.path.join(tmp, "python3"), f'#!/bin/sh\necho "$@" >> {log}\n')
            for cpu in ("arm64", "x64"):
                env = dict(os.environ, PATH=f"{tmp}:{os.environ['PATH']}", LB_ANDROID_CPU=cpu)
                subprocess.run(["bash", "-c", line], env=env, check=True)
            with open(log) as f:
                self.assertEqual(f.read(), "android/scripts/java_classpath.py "
                                           "android/build/src/out/arm64 java-classpath.tar.gz\n")

    # What Google Play reads a release's crash stacks with: the build job keeps the two files where
    # bundle_crash_files.py looks for them, and makes the second only when there is a bundle.
    def test_a_release_keeps_plays_crash_files(self):
        block = self.jobs[".android"]
        apks = "android/build/src/out/$LB_ANDROID_CPU/apks"
        for name in ("mapping", "symbols.zip"):
            self.assertIn(f"      - {apks}/ChromePublic.aab.{name}\n", block)
        line = re.search(r"(?m)^    - (if .*native_symbols\.py.*)$", block).group(1)
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, "log")
            executable(os.path.join(tmp, "python3"), f'#!/bin/sh\necho "$@" >> {log}\nexit 1\n')
            env = dict(os.environ, PATH=f"{tmp}:{os.environ['PATH']}", LB_ANDROID_CPU="x64")
            run = ["bash", "-eo", "pipefail", "-c", line]
            subprocess.run(run, env=env, cwd=tmp, check=True)
            self.assertFalse(os.path.exists(log))
            out = "android/build/src/out/x64"
            os.makedirs(os.path.join(tmp, out, "apks"))
            open(os.path.join(tmp, out, "apks/ChromePublic.aab"), "w").close()
            subprocess.run(run, env=env, cwd=tmp, check=True)   # its failure isn't the job's
            with open(log) as f:
                self.assertEqual(f.read(), "android/scripts/native_symbols.py android/build/src "
                                           f"{out} {out}/apks/ChromePublic.aab "
                                           f"{out}/apks/ChromePublic.aab.symbols.zip\n")

    # A build whose tests fail still makes the classpath and the symbols `when: always` keeps,
    # and still fails the job.
    def test_a_failed_build_keeps_its_artifacts_and_fails(self):
        block = self.jobs[".android"]
        script = block[block.index("  script:\n"):block.index("  artifacts:\n")]
        lines = re.findall(r"(?m)^    - (.*)$", script)
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, "log")

            def fake(rel, body):
                executable(os.path.join(tmp, rel),
                           f'#!/bin/sh\necho "$(basename "$0")" >> {log}\n{body}')

            fake("android/scripts/fetch.sh", "")
            fake("android/build/src/build/install-build-deps.sh", "")
            apks = "android/build/src/out/arm64/apks"
            fake("android/scripts/build.sh", f"mkdir -p {apks} && touch {apks}/ChromePublic.aab\nexit 1\n")
            fake("bin/python3", "")
            fake("android/build/src/third_party/llvm-build/Release+Asserts/bin/llvm-nm",
                 "echo '0000 T f'\n")
            env = dict(os.environ, PATH=f"{tmp}/bin:{os.environ['PATH']}", LB_ANDROID_CPU="arm64")
            env.pop("CI_COMMIT_TAG", None)
            # GitLab runs a job's script lines in one bash, with errexit and pipefail on.
            result = subprocess.run(["bash", "-eo", "pipefail", "-c", "\n".join(lines)],
                                    cwd=tmp, env=env)
            self.assertEqual(result.returncode, 1)
            with open(log) as f:
                self.assertEqual(f.read().split(), ["fetch.sh", "install-build-deps.sh",
                                                    "build.sh", "python3", "llvm-nm", "python3"])
            self.assertTrue(os.path.getsize(os.path.join(tmp, "libchrome-symbols.txt.gz")))


class BuildCpuTest(unittest.TestCase):
    # A CPU build.sh doesn't build fails before it looks at the tree.
    def test_another_cpu_is_refused(self):
        for cpu in ("x86", "arm", "aarch64", "x86_64"):
            result = subprocess.run(["bash", BUILD_SH, cpu], capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0, cpu)
            self.assertIn("usage: build.sh [arm64|x64]", result.stderr, cpu)


if __name__ == "__main__":
    unittest.main()
