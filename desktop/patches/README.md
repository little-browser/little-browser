# Desktop patches

Our Chromium patches for the desktop, applied by `scripts/fetch.sh` after ungoogled-chromium's core
and platform patches and after the shared series, in the order `series` lists them. How to write
one is in `../AGENTS.md` ("Changing Chromium code"); `ungoogled-exclude.txt`, `domsub-exclude.txt`
and `prune-keep.txt` are explained in `../README.md`.

## Shared and desktop patches

The engine patches for a feature every Chromium platform has (the ad blocker, element hiding,
tracking parameters, Safe Browsing's standard mode, our prefs) are in `../../chromium/patches`,
with their own `series`, applied before this one. A shared patch holds engine code only: its view
half (`<name>-ui.patch`) stays here, and its Java half goes in `android/patches`. Everything that
only the desktop needs, engine code included (the tab strip, sessions, extensions, menus), is
here. Desktop and Android both apply the shared series before their own. The two trees differ (desktop
has ungoogled-chromium's patches, Android doesn't), so `check_patches.py` checks the shared series
on the desktop tree, `android/scripts/fetch.sh --patches-only` on Android's. A shared patch that
can't fit both is two entries in the shared series: the desktop's copy tagged `[desktop]` (every
desktop platform) and its twin tagged `[android]`.

## Layers

A patch for every platform holds one layer:

- **Engine:** everything that isn't view code: components, `content`, `extensions`,
  `chrome/browser` outside its UI folders, and models such as the tab strip and menu models.
- **View:** Views (`ui/views/`, `chrome/browser/ui/views/`), Cocoa (`chrome/browser/ui/cocoa/`)
  and WebUI (`chrome/browser/resources/`, `ui/webui/resources/`, `chrome/browser/ui/webui/`).

Strings (`.grd`, `.grdp`) can go with either. A change that needs both layers is two patches,
`<name>.patch` with the engine half and its reason, and `<name>-ui.patch` with the view half,
listed right after it. Linux and Windows use the same Views code, but Android and any other shell
don't: keeping the layers apart lets them take the engine half as it is. Our own UI lives in
`../../chromium/lb/`; view patches only hook it in. The one exception is WebUI pages inside a
Chromium WebUI: its `build_webui` takes only files in its own folder, so a page of ours there
(Settings' `lb_spaces/`) is new files in its `-ui.patch`, whose C++ side is still in
`../../chromium/lb/`.

## Platform tags

A patch for one platform starts its reason with the platform's tag, as in
`lb/updater.patch  # [mac] start the updater …`. The other platforms' builds skip it. A patch that
touches a platform's own files must be tagged: for macOS that is `.mm`, `*_mac.*`, `mac/` and
`cocoa/` (`_win`/`win/` and `_linux`/`linux/` likewise). A tagged patch is for one platform only,
so it may span layers. When a change needs a platform's files and shared ones that the other
platforms need too, the shared part is its own patch: `no-reopen-closed.patch` (engine),
`no-reopen-closed-ui.patch` (Views, WebUI) and `no-reopen-closed-mac.patch` (`[mac]`, Cocoa).

A patch has one set of line numbers, so every desktop platform that applies it must have applied
the same earlier patches of ours to its files. A tagged patch therefore comes after the untagged
patches that touch the same files, and a tagged one in the shared series moves here when a patch
here touches its files; otherwise the lines it adds move the later patch's hunks on its platform
only. Android is left out of this: its tree has none of ungoogled-chromium's patches, so its line
numbers differ anyway, and `git apply` takes a hunk at an offset.

## Checks

- `../../chromium/scripts/check_series.py` (CI `patch-layers`, every push): every entry exists and every patch
  is listed, tags name a platform in `../platforms/`, platform files are tagged, and no untagged
  patch mixes layers, and that each patch's files reach it with the same earlier patches of ours on
  every desktop platform (the ungoogled-chromium repos' patches are `check_patches.py`'s to check). It checks `android/patches` too, where Java and native code are the layers.
- `../../chromium/scripts/check_patches.py [--platform <name>]`: for every desktop platform
  (`--platform` for one), the platform repo's clone in `../third_party` is at its pinned tag (a
  missing or stale one is that platform's problem, reported with the clone command), its whole
  series applies, with our carried copies (`../carried/<name>/patches`, `../README.md`) in place
  of its own, and then ours for it, the patches tagged for it included, to that clean tree with no
  fuzz or offset; last, that the platform's pinned tag is one `fetch.sh` takes, with carried copies
  made for it (`../carried/<name>/TAG`). One platform's problems don't stop the next platform's
  check. CI's `patch-check` runs `fetch.sh --patches-only` for each platform and then this once,
  on a Chromium bump or a patch change, in a merge request or pushed to main. It uses GNU `patch`,
  which is stricter than macOS's about uneven context: a hunk with more context lines on one side
  needs fuzz there. With `--refresh` it first rewrites the line numbers of our hunks that only
  moved, as a Chromium bump's do, platform by platform, so a platform's own patches move with it,
  and then checks every platform again as the patches end up; the bot runs it on every bump it
  opens. Fuzz, a rejected hunk, and a moved hunk whose text is in the file more than once are left
  for a person, and fail.
