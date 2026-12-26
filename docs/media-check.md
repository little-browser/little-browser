# Media check before a release

What a release's builds are checked with before a person publishes them (design.md §13, step 7),
on every platform that has a build: macOS, Linux and Android. Two parts: an automatic check of
what the engine can do, and the streaming sites, played by hand. Both run on the signed build the
release will ship (the `.dmg`'s app, the Linux build's binary, the APK), with the ad blocker on,
as installed.

## The automatic check

`chromium/scripts/media_check.py` opens `chromium/scripts/media-check/index.html`, served from the
machine running it, in the build, and reads the page's outcome over Chromium's DevTools protocol.
The page asks the engine what a player would ask it:

| Probe | What passes |
|---|---|
| `secure` | The page is a secure context (encrypted media needs one) |
| `h264`, `aac`, `vp9`, `av1`, `opus` | MediaCapabilities says the engine decodes the codec at 720p (H.264 High, AAC-LC, VP9, AV1 Main, Opus); the report adds whether smoothly and power-efficiently, as the player sees it |
| `mse` | A MediaSource attached to a video opens and takes an H.264 buffer (HLS and DASH players play through it) |
| `clearkey` | ClearKey end to end: its MediaKeys, a session whose request for a key id gets a licence request, and the key given in a licence becomes usable |
| `widevine` | Widevine as a player uses it: its MediaKeys (which starts the CDM's process and loads the module), and a session whose `cenc` request the CDM answers with a licence request. Asked for again every 5 s for up to two minutes, since a fresh profile is still downloading the CDM through the component updater (design.md §7.12), whose first check is a minute after startup (10 s in a build the script starts) |
| `pip`, `fullscreen` | The Picture-in-Picture and Fullscreen APIs are available |
| `cdm_helper` (macOS, added by the script once Widevine works) | Among the browser's own processes (the one the script started, or, with `--port`, the one listening on it) is the helper signed without library validation, `Little Browser Helper (Plugin)` (`chromium/lb/browser/media/cdm_helper.h`); in any other helper macOS refuses the module in a signed package |
| `hevc`, `hls` | Reported, not required: HEVC needs the hardware's decoder, and HLS outside Media Source Extensions is the Android engine's alone |

Every probe but `hevc` and `hls` is required on every platform, except Widevine where the
platform has no CDM: Linux arm64, for which Google publishes none, and the Android SDK emulator,
which has only ClearKey.
The platform is the script's `--platform`, or this machine's or the device's when left out
(`android-emulator` when the device says it is the emulator).

**macOS and Linux.** The script starts the build on a fresh profile, with no first-run prompts,
the profile kept out of the keychain or keyring (as `desktop/platforms/<platform>.sh` starts a dev
build) and the component updater's first check at 10 s instead of a minute
(`--component-updater=fast-update`), so the release's download of the CDM is checked too, and
quits it afterwards; `--keep` leaves it open afterwards, ready for the sites below (the check page's own
server stops with the script, so its report lasts until the tab reloads: `--out` keeps it), and
`--profile` reuses a profile. The page gets `--timeout` seconds (180 by default) to finish, the
CDM's download and retries included.

```bash
chromium/scripts/media_check.py desktop --app "/Volumes/Little Browser/Little Browser.app" --keep   # the release's .dmg, mounted
chromium/scripts/media_check.py desktop --app desktop/build/src/out/Default/chrome                   # the Linux build's binary (the package's, once design.md §13 builds one)
chromium/scripts/media_check.py desktop --port 9222   # a browser already running with --remote-debugging-port=9222
```

A dev build works the same way (`desktop/build/src/out/Dev/Little Browser.app`); there
`--lb-sidebar-demo=widevine` checks the CDM and its helper as well (`chromium/lb/README.md`),
but whether the signature lets the module load shows only in the signed package.

**Android.** With the APK installed on a device or emulator (`android/README.md`, "Run it on an
emulator"), the script reaches the app's DevTools socket and the page through adb (`adb` on
`PATH`, or `ANDROID_HOME` set), opens the page in the app and reads the outcome; `--serial` picks
the device when several are connected. The app's socket is told from another browser's (Chrome
on a phone holds the plain name) by the package it answers with. Widevine is checked on a device:
the emulator has none.

```bash
chromium/scripts/media_check.py android --serial <device>
```

The script prints each probe with `PASS`, `FAIL` or `info` and ends with `media check
(<platform>): PASS` or `FAIL: <probes>`, exits 1 on a failure, and writes the outcome as JSON
with `--out`. A failure is a fault of the build, not of a site, and holds that build's publish
job until a new revision fixes it: a codec, the build arguments (`desktop/args/`, `android/args/`;
proprietary codecs and Chrome's ffmpeg branding); Widevine, the component updater's check for the
CDM (`desktop/README.md`, "Widevine") or, with `cdm_helper`, the package's signing and the helper's
entitlements (`desktop/scripts/package-macos.sh`); picture-in-picture or fullscreen, a feature
flag. The check doesn't decode a picture or talk to a service: the sites do.

## The streaming sites

Played by hand in the same build, with ads blocked (the default). Fill the table in once per
build of the release: macOS arm64 and x64, Linux x64 and arm64, and Android (a phone or tablet;
arm64 and, for Chromebooks, x64 share one engine, so one device covers the sites and the other
build gets the automatic check). The sites' players change on their own, and so do the filter
lists (every 4 days), so the table is the check of the release day.

| Site | Play | Plays | Seeks | Quality | Fullscreen | PiP | Live |
|---|---|---|---|---|---|---|---|
| YouTube | A video at 1080p or above; a live stream | | | | | | |
| Twitch | A live stream | | | | | | — |
| BiliBili | A video; a live stream | | | | | | |
| Vimeo | A video | | | | | | — |
| Dailymotion | A video | | | | | | — |
| Netflix (Widevine; an account) | An episode | | | | | | — |
| Spotify (Widevine; an account) | A track in the web player | | | | | | — |

- **Plays**: picture and sound start and keep going, with the right codec where the site offers
  several (YouTube's stats for nerds say which).
- **Seeks**: a jump forward and back resumes within a moment; on a live stream, back into the
  buffer and back to live.
- **Quality**: a switch in the player's settings takes effect; note the highest quality the
  service gives (Netflix and Spotify cap browsers without a VMP signature, design.md §7.12).
- **Fullscreen**: the player's button, and Escape back.
- **PiP**: the pop-out button on the playing video and the window it opens; switching to another
  tab pops the video out by itself (auto-PiP, ux.md §6), and coming back closes the window. On
  Android, Home takes the app into picture-in-picture with the video.
- **Live**: the site's live stream plays, with the player saying it is live.

**The ad blocker.** A player that doesn't start or stalls is checked again with ads allowed on the
site (page info → Cookies and site data → the Ads switch; on desktop also the command bar's
"Allow ads on this site"): if it plays then, a filter rule or an element-hiding rule broke it, and
that is a blocker bug, filed with the site and the rule, and reported to the list's maintainers;
the Ads switch is the way round in the meantime. A site that worked at the release can break
between releases, as the lists update on their own: a report of one is handled the same way.

**Linux.** The Linux CDM has no VMP signature, so Linux needs none, but a service may still
refuse or cap a browser it doesn't know: the Netflix and Spotify rows record whether they play
and at what quality. Linux arm64 has no CDM, so its DRM rows are "no CDM", not failures. The
Linux rows are filled in once its build runs as a browser (design.md §11).

**Android.** The emulator has no Widevine: the DRM rows need a device. A phone checks the phone
shell's player controls, a tablet the sidebar's.

The person publishing keeps the script's output (`--out`) and the filled-in table for the
release; a site that fails is fixed before the publish job runs, or the publish waits.
