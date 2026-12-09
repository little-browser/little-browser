# Desktop platforms

`scripts/fetch.sh` and `scripts/build.sh` do the steps every desktop platform shares. Each
platform is one entry here, `<name>.sh`, that they source after `../chromium/VERSIONS` and
`../chromium/scripts/lib.sh`; `--platform <name>` picks it, and the default is this machine's (`mac` on
macOS, `linux` on Linux, `win` on Windows). The entries are macOS (`mac.sh`) and Linux (`linux.sh`).

## What an entry defines

`load_platform` (`../chromium/scripts/lib.sh`) stops with the missing name when an entry lacks one of these.

| Variable | What |
|---|---|
| `PLATFORM_LABEL` | Name in messages, e.g. `macOS` |
| `PLATFORM_HOST` | `uname -s` of the machine that builds it (`--patches-only` runs anywhere) |
| `PLATFORM_ARCHS` | Architectures it builds: `arm64`, `x64` (the names used everywhere; `check_arch` takes no other spelling) |
| `PLATFORM_REPO`, `PLATFORM_REPO_URL`, `PLATFORM_TAG` | Its ungoogled-chromium platform repo, cloned into `third_party/<repo>` at the tag pinned in `chromium/VERSIONS` |
| `PLATFORM_FLAGS` | That repo's GN flags file, applied after ungoogled's `flags.gn` |
| `PLATFORM_GN`, `PLATFORM_NINJA` | The gn and ninja commands, relative to `build/src` or on `PATH` |
| `PLATFORM_TARGETS` | What `build.sh` builds (`chrome`) |

| Function | Called | What |
|---|---|---|
| `platform_fetch_source <arch>` | fetch, step 2 | Unpack the pinned Chromium tarball into `$SRC` |
| `platform_toolchains` | fetch, step 5, and `fetch.sh --toolchains-only` | The compilers and tools the build uses, for this machine, able to build every architecture in `PLATFORM_ARCHS` (both: Chromium's own clang and Rust at the revisions the tree pins, `chromium_toolchains`, Node.js at the tree's version, `tree_node`, and Dawn's Go, `dawn_go`, in `chromium/scripts/lib.sh`; Linux, on x64 hosts: also every architecture's sysroot, esbuild and the unit tests' fonts, arm64 being cross-compiled) |
| `platform_branding <src>` | fetch, step 6 | The platform's own icons, after the shared ones (`scripts/brand_assets.sh`) |
| `platform_prebuild <out dir>` | build, in `$SRC`, after `args.gn` | Platform args (macOS: `mac_sdk_path`), the environment the build needs (exported in `build.sh`'s shell; Linux: Node.js on `PATH`), the tools the build runs where it looks for them, and tools built once (gn; on Linux with Chromium's clang) |
| `platform_report <out dir>` | build, at the end | Print what was built |
| `platform_run <out dir> <profile> <hint> [args...]` | `run.sh` | Start that build with the developer profile and the browser arguments; `<hint>` completes the `build.sh` command it suggests when the build is missing |
| `platform_package [--arch <arch>]` | `build.sh --package [<arch>]` | Package the release build of that architecture (default: this machine's) |

Entries see `DESKTOP`, `UG` (ungoogled-chromium), `PU` (their own repo), `BUILD`, `SRC` and the
helpers in `../chromium/scripts/lib.sh` (`die`, `log`, …).

## Adding a platform

1. `<name>.sh` here, with everything above.
2. `args/<name>.gn`, applied after `args/common.gn`.
3. Its repo's tag in `../chromium/VERSIONS`, for the pinned ungoogled-chromium release, or for an
   older one while its repo hasn't tagged that release (`fetch.sh` stops on a newer one:
   `check_platform_tag`). On an older tag, our rebased copies of its patches that no longer apply
   go in `../carried/<name>/patches` at their paths in its repo, with its `series` there too when
   that changes, and `../carried/<name>/TAG` names the tag they were made for; `fetch.sh` and
   `check_patches.py` use them in place of its own, and stop when `TAG` isn't the pinned tag, or
   once its repo has tagged the release and the copies are stale. The release bot (`scripts/upstream.sh`,
   `release-bot.sh`) proposes a bump on each ungoogled-chromium release, with each platform's
   newest tag for it or an older one, and deletes the copies of a platform that has caught up; a
   new platform's repo joins its check.
4. Its own patches tagged `[<name>]` in `patches/series` (shared patches tagged `[desktop]` in
   `../chromium/patches/series` apply to it already); `../chromium/scripts/check_series.py` then
   requires the tag on any patch that touches its files, and `patch-check` checks its series.
5. A CI build job. A Linux-hosted one extends `.linux-chromium` (x64, merge requests) or
   `.linux-chromium-release` (protected refs), or their `-arm64` twins on the Graviton runners, in
   `.gitlab-ci.yml`: the build runners, a fresh `ubuntu:26.04` with sccache
   (`scripts/linux-build-host.sh`), and the compiler cache in S3, as the Android build uses them.

`../chromium/scripts/test_lib_sh.py` loads every entry here and checks it is complete and has its args file.
