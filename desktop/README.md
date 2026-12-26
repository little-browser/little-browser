# Desktop (macOS, Windows, Linux) — Chromium fork

Upstream Chromium **stable** + **ungoogled-chromium** patch set + our patches and source tree.
See [docs/design.md §4.1](../docs/design.md#41-desktop-how-we-fork-chromium).

## Layout

| Path | What |
|---|---|
| `../chromium/` | Shared with Android: our code (`lb/`, linked as `src/lb`), the shared engine patches, `VERSIONS`, `lib.sh` and the check scripts (`../chromium/README.md`) |
| `args/` | GN build args: `common.gn` + one per platform, applied after ungoogled's `flags.gn` |
| `platforms/` | One entry per desktop platform (`mac.sh`, `linux.sh`): what differs in fetching and building; `platforms/README.md` |
| `patches/series` | Our desktop Chromium patches, in order, one concern and one layer each, some tagged for one platform, applied after the shared ones (`../chromium/patches/series`); `patches/README.md` |
| `patches/ungoogled-exclude.txt` | ungoogled patches we skip (Safe Browsing and the Chrome Web Store are kept, MV2 is off) |
| `carried/<platform>/patches`, `carried/<platform>/TAG` | Our copies of a platform repo's patches, rebased for the pinned release while that repo hasn't tagged it, and the repo tag they were made for ("Platform patches" below); empty when every repo is caught up |
| `patches/domsub-exclude.txt` | Paths kept out of domain substitution (Safe Browsing, Widevine, the Chrome Web Store) |
| `entitlements/helper-plugin-entitlements.plist` | The Widevine CDM's helper's entitlements (library validation off), the repo's own: ungoogled-chromium-macos signs no plugin helper, so its copy is unused there and may go; the other helpers' come from it |
| `scripts/fetch.sh` | Download + prepare the source tree into `build/src` (`--platform <name>`; default: this machine's) |
| `scripts/brand_assets.sh` | Install the shared product logos from the repo's `branding/exports`; each platform entry adds its own icons (macOS `app.icns` + `Assets.car` via `actool`) |
| `scripts/build.sh` | Generate args and build with GN + Ninja (`--dev` for the fast dev build) |
| `scripts/linux-build-host.sh` | Prepare a CI container on the Linux build runners: fetch tools, and sccache built with our patches (`chromium/scripts/build-sccache.sh`) (`desktop`: also ninja and clang-format for the Linux desktop build) |
| `scripts/linux-unit-tests.sh` | Run our unit tests of a Linux release build, on a machine of its architecture |
| `scripts/run.sh` | Launch a build with a separate developer profile (macOS and Linux: each entry's `platform_run`) |
| `scripts/upstream.sh`, `release-bot.sh`, `macos-host.sh` | Release automation (CI); see `AGENTS.md` |

`build/` and `third_party/` are git-ignored.

## Prerequisites (macOS)

- ~100 GB free disk, 16 GB+ RAM (32 GB+ comfortable)
- Xcode with the Metal toolchain: `xcodebuild -downloadComponent MetalToolchain` if
  `xcrun metal --version` fails (≈840 MB from Apple)
- A macOS SDK the pinned LLVM can read: `build.sh` picks the newest one without the `arm64e.x1`
  target (on this setup the Command Line Tools' 26.5 SDK); override with `LB_MAC_SDK=/path/to/sdk`
- Tools from Homebrew, or the same ones from MacPorts:

```bash
brew install ninja coreutils esbuild typescript go python
```

- Python 3.10 or newer as `python3`: macOS's own `/usr/bin/python3` (3.9) fails Chromium's build
  scripts, so the package manager's `bin` (Homebrew: `/opt/homebrew/bin` on Apple silicon,
  `/usr/local/bin` on Intel; MacPorts: `/opt/local/bin`, where `port select --set python3
  python312` makes `python3`) has to come before `/usr/bin` in `PATH`;
  `fetch.sh` and `build.sh` stop at once on an older one. A CI runner's shell executor runs jobs
  in a login bash, where `/etc/profile`'s `path_helper` puts `/usr/bin` first again, whatever the
  runner's `environment` says: put the package manager's `bin` first in that user's
  `~/.bash_profile`. The DevTools frontend builds with the
  `tsc` and `esbuild` found on `PATH`

## Prerequisites (Linux)

Linux builds run in CI (`linux-x64`, `linux-arm64`), on the x64 build runners, for both
architectures: Chromium publishes its clang and Rust for x64 Linux hosts only, so arm64 is
cross-compiled against Chromium's arm64 sysroot into `out/Default-arm64`. Its unit tests run
natively on an arm64 runner (`linux-arm64-tests`, Graviton), from the build job's test binaries,
after `install-build-deps.py` has installed the libraries they load. A machine of our own builds
the same way: x64, Ubuntu 26.04 or similar, ~100 GB free disk, then, as root,
`scripts/linux-build-host.sh desktop` (fetch tools, ninja, clang-format, sccache) and, once `fetch.sh` has made the tree, `build/src/build/install-build-deps.sh
--no-prompt --no-chromeos-fonts --no-arm`. The toolchains are Chromium's own (`tools/clang`,
`tools/rust`), Node.js comes from nodejs.org at the tree's version with its published checksum,
the DevTools frontend builds with its own pinned TypeScript compiler from the tarball, and esbuild
comes from npm at the version DevTools pins. The unit tests' fonts are Chromium's, from the
Cloud Storage object `DEPS` pins, checked against its SHA-256. On both platforms, Dawn generates
part of its source during the build with Go: `fetch.sh` downloads the release Dawn's `DEPS` pins
from go.dev, checked against the SHA-256 Go publishes, into the tree where Dawn runs it (gclient
puts it there; the source tarball leaves it out). `scripts/linux-unit-tests.sh` runs our unit tests of a
build made with `LB_EXTRA_TARGETS="lb_unittests lb_core_unittests"`, on a machine of that build's
architecture, and `scripts/run.sh` starts
`out/Default/chrome` with the developer profile and the basic password store. User data lives in
`~/.config/little-browser`, policies in `/etc/little-browser/policies`.

## Build

Prepare the source tree (downloads the Chromium tarball and toolchains, applies all patches):

```bash
desktop/scripts/fetch.sh
```

Build (first run takes hours; re-run for incremental builds):

```bash
desktop/scripts/build.sh
```

Fast development build into `out/Dev` (component build, no LTO; first build takes hours like the
release one, after that most edits rebuild and link in seconds to a couple of minutes):

```bash
desktop/scripts/build.sh --dev
```

Run a build with a separate developer profile (`--dev` for `out/Dev`, `--fresh` for an empty profile):

```bash
desktop/scripts/run.sh --dev
```

Ad-hoc signed `.dmg` of the release build (`build/LittleBrowser-macos-<arch>.dmg`, `<arch>` being
`arm64` or `x64`, the app next to an Applications link), through `scripts/package-macos.sh`:

```bash
desktop/scripts/build.sh --package
```

Releases use `scripts/package-macos.sh --release` in CI: a Developer ID signature with the
hardened runtime, notarised and stapled, with the certificate and an App Store Connect API key read from
AWS Secrets Manager (`little-browser/signing/apple-developer-id` and `apple-notarization`) by the
release builder. While those secrets are empty it falls back to an ad-hoc signature. An ad-hoc
signature carries no signing options: the hardened runtime's library validation needs a Team ID.

Local builds are ad-hoc signed and the signature changes with every rebuild, so macOS asks for
the "Little Browser Safe Storage" keychain item each time ("Always Allow" is tied to the
signature). `run.sh` passes `--use-mock-keychain`. The flag covers only that item: importing
cookies still reads the other browser's real "‹browser› Safe Storage" key, and macOS asks.

The item is Little Browser's own (`patches/lb/keychain-name.patch`, `../chromium/lb/browser/keychain/`), not
Chromium's default "Chromium Safe Storage", which real Chromium shares. An install whose profile
already existed copies its password from "Chromium Safe Storage" once; a new install never reads
that item. A release's designated requirement pins our Team ID, because macOS lets whatever meets
it read the item without asking.

| Build | Folder | Use for |
|---|---|---|
| Release | `out/Default` | packaging, performance/memory measurements, final checks |
| Dev | `out/Dev` | day-to-day feature work (`args/dev.gn`) |

Those folders hold builds for this Mac's own architecture. A build for the other one
(`build.sh x64` on Apple silicon, `build.sh arm64` on an Intel Mac) goes to its own folder,
`out/Default-x64` or `out/Dev-arm64`, so it never replaces the native build; `run.sh --arch x64`
and `build.sh --package x64` use it. `build.sh` refuses to reuse a folder that holds another
architecture's build. One source tree builds both: `fetch.sh` installs Chromium's own clang
and Rust for this Mac (`tools/clang/scripts/update.py`, `tools/rust/update_rust.py`, at the
revisions the tree pins), which build for either architecture: Chromium builds Rust's standard
library itself, and its Rust package brings bindgen and Crubit. `fetch.sh --toolchains-only`
installs them again in an existing tree. Run the
scripts in a native shell: under Rosetta an Apple silicon Mac passes for an Intel one, and they stop.

We follow ungoogled-chromium-macos's recipe (`third_party/ungoogled-chromium-macos`, pinned in
`../chromium/VERSIONS`), with three differences: the Chromium **source tarball** instead of a git
clone (no `depot_tools`, much smaller download), PGO off (`chrome_pgo_phase = 0`: the tarball has
no profiles), and **Chromium's own toolchains** instead of the recipe's: its clang and Rust, the
ones Chrome is built with, from Google's Cloud Storage at the revisions the tree pins, and Node.js
from nodejs.org with its published checksum, as on Linux. The recipe's own LLVM and Rust are its
Chromium release's, so a macOS repo behind ours (`carried/mac`) would hold the toolchain back; its
patches for them are skipped (`patches/ungoogled-exclude.txt`).

CI cannot use standard hosted runners (time and disk limits). Builds run on Macs of our own, one
per architecture (`lb-macos-arm64`, `lb-macos-x64`), each building natively with a local sccache
compiler cache; a per-release EC2 Mac host that `scripts/macos-host.sh` brings up can take the
arm64 builds instead (`LB_MACOS_HOST`, see `AGENTS.md`).

## Things the base patch set changes that we must undo

ungoogled-chromium removes every Google endpoint. We keep three on purpose:

1. **Safe Browsing, standard mode.** ungoogled removes it in four layers; we undo each:

   | ungoogled layer | Our counter-measure |
   |---|---|
   | `safe_browsing_mode=0` in `flags.gn` | `safe_browsing_mode = 1` in `args/common.gn` |
   | 3 build-without-Safe-Browsing patches (core ×2, macOS ×1) | skipped (`patches/ungoogled-exclude.txt`). The macOS one also removes Screen AI / translation sandbox code that `disable-ai.patch` needs gone; that hunk is carried as `lb/macos-no-ai-sandbox-params.patch`. The core one also takes out a dependency that `missing-dependencies.patch` adds on the download file types proto, at a path Chromium no longer has; `lb/ungoogled-download-file-types-dep.patch` points it at the proto's folder |
   | `remove-unused-preferences-fields.patch` (~6,000 lines: Safe Browsing + unused sign-in prefs) and `move-js-optimizer-unfamiliar-sites.patch` (only needed because of it) | skipped as a whole — cheaper to maintain than splitting it every release. Cost: some unused sign-in fields stay in the Preferences file; sign-in itself stays disabled |
   | `pruning.list` deletes `safe_browsing_prefs.{h,cc}` and `signin_pref_names.{h,cc}` | kept (`patches/prune-keep.txt`) |

   `remove-uneeded-ui.patch` is written on top of `remove-unused-preferences-fields.patch`, so
   without it one hunk needs fuzz, which GNU `patch` (Linux CI) rejects. We skip it too and carry
   it rebased onto our tree, split by layer: `lb/ungoogled-remove-uneeded-ui.patch` and its `-ui`
   half. At 157.0.8103.78 the other 124 ungoogled patches apply cleanly without these six and the
   two in item 3.

   Then `chromium/patches/safe-browsing-standard-only.patch` makes it *standard only*: enhanced
   protection and extended reporting are hard-disabled (no pref, policy or sync can turn them on),
   real-time hash-prefix lookups are off (local hash-prefix database only), and no warning page
   offers either. `desktop/patches/lb/safe-browsing-standard-only-ui.patch` hides both options in
   Settings.

   Settings shows only Standard / No protection. Its only traffic is
   `safebrowsing.googleapis.com/v4/threatListUpdates:fetch` (no component updater, no real-time
   relay). A fresh profile also downloads the ad blocker's filter lists from their maintainers a
   few seconds after startup (`easylist.to`, `ublockorigin.github.io`, `pgl.yoyo.org`;
   `docs/desktop-ui.md`).

   The threat lists need an API key. A release build (`LB_RELEASE`) takes it from the CI
   variable `LB_GOOGLE_API_KEY` as `google_api_key` (`add_google_api_key` in
   `chromium/scripts/lib.sh`) and fails without it; the key's Google Cloud project enables the
   Safe Browsing API only, and `chromium/patches/api-key-safe-browsing-only.patch` keeps the
   features that start once a key is configured (translation, password affiliation lookups) off.
   Dev and merge-request builds have no key, so Google answers their request with `400` /
   "Permission denied" and their database stays empty. To try the lists in a dev build, start it
   with the key in `GOOGLE_API_KEY` (`GOOGLE_API_KEY=… desktop/scripts/run.sh --dev`): within five
   minutes the profile's `Safe Browsing` folder has its `.store` files. The database asks only
   for the lists Google gives a key (`chromium/patches/safe-browsing-public-lists.patch`): one
   it refuses, such as malicious binaries or billing, would fail the whole update, so downloads
   aren't checked against malicious binaries.
2. **Widevine.** The CDM arrives through Chromium's component updater from Google
   (`enable_widevine = true` in `args/common.gn`): downloaded at startup, then checked for updates
   every few hours. ungoogled's domain substitution breaks those URLs, so the updater paths are
   excluded from substitution (`patches/domsub-exclude.txt`). `lb/update-checks.patch` lets the
   component updater check for the Widevine CDM and nothing else (below). The CDM runs in a
   helper of its own, `Little Browser Helper (Plugin)` (`lb/cdm-helper.patch`,
   `chromium/lb/browser/media/cdm_helper.h`), which `scripts/package-macos.sh` signs with the
   hardened runtime but without library validation (`entitlements/helper-plugin-entitlements.plist`):
   under library validation a process loads only libraries signed by Apple or by its own team, and
   the CDM is Google's, so in the other helpers macOS refuses it and protected media can't play.
   `--lb-sidebar-demo=widevine` checks that the module loads and that its process is that helper;
   whether the signature really lets it load shows only in a Developer ID package, which
   `../chromium/scripts/media_check.py desktop --app <the package's app>` checks before a release
   (`../docs/media-check.md`).
3. **Extensions from the Chrome Web Store, updated without pings.** ungoogled keeps extensions
   but cuts them off from the store; we undo that and keep Manifest V2 off:

   | ungoogled layer | Our counter-measure |
   |---|---|
   | Domain substitution of the store's addresses, its update URL, which pages get `chrome.webstorePrivate`, which requests extensions may not see, the namespace of the update manifests `ExtensionDownloader` reads, and the update server store extensions check (`update.googleapis.com`) | `extension_urls.cc`, `_api_features.json`, `web_request_permissions.cc`, `safe_manifest_parser.cc` and `component_updater_url_constants.cc` are excluded (`patches/domsub-exclude.txt`) |
   | `disable-webstore-urls.patch`: no update checks, no process isolation for the store, store extensions treated as off-store | skipped (`patches/ungoogled-exclude.txt`) |
   | `0005-disable-default-extensions.patch` empties the store installer's download and install steps | put back by `lb/web-store-install.patch` (the rest of that patch stays) |
   | `remove-uneeded-ui.patch` removes every link to the store | `lb/web-store-links.patch` restores "Visit Chrome Web Store" (app menu → Extensions) and the store links on `chrome://extensions`; the empty list's link takes the store address from `extension_urls`, like the sidebar's |
   | `extensions-manifestv2.patch` keeps MV2 extensions running | skipped: MV3 only, as upstream |

   Updates: store extensions update through `update_client` from `update.googleapis.com`; those
   installed by policy, by another program or from a self-hosted server through
   `ExtensionDownloader`. ungoogled's `block-requests.patch` stops every `update_client` check;
   `lb/update-checks.patch` lets extensions' checks (product id CRX) and the component
   updater's check for the Widevine CDM through (`chromium/lb/browser/update/update_checks.h`),
   while every other component's stays stopped, and takes out the pings, the install id and the
   hardware fields. `ExtensionDownloader` sends no pings because its ping domain stays domain-substituted.
   What a check carries is listed in `docs/design.md` §5. `lb/web-store-no-referrer-chain.patch`
   keeps Safe Browsing's referrer chain from the store page.

   Checked in the built browser with `--lb-sidebar-demo=web-store`, `=extension-update`,
   `=update-manifest`, `=mv2-off` and `=store-links` (`../chromium/lb/README.md`). In `lb_unittests`,
   `WebStoreTest` fails if the store's addresses or update server get substituted, and
   `ExtensionUpdateCheckTest` runs an update check against a local server: it fails if a check
   carries a ping, an install id or hardware fields, or if a check that isn't an extension's
   goes out. `fetch.sh` stops if a line of `patches/domsub-exclude.txt` matches no file.

## Branding

Done by scripts at the end of `fetch.sh`, not by patches — they survive Chromium updates unchanged:

- `../chromium/branding/BRANDING` → product name, company, copyright, macOS bundle ID (`app.littlebrowser.LittleBrowser`).
- `../chromium/scripts/rebrand_strings.py --chrome` replaces "Chromium", "Chrome" and "Google
  Chrome" (not "Chromium OS", "The Chromium Authors", URLs, or other things named after Chrome such
  as the Chrome Web Store; "Chromium browser" becomes the name alone) in
  `chrome/app/chromium_strings.grd`, `components/components_chromium_strings.grd`,
  `chrome/app/generated_resources.grd` and `components/components_strings.grd` plus their `.grdp`
  parts. Translations are keyed by a fingerprint of the English text, so it recomputes the
  fingerprints with Chromium's own grit and re-keys every translation — otherwise all locales would
  silently fall back to English. (157.0.8103.78: 967 replacements, 591 messages, ~44,000
  translations in 81 languages.)
- `brand_assets.sh` copies the icons exported by the repo-root `branding/` (run `npm run export` there after
  changing the SVG masters) and compiles the macOS asset catalog with Xcode's `actool`.

Strings outside those two files that mention Chromium (e.g. some developer-facing pages) are not
rebranded.

## Platform patches

ungoogled-chromium's core repo is not enough to build on its own; each platform repo adds build
patches and steps. **macOS and Linux are wired up** (`ungoogled-chromium-macos`,
`ungoogled-chromium-portablelinux`, each series applied after the core series, minus
`ungoogled-exclude.txt`). Linux skips the Linux repo's `fix-compiling-on-arm64.patch`, which
builds LLVM and Rust on arm64 hosts; we cross-compile arm64 instead. Windows
(`ungoogled-chromium-windows`) is still to add.

A platform repo can lag behind ungoogled-chromium's release. Then `chromium/VERSIONS` pins its
newest tag, for an older release, and `carried/<platform>/patches` holds our copies of its patches
rebased for this one, at their paths in its repo (and its `series` when that changes: a patch the
new Chromium already has drops out). `carried/<platform>/TAG` names the repo tag a person made or
last checked them for. `fetch.sh --platform <name>` and `check_patches.py` take them in place of
its own, and fail when `TAG` isn't the pinned tag: a newer tag, still behind, may change or add
patches the copies don't have, and no check can see that, so a person compares the copies and
the series with the new tag's, then rewrites `TAG` (the bump's description says so).
`check_patches.py` checks the platform's whole series first, so it still names each patch that
needs carrying, and `--refresh` still refreshes ours. When the repo tags the release, the release
bot's bump takes the tag and deletes the copies.
