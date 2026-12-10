# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Desktop platform entry: macOS. Sourced by desktop/scripts/fetch.sh, build.sh and run.sh, which
# set DESKTOP, UG, PU (this platform's ungoogled-chromium repo), BUILD and SRC; see README.md here.
# shellcheck shell=bash
# shellcheck disable=SC2034  # the PLATFORM_* variables are read by fetch.sh and build.sh

PLATFORM_LABEL="macOS"
PLATFORM_HOST="Darwin"
PLATFORM_ARCHS="arm64 x64"
PLATFORM_REPO="ungoogled-chromium-macos"
PLATFORM_REPO_URL="https://github.com/ungoogled-software/ungoogled-chromium-macos"
PLATFORM_TAG="$UNGOOGLED_MACOS_TAG"
PLATFORM_FLAGS="flags.macos.gn"
PLATFORM_GN="out/Default/gn"   # bootstrapped by platform_prebuild
PLATFORM_NINJA="ninja"         # Homebrew's
PLATFORM_TARGETS="chrome"

# The macOS repo's helper scripts expect ./ungoogled-chromium (a submodule) and ./build next to
# them, and work in build/src. Point both at ours so there is a single source tree:
# desktop/build/src. Before each use of its scripts, so they never work in a tree of their own.
mac_link_repo() {
  rm -rf "$PU/ungoogled-chromium" && ln -s ../ungoogled-chromium "$PU/ungoogled-chromium"
  if [ ! -L "$PU/build" ]; then rm -rf "$PU/build" && ln -s ../../build "$PU/build"; fi
}

# The Chromium source tarball, unpacked into $SRC.
platform_fetch_source() {
  mac_link_repo
  python3 "$PU/retrieve_and_unpack_resource.py" --download --generic "$(mac_arch "$1")"
}

# The machine python3 runs as, as the macOS repo's script sees it.
mac_python_machine() {
  python3 -c 'import platform; print(platform.machine())'
}

# mac_arch <arch>: the macOS repo's name for an architecture, which calls x64 x86_64.
mac_arch() {
  case "$1" in
    arm64) echo arm64 ;;
    x64) echo x86_64 ;;
    *) die "an architecture is arm64 or x64, not $1" ;;
  esac
}

# mac_node_dir: where Chromium looks for the tree's Node.js on this Mac (third_party/node/node.py),
# and nodejs.org's name for its build.
mac_node_dist() {
  case "$(host_arch)" in
    arm64) echo darwin-arm64 ;;
    x64) echo darwin-x64 ;;
  esac
}
mac_node_dir() {
  case "$(host_arch)" in
    arm64) echo "$SRC/third_party/node/mac_arm64/node-darwin-arm64" ;;
    x64) echo "$SRC/third_party/node/mac/node-darwin-x64" ;;
  esac
}

# Chromium's own clang and Rust for this Mac, at the revisions the tree pins, as on Linux
# (chromium_toolchains): its Rust has the standard library of both architectures, so the tree
# builds both (build.sh <arch>), and carries Crubit and bindgen. Not the macOS repo's own LLVM and
# Rust, which are its Chromium release's: a macOS repo behind ours (desktop/carried/mac) would hold
# the toolchain back too. Node.js at the tree's version, and Dawn's Go. Chromium's scripts tell
# the host by Python's platform.machine(): a python3 built only for Intel, on Apple silicon, would
# fetch Intel toolchains, so it has to agree with this shell.
#
# Chromium's download scripts are Python, which checks HTTPS against its own OpenSSL's
# certificates, and a python.org Python has none until its "Install Certificates" step: they get
# macOS's own bundle, MAC_CA_BUNDLE, unless SSL_CERT_FILE already names one.
MAC_CA_BUNDLE=/etc/ssl/cert.pem
platform_toolchains() {
  local host py
  host="$(host_arch)"
  py="$(arch_from_machine "$(mac_python_machine)")"
  [ "$py" = "$host" ] ||
    die "python3 ($(command -v python3)) runs as $py on this $host Mac; use a native python3 first on PATH"
  if [ -z "${SSL_CERT_FILE:-}" ] && [ -f "$MAC_CA_BUNDLE" ]; then
    export SSL_CERT_FILE="$MAC_CA_BUNDLE"
  fi
  chromium_toolchains objdump  # llvm-otool, for the linker driver
  tree_node "$(mac_node_dist)" "$(mac_node_dir)"
  dawn_go darwin
}

# The icons only macOS uses, after the shared ones (desktop/scripts/brand_assets.sh): the 22 px
# monochrome status-tray logo, app.icns, and Assets.car compiled with Xcode's actool from the
# 1024 px icon (Chromium ships a prebuilt Assets.car; the app uses it as its icon on current macOS).
platform_branding() {
  local ex="$DESKTOP/../branding/exports" t="$1/chrome/app/theme/chromium" tmp set_dir images s k px f
  sips -s format png -z 22 22 "$ex/macos/MenuBarTemplate@2x.png" --out "$t/product_logo_22_mono.png" >/dev/null
  cp "$ex/macos/LittleBrowser.icns" "$t/mac/app.icns"
  tmp="$(mktemp -d)"
  set_dir="$tmp/Assets.xcassets/AppIcon.appiconset"
  mkdir -p "$set_dir"
  images=""
  for s in 16 32 128 256 512; do
    for k in 1 2; do
      px=$((s * k))
      f="appicon_${s}@${k}x.png"
      sips -z "$px" "$px" "$ex/macos/icon-1024.png" --out "$set_dir/$f" >/dev/null
      images+="{\"idiom\":\"mac\",\"size\":\"${s}x${s}\",\"scale\":\"${k}x\",\"filename\":\"$f\"},"
    done
  done
  printf '{"images":[%s],"info":{"version":1,"author":"xcode"}}\n' "${images%,}" > "$set_dir/Contents.json"
  printf '{"info":{"version":1,"author":"xcode"}}\n' > "$tmp/Assets.xcassets/Contents.json"
  mkdir -p "$tmp/out"
  xcrun actool --compile "$tmp/out" --platform macosx --minimum-deployment-target 12.0 \
    --app-icon AppIcon --output-partial-info-plist "$tmp/partial.plist" \
    "$tmp/Assets.xcassets" >/dev/null
  cp "$tmp/out/Assets.car" "$t/mac/Assets.car"
  # Keep the in-tree sources consistent with what we compiled (Chromium's own Icon Composer
  # source is not used by the build and is removed to avoid confusion).
  rm -rf "${t:?}/mac/Assets.xcassets" "${t:?}/mac/AppIcon.icon"
  cp -R "$tmp/Assets.xcassets" "$t/mac/Assets.xcassets"
  rm -rf "${tmp:?}"
}

# macOS SDK: the pinned prebuilt LLVM can't read SDKs whose .tbd stubs list targets it doesn't know
# (e.g. "arm64e.x1-macos" in the 27.x SDKs). LB_MAC_SDK if set, else the newest installed SDK
# without unknown targets. (Same mechanism as ungoogled-chromium-macos's `build.sh -s`.)
mac_pick_sdk() {
  local sdk dev
  dev="$(xcode-select -p 2>/dev/null || true)"
  while IFS= read -r sdk; do
    [ -d "$sdk" ] && [ ! -L "$sdk" ] || continue   # unmatched globs and version symlinks
    grep -q '\.x1-' "$sdk/usr/lib/libc.tbd" 2>/dev/null || { echo "$sdk"; return; }
  done < <(printf '%s\n' /Library/Developer/CommandLineTools/SDKs/MacOSX[0-9]*.sdk \
             "$dev"/Platforms/MacOSX.platform/Developer/SDKs/MacOSX[0-9]*.sdk | sort -t X -k 3 -V -r)
}

# ANGLE compiles Metal shaders. `xcrun -f metal` finds a stub even when the toolchain is missing,
# so actually run it, and show what xcrun said when it fails: the toolchain can be installed and
# still not run in the job's environment.
mac_check_metal() {
  local out
  out="$(xcrun metal --version 2>&1)" && return
  printf '%s\n' "$out" >&2
  die "xcrun metal doesn't run (its output is above); if the Metal toolchain is missing, run: xcodebuild -downloadComponent MetalToolchain"
}

# Run in $SRC after args.gn is written, before gn gen: the SDK arg, and the tools the macOS recipe
# builds once (from ungoogled-chromium-macos/build.sh). Each tool is skipped when it already
# exists; they live in the source tree and out/Default and serve both builds.
platform_prebuild() {
  local out_rel="$1" sdk esbuild_version esbuild_module
  mac_check_metal
  sdk="${LB_MAC_SDK:-$(mac_pick_sdk)}"
  [ -f "$sdk/SDKSettings.json" ] || die "no usable macOS SDK (set LB_MAC_SDK)"
  export SDKROOT="$sdk" # the build's scripts that ask xcrun for the SDK
  echo "macOS SDK: $sdk"
  # Chromium's sdk_inputs action requires the SDK path inside root_build_dir.
  mkdir -p "$out_rel/sdk" && ln -sfn "$sdk" "$out_rel/sdk/selected_macos_sdk"
  echo "mac_sdk_path = \"//$out_rel/sdk/selected_macos_sdk\"" >> "$out_rel/args.gn"

  mac_devtools_tools

  # DevTools frontend needs the Homebrew esbuild binary as a node module.
  esbuild_version="$(esbuild --version)"
  esbuild_module="$DESKTOP/build/esbuild-node/node_modules/esbuild"
  if [ ! -f "$esbuild_module/package.json" ] ||
     [ "$(node -p 'require(process.argv[1]).version' "$esbuild_module/package.json")" != "$esbuild_version" ]; then
    npm install --prefix "$DESKTOP/build/esbuild-node" --no-save --package-lock=false --no-bin-links \
      --ignore-scripts --omit=optional --no-audit --no-fund "esbuild@$esbuild_version"
  fi
  rm -rf third_party/devtools-frontend/src/node_modules/esbuild
  ln -s "$esbuild_module" third_party/devtools-frontend/src/node_modules/esbuild

  mac_bootstrap_gn
}

# The macOS repo's patches point the DevTools frontend at Homebrew's tsc and esbuild under
# /opt/homebrew/bin, where Homebrew lives on Apple silicon; on an Intel Mac it is /usr/local/bin.
# Point those files at the tsc and esbuild on PATH instead. A file is only written when it still
# names /opt/homebrew and the tool is elsewhere, so a build that changes nothing doesn't touch it.
# Run in $SRC.
mac_devtools_tools() {
  local tsc esbuild dt=third_party/devtools-frontend/src
  tsc="$(command -v tsc)" || die "tsc isn't on PATH: brew install typescript"
  esbuild="$(command -v esbuild)" || die "esbuild isn't on PATH: brew install esbuild"
  if [ "$tsc" != /opt/homebrew/bin/tsc ]; then
    repoint_files /opt/homebrew/bin/tsc "$tsc" \
      "$dt/scripts/build/typescript/typescript_vars.gni" "$dt/third_party/typescript/typescript.py"
  fi
  [ "$esbuild" != /opt/homebrew/bin/esbuild ] || return 0
  repoint_files /opt/homebrew/bin/esbuild "$esbuild" \
    "$dt/scripts/build/ninja/bundle.gni" "$dt/scripts/devtools_paths.py"
  # esbuild.js spells the folder as path.join('/', 'opt', 'homebrew', 'bin', binaryName).
  repoint_files "'/',\s*'opt',\s*'homebrew',\s*'bin'," "'$(dirname "$esbuild")'," "$dt/scripts/build/esbuild.js"
}

# gn, built once into $PLATFORM_GN (out/Default/gn) for every build of the tree. Its bootstrap
# copies the binary there without making the folder, which a tree that has only built another
# architecture (out/Default-x64) doesn't have yet. Given no CXX, the bootstrap fetches a pinned
# clang with cipd, which we don't have, so it gets the Mac's own clang++ and ar. Run in $SRC.
mac_bootstrap_gn() {
  [ -x "$PLATFORM_GN" ] && return
  mkdir -p "$(dirname "$PLATFORM_GN")"
  CXX=clang++ AR=ar ./tools/gn/bootstrap/bootstrap.py -o "$PLATFORM_GN" --skip-generate-buildfiles
}

# What the build made.
platform_report() {
  local app
  for app in "$1"/*.app; do
    case "$app" in *" Helper"*) ;; *) echo "Built: $app"; break ;; esac
  done
}

# run.sh: start the build in <out dir> with <profile>, and the rest as browser arguments; <hint>
# completes the build command to suggest when it isn't built. --use-mock-keychain: local builds get
# a new ad-hoc signature on every rebuild, so macOS would ask for the "Safe Storage" keychain item
# each time ("Always Allow" is tied to the signature). The dev profile doesn't need real keychain
# protection.
platform_run() {
  local app="$1/Little Browser.app" profile="$2" hint="$3"
  shift 3
  [ -d "$app" ] || die "$app not built — run desktop/scripts/build.sh$hint"
  exec "$app/Contents/MacOS/Little Browser" --user-data-dir="$profile" --use-mock-keychain "$@"
}

# build.sh --package: an ad-hoc signed .dmg of the release build.
platform_package() {
  exec "$DESKTOP/scripts/package-macos.sh" "$@"
}
