# Android — Chromium fork

Chromium's own Android app (`chrome_public_apk`) with the app ID `app.littlebrowser.browser`, the
engine patches every Chromium platform shares (`chromium/patches`) and our Android privacy and
ad-blocker patches, with our source tree linked in, and our shell on top (`chromium/lb/android`):
spaces, the bar at the bottom, the search screen, the all-tabs view and spaces sheet, the tablet
sidebar on Chromium's vertical tabs, Peek opening as a tab, the little window, first run's
search engine and password-manager questions, a window per profile, bookmarks file import and the
per-site Ads switch. See [docs/design.md §4.2](../docs/design.md#42-android); the shell, what it
shares with desktop and how each macOS feature comes to Android are in
[docs/android-ui.md](../docs/android-ui.md). It uses
`lb-core` through the desktop's C++ binding, and its Java reaches it through Chromium's JNI
(`chromium/lb/android`).

It is built from Chromium itself, not ungoogled-chromium: ungoogled-chromium has no maintained
Android platform repo, and its patches and flags are only tested on desktop. The Chromium version is
the desktop one, in `chromium/VERSIONS`. `fetch.sh` links `src/lb` → `chromium/lb` and `src/lb_core`
→ `core/lb-core`, as the desktop's does, and applies the shared series before ours, so the build
compiles `//lb`'s targets for every platform (`chromium/lb/AGENTS.md`). The `android-arm64` and
`android-x64` CI jobs build it and run our Java's Robolectric tests; what has been checked on a phone emulator is in
[docs/android-ui.md](../docs/android-ui.md).

## Layout

| Path | What |
|---|---|
| `args/android.gn` | GN args: Android, official release build, app ID, no Google API keys or field-trial config |
| `patches/series` | Our Android Chromium patches, in order, one concern each, applied after `chromium/patches/series` |
| `scripts/fetch.sh` | depot_tools, a gclient checkout of Chromium with the Android SDK, NDK and PGO profiles, then the shared patches and ours, and the links to our source tree, into `build/src`; `--patches-only` checks both series still apply |
| `scripts/build.sh` | Generate args and build `ChromePublic.apk` with GN + Ninja, then run our Java's Robolectric tests (`lb_junit_tests`) |
| `scripts/java_classpath.py` | Pack the jars on Chrome's Java compile classpath and the generated sources into `java-classpath.tar.gz`, so our Java and the Java our patches change compile with plain `javac` on any machine; tested by `test_java_classpath.py` |
| `scripts/version_code.py` | A release's version code (Release, below) |
| `scripts/sign.sh`, `scripts/signing-keys.sh`, `scripts/keys.sh` | Sign a release's APK and App Bundle; make the keys, once; read a key and its pinned certificate |
| `scripts/native_symbols.py`, `scripts/bundle_crash_files.py` | What Google Play reads a release's crash stacks with: pack the function names of the bundle's native libraries; put them and R8's map in the bundle before it is signed |
| `scripts/play.py` | Google Play's Developer API: upload, promote, store listing |
| `scripts/fdroid-repo.sh` | Our F-Droid repository on the downloads host |
| `scripts/package-android.sh`, `scripts/publish-android.sh`, `scripts/play-android.sh`, `scripts/fetch-secrets.sh`, `scripts/release-host.sh` | The release jobs' steps |
| `signing/` | SHA-256 fingerprints of our keys' certificates, which the scripts check every signature against; `signing-keys.sh` writes each as it makes the key, and until then the release jobs that need it stop |
| `listing/` | The store listing Google Play and F-Droid show: `en-US`, and each website language's copy, written by `desktop/scripts/site_i18n.py build` from `site-i18n/<lang>.json`'s `listing` part |

`build/` and `third_party/` are git-ignored. The scripts share their helpers with the desktop
ones (`chromium/scripts/lib.sh`: the series, GN args, gn + ninja, sccache, the CI build log).

The patches change native code or Java, never both in one patch; `chromium/scripts/check_series.py`
checks this along with the desktop series (`desktop/patches/README.md`).

## Privacy

The baseline is docs/design.md §5. A Chromium build that isn't Google Chrome already leaves out
usage statistics (UMA), crash uploads, repeated field-trial fetches, Omaha update checks, Google
sign-in and accounts (no Google Play services bridge), Lens, surveys and WebAPK minting. It has
no Google API keys, but for a release's Safe Browsing key (below). Our patches turn off what still reaches Google on its own, and set the privacy
defaults the desktop build has:

| Patch | Stops or changes |
|---|---|
| `no-first-run-variations-seed` | Field-trial seed from `clientservices.googleapis.com` during first run |
| `no-component-updates` | Component updater checks to `update.googleapis.com` |
| `no-network-time-queries` | Time queries to `clients2.google.com` |
| `no-autofill-server` | Form signatures sent to `content-autofill.googleapis.com` |
| `no-search-preconnect` | Background connections to the search engine |
| `no-popular-sites` | The "popular sites" list from `www.gstatic.com` for new tab tiles |
| `no-discover-feed` | The Discover feed (`discover-pa.googleapis.com`) on the new tab page |
| `no-google-doodle` | Doodle and logo downloads from `www.google.com` on every new tab |
| `no-google-favicon-server` | Favicons from `t0.gstatic.com`, which would learn the sites behind tiles and bookmarks |
| `no-thumbnails-on-disk` | The files of Chromium's thumbnail cache; home saves its own tab previews, one small picture a tab (docs/ux.md §10), and `tab-previews-cleared` deletes them with browsing data |
| `translate-off-by-default` | Translate offers (they fetch from `translate.googleapis.com`) and the ranker model |
| `welcome-terms-url`, `welcome-terms` | The welcome screen's terms link opens our terms of use (littlebrowser.app/terms), not Google's |
| `no-account-button` | The Google account button on the new tab page's bar, which only led to sign-in |
| `no-adaptive-toolbar-button` | The bar's adaptive shortcut button (Ask Gemini, New tab, Share and others) and Settings › Appearance's Toolbar shortcut |
| `settings-no-google-deps`, `settings-no-google` | Settings' Google services, sign-in and Password Manager rows: Settings has no "You and Google" section, its "Autofill" page has no Password Manager card, Delete browsing data has no "Saved passwords", and search suggestions' switch is on the Search engine page. The Google services page, which Privacy and security links to for Touch to Search, shows Google's own switches (sign-in, usage statistics and crash reports, pages' addresses sent to Google) only while they are on |
| `privacy-default-prefs` | Google sign-in not allowed; Touch to Search off. The other privacy defaults are shared with the desktop (`chromium/lb/browser/prefs/pref_defaults.*`): third-party cookies blocked; search suggestions, hyperlink auditing, address and card autofill, password saving and auto sign-in, and payment-method queries off |
| `first-run-usage-stats-off` | The first-run screen no longer opts in to usage statistics |
| `safe-browsing-local-database` | Safe Browsing's checks through Google Play services, which this build has no bridge to, so they would check no page: pages are checked against the desktop's local hash-prefix database instead, which sends Google only a short hash prefix on a match. It downloads the page lists (phishing, malware, unwanted software), not the desktop's download and extension lists (`chromium/patches/safe-browsing-public-lists.patch`). Standard protection only, as on the desktop (`chromium/patches/safe-browsing-standard-only.patch`) |
| `no-adservices` | The ad services permission and configuration Chrome's manifest keeps, though Chromium no longer has the Privacy Sandbox ad APIs that used them. `check_apk.py`, which `build.sh` runs, stops a build whose APK, or a release's bundle for Google Play, asks for ad services or the advertising ID |
| `no-unused-service-permissions` | The permissions for the kinds of foreground service the app never runs: camera, microphone, screen sharing and data sync. `check_apk.py` stops a build that asks for any kind but media playback |

HTTPS-First (balanced mode) is already Chromium's default.

Safe Browsing's threat lists need a Google API key. A release build (`LB_RELEASE`) takes it from
the CI variable `LB_GOOGLE_API_KEY` as `google_api_key` (`add_google_api_key` in
`chromium/scripts/lib.sh`) and stops without it; the key's Google Cloud project enables the Safe
Browsing API only, and `chromium/patches/api-key-safe-browsing-only.patch` keeps the features that
start once a key is configured (translation, password affiliation lookups) off. Other builds have
no key, so Google refuses their list downloads and their database stays empty.

## Not a test build

Chromium takes a build with no release channel, which ours are, for one of its developers' own, and
opens to other apps what Chrome's releases keep to themselves, or leaves its developers' tools on.
`args/android.gn` turns off the tracing it adds to the Java, and these patches take out the rest
that matters to people. (Naming the channel "stable" instead would need patches of its own: an x64
bundle then wants a file Chromium doesn't have, and some installs would keep a log for crash
reports.)

| Patch | Takes out |
|---|---|
| `no-test-entry-points-manifest`, `no-test-entry-points` | The AI agent's service, with which any app could stop the browser; the broadcast that stands in for Android's word that a web app is gone; the intent that switches the incognito launcher off. `check_apk.py` stops a build that has either of the first two |
| `no-partner-customizations` | The homepage, bookmarks and incognito switch a phone's maker can set for the browser it ships, which a test build takes from any app |
| `card-editor-secure` | A payment card's number in screenshots, screen recordings and Recents while it is edited in Settings |
| `no-test-manifest-entries` | Profiling by a computer trusted for USB debugging, which `check_apk.py` refuses too, and the offer to open Web Bundles, which the browser can't show |
| `small-crash-dumps` | The larger part of the memory a crash report kept on the phone; none is ever sent |
| `developer-options-hidden` | Developer options in Settings, until the version in About is tapped seven times |
| `no-binder-timing` | The timing of calls to Android's services on the main thread. `check_apk.py` stops a build that has it |
| `dex-repair` | Nothing: puts back Chromium's repair, on Android 10, of compiled code the page processes can't read |
| `no-strict-mode` | Android's StrictMode, which logs programming mistakes with their stack traces |
| `web-push-address` | The test servers' address sites got for push messages, in place of the push service's public one. `check_apk.py` stops a build that has it |

## No promos

Chromium's app promotes its own features; these patches remove that, as docs/ux.md §1 (Calm)
asks:

| Patch | Removes |
|---|---|
| `no-home-modules` | The new tab page's home modules: Chrome tips and the setup list, "continue with this tab", Safety Hub notices, price tracking, the promo to share tabs with Android's search |
| `no-ntp-customization-promo` | The "Now you can customize your homepage" sheet, its help bubble and its promo card; customising stays in the menu |
| `no-startup-notification-prompt` | The notification permission prompt at startup; a site or feature that needs notifications still asks when it does: `contextual-notification-permission` turns those requests on (the first incognito tab, whose notification closes them all and shows once notifications are allowed; a download, one question at a time however many progress updates ask and in whichever window; twice at most, a week apart), which Google turns on by field trial |

## Branding

`scripts/fetch.sh` renames the product in Chromium's string files with the desktop's script,
`chromium/scripts/rebrand_strings.py`, re-keying their translations. Chromium's Android strings
call the app "Chrome" as often as "Chromium" ("Welcome to Chrome"), so it renames both
(`--chrome`), but not other things named after Chrome (ChromeOS, the Chrome Web Store) or
Google's terms of service. The app's name itself is a resource, not a string: `app-name.patch`.
`scripts/brand_assets.sh` copies the launcher icon's layers and the logos from
`branding/exports/android` over Chromium's: `app-icon.patch` puts the layers together as the
adaptive icon, with our mark as the monochrome layer of themed icons, and `logo-dark.patch` lists
the lockup's white copy for dark mode. Chromium's animated logo (`signin_spin.json`), drawn over the
welcome screen's logo, is taken out of its layouts (`no-chromium-logo-animation.patch`): it only
turns into the Google account's picture when signing in, which this build doesn't allow.

## Prerequisites

Chromium builds Android only on Linux x64. Ubuntu 26.04, as in CI (Chromium supports 22.04 and
24.04 too), 100 GB+ free disk, 16 GB+ RAM, and `git`, `python3`, `curl`, `lsb-release` and
`sudo`. Not macOS, so not the desktop build machine.

## Build

Prepare the source tree. This is a gclient checkout without history (tens of GB), not the source
tarball, which lacks the Android SDK and NDK:

```bash
android/scripts/fetch.sh
```

Install Chromium's build dependencies for Android (uses `sudo`):

```bash
android/build/src/build/install-build-deps.sh --android --no-chromeos-fonts
```

Build (first run takes hours; re-run for incremental builds). The default is arm64, for phones, tablets
and Arm Chromebooks; `x64` is for Intel and AMD Chromebooks and x64 emulators:

```bash
android/scripts/build.sh
```

The APK is `android/build/src/out/arm64/apks/ChromePublic.apk` (`out/x64/` for an x64 build).
It is signed with Chromium's public debug key, so it is for testing only.

### CI's compiler cache

A build on your own machine can read the compiler cache that merge-request builds fill in S3
(`sccache/mr/`), and download what CI already compiled rather than compiling it: on a small
machine, the first build after a Chromium bump drops from a day to a few hours. It finds CI's
objects only with CI's settings: the same Chromium version, `android/args/android.gn` unchanged
and the same build folder (`out/arm64`, `out/x64`). It reads with a key for a read-only IAM user,
which a maintainer makes and puts in your `~/.aws/credentials` as the `lb-cache` profile (the
orinta-build infrastructure repo, little-browser README, "Compiler cache on our own machines").
It never writes to the cache, and can't reach the release builds' `sccache/release/`.

Build CI's sccache, with our patches, onto your `PATH` (it needs cargo, Rust 1.91 or later; a
stock sccache caches none of Chromium's compiles):

```bash
chromium/scripts/build-sccache.sh ~/.local/bin
```

Then build with, in place of `<bucket>`, the `LB_SCCACHE_BUCKET` CI/CD variable:

```bash
export LB_CC_WRAPPER=sccache AWS_PROFILE=lb-cache SCCACHE_BUCKET=<bucket> SCCACHE_REGION=ap-southeast-2 \
  SCCACHE_S3_KEY_PREFIX=sccache/mr/ SCCACHE_S3_SERVER_SIDE_ENCRYPTION=true
android/scripts/build.sh
```

sccache notices it can't write and runs read-only; its statistics at the end of the build count
the objects it found.

## Run it on an emulator

The emulator runs on any machine with the Android SDK, such as a Mac with Android Studio. Copy the
APK there from the build host. An Apple Silicon Mac runs arm64 system images, so it needs the arm64
build; an x64 machine needs `x64`.

Put the SDK's tools on your `PATH` (Android Studio installs the SDK in `~/Library/Android/sdk` on
macOS and `~/Android/Sdk` on Linux). In `~/.zshrc` or `~/.bashrc`:

```bash
export ANDROID_HOME="$HOME/Library/Android/sdk"
export PATH="$ANDROID_HOME/emulator:$ANDROID_HOME/platform-tools:$PATH"
```

Create a virtual device in Android Studio's Device Manager, then list the names the emulator knows.
The name is the device's `.ini` file in `~/.android/avd`, such as `Medium_Phone_API_36.1`, not
its `.avd` folder:

```bash
emulator -list-avds
```

Start it, and wait until it has booted (`adb install` fails on a device that is still starting):

```bash
emulator -avd Medium_Phone_API_36.1 &
```

```bash
adb wait-for-device && until [ "$(adb shell getprop sys.boot_completed | tr -d '\r')" = 1 ]; do sleep 2; done
```

Install the APK (`-r` replaces an installed build and keeps its data), and start it:

```bash
adb install -r ChromePublic.apk
```

```bash
adb shell monkey -p app.littlebrowser.browser -c android.intent.category.LAUNCHER 1
```

Its log:

```bash
adb logcat --pid="$(adb shell pidof app.littlebrowser.browser)"
```

To start again with no data, uninstall it before installing:

```bash
adb uninstall app.littlebrowser.browser
```

The same `adb` commands work on a phone connected by USB with USB debugging on.

## Changing a patch

`fetch.sh --patches-only` checks both series, the shared one (`chromium/patches`) and then
Android's, against a sparse checkout of just the files they touch, on any OS, in seconds, and
leaves that checkout in `build/patch-check/` with both applied. To change a patch, edit its files
there and replace everything below the patch's `#` header with `git -C android/build/patch-check
diff -- <its files>`. That diff holds every patch's changes to those files, so where another patch
changes the same file (`chrome/browser/prefs/browser_prefs.cc` is in
`chromium/patches/sidebar-prefs.patch` and in Chromium's own tree changes), keep only this
patch's hunks; the next `--patches-only` run shows whether it still applies after the patches
before it. For a new file, add its path to the sparse checkout first
(`git sparse-checkout add /<path>`). Patches are applied with `git apply`, so a patch must match
exactly: no fuzz.

## CI

- `android-patch-check` runs `fetch.sh --patches-only` on merge requests, and pushes to main, that
  change `chromium/VERSIONS` or the patches.
- `android-arm64` (every merge request that touches the browser, otherwise manual) and `android-x64`
  (manual) run the full build for their CPU, and our Java's tests, on the `lb-linux-build` runner and keep the APK for 30 days, with what reads its crash stacks: R8's
  map of the renamed Java classes (`ChromePublic.apk.mapping`) and `libchrome-symbols.txt.gz`,
  libchrome.so's function addresses, which the APK's stripped copy lacks; a failed job keeps them too. `android-arm64` also
  keeps `java-classpath.tar.gz`. Google Play serves the x64 APK to Intel and AMD Chromebooks and the
  arm64 one to everything else; Chromium gives each CPU its own version code, so both can be
  uploaded for the same release. It extends `.linux-chromium`, the template every Linux-hosted Chromium build uses:
  a fresh `ubuntu:26.04` prepared by `desktop/scripts/linux-build-host.sh`, and sccache with its
  cache in S3 (`LB_CC_WRAPPER=sccache`, `sccache/mr/`).
- On a release tag, the same `android-<cpu>` jobs build each CPU on the release runner instead
  (`lb-linux-release`, `sccache/release/`; the workflow's rules pick the runner), with the version
  code and App Bundle, and start that CPU's release chain (Release, below), waiting for no other job.
- `android-signing-tests` runs `sign.sh`'s and `signing-keys.sh`'s tests with the real keytool,
  jarsigner and apksigner, installed as the release jobs install them (`release-host.sh`), on
  every pipeline; the other script tests skip them where those tools are missing.

## Release

A release tag (`v<Chromium version>-<revision>`, docs/design.md §13) runs these jobs, one per CPU
except `android-play` (5), which is one for both:

1. `android-<cpu>`: `build.sh` with `LB_RELEASE`, which puts the revision into the
   version code (GN's `lb_android_version_code`, `release-version-code.patch`), `{Chromium build}{3-digit patch}{revision − 1}{ABI digit}` (`version_code.py`;
   the ABI digit is 4 for arm64 and 9 for x64, Chromium's for its CHROME_HIGH builds, so a build
   without a release, ChromePublic's own 2 and 8, is below every release), and builds
   `ChromePublic.aab`, the App Bundle Google Play takes, next to the APK. A revision is 1 to 10,
   so it fits one digit; the `release-tag` check fails a `v*` tag in any other form. The job also
   keeps what Play reads the bundle's crash stacks with: R8's map of its renamed Java classes
   (`ChromePublic.aab.mapping`; the APK's is another) and its libraries' function names
   (`ChromePublic.aab.symbols.zip`, `native_symbols.py`).
2. `android-<cpu>-package`: `sign.sh` puts those two in the bundle, where Play looks for them and
   phones never get them (`bundle_crash_files.py`; it warns and goes on without one that is
   missing), and signs the APK with our app signing key and the bundle with
   our upload key, into `android/build/LittleBrowser-android-<cpu>.apk` and `.aab`: the internal
   test build, the job's artifacts for at least 30 days. It doesn't talk to Google Play.
3. `android-<cpu>-internal`: `play-android.sh upload` puts the bundle on Google Play's internal
   track (a bundle Play already has, as when the job runs again, isn't sent twice). Play keeps the
   first bundle it gets for a version code, so a tag re-made on another commit needs a new
   revision to reach Play: `play.py` warns when Play's bundle isn't the job's. The job may fail,
   as it does until Play has the app's first build, and no other job needs it. It also fails,
   after sending the bundle, when that lacks one of the crash stack files: Play Console takes them
   by hand, in the App bundle explorer (the build's Downloads tab, under Assets). Play takes one
   edit at a time per account, so every job that talks to Play shares the `downloads` resource
   group with the publish jobs.
4. `android-<cpu>-publish` (manual, after testing; needs only the package job):
   `publish-android.sh` puts the APK on `downloads.littlebrowser.app` and in `releases.json`
   (`desktop/scripts/publish-release.sh`), from where the website offers it, and adds it to our
   F-Droid repository (`fdroid-repo.sh`). Google Play doesn't have to be set up for it. Run again
   after a failure, it skips what is done, as the bucket shows it: the APK listed in
   `releases.json`, the APK listed in the F-Droid index. With `LB_DRY_RUN=1` it uploads nothing.
5. `android-play`, one job for both CPUs (manual, after both publish jobs; it needs the package
   jobs too, for the bundles): `play-android.sh promote` moves the builds to Google Play's
   `LB_PLAY_TRACK` track as one release, so Google reviews both together, with the notes the
   publish jobs put in `releases.json` (uploading a bundle first if Play doesn't have it), and
   sends the store listing. With `LB_DRY_RUN=1` it only says what it would send. Run again, as
   after a listing that failed, it leaves its own release on the track as it is, whether a
   draft, rolled out in stages or to everyone, and sends the listing. A halted release stops it,
   and so does another release that Play Console rolls out in stages or holds as a draft: that
   is a person's decision, which it never overwrites. By default, a change sent through Google's
   API takes back what is in review and sends it all again, so run it again once the review is
   over.
   Intel and AMD Chromebooks run arm64 builds too, and Play gives each device the highest version
   code it runs, so without x64's build in the release they would get arm64's, under translation.
   On the internal track, where each CPU's job sends its build when it is ready, they do until
   x64's joins it (`play.py` warns when that happens).
   When one CPU's build can't be made, or the media check holds it back (docs/media-check.md), the
   job can't release the other: that one goes to the track by hand, in Play Console. If it is
   x64's, include arm64's last build in the same release, as phones can't run x64's. If it is
   arm64's, Intel and AMD Chromebooks get it too, under translation.
6. `android-<cpu>-release`, after the publish job: GitLab's release for the tag lists the build.

People who download the APK add our F-Droid repository once, in F-Droid or another client
(Droid-ify, Neo Store, Obtainium), which then updates it:
`https://downloads.littlebrowser.app/fdroid/repo`, whose key's fingerprint is
`signing/fdroid-repo-certificate.sha256`.

Play App Signing holds a copy of our app signing key, so Play's copy, our APK and F-Droid's are
one app, signed alike, and any of them updates the others.

### Signing keys

Made once, by a maintainer with access to the Little Browser AWS account, then never replaced
(an app signing key can't change without breaking every installed copy's updates). Each is a
Secrets Manager secret the infrastructure repository creates, empty, with the role release-tag
jobs read them with, `LB_ANDROID_SIGNING_ROLE_ARN`:

| Secret | What |
|---|---|
| `little-browser/signing/android-app-signing` | The app signing key: signs the APK; Play holds a copy |
| `little-browser/signing/android-upload` | The upload key: signs the bundle we send Play |
| `little-browser/signing/fdroid-repo` | Signs our F-Droid repository's index |
| `little-browser/play/service-account` | The JSON key of a Google Cloud service account with the app permissions below in Play Console |

Make each key with `signing-keys.sh create <android-app-signing|android-upload|fdroid-repo>`
(keytool, jq and the aws CLI, with `LB_AWS_REGION` set): it stores the key, refuses a secret that
already has one, and writes its certificate's fingerprint to `signing/`, to commit. Then, in Play
Console:

1. Create the app, `app.littlebrowser.browser`, and under Setup → App signing choose to use your
   own key: Play gives `pepk.jar` and an encryption key, and
   `signing-keys.sh play-export pepk.jar <encryption key> app-key.zip` encrypts the app signing
   key for upload there. Register the upload key there too, with its certificate from
   `signing-keys.sh upload-certificate upload.pem`, so Play takes the bundles CI signs with it.
2. Fill in what Play asks of every app once by hand (content rating, data safety, target
   audience, the privacy policy at littlebrowser.app/privacy, and the foreground service
   declaration, for media playback only). The listing's text, screenshots
   (`listing/en-US/images/`, which Play shows for every language) and brand images come from
   `listing/` and `branding/exports/android` with each release.
3. Make the service account (Users and permissions → invite its address, with this app's
   permissions to release to testing tracks, to release to production, and to manage store
   presence, which the store listing needs) and store its JSON key in `little-browser/play/service-account`.
4. Play's API works only on an app with a build in Play Console, so the first release's bundle
   goes there by hand: its `android-arm64-internal` job fails at Play. Download
   `LittleBrowser-android-arm64.aab` from the `android-arm64-package` job's artifacts, upload it
   to the internal testing track in Play Console and roll it out, then run the internal job
   again: `play.py` finds the bundle there and only puts it on the track. Until Play has published
   the app, it takes only draft releases on the other tracks: `android-play` then sends a
   draft, with a warning, to roll out in Play Console. The next release's job stops at a draft
   left there, and Play refuses it while the release rolled out isn't published yet.
5. A personal developer account runs a closed test before its first production release: at
   least 12 testers opted in for 14 days in a row. Until Play grants production access, set the
   CI/CD variable `LB_PLAY_TRACK` to `alpha` (the closed test track), and remove it once granted.

Until a key exists, a release's package job stops. Until Play's service account key exists, the
internal job leaves Google Play out, with a warning, and the Play job stops; neither keeps the
APK from downloads.littlebrowser.app and the F-Droid repository.
