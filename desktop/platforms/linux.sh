# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Desktop platform entry: Linux. Sourced by desktop/scripts/fetch.sh, build.sh and run.sh, which
# set DESKTOP, UG, PU (this platform's ungoogled-chromium repo), BUILD and SRC; see README.md here.
#
# Linux builds on x64 hosts only, for both architectures: Chromium publishes its clang and Rust
# for x64 Linux hosts alone, so arm64 is cross-compiled against Chromium's arm64 sysroot, as
# Google builds Chrome for arm64 Linux. The toolchains are Chromium's own (tools/clang,
# tools/rust), not the distribution's: the Linux repo's flags point Rust at a rustup toolchain,
# which args/linux.gn undoes.
# shellcheck shell=bash
# shellcheck disable=SC2034  # the PLATFORM_* variables are read by fetch.sh and build.sh

PLATFORM_LABEL="Linux"
PLATFORM_HOST="Linux"
PLATFORM_ARCHS="arm64 x64"
PLATFORM_REPO="ungoogled-chromium-portablelinux"
PLATFORM_REPO_URL="https://github.com/ungoogled-software/ungoogled-chromium-portablelinux"
PLATFORM_TAG="$UNGOOGLED_LINUX_TAG"
PLATFORM_FLAGS="flags.linux.gn"
PLATFORM_GN="out/Default/gn"   # bootstrapped by platform_prebuild
PLATFORM_NINJA="ninja"         # the distribution's (ninja-build)
PLATFORM_TARGETS="chrome"

# The Chromium source tarball, unpacked into $SRC, by ungoogled-chromium's own download script
# (the one the Linux repo uses). It works on any OS, so fetch.sh --patches-only runs anywhere.
platform_fetch_source() {
  mkdir -p "$BUILD/download_cache"
  python3 "$UG/utils/downloads.py" retrieve -i "$UG/downloads.ini" -c "$BUILD/download_cache"
  python3 "$UG/utils/downloads.py" unpack -i "$UG/downloads.ini" -c "$BUILD/download_cache" "$SRC"
}

# linux_sysroot_arch <arch>: Chromium's sysroot name for an architecture (Debian's).
linux_sysroot_arch() {
  case "$1" in
    arm64) echo arm64 ;;
    x64) echo amd64 ;;
    *) die "an architecture is arm64 or x64, not $1" ;;
  esac
}

# linux_check_host: Chromium's toolchains run on x64 Linux only.
linux_check_host() {
  [ "$(host_arch)" = x64 ] ||
    die "the Linux build runs on x64 hosts (Chromium has no arm64 Linux clang or Rust); arm64 is cross-compiled there: build.sh arm64"
}

# linux_node_bin: the folder of the tree's Node.js, where Chromium looks for it
# (third_party/node/node.py).
linux_node_bin() {
  echo "$SRC/third_party/node/linux/node-linux-x64/bin"
}

# Node.js at the tree's version, where Chromium looks for it (tree_node).
linux_node() {
  tree_node linux-x64 "$(dirname "$(linux_node_bin)")"
}

# linux_test_fonts_object: the bucket, object name and SHA-256 of Chromium's test fonts, the
# DEPS entry src/third_party/test_fonts/test_fonts (a Cloud Storage object gclient fetches; the
# source tarball doesn't have it).
linux_test_fonts_object() {
  python3 - "$SRC/DEPS" <<'PY'
import re, sys
deps = open(sys.argv[1]).read()
entry = re.search(r"'src/third_party/test_fonts/test_fonts':\s*\{(.*?)\]", deps, re.S)
fields = {k: re.search(rf"'{k}':\s*'([^']+)'", entry.group(1)) if entry else None
          for k in ("bucket", "object_name", "sha256sum")}
if not all(fields.values()):
    sys.exit("DEPS has no Cloud Storage entry for src/third_party/test_fonts/test_fonts")
print(" ".join(m.group(1) for m in fields.values()))
PY
}

# Chromium's test fonts, which the unit tests (lb_unittests) need on Linux, where Chromium's build
# looks for them (third_party/test_fonts/test_fonts), at the version DEPS pins and checked against
# its SHA-256. Kept in the download cache; a cached file that doesn't match is deleted, so the next
# fetch downloads it again.
linux_test_fonts() {
  local bucket object sum file cache="$BUILD/download_cache" dir="$SRC/third_party/test_fonts"
  read -r bucket object sum < <(linux_test_fonts_object) || return
  file="$cache/test_fonts-$object.tar.gz"
  mkdir -p "$cache"
  [ -f "$file" ] ||
    download "https://commondatastorage.googleapis.com/$bucket/$object" "$file"
  if ! echo "$sum  $file" | sha256sum -c --quiet -; then
    rm -f "$file"
    die "$file doesn't match DEPS' checksum (deleted: fetch again)"
  fi
  rm -rf "${dir:?}/test_fonts" && mkdir -p "$dir/test_fonts" && tar -xzf "$file" -C "$dir/test_fonts"
  [ -f "$dir/test_fonts/Ahem.ttf" ] || die "$file has no test_fonts/Ahem.ttf"
}

# linux_devtools_version <package>: the exact version the DevTools frontend pins for one of its npm
# packages (its package.json). Anything but a plain version (a range, an alias) is an error.
linux_devtools_version() {
  python3 - "$SRC/third_party/devtools-frontend/src/package.json" "$1" <<'PY'
import json, re, sys
spec = json.load(open(sys.argv[1])).get("devDependencies", {}).get(sys.argv[2], "")
if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", spec):
    sys.exit(f"DevTools pins {sys.argv[2]!r} as {spec!r}, not as one version")
print(spec)
PY
}

# linux_esbuild_bin: the esbuild binary the DevTools frontend builds with.
linux_esbuild_bin() {
  echo "$BUILD/devtools-node/node_modules/@esbuild/linux-x64/bin/esbuild"
}

# esbuild at the version the DevTools frontend pins: the tarball ships its JavaScript package but
# not the binary it runs. Installed into $BUILD/devtools-node with the tree's own Node.js.
linux_esbuild() {
  local v node_bin
  node_bin="$(linux_node_bin)"
  v="$(linux_devtools_version esbuild)" || return
  PATH="$node_bin:$PATH" "$node_bin/npm" install --prefix "$BUILD/devtools-node" --no-save \
    --package-lock=false --no-audit --no-fund "esbuild@$v"
}

# Chromium's clang and Rust for this x64 host, the sysroot of every architecture the platform
# builds, Node.js, esbuild, Dawn's Go and the unit tests' fonts.
platform_toolchains() {
  local a
  linux_check_host
  chromium_toolchains
  for a in $PLATFORM_ARCHS; do
    python3 "$SRC/build/linux/sysroot_scripts/install-sysroot.py" --arch="$(linux_sysroot_arch "$a")"
  done
  linux_node
  linux_esbuild
  dawn_go linux
  linux_test_fonts
}

# Linux takes the shared icons only (desktop/scripts/brand_assets.sh): product_logo_*.png, which
# the packages install into the icon theme and the window uses.
platform_branding() { :; }

# Run in $SRC after args.gn is written, before gn gen: the tools the build runs, where it looks for
# them, and gn, built once into $PLATFORM_GN for every build of the tree.
#   - Node.js on PATH, exported (build.sh runs this in its own shell, so the build sees it): the
#     TypeScript compiler is a script that starts with "#!/usr/bin/env node".
#   - TypeScript: DevTools' own pinned compiler, which the tarball ships, where Chromium's and
#     DevTools' builds run it (third_party/typescript/linux-amd64/src/lib/tsc).
#   - esbuild, gperf, and clang-format (Crubit formats its generated code with it; ungoogled
#     prunes Chromium's copy).
#   - The Linux repo's patches name tsc and esbuild where its build image installs them,
#     /usr/bin: those files are pointed at ours instead.
#   - gn is compiled with Chromium's clang: the host has no compiler of its own.
platform_prebuild() {
  local node_bin dt=third_party/devtools-frontend/src esbuild gperf clang_format
  local tsc="$SRC/third_party/devtools-frontend/src/node_modules/@typescript/tsc/bin/tsc"
  local llvm="$SRC/third_party/llvm-build/Release+Asserts/bin"
  linux_check_host
  node_bin="$(linux_node_bin)"
  esbuild="$(linux_esbuild_bin)"
  [ -x "$node_bin/node" ] && [ -x "$esbuild" ] ||
    die "no Node.js or esbuild for the build: run fetch.sh --toolchains-only"
  [ -f "$tsc" ] || die "no DevTools TypeScript compiler at $tsc"
  [ -x "$llvm/clang++" ] || die "no Chromium clang in $llvm: run fetch.sh --toolchains-only"
  gperf="$(command -v gperf)" || die "gperf isn't on PATH: run build/install-build-deps.sh"
  clang_format="$(command -v clang-format)" ||
    die "clang-format isn't on PATH: apt-get install clang-format"
  command -v "$PLATFORM_NINJA" >/dev/null || die "ninja isn't on PATH: apt-get install ninja-build"
  export PATH="$node_bin:$PATH"
  mkdir -p third_party/typescript/linux-amd64/src/lib third_party/gperf/cipd/bin \
    buildtools/linux64-format
  ln -sfn "$tsc" third_party/typescript/linux-amd64/src/lib/tsc
  ln -sfn "$gperf" third_party/gperf/cipd/bin/gperf
  ln -sfn "$clang_format" buildtools/linux64-format/clang-format
  rm -rf "$dt/node_modules/esbuild"
  ln -sfn "$BUILD/devtools-node/node_modules/esbuild" "$dt/node_modules/esbuild"
  repoint_files /usr/bin/tsc //third_party/typescript/linux-amd64/src/lib/tsc \
    third_party/typescript/tsgo.gni
  repoint_files /usr/bin/esbuild "$esbuild" "$dt/scripts/build/ninja/bundle.gni"
  # esbuild.js spells the folder as path.join('/', 'usr', 'bin', binaryName).
  repoint_files "'/',\s*'usr',\s*'bin'," "'$(dirname "$esbuild")'," "$dt/scripts/build/esbuild.js"
  if [ ! -x "$PLATFORM_GN" ]; then
    mkdir -p "$(dirname "$PLATFORM_GN")"
    CC="$llvm/clang" CXX="$llvm/clang++" AR="$llvm/llvm-ar" \
      ./tools/gn/bootstrap/bootstrap.py -o "$PLATFORM_GN" --skip-generate-buildfiles
  fi
}

# What the build made.
platform_report() {
  echo "Built: $1/chrome"
}

# run.sh: start the build in <out dir> with <profile>, and the rest as browser arguments; <hint>
# completes the build command to suggest when it isn't built. The basic password store keeps the
# throwaway developer profile out of the desktop's keyring.
platform_run() {
  local out="$1" profile="$2" hint="$3"
  shift 3
  [ -x "$out/chrome" ] || die "$out/chrome not built — run desktop/scripts/build.sh$hint"
  exec "$out/chrome" --user-data-dir="$profile" --password-store=basic "$@"
}

# Packages (.deb, .rpm, Flathub) come with the Linux packaging.
platform_package() {
  die "Linux packages aren't built yet"
}
