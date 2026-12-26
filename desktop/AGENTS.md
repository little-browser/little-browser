# desktop/ — the Chromium fork

`README.md` here covers prerequisites, the Safe Browsing and Widevine exceptions, and branding.
This file covers how to work in the fork.

## How the source tree is made

`scripts/fetch.sh` builds `build/src` (git-ignored, about 100 GB) in this order:

1. the Chromium tarball pinned in `../chromium/VERSIONS`;
2. ungoogled-chromium's core patches, then its platform patches (macOS: ungoogled-chromium-macos),
   minus `patches/ungoogled-exclude.txt`;
3. our shared engine patches, `../chromium/patches/series`, then our desktop patches,
   `patches/series`, each without the patches tagged for another platform;
4. domain substitution, which rewrites Google domains to `*.qjz9zk` in listed files, minus
   `patches/domsub-exclude.txt`;
5. the platform's toolchains, for this machine, able to build both architectures: on both,
   Chromium's own clang and Rust at the revisions the tree pins (its Rust carries Crubit and
   bindgen and builds each architecture's standard library), Node.js at the tree's version, and
   the Go release Dawn's `DEPS` pins, which generates part of Dawn's source during the build; on
   Linux, on x64 hosts only, also both sysroots, esbuild and the unit tests' fonts, with arm64
   cross-compiled by `build.sh arm64`. The macOS repo's own LLVM and Rust, and its patches for
   them, aren't used (`patches/ungoogled-exclude.txt`);
   `fetch.sh --toolchains-only` redoes this step in an existing tree;
6. branding: `rebrand_strings.py`, `brand_assets.sh` and the platform's own icons;
7. symlinks `src/lb` → `chromium/lb` and `src/lb_core` → `core/lb-core`.

`fetch.sh` and `build.sh` do the steps every platform shares; what differs per platform (its
ungoogled-chromium repo, the tarball and toolchain download, its icons, the tools it builds before
GN, what it packages) is one file, `platforms/<name>.sh`, plus `args/<name>.gn`.
`platforms/README.md` lists what an entry defines and how to add one.

So **our patches apply before domain substitution**. A patch must be made against the text as it
is before substitution, not against what you see in `build/src`.

## Changing Chromium code

Follow the minimal-patch rule in `CONTRIBUTING.md`, in this order: build flag (`args/`), default
pref or feature flag, hiding in the UI, and only then a patch. Our features live in `../chromium/lb/`. Patches
only hook them in, except a WebUI page inside one of Chromium's WebUIs, which its build takes only from
its own folder (`patches/README.md`).

Workflow for a patch:

1. **Get the clean base.** Run `../chromium/scripts/check_patches.py --keep "$T"` with a fresh `$T`:
   `$T/<platform>/base/<file>` is each file our series touches on that platform, exactly as
   `fetch.sh` sees it just before our patches (Chromium tarball plus ungoogled-chromium's patches,
   from the clones in `third_party`, which the checker requires at their pinned tags). For a file no patch touches yet, the base is the
   file in `build/src` if `grep -c qjz9zk` finds nothing there; otherwise get it from the tarball
   and ungoogled's patches the same way. Never use `build/domsubcache.tar.gz`: its `orig/` copies
   were saved after our series ran, so they already contain our patches.
2. **Edit a copy and diff it against the base.** Write the patch with
   `diff -u --label a/<file> --label b/<file> "$T/<platform>/base/<file>" <your copy>` (or keep the history
   in a scratch git repo such as `build/minitree`, committing the base as `base: …`).
3. **Write the patch.** Save it as `patches/lb/<name>.patch`, starting with `#` comment lines
   that explain why the patch exists. One concern per patch, and one layer: engine code and view
   code (Views, Cocoa, WebUI) go in separate patches, `<name>.patch` and `<name>-ui.patch`, so
   another platform can take the engine half (`patches/README.md`). The engine half of a feature
   every Chromium platform has goes in `../chromium/patches/<name>.patch` instead.
4. **Add it to the series.** List it in `patches/series` (or `../chromium/patches/series`) with a
   one-line reason, starting with
   `[mac]` (or another platform's tag) when it is for one platform only; a patch that touches a
   platform's own files (`.mm`, `*_mac.*`, `cocoa/`) must be. Order matters: a patch comes after
   the patches for every platform that touch the same file, and is diffed from the state after
   them (`$T/<platform>/patched` holds every file after the whole series); a patch for every platform comes
   before those tagged for one platform that touch its files, so its line numbers are the same on
   each (`patches/README.md`), and a tagged one goes last. `../chromium/scripts/check_series.py`
   checks the layers, the tags and this order on every push.
5. **Check it applies to a clean tree:** `../chromium/scripts/check_patches.py`, which checks every
   desktop platform's series, the patches tagged for one platform included (`--platform <name>`
   narrows it to one while you iterate; run it for all before you commit, since a refresh of one
   platform leaves another's tagged patches as they are). It fails on any rejected
   hunk, fuzz or offset. `git apply --check -R` against `build/src` is not enough: `build/src`
   already contains every patch, so a patch made from the wrong base passes it.
6. **Mirror the change into `build/src`.** Copy the patched file across, or edit it in place if it
   contains `qjz9zk`, so that you don't undo the substitution. A clean `fetch.sh` remains the
   final test before a release.

A new `.cc` or `.h` file under `../chromium/lb/` has to be registered. View-free logic and its tests go in
`../chromium/lb/BUILD.gn` (`//lb:engine` when Android needs it too, else `//lb:model`; `lb_unittests`), and
browser-process code every Chromium platform runs in `//lb:browser`, with no patch needed. View code goes in the sources
list in `patches/lb/sidebar-hooks.patch` (the `vertical_tab_strip_region_view` target); regenerate
that patch afterwards. Code that runs in a page's renderer process goes in `../chromium/lb/BUILD.gn`'s
`//lb:renderer`, which `chrome/renderer` depends on (`chromium/patches/element-hiding.patch`), and
talks to the browser over a Mojo interface in `../chromium/lb/common` (`//lb:mojom`). View-free logic both sides
share goes in `../chromium/lb/common` too, in a tested target such as `//lb:page_names`.

## Build

```bash
scripts/build.sh --dev            # out/Dev: component build; a one-file edit rebuilds in ~30 s
scripts/build.sh                  # out/Default: release; for packaging and performance numbers
scripts/build.sh x64              # another architecture than this Mac's: out/Default-x64
LB_NINJA_FLAGS="-k 0" scripts/build.sh --dev   # keep going and collect every error in one pass
LB_EXTRA_TARGETS="lb_unittests lb_core_unittests" scripts/build.sh   # the unit tests in the same build
```

Changes to `BUILD.gn` or `.grd`/`.grdp` files take minutes, not seconds.

**Compiler cache.** `LB_CC_WRAPPER=sccache scripts/build.sh …` sets GN `cc_wrapper`, so
compiles are cached by file content and still hit after `fetch.sh` recreates the tree. It also
sets `use_clang_modules = false`, because sccache caches no compile that uses Clang modules (the
macOS tree has them off already; Chromium turns them on for Android). Its stats at the end of the
build say how many compiles it could not cache, and why. An sccache that can't start (its S3
cache unreachable) is left out with a warning, and the build runs without it. Configure
the cache with sccache's own variables (`SCCACHE_DIR`, `SCCACHE_CACHE_SIZE`, `SCCACHE_BUCKET` for
S3). Turning it on or off changes every compile command, so the next build recompiles everything
once. Machines that share a cache need the same checkout path, or the keys won't match.

**A release's version.** `LB_RELEASE=157.0.8103.78-3 scripts/build.sh` builds release
`v157.0.8103.78-3`: the About page and `chrome://version` show that version (GN
`lb_release_revision`), and the build stops if the tree isn't on that Chromium version. CI sets it
from the tag. Without it the build shows the Chromium version alone.

## Release automation

- `scripts/upstream.sh` says whether ungoogled-chromium has a release, or a platform repo a tag,
  newer than `../chromium/VERSIONS`, and which platform repos haven't tagged the release yet;
  `--write` updates it and deletes `carried/<platform>` of a platform that has caught up. Safe
  to run locally.
- `scripts/fetch.sh --patches-only` stops after the patches, on any OS. CI's `patch-check` runs it
  for each platform, then `check_patches.py` for all of them, on merge requests and pushes to main
  that touch the pins, the patches, the platform entries, the carried copies or the scripts that
  apply them (the job's `changes:` list).
- `scripts/release-bot.sh bump|tag` is CI-only (it pushes as the bot); `LB_DRY_RUN=1` prints the
  push instead. `bump` also refreshes our patches' line numbers for the new Chromium
  (`check_patches.py --refresh`, safe to run locally); what that can't fix goes ahead in the merge
  request for `patch-check` to report.
- `scripts/macos-host.sh up` is CI-only, and runs only while macOS builds are on the EC2 Mac
  (`LB_MACOS_HOST` `ec2`; normally they run on Macs of our own): it allocates or reuses the per-release EC2 Mac
  host, starts the builder and, if one is configured, attaches its persistent data volume. The infrastructure behind it lives in
  the infrastructure repository.
- `scripts/package-macos.sh [--arch <arch>] [--release] [<version>]` signs out/Default's app
  (out/Default-<arch> for the other architecture) and makes `LittleBrowser-macos-<arch>.dmg`,
  `<arch>` being `arm64` or `x64`; the app reads its own architecture's update feed,
  `updates/macos-<arch>.xml`; `--release` (CI) uses the Developer ID from Secrets Manager and notarises. `build.sh
  --package` runs it without `--release` (ad-hoc). With a version and an update key it also adds
  the updater (Sparkle) and writes the `.dmg`'s update signature to a `.update.json`; to try an
  update locally, give it `LB_UPDATE_KEY_FILE` and `LB_UPDATE_FEED_URL` (see its header). The
  version has to be the one the build was made for (`LB_RELEASE`, in `out/Default/args.gn`):
  `--release` stops otherwise, a local run warns. `--input <tarball>` packages a build made on
  another Mac, which `scripts/pack-macos-build.sh <arch> <tarball>` packed there with its
  `args.gn` and entitlements: CI signs the Intel Mac's x64 build this way on the Apple silicon Mac.
- `scripts/release_notes.py notes …` prints a release's notes from the commits' `Release-note:`
  lines, and `markdown …` a release in `releases.json` as Markdown; safe to run locally.
- `scripts/publish-release.sh <version> <LittleBrowser-macos-<arch>.dmg>` (or an Android
  `LittleBrowser-android-<arch>.apk`, for `android/scripts/publish-android.sh`) and
  `scripts/deploy-site.sh` are CI-only: they put a release on downloads.littlebrowser.app (in
  `releases.json`, and for macOS in the update feed, written by `scripts/update_feed.py`) and
  upload `site/` to littlebrowser.app.
  `scripts/download-stats.sh` (CI-only, daily) counts each file's downloads and updates from the
  downloads host's logs (`scripts/download_stats.py`) into `stats.json`.
  `scripts/publish-homebrew.sh <version> macos-<arch>` (CI-only, after a macOS build's publish)
  rewrites the Homebrew cask in our tap from `releases.json` (`scripts/homebrew_cask.py`, which is
  safe to run locally) and pushes it to the tap's `main`. `LB_DRY_RUN=1` prints what they would
  do. The Python scripts' tests: `python3 -I -m unittest discover -s scripts`.

## Run and verify

```bash
scripts/run.sh --dev              # dev profile in build/dev-profile-dev
scripts/run.sh --dev --fresh      # move that profile aside first and start clean
```

For scripted checks, launch the binary directly with a throwaway profile:

```bash
APP="build/src/out/Dev/Little Browser.app/Contents/MacOS/Little Browser"
"$APP" --user-data-dir="$T/p" --use-mock-keychain [--no-first-run] [--lb-ui-snapshot=$T/x.png]
```

- **Always pass `--use-mock-keychain`.** Each rebuild gets a new ad-hoc signature, and macOS
  would otherwise ask for keychain access every time.
- **Turn off the quit warning first.** "Warn Before Quitting" is on by default, so a scripted
  quit stops at a dialog. Write `{"browser":{"confirm_to_quit":false}}` to `$T/p/Local State`
  before the first launch.
- **Test both first-run paths.** `--no-first-run` skips first-run code: the welcome tab, the
  first-run profile naming and the default-browser prompt. Run without it as well when a change
  touches startup.
- **AppleScript quit.** Address the app by bundle id,
  `tell application id "app.littlebrowser.LittleBrowser" to quit`, not by path.
- **Snapshots.** `--lb-ui-snapshot*` capture a PNG and then quit the app. `--lb-sidebar-demo=…`
  drives sidebar states for them (see `../chromium/lb/README.md`).
- **Logs.** `--enable-logging=stderr --vmodule=<file>=1` shows `VLOG(1)` output. The
  `objc[…]: Class … is implemented in both` lines are harmless; they come from the component
  build.
- **Start pages.** Most `chrome://` URLs passed on the command line are ignored. Reach them
  through first run or the UI.
- **No keystrokes.** Keystroke and click automation usually isn't permitted on this machine. Say
  what you couldn't drive instead of assuming it works.

User data lives in `~/Library/Application Support/Little Browser`. Dev runs use
`build/dev-profile-dev` instead.
