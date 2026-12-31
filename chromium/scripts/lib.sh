# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Helpers shared by the desktop and Android fetch and build scripts. Source it; don't run it.
# Tested by chromium/scripts/test_lib_sh.py.
# shellcheck shell=bash

log() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

# branding_value <key>: a value from the product's branding, chromium/branding/BRANDING (Chromium's
# own format, which each fetch script also copies into its tree), such as PRODUCT_FULLNAME.
branding_value() {
  local file
  file="$(cd "$(dirname "${BASH_SOURCE[0]}")/../branding" && pwd)/BRANDING"
  [ -r "$file" ] || die "can't read $file"
  sed -n "s/^$1=//p" "$file"
}

# lists_build <releases.json> <version> <platform> <arch>: whether the release <version> lists its
# file for that platform and architecture, which says that it is published.
lists_build() {
  jq -e --arg v "$2" --arg p "$3" --arg a "$4" \
    'any(.releases[]; .version == $v and any(.files[]; .platform == $p and .arch == $a))' "$1" >/dev/null
}

# Strip comments and blank lines from a list file.
clean_list() { sed -e 's/[[:space:]]*#.*$//' -e '/^[[:space:]]*$/d' "$1"; }

# series_for <series file> <platform>: the patch paths to apply on <platform>. A line whose
# comment starts with a platform tag, as in `lb/x.patch  # [mac] reason`, is for that platform
# only, and `[desktop]` for every desktop platform; every other line is for all of them. A series
# file that can't be read is an error.
series_for() {
  [ -r "$1" ] || die "can't read the patch series $1"
  awk -v want="$2" '
    { line = $0; sub(/^[[:space:]]+/, "", line) }
    line == "" || substr(line, 1, 1) == "#" { next }
    {
      path = line; sub(/[[:space:]]*#.*$/, "", path)
      tag = ""
      if (match(line, /#[[:space:]]*\[[A-Za-z0-9_-]+\]/)) {
        tag = substr(line, RSTART, RLENGTH); sub(/^#[[:space:]]*\[/, "", tag); sub(/\]$/, "", tag)
      }
      if (tag == "" || tag == want || (tag == "desktop" && want != "android")) print path
    }' "$1"
}

# prepare_series <patches dir> <carried dir or ""> <copy> <platform> <exclude list>: copy the
# patches dir to <copy>, with the carried dir's files (our rebased copies of a platform repo's
# patches, and its series when that changes; desktop/carried/<platform>/patches) in place of the
# repo's own, and leave in the copy's series only what to apply: the entries series_for picks for
# the platform, minus those the exclude list names.
prepare_series() {
  local from="$1" carried="$2" to="$3" platform="$4" exclude="$5" series list excluded
  [ -r "$from/series" ] || die "can't read the patch series $from/series"
  [ -r "$exclude" ] || die "can't read the exclude list $exclude"
  rm -rf "${to:?}"
  cp -R "$from" "$to" || die "can't copy $from to $to"
  if [ -n "$carried" ] && [ -d "$carried" ]; then
    cp -R "$carried/." "$to" || die "can't copy the carried patches $carried"
  fi
  series="$(cat "$to/series")" || die "can't read the patch series $to/series"
  list="$(series_for <(printf '%s\n' "$series") "$platform")" || return
  excluded="$(clean_list "$exclude")" || die "can't read the exclude list $exclude"
  # grep's 1 is no line left: nothing to apply.
  { grep -v -x -F -f <(printf '%s\n' "$excluded") <<<"$list" || [ $? -eq 1 ]; } > "$to/series"
}

# series_paths <patches dir> <platform>: series_for of <patches dir>/series, each path prefixed
# with <patches dir>/, one per line (any characters in the directory are kept as they are).
series_paths() {
  local dir="$1" p list
  list="$(series_for "$dir/series" "$2")" || return
  while IFS= read -r p; do
    if [ -n "$p" ]; then printf '%s/%s\n' "$dir" "$p"; fi
  done <<< "$list"
}

# version_pins <VERSIONS file>: KEY=value for each key it sets, with the value the build scripts
# read when they source it (so comments, quoting and spacing don't count), sorted. Two files with
# the same pins build the same release. The file is read once, so a pipe works too.
version_pins() {
  local text
  text="$(cat "$1")" || return
  (
    eval "$text" >/dev/null || exit
    grep -oE '^[A-Za-z_][A-Za-z0-9_]*=' <<<"$text" | while IFS='=' read -r key _; do
      printf '%s=%s\n' "$key" "${!key-}"
    done
  ) | sort -u
}

# check_tree_links <src> <repo>: the Chromium tree links our code from this checkout (src/lb →
# chromium/lb, src/lb_core → core/lb-core). A tree whose links point elsewhere was fetched for
# another checkout or another layout, and its patches may not be this checkout's: fetch it again.
check_tree_links() {
  local src="$1" repo="$2" link target
  for link in lb:chromium/lb lb_core:core/lb-core; do
    target="$(cd "$repo/${link#*:}" && pwd -P)"
    [ "$(cd "$src/${link%%:*}" 2>/dev/null && pwd -P)" = "$target" ] ||
      die "$src/${link%%:*} doesn't link to $target, so the tree wasn't fetched for this checkout. Delete $src and fetch it again."
  done
}

# clone_at <repo url> <tag> <dir>: shallow clone, or verify an existing clone is at <tag>.
clone_at() {
  if [ ! -d "$3/.git" ]; then
    git -c advice.detachedHead=false clone --depth 1 --branch "$2" "$1" "$3"
  elif [ "$(git -C "$3" rev-parse HEAD)" != "$(git -C "$3" rev-parse "refs/tags/$2^{commit}" 2>/dev/null)" ]; then
    die "$3 is not at tag $2 — delete it and re-run."
  fi
}

# Architectures are arm64 and x64 everywhere: script arguments, platform entries, folders, GN's
# target_cpu, file names and releases.json. A tool that names them otherwise is translated where
# its output is read (arch_from_machine) or where it is called (macOS: mac_arch).

# arch_from_machine <name>: our name for an architecture as uname -m or lipo names it.
arch_from_machine() {
  case "$1" in
    arm64|aarch64) echo arm64 ;;
    x86_64) echo x64 ;;
    *) die "unknown machine architecture $1" ;;
  esac
}

# check_arch_name <arch>: stop unless it is arm64 or x64.
check_arch_name() {
  case "$1" in
    arm64|x64) ;;
    *) die "an architecture is arm64 or x64, not ${1:-nothing}" ;;
  esac
}

# check_python: stop unless the python3 first on PATH is 3.10 or newer, which Chromium's build
# scripts need (they use `X | Y` type unions). macOS's own /usr/bin/python3 is 3.9, and a build
# with it fails only once ninja reaches the first of those scripts.
check_python() {
  local v major minor
  v="$(python3 -c 'import sys; print("%d.%d" % sys.version_info[:2])' 2>/dev/null)" ||
    die "no working python3 on PATH; the build needs Python 3.10 or newer"
  major="${v%%.*}" minor="${v#*.}"
  [ "$major" -gt 3 ] || { [ "$major" -eq 3 ] && [ "$minor" -ge 10 ]; } ||
    die "python3 ($(command -v python3)) is $v; the build needs 3.10 or newer first on PATH"
}

# host_arch: this machine's architecture. A shell running under Rosetta reports an Intel chip on
# an Apple silicon Mac, which would fetch and build for the wrong host: stop.
host_arch() {
  [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" != 1 ] ||
    die "this shell runs under Rosetta on Apple silicon; use a native one, and build.sh x64 for Intel"
  arch_from_machine "$(uname -m)"
}

# download <url> <file>: download to <file>, through a temporary name, so an interrupted download
# never leaves a file that looks complete.
download() {
  curl -fsSL -o "$2.part" "$1" && mv "$2.part" "$2"
}

# Where Chromium's clang and Rust packages live. Domain substitution, which runs before the
# toolchains step, rewrites this address in tools/clang/scripts/update.py (whose download
# tools/rust/update_rust.py uses too); the scripts read it from this variable first.
CHROMIUM_TOOLCHAIN_BUCKET="https://commondatastorage.googleapis.com/chromium-browser-clang"

# chromium_toolchains [<package>...]: Chromium's own clang and Rust for this host, at the revisions
# the tree pins (tools/clang/scripts/update.py, tools/rust/update_rust.py), from the real address,
# then clang's other <package>s that the platform's build needs (update.py --package; macOS:
# objdump, with llvm-otool, which its linker driver runs). Its Rust carries Crubit and bindgen, and
# Chromium builds Rust's standard library for each architecture itself.
chromium_toolchains() {
  local package
  CDS_CLANG_BUCKET_OVERRIDE="$CHROMIUM_TOOLCHAIN_BUCKET" python3 "$SRC/tools/clang/scripts/update.py"
  CDS_CLANG_BUCKET_OVERRIDE="$CHROMIUM_TOOLCHAIN_BUCKET" python3 "$SRC/tools/rust/update_rust.py"
  for package in "$@"; do
    CDS_CLANG_BUCKET_OVERRIDE="$CHROMIUM_TOOLCHAIN_BUCKET" \
      python3 "$SRC/tools/clang/scripts/update.py" --package="$package"
  done
}

# tree_node_version: the Node.js release the tree pins (third_party/node/update_node_binaries,
# whose downloads the tarball leaves out).
tree_node_version() {
  local v
  v="$(sed -n 's/^NODE_VERSION="\(v[0-9.]*\)"$/\1/p' "$SRC/third_party/node/update_node_binaries")"
  [ -n "$v" ] || die "no NODE_VERSION in $SRC/third_party/node/update_node_binaries"
  echo "$v"
}

# tree_node <dist> <dir>: Node.js at the tree's version for <dist> (nodejs.org's name for a build:
# linux-x64, darwin-arm64, darwin-x64), unpacked into <dir>, where Chromium looks for it
# (third_party/node/node.py), with the checksum nodejs.org publishes for it. Kept in the download
# cache; a cached file that doesn't match is deleted, so the next fetch downloads it again.
tree_node() {
  local dist="$1" dir="$2" v file sums cache="$BUILD/download_cache" want
  v="$(tree_node_version)" || return
  file="node-$v-$dist.tar.xz"
  sums="$cache/node-$v-SHASUMS256.txt"
  mkdir -p "$cache"
  [ -f "$sums" ] || download "https://nodejs.org/dist/$v/SHASUMS256.txt" "$sums"
  [ -f "$cache/$file" ] || download "https://nodejs.org/dist/$v/$file" "$cache/$file"
  want="$(awk -v f="$file" '$2 == f {print $1}' "$sums")"
  if [ -z "$want" ] || [ "$(sha256_of "$cache/$file")" != "$want" ]; then
    rm -f "$cache/$file" "$sums"
    die "$file doesn't match nodejs.org's checksum (both deleted: fetch again)"
  fi
  rm -rf "${dir:?}" && mkdir -p "$dir"
  tar -xJf "$cache/$file" -C "$dir" --strip-components 1
}

# sha256_of <file>: its SHA-256, in hex (Python's: macOS has no sha256sum everywhere).
sha256_of() {
  python3 -c 'import hashlib, sys
digest = hashlib.sha256()
with open(sys.argv[1], "rb") as f:
    for block in iter(lambda: f.read(1 << 20), b""):  # the Chromium tarball is about 1 GB
        digest.update(block)
print(digest.hexdigest())' "$1"
}

# dawn_go_version: the Go release Dawn's DEPS pins for its build-time source generator
# (third_party/dawn/tools/generate-sources-gn.py), as "version:<n>@<release>".
dawn_go_version() {
  local v deps="$SRC/third_party/dawn/DEPS"
  v="$(sed -n "s/^ *'dawn_go_version': *'version:[0-9]*@\([0-9][0-9.]*\)',\$/\1/p" "$deps" 2>/dev/null)"
  [ -n "$v" ] || die "no dawn_go_version in $deps"
  echo "$v"
}

# dawn_go <linux|darwin>: Go at the release Dawn's DEPS pins, for this host, where Dawn's generator
# runs it (third_party/dawn/tools/golang/<linux|mac>-<amd64|arm64>/bin/go; gclient puts it there,
# the source tarball leaves it out). From go.dev's downloads, checked against the SHA-256 Go
# publishes beside each one. Kept in the download cache; a cached file that doesn't match is
# deleted, so the next fetch downloads it again.
dawn_go() {
  local os="$1" v goarch file url cache="$BUILD/download_cache" sum dir
  case "$os" in
    linux) dir=linux ;;
    darwin) dir=mac ;;
    *) die "dawn_go takes linux or darwin, not $os" ;;
  esac
  case "$(host_arch)" in
    arm64) goarch=arm64 ;;
    x64) goarch=amd64 ;;
  esac
  v="$(dawn_go_version)" || return
  file="go$v.$os-$goarch.tar.gz"
  url="https://dl.google.com/go/$file"
  dir="$SRC/third_party/dawn/tools/golang/$dir-$goarch"
  mkdir -p "$cache"
  [ -f "$cache/$file.sha256" ] || download "$url.sha256" "$cache/$file.sha256"
  [ -f "$cache/$file" ] || download "$url" "$cache/$file"
  sum="$(sha256_of "$cache/$file")"
  if [ "$sum" != "$(tr -d '[:space:]' < "$cache/$file.sha256")" ]; then
    rm -f "$cache/$file" "$cache/$file.sha256"
    die "$file doesn't match Go's checksum (both deleted: fetch again)"
  fi
  rm -rf "${dir:?}" && mkdir -p "$dir"
  tar -xzf "$cache/$file" -C "$dir" --strip-components 1
  [ -x "$dir/bin/go" ] || die "$file has no bin/go"
}

# out_dir <kind> <arch> <host arch>: the output folder, relative to the source tree, for a build of
# <kind> (Default: release, Dev) for <arch> on a machine of <host arch>. The host's own
# architecture keeps the plain name (out/Default); another gets its own folder (out/Default-x64),
# so building one never replaces the other's build.
out_dir() {
  check_arch_name "$2"
  check_arch_name "$3"
  if [ "$2" = "$3" ]; then echo "out/$1"; else echo "out/$1-$2"; fi
}

# merge_gn_args <arg file>...: print the merged "key = value" lines; later files override earlier ones.
merge_gn_args() {
  python3 - "$@" <<'PY'
import sys
args = {}
for path in sys.argv[1:]:
    for line in open(path):
        line = line.split('#', 1)[0].strip()
        if '=' in line:
            k, v = (s.strip() for s in line.split('=', 1))
            args[k] = v
print("\n".join(f"{k} = {v}" for k, v in args.items()))
PY
}

# release_revision <release> <Chromium version>: the revision of a release version,
# <Chromium version>-<revision> as its tag v<release> names it, such as 3 for 157.0.8103.78-3. The
# revision is 1 to 10, written without leading zeros (the CI release-tag rules in .gitlab-ci.yml
# take the same form, and its release-tag job fails a v* tag of another): Android's version code
# has one digit for it (android/scripts/version_code.py). A release on another Chromium version
# than the tree's, or not in that form, is an error.
release_revision() {
  local release="$1" chromium="$2"
  [[ "$release" =~ ^([0-9]+(\.[0-9]+){3})-([1-9]|10)$ ]] ||
    die "release $release is not <Chromium version>-<revision>, such as $chromium-1"
  [ "${BASH_REMATCH[1]}" = "$chromium" ] ||
    die "release $release is not on this tree's Chromium version, $chromium"
  echo "${BASH_REMATCH[3]}"
}

# check_release_tree <src>: with LB_RELEASE set, the tree at <src> is on CHROMIUM_VERSION, the
# Chromium version the release names: the About page shows the tree's version (chrome/VERSION),
# and a tree fetched before a VERSIONS bump would show the old one with the new revision. Without
# LB_RELEASE, nothing to check.
check_release_tree() {
  [ -n "${LB_RELEASE:-}" ] || return 0
  local tree
  tree="$(awk -F= '$1 == "MAJOR" { a = $2 } $1 == "MINOR" { b = $2 } $1 == "BUILD" { c = $2 }
    $1 == "PATCH" { d = $2 } END { print a "." b "." c "." d }' "$1/chrome/VERSION" 2>/dev/null)" ||
    die "can't read $1/chrome/VERSION"
  [ "$tree" = "${CHROMIUM_VERSION:?source chromium/VERSIONS first}" ] ||
    die "$1 is Chromium $tree, not $CHROMIUM_VERSION (chromium/VERSIONS): fetch it again to build release $LB_RELEASE"
}

# export_instance_credentials: on a CI build host, the instance role's temporary credentials,
# exported as AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY and AWS_SESSION_TOKEN for sccache's S3
# cache. sccache's own lookup of them (IMDSv2, from the job's container) fails now and then,
# and then every compile fails; fetched once here, they are in the environment every sccache
# server it starts inherits. Nothing is printed. Credentials already set, or no metadata service
# (a developer's machine), leave everything as it is.
export_instance_credentials() {
  [ -z "${AWS_ACCESS_KEY_ID:-}" ] || return 0
  command -v curl >/dev/null || return 0
  local imds="${LB_IMDS_URL:-http://169.254.169.254}" token role json key secret session
  token="$(curl -fsS -m 3 -X PUT "$imds/latest/api/token" \
    -H 'X-aws-ec2-metadata-token-ttl-seconds: 21600' 2>/dev/null)" || return 0
  role="$(curl -fsS -m 3 -H "X-aws-ec2-metadata-token: $token" \
    "$imds/latest/meta-data/iam/security-credentials/" 2>/dev/null)" || return 0
  [ -n "$role" ] || return 0
  json="$(curl -fsS -m 3 -H "X-aws-ec2-metadata-token: $token" \
    "$imds/latest/meta-data/iam/security-credentials/$role" 2>/dev/null)" || return 0
  { read -r key; read -r secret; read -r session; } < <(python3 -c '
import json, sys
c = json.load(sys.stdin)
print(c["AccessKeyId"]); print(c["SecretAccessKey"]); print(c["Token"])' <<<"$json" 2>/dev/null) ||
    return 0
  [ -n "$key" ] && [ -n "$secret" ] && [ -n "$session" ] || return 0
  export AWS_ACCESS_KEY_ID="$key" AWS_SECRET_ACCESS_KEY="$secret" AWS_SESSION_TOKEN="$session"
}

# aws_secret <region> <secret id>: a Secrets Manager secret's value, or nothing while it has none
# (Secrets Manager answers ResourceNotFound). Any other failure (no aws CLI, no credentials, no
# permission) stops the run, with the CLI's message. The CLI's stderr never mixes into the value.
aws_secret() {
  local err out msg
  command -v aws >/dev/null || die "reading $2 needs the aws CLI on PATH"
  err="$(mktemp)"
  if out="$(aws --region "$1" secretsmanager get-secret-value --secret-id "$2" \
      --query SecretString --output text 2>"$err")"; then
    rm -f "$err"
    printf '%s' "$out"
    return
  fi
  msg="$(cat "$err")"
  rm -f "$err"
  case "$msg" in *ResourceNotFoundException*) return ;; esac
  die "can't read $2: $msg"
}

# write_gn_args <out dir> <target cpu> <arg file>...: <out dir>/args.gn from the merged files,
# then target_cpu (the only one: an arg file's own is dropped), then lb_release_revision when
# LB_RELEASE names the release being built (its version, such as 157.0.8103.78-3, on
# CHROMIUM_VERSION from chromium/VERSIONS), then cc_wrapper when LB_CC_WRAPPER names a compiler
# cache (sccache). With sccache, Clang modules are off too: sccache caches no compile that uses
# them (-fmodules, and their -Xclang flags, which C files get as well), and Chromium turns them on
# for Android. The sccache server is started here, once for the whole build (gn_build stops it):
# an sccache that can't start (its cache unreachable: every compile would fail) is left out, with
# a warning: the build is slower, not broken. A folder that already holds a build for another
# target_cpu is left alone: rewriting it would throw that build away.
write_gn_args() {
  local out="$1" cpu="$2" had revision=""
  shift 2
  if [ -n "${LB_RELEASE:-}" ]; then
    # || return: a failed check stops this function even where the caller's errexit is off
    # (in an if or after ||), which a die inside $(...) alone wouldn't.
    revision="$(release_revision "$LB_RELEASE" "${CHROMIUM_VERSION:?source chromium/VERSIONS first}")" ||
      return
  fi
  mkdir -p "$out"
  had=""
  [ ! -f "$out/args.gn" ] || had="$(sed -n 's/^target_cpu = "\(.*\)"$/\1/p' "$out/args.gn" | tail -1)"
  [ -z "$had" ] || [ "$had" = "$cpu" ] ||
    die "$out holds an $had build, not $cpu: move or delete it to build $cpu there"
  merge_gn_args "$@" | { grep -v '^target_cpu = ' || true; } > "$out/args.gn"
  echo "target_cpu = \"$cpu\"" >> "$out/args.gn"
  if [ -n "$revision" ]; then echo "lb_release_revision = $revision" >> "$out/args.gn"; fi
  if [ -n "${LB_CC_WRAPPER:-}" ]; then
    command -v "$LB_CC_WRAPPER" >/dev/null || die "LB_CC_WRAPPER=$LB_CC_WRAPPER not found in PATH"
    if [ "$LB_CC_WRAPPER" = sccache ]; then
      # An S3 cache signs with the host's role (export_instance_credentials).
      if [ -n "${SCCACHE_BUCKET:-}" ]; then export_instance_credentials; fi
      # A server that is already running has another environment: stop it. --start-server checks
      # the cache storage and fails when it is unreachable (--show-stats starts no server, so it
      # can't tell). With no idle timeout the server lives until gn_build stops it, rather than
      # exiting during a long stretch without compiles (a link) and restarting mid-build, when
      # the credentials it was started with may have expired and the new one fails every compile;
      # it also keeps the stats of the whole build.
      export SCCACHE_IDLE_TIMEOUT=0
      sccache --stop-server >/dev/null 2>&1 || true
      if ! sccache --start-server >/dev/null; then
        printf 'warning: sccache could not start (above); building without the compiler cache\n' >&2
        return 0
      fi
    fi
    echo "cc_wrapper = \"$LB_CC_WRAPPER\"" >> "$out/args.gn"
    if [ "$LB_CC_WRAPPER" = sccache ]; then echo "use_clang_modules = false" >> "$out/args.gn"; fi
  fi
}

# run_ninja <ninja command>...: in CI, one line per step (~58,000 for a desktop build) overruns
# GitLab's 4 MiB job-log limit, after which the log stops: keep every 500th progress line and
# everything else (warnings, errors) in full.
run_ninja() {
  if [ -z "${CI:-}" ]; then "$@"; return; fi
  "$@" | awk '
    /^\[[0-9]+\/[0-9]+\] / { split(substr($1, 2), p, "/"); if (p[1] % 500 && p[1] != p[2] + 0) next }
    { print; fflush() }'
}

# check_google_api_key: on a release build (LB_RELEASE), stops unless LB_GOOGLE_API_KEY (a CI
# variable) holds an API key. The build scripts call it before anything starts, such as sccache's
# server, so a release without the key stops at once; add_google_api_key calls it too.
check_google_api_key() {
  [ -n "${LB_RELEASE:-}" ] || return 0
  [ -n "${LB_GOOGLE_API_KEY:-}" ] ||
    die "a release build needs LB_GOOGLE_API_KEY (the Safe Browsing key, a CI variable)"
  [[ "$LB_GOOGLE_API_KEY" =~ ^[A-Za-z0-9_-]+$ ]] ||
    die "LB_GOOGLE_API_KEY isn't an API key: only letters, digits, - and _"
}

# add_google_api_key <out dir>: on a release build (LB_RELEASE), sets google_api_key in
# <out dir>/args.gn to LB_GOOGLE_API_KEY (a CI variable), replacing the empty one ungoogled's
# flags.gn sets. The key lets Safe Browsing download its threat lists (desktop/README.md); the
# Google Cloud project behind it enables the Safe Browsing API only. A release without the key
# fails rather than ship with an empty database (check_google_api_key); other builds are left
# keyless. gn_build doesn't print the key.
add_google_api_key() {
  local out="$1"
  [ -n "${LB_RELEASE:-}" ] || return 0
  check_google_api_key
  { grep -v '^google_api_key = ' "$out/args.gn" || true; } > "$out/args.gn.new"
  echo "google_api_key = \"$LB_GOOGLE_API_KEY\"" >> "$out/args.gn.new"
  mv "$out/args.gn.new" "$out/args.gn"
}

# gn_build <src> <out dir, relative to src> <gn> <ninja> <target>...: gn gen (every arg must be
# one the tree knows), then ninja, with LB_NINJA_FLAGS (e.g. "-k 0" to collect every error in
# one pass). <gn> and <ninja> are commands, relative to <src> or on PATH. With sccache, its stats
# follow, then its server (started by write_gn_args) stops, whether the build passed or failed.
gn_build() {
  local src="$1" out_rel="$2" gn="$3" ninja="$4" status=0
  shift 4
  echo "args.gn ($out_rel):"
  sed -e 's/^google_api_key = "..*"$/google_api_key = (set)/' -e 's/^/  /' "$src/$out_rel/args.gn"
  # Chained with &&: errexit is off inside a command followed by ||.
  # shellcheck disable=SC2086
  (
    cd "$src" &&
      "$gn" gen "$out_rel" --fail-on-unused-args &&
      run_ninja "$ninja" ${LB_NINJA_FLAGS:-} -C "$out_rel" "$@"
  ) || status=$?
  if grep -q '^cc_wrapper = "sccache"' "$src/$out_rel/args.gn"; then
    sccache --show-stats
    sccache --stop-server >/dev/null 2>&1 || true
  fi
  return "$status"
}

# Desktop platform entries ------------------------------------------------------------------------
# Each desktop platform is one file, desktop/platforms/<name>.sh, that sets these variables and
# defines these functions (desktop/platforms/README.md says what each one is for).

LB_PLATFORM_VARS=(PLATFORM_LABEL PLATFORM_HOST PLATFORM_ARCHS PLATFORM_REPO PLATFORM_REPO_URL
  PLATFORM_TAG PLATFORM_FLAGS PLATFORM_GN PLATFORM_NINJA PLATFORM_TARGETS)
LB_PLATFORM_HOOKS=(platform_fetch_source platform_toolchains platform_branding platform_prebuild
  platform_report platform_run platform_package)

# host_platform: the desktop platform this machine builds by default.
host_platform() {
  case "$(uname -s)" in
    Darwin) echo mac ;;
    Linux) echo linux ;;
    MINGW* | MSYS* | CYGWIN*) echo win ;;
    *) die "no desktop platform for $(uname -s)" ;;
  esac
}

# load_platform <platforms dir> <name>: source the entry and check it is complete.
load_platform() {
  local dir="$1" name="$2" v f
  if [ ! -f "$dir/$name.sh" ]; then
    local have=() p
    for p in "$dir"/*.sh; do have+=("$(basename "$p" .sh)"); done
    die "no desktop platform \"$name\" (have: ${have[*]})"
  fi
  # shellcheck source=/dev/null
  source "$dir/$name.sh"
  for v in "${LB_PLATFORM_VARS[@]}"; do
    [ -n "${!v:-}" ] || die "$dir/$name.sh doesn't set $v"
  done
  for f in "${LB_PLATFORM_HOOKS[@]}"; do
    [ "$(type -t "$f")" = function ] || die "$dir/$name.sh doesn't define $f"
  done
  # shellcheck disable=SC2034  # read by the scripts that source this file
  PLATFORM="$name"
}

# check_platform_tag <platform tag> <ungoogled-chromium tag> <label> <carried dir>: the platform
# repo's tag is for that ungoogled-chromium release, "<tag>" or "<tag>.<platform revision>", or,
# while that repo hasn't tagged it yet, for an older release. Then its patches go on a newer tree
# than they were made for, and the ones that no longer apply are our rebased copies in the carried
# dir (desktop/carried/<platform>; check_patches.py checks they apply). The carried dir's TAG names
# the platform tag its copies were made for: another tag's patches and series may differ, so the
# copies are checked against it and the file rewritten before that tag is used. Once the repo has
# tagged the release, the carried copies are stale and have to go.
check_platform_tag() {
  if tag_is_for "$1" "$2"; then
    [ ! -e "$4" ] ||
      die "$3's repo has tagged ungoogled-chromium $2 ($1): delete $4, our copies of its patches for the release it hadn't tagged"
  elif [ -z "$1" ] || ! release_older "$1" "$2"; then
    die "$3's ungoogled-chromium tag ${1:-(none)} is for neither ungoogled-chromium $2 (chromium/VERSIONS) nor an older release"
  elif [ -e "$4" ]; then
    local made_for
    made_for="$(carried_tag "$4")"
    [ "$made_for" = "$1" ] ||
      die "$4 holds copies of $3's patches made for its tag ${made_for:-(none: no TAG file)}, not $1 (chromium/VERSIONS): check them and its series against $1, rebase what changed, then write $1 to $4/TAG"
  fi
}

# carried_tag <carried dir>: the platform tag its copies were made for, from its TAG file (spaces
# and line ends don't count), or nothing when it has none.
carried_tag() {
  [ ! -f "$1/TAG" ] || tr -d '[:space:]' <"$1/TAG"
}

# release_older <tag> <tag>: whether both are ungoogled-chromium tags ("<chromium version>-<rev>",
# maybe ".<platform rev>") and the first sorts before the second as a version (sort -V):
# "157.0.1.2-1.1" before "158.0.1.2-1", "158.0.1.2-1.1" before "158.0.1.2-2".
release_older() {
  local tag='^[0-9]+(\.[0-9]+){3}-[0-9]+(\.[0-9]+)?$'
  [[ "$1" =~ $tag && "$2" =~ $tag ]] && [ "$1" != "$2" ] &&
    [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | head -1)" = "$1" ]
}

# tag_is_for <platform tag> <ungoogled-chromium tag>: whether a platform repo's tag is for that
# ungoogled-chromium release: the tag itself, or it plus ".<platform revision>".
tag_is_for() {
  case "$1" in
    "$2" | "$2".*) [[ "${1#"$2"}" =~ ^(\.[0-9]+)?$ ]] ;;
    *) return 1 ;;
  esac
}

# repoint_files <perl regex> <replacement text> <file...>: replace the regex in each file that
# matches it (perl, not sed: BSD and GNU sed disagree on -i). A file is only written when it still
# matches, so running it again changes nothing and a build doesn't see the file as new.
repoint_files() {
  local from="$1" to="$2" f
  shift 2
  for f in "$@"; do
    LB_FROM="$from" perl -0ne 'exit(/$ENV{LB_FROM}/ ? 0 : 1)' "$f" || continue
    LB_FROM="$from" LB_TO="$to" perl -0pi -e 's/$ENV{LB_FROM}/$ENV{LB_TO}/g' "$f"
  done
}

# check_arch <arch>: the arch is one the loaded platform builds.
check_arch() {
  case " $PLATFORM_ARCHS " in
    *" $1 "*) ;;
    *) die "$PLATFORM_LABEL builds $PLATFORM_ARCHS, not $1" ;;
  esac
}
