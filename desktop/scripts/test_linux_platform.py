# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for the Linux platform entry (desktop/platforms/linux.sh): it builds on x64 hosts only and
cross-compiles arm64; its toolchains are Chromium's own, downloaded from the real address that
domain substitution rewrote, with every architecture's sysroot; Node.js comes at the tree's version
and only with nodejs.org's checksum; esbuild at the exact version DevTools pins; the prebuild puts
the tools where the build runs them, repoints the Linux repo's /usr/bin paths, puts Node.js on PATH
and compiles gn with Chromium's clang; run.sh starts the build.
Stand-in tools on PATH and stand-in tree scripts play the machine and the tree."""

import hashlib
import io
import os
import shlex
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(SCRIPTS))
DESKTOP = os.path.join(REPO, "desktop")
LINUX = os.path.join(DESKTOP, "platforms", "linux.sh")
LIB = os.path.join(REPO, "chromium", "scripts", "lib.sh")
VERSIONS = os.path.join(REPO, "chromium", "VERSIONS")
BUCKET = "https://commondatastorage.googleapis.com/chromium-browser-clang"


def write(path, text, executable=False):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    if executable:
        os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)


def read(path):
    with open(path) as f:
        return f.read()


class LinuxEntryTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-linux-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.bin = os.path.join(self.tmp, "bin")
        self.src = os.path.join(self.tmp, "src")
        self.build = os.path.join(self.tmp, "build")
        self.machine("x86_64")

    def machine(self, name):
        # host_arch reads uname -m (and, on macOS, whether the shell runs under Rosetta).
        write(os.path.join(self.bin, "uname"),
              f'#!/bin/sh\n[ "$1" = -m ] && echo {name} || echo Linux\n', executable=True)
        write(os.path.join(self.bin, "sysctl"), "#!/bin/sh\nexit 1\n", executable=True)

    def tool(self, name, body="exit 0", where=None):
        path = os.path.join(where or self.bin, name)
        write(path, "#!/bin/bash\n" + body + "\n", executable=True)
        return path

    def run_entry(self, script, check=True, path=None):
        full = (f"set -euo pipefail\nsource {shlex.quote(VERSIONS)}\nsource {shlex.quote(LIB)}\n"
                f"source {shlex.quote(LINUX)}\nSRC={shlex.quote(self.src)}\n"
                f"BUILD={shlex.quote(self.build)}\n{script}")
        env = dict(os.environ, PATH=path or (self.bin + os.pathsep + os.environ["PATH"]))
        env.pop("CDS_CLANG_BUCKET_OVERRIDE", None)
        result = subprocess.run(["bash", "-c", full], capture_output=True, text=True, env=env)
        if check and result.returncode != 0:
            raise AssertionError(f"bash failed ({result.returncode}):\n{result.stderr}")
        return result


class HostTest(LinuxEntryTest):
    def test_builds_on_x64_hosts(self):
        self.assertEqual(self.run_entry("linux_check_host && echo ok").stdout.strip(), "ok")

    def test_an_arm64_host_is_told_to_cross_compile(self):
        self.machine("aarch64")
        result = self.run_entry("linux_check_host", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("runs on x64 hosts", result.stderr)
        self.assertIn("build.sh arm64", result.stderr)

    def test_sysroot_names(self):
        self.assertEqual(self.run_entry("linux_sysroot_arch x64; linux_sysroot_arch arm64").stdout.split(),
                         ["amd64", "arm64"])
        result = self.run_entry("linux_sysroot_arch x86_64", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("arm64 or x64, not x86_64", result.stderr)


class ToolchainsTest(LinuxEntryTest):
    def setUp(self):
        super().setUp()
        self.log = os.path.join(self.tmp, "calls")
        logger = ("import os, sys\n"
                  f"open({self.log!r}, 'a').write(' '.join(sys.argv) + ' bucket='"
                  " + os.environ.get('CDS_CLANG_BUCKET_OVERRIDE', 'unset') + '\\n')\n")
        for rel in ("tools/clang/scripts/update.py", "tools/rust/update_rust.py",
                    "build/linux/sysroot_scripts/install-sysroot.py"):
            write(os.path.join(self.src, rel), logger)

    def calls(self):
        return [line.replace(self.src + "/", "") for line in read(self.log).splitlines()]

    def toolchains(self, **kw):
        log = shlex.quote(self.log)
        return self.run_entry(f"linux_node() {{ echo node >> {log}; }}\n"
                              f"linux_esbuild() {{ echo esbuild >> {log}; }}\n"
                              f"dawn_go() {{ echo \"dawn_go $*\" >> {log}; }}\n"
                              f"linux_test_fonts() {{ echo test_fonts >> {log}; }}\n"
                              "platform_toolchains", **kw)

    def test_chromiums_toolchains_and_every_architectures_sysroot(self):
        self.toolchains()
        self.assertEqual([c.split(" bucket=")[0] for c in self.calls()], [
            "tools/clang/scripts/update.py",
            "tools/rust/update_rust.py",
            "build/linux/sysroot_scripts/install-sysroot.py --arch=arm64",
            "build/linux/sysroot_scripts/install-sysroot.py --arch=amd64",
            "node",
            "esbuild",
            "dawn_go linux",
            "test_fonts",
        ])

    def test_the_toolchains_come_from_the_real_address(self):
        # Domain substitution rewrites update.py's own address before this step runs; the scripts
        # read the address from CDS_CLANG_BUCKET_OVERRIDE first.
        self.toolchains()
        calls = self.calls()
        self.assertEqual(calls[0], f"tools/clang/scripts/update.py bucket={BUCKET}")
        self.assertEqual(calls[1], f"tools/rust/update_rust.py bucket={BUCKET}")

    def test_nothing_is_fetched_on_an_arm64_host(self):
        self.machine("aarch64")
        result = self.toolchains(check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(os.path.exists(self.log))


class NodeTest(LinuxEntryTest):
    VERSION = "v24.12.0"

    def setUp(self):
        super().setUp()
        write(os.path.join(self.src, "third_party/node/update_node_binaries"),
              f'#!/bin/bash\n# 1) Update NODE_VERSION\nNODE_VERSION="{self.VERSION}"\n')
        self.cache = os.path.join(self.build, "download_cache")
        os.makedirs(self.cache)
        self.file = f"node-{self.VERSION}-linux-x64.tar.xz"
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w:xz") as tar:
            data = b"#!/bin/sh\necho node\n"
            info = tarfile.TarInfo(f"node-{self.VERSION}-linux-x64/bin/node")
            info.size, info.mode = len(data), 0o755
            tar.addfile(info, io.BytesIO(data))
        self.tarball = buf.getvalue()
        with open(os.path.join(self.cache, self.file), "wb") as f:
            f.write(self.tarball)
        # A curl that must not be needed: everything is in the download cache.
        self.tool("curl", "echo curl $* >&2; exit 7")

    def sums(self, digest):
        write(os.path.join(self.cache, f"node-{self.VERSION}-SHASUMS256.txt"),
              f"{'0' * 64}  node-{self.VERSION}-darwin-arm64.tar.xz\n{digest}  {self.file}\n")

    def test_the_trees_version(self):
        self.assertEqual(self.run_entry("tree_node_version").stdout.strip(), self.VERSION)

    def test_no_version_is_an_error(self):
        write(os.path.join(self.src, "third_party/node/update_node_binaries"), "#!/bin/bash\n")
        result = self.run_entry("tree_node_version", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no NODE_VERSION", result.stderr)

    def test_unpacked_where_chromium_looks_for_it(self):
        self.sums(hashlib.sha256(self.tarball).hexdigest())
        self.run_entry("linux_node")
        node = os.path.join(self.src, "third_party/node/linux/node-linux-x64/bin/node")
        self.assertTrue(os.access(node, os.X_OK))

    def test_a_download_that_doesnt_match_the_checksum_stops_it_and_is_deleted(self):
        # So the next fetch downloads it again instead of failing the same way forever.
        self.sums("1" * 64)
        result = self.run_entry("linux_node", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("doesn't match nodejs.org's checksum", result.stderr)
        self.assertFalse(os.path.exists(os.path.join(self.src, "third_party/node/linux")))
        self.assertFalse(os.path.exists(os.path.join(self.cache, self.file)))

    def test_a_file_the_checksums_dont_list_stops_it(self):
        write(os.path.join(self.cache, f"node-{self.VERSION}-SHASUMS256.txt"), "")
        result = self.run_entry("linux_node", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("doesn't match nodejs.org's checksum", result.stderr)

    def test_an_interrupted_download_leaves_no_file_behind(self):
        # curl writes half the file, then fails: nothing under the real name is left to be taken
        # for a complete download next time.
        os.remove(os.path.join(self.cache, self.file))
        self.sums(hashlib.sha256(self.tarball).hexdigest())
        self.tool("curl", 'while [ "$1" != -o ]; do shift; done; echo half > "$2"; exit 18')
        result = self.run_entry("linux_node", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(os.path.exists(os.path.join(self.cache, self.file)))


class TestFontsTest(LinuxEntryTest):
    """linux_test_fonts: Chromium's test fonts at the version DEPS pins, from the download cache
    here (a curl that runs fails the test), unpacked where Chromium's build looks for them."""

    OBJECT = "9c07d19d9c5ee1ff94f717e6fb17e0c8c354e6f9"

    def setUp(self):
        super().setUp()
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w:gz") as tar:
            for name in ("./Ahem.ttf", "./Arimo-Regular.ttf"):
                info = tarfile.TarInfo(name)
                info.size = 4
                tar.addfile(info, io.BytesIO(b"font"))
        self.archive = buf.getvalue()
        self.cache = os.path.join(self.build, "download_cache")
        os.makedirs(self.cache)
        self.cached = os.path.join(self.cache, f"test_fonts-{self.OBJECT}.tar.gz")
        with open(self.cached, "wb") as f:
            f.write(self.archive)
        self.deps(hashlib.sha256(self.archive).hexdigest())
        self.tool("curl", "echo curl $* >&2; exit 7")

    def deps(self, digest, name="src/third_party/test_fonts/test_fonts"):
        write(os.path.join(self.src, "DEPS"), f"""deps = {{
  'src/third_party/other': {{
      'dep_type': 'gcs',
      'bucket': 'other-bucket',
      'objects': [{{'object_name': 'nope', 'sha256sum': '{'0' * 64}'}}],
  }},
  '{name}': {{
      'dep_type': 'gcs',
      'condition': 'non_git_source',
      'bucket': 'chromium-fonts',
      'objects': [
          {{
              'object_name': '{self.OBJECT}',
              'sha256sum': '{digest}',
              'size_bytes': {len(self.archive)},
          }},
      ],
  }},
}}
""")

    def fonts(self):
        return os.path.join(self.src, "third_party/test_fonts/test_fonts")

    def test_the_object_deps_pins(self):
        self.assertEqual(self.run_entry("linux_test_fonts_object").stdout.split(),
                         ["chromium-fonts", self.OBJECT, hashlib.sha256(self.archive).hexdigest()])

    def test_unpacked_where_chromiums_build_looks_for_them(self):
        os.makedirs(self.fonts())
        write(os.path.join(self.fonts(), "stale.ttf"), "old")
        self.run_entry("linux_test_fonts")
        self.assertEqual(sorted(os.listdir(self.fonts())), ["Ahem.ttf", "Arimo-Regular.ttf"])

    def test_downloaded_from_the_bucket_deps_names(self):
        os.remove(self.cached)
        archive = os.path.join(self.tmp, "archive.tar.gz")
        with open(archive, "wb") as f:
            f.write(self.archive)
        log = os.path.join(self.tmp, "curl")
        self.tool("curl", f'echo "$@" > {shlex.quote(log)}\n'
                          f'while [ "$1" != -o ]; do shift; done; cp {shlex.quote(archive)} "$2"')
        self.run_entry("linux_test_fonts")
        self.assertIn(f"https://commondatastorage.googleapis.com/chromium-fonts/{self.OBJECT}", read(log))
        self.assertTrue(os.path.exists(os.path.join(self.fonts(), "Ahem.ttf")))
        self.assertTrue(os.path.exists(self.cached))

    def test_a_download_that_doesnt_match_the_checksum_stops_it_and_is_deleted(self):
        self.deps("1" * 64)
        result = self.run_entry("linux_test_fonts", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("doesn't match DEPS' checksum", result.stderr)
        self.assertFalse(os.path.exists(self.cached))
        self.assertFalse(os.path.exists(self.fonts()))

    def test_no_deps_entry_is_an_error(self):
        self.deps(hashlib.sha256(self.archive).hexdigest(), name="src/third_party/other_fonts")
        result = self.run_entry("linux_test_fonts", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no Cloud Storage entry for src/third_party/test_fonts/test_fonts", result.stderr)

    def test_an_archive_without_the_fonts_stops_it(self):
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w:gz") as tar:
            info = tarfile.TarInfo("./README")
            info.size = 1
            tar.addfile(info, io.BytesIO(b"x"))
        self.archive = buf.getvalue()
        with open(self.cached, "wb") as f:
            f.write(self.archive)
        self.deps(hashlib.sha256(self.archive).hexdigest())
        result = self.run_entry("linux_test_fonts", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("has no test_fonts/Ahem.ttf", result.stderr)


class EsbuildTest(LinuxEntryTest):
    def package_json(self, esbuild='"0.28.2"'):
        write(os.path.join(self.src, "third_party/devtools-frontend/src/package.json"),
              '{"devDependencies": {"esbuild": %s, '
              '"typescript": "npm:@typescript/typescript6@6.0.2"}}\n' % esbuild)

    def npm(self):
        self.npm_log = os.path.join(self.tmp, "npm")
        write(os.path.join(self.src, "third_party/node/linux/node-linux-x64/bin/npm"),
              f'#!/bin/bash\necho "$*" > {shlex.quote(self.npm_log)}\n', executable=True)

    def test_the_exact_version_devtools_pins(self):
        self.package_json()
        self.assertEqual(self.run_entry("linux_devtools_version esbuild").stdout.strip(), "0.28.2")

    def test_anything_but_one_version_is_an_error(self):
        for spec in ('"^0.28.2"', '"npm:esbuild@0.28.2"', '"latest"', '""'):
            with self.subTest(spec=spec):
                self.package_json(spec)
                result = self.run_entry("linux_devtools_version esbuild", check=False)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("not as one version", result.stderr)

    def test_installed_with_the_trees_npm(self):
        self.package_json()
        self.npm()
        self.run_entry("linux_esbuild")
        args = read(self.npm_log).split()
        self.assertIn(os.path.join(self.build, "devtools-node"), args)
        self.assertEqual([a for a in args if a.startswith("esbuild@")], ["esbuild@0.28.2"])
        self.assertFalse([a for a in args if a.startswith("typescript")])

    def test_a_version_it_cant_read_installs_nothing(self):
        # A failed lookup must not reach npm as "esbuild@", which npm reads as any version.
        self.package_json('"*"')
        self.npm()
        result = self.run_entry("linux_esbuild", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(os.path.exists(self.npm_log))


class PrebuildTest(LinuxEntryTest):
    DT = "third_party/devtools-frontend/src"

    def setUp(self):
        super().setUp()
        self.node_bin = os.path.join(self.src, "third_party/node/linux/node-linux-x64/bin")
        self.tool("node", "echo node", where=self.node_bin)
        self.esbuild = self.tool("esbuild", "exit 0", where=os.path.join(
            self.build, "devtools-node/node_modules/@esbuild/linux-x64/bin"))
        os.makedirs(os.path.join(self.build, "devtools-node/node_modules/esbuild"))
        self.tsc = os.path.join(self.src, self.DT, "node_modules/@typescript/tsc/bin/tsc")
        write(self.tsc, "#!/usr/bin/env node\n")
        self.llvm = os.path.join(self.src, "third_party/llvm-build/Release+Asserts/bin")
        for name in ("clang", "clang++", "llvm-ar"):
            self.tool(name, where=self.llvm)
        os.makedirs(os.path.join(self.src, self.DT, "node_modules/esbuild"))
        self.gn_env = os.path.join(self.tmp, "gn-env")
        write(os.path.join(self.src, "tools/gn/bootstrap/bootstrap.py"),
              "#!/usr/bin/env python3\nimport os, sys\n"
              f"open({self.gn_env!r}, 'w').write(os.environ.get('CXX', '') + ' ' + os.environ.get('AR', ''))\n"
              "open(sys.argv[sys.argv.index('-o') + 1], 'w').write('gn')\n",
              executable=True)
        # The Linux repo's patches, as they leave these files.
        write(os.path.join(self.src, "third_party/typescript/tsgo.gni"),
              'tsgo_inputs = [\n  "//third_party/typescript/typescript.py",\n  "/usr/bin/tsc",\n]\n')
        write(os.path.join(self.src, self.DT, "scripts/build/ninja/bundle.gni"),
              '    _esbuild = "/usr/bin/esbuild"\n')
        write(os.path.join(self.src, self.DT, "scripts/build/esbuild.js"),
              "process.env.ESBUILD_BINARY_PATH = path.join(\n    '/',\n    'usr',\n    'bin',\n"
              "    binaryName,\n);\n")
        self.gperf = self.tool("gperf")
        self.clang_format = self.tool("clang-format")
        self.tool("ninja")
        # Only our stand-ins, this python3 and the basic tools: no node, gperf or clang-format of the
        # machine.
        os.symlink(sys.executable, os.path.join(self.bin, "python3"))
        self.path = self.bin + os.pathsep + "/usr/bin:/bin"

    def prebuild(self, then="", check=True):
        return self.run_entry(f"cd {shlex.quote(self.src)}\nplatform_prebuild out/Default\n{then}",
                              check=check, path=self.path)

    def link(self, rel):
        return os.readlink(os.path.join(self.src, rel))

    def test_tools_where_the_build_runs_them(self):
        self.prebuild()
        self.assertEqual(self.link("third_party/typescript/linux-amd64/src/lib/tsc"), self.tsc)
        self.assertEqual(self.link(self.DT + "/node_modules/esbuild"),
                         os.path.join(self.build, "devtools-node/node_modules/esbuild"))
        self.assertEqual(self.link("third_party/gperf/cipd/bin/gperf"), self.gperf)
        self.assertEqual(self.link("buildtools/linux64-format/clang-format"), self.clang_format)

    def test_the_linux_repos_usr_bin_paths_point_at_ours(self):
        self.prebuild()
        tsgo = read(os.path.join(self.src, "third_party/typescript/tsgo.gni"))
        self.assertNotIn("/usr/bin", tsgo)
        self.assertIn('"//third_party/typescript/linux-amd64/src/lib/tsc"', tsgo)
        self.assertEqual(read(os.path.join(self.src, self.DT, "scripts/build/ninja/bundle.gni")),
                         f'    _esbuild = "{self.esbuild}"\n')
        esbuild_js = read(os.path.join(self.src, self.DT, "scripts/build/esbuild.js"))
        self.assertIn(f"path.join(\n    '{os.path.dirname(self.esbuild)}',\n    binaryName,", esbuild_js)

    def test_node_is_on_the_builds_path(self):
        # The TypeScript compiler is a "#!/usr/bin/env node" script the build runs directly.
        out = self.prebuild("command -v node").stdout.strip().splitlines()[-1]
        self.assertEqual(out, os.path.join(self.node_bin, "node"))

    def test_gn_is_compiled_with_chromiums_clang(self):
        self.prebuild()
        self.assertTrue(os.path.isfile(os.path.join(self.src, "out/Default/gn")))
        self.assertEqual(read(self.gn_env), f"{self.llvm}/clang++ {self.llvm}/llvm-ar")

    def test_again_changes_nothing(self):
        self.prebuild()
        before = {rel: read(os.path.join(self.src, rel)) for rel in (
            "third_party/typescript/tsgo.gni", self.DT + "/scripts/build/ninja/bundle.gni",
            self.DT + "/scripts/build/esbuild.js")}
        self.prebuild()
        for rel, text in before.items():
            self.assertEqual(read(os.path.join(self.src, rel)), text, rel)
        self.assertTrue(os.path.islink(os.path.join(self.src, self.DT, "node_modules/esbuild")))

    def test_without_node_or_esbuild(self):
        for path in (os.path.join(self.node_bin, "node"), self.esbuild):
            with self.subTest(missing=path):
                os.rename(path, path + ".away")
                try:
                    result = self.prebuild(check=False)
                finally:
                    os.rename(path + ".away", path)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("fetch.sh --toolchains-only", result.stderr)

    def test_without_the_devtools_compiler(self):
        os.remove(self.tsc)
        result = self.prebuild(check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no DevTools TypeScript compiler", result.stderr)

    def test_without_chromiums_clang(self):
        os.remove(os.path.join(self.llvm, "clang++"))
        result = self.prebuild(check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no Chromium clang", result.stderr)

    def test_without_the_machines_tools(self):
        for name, hint in (("gperf", "install-build-deps.sh"), ("clang-format", "apt-get install clang-format"),
                           ("ninja", "apt-get install ninja-build")):
            with self.subTest(tool=name):
                if shutil.which(name, path="/usr/bin:/bin"):
                    continue  # this machine has its own (macOS ships gperf)
                path = os.path.join(self.bin, name)
                os.rename(path, path + ".away")
                try:
                    result = self.prebuild(check=False)
                finally:
                    os.rename(path + ".away", path)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(hint, result.stderr)


class RunTest(LinuxEntryTest):
    def test_starts_the_build_with_the_profile_and_the_basic_password_store(self):
        out = os.path.join(self.tmp, "out")
        self.tool("chrome", 'printf "[%s]" "$@"', where=out)
        result = self.run_entry(f"platform_run {shlex.quote(out)} /p ' --dev' https://example.org")
        self.assertEqual(result.stdout, "[--user-data-dir=/p][--password-store=basic][https://example.org]")

    def test_an_unbuilt_build_names_the_build_command(self):
        result = self.run_entry(f"platform_run {shlex.quote(self.tmp)}/out /p ' --dev arm64'", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("/out/chrome not built", result.stderr)
        self.assertIn("desktop/scripts/build.sh --dev arm64", result.stderr)


# The Rust lines of the Linux repo's flags.linux.gn (158.0.8127.88-1): what args/linux.gn undoes.
LINUX_REPO_RUST_FLAGS = """\
is_clang=true
use_sysroot=true
rust_crubit_root="//third_party/rust-toolchain/crubit/"
added_rust_stdlib_libs=["addr2line", "adler2", "gimli", "miniz_oxide"]
"""


class ArgsTest(unittest.TestCase):
    def merged(self, flags):
        result = subprocess.run(
            ["bash", "-c", f'source {shlex.quote(LIB)}; merge_gn_args "$@"', "-", flags,
             os.path.join(DESKTOP, "args", "common.gn"), os.path.join(DESKTOP, "args", "linux.gn")],
            capture_output=True, text=True, check=True)
        return dict(line.split(" = ", 1) for line in result.stdout.splitlines())

    def check(self, merged):
        self.assertEqual(merged["rust_crubit_root"], '""')
        self.assertEqual(merged["added_rust_stdlib_libs"], "[]")
        self.assertNotIn("rust_sysroot_absolute", merged)
        self.assertEqual(merged["target_os"], '"linux"')

    def test_chromiums_rust_toolchain_over_the_linux_repos(self):
        # The Linux repo's flags are for a rustup toolchain; ours, applied after them, put back
        # Chromium's defaults for the toolchain update_rust.py installs.
        with tempfile.NamedTemporaryFile("w", suffix=".gn", delete=False) as f:
            f.write(LINUX_REPO_RUST_FLAGS)
        self.addCleanup(os.remove, f.name)
        self.check(self.merged(f.name))

    def test_over_the_pinned_linux_repos_own_flags(self):
        flags = os.path.join(DESKTOP, "third_party", "ungoogled-chromium-portablelinux", "flags.linux.gn")
        if not os.path.exists(flags):
            self.skipTest("no Linux repo checkout (fetch.sh --platform linux clones it)")
        self.check(self.merged(flags))


if __name__ == "__main__":
    unittest.main()
