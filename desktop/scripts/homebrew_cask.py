#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Writes the Homebrew cask for Little Browser from the published releases.json.

    homebrew_cask.py https://downloads.littlebrowser.app > little-browser.rb
    homebrew_cask.py https://downloads.littlebrowser.app 157.0.8103.78-3 macos-arm64 [<tap's cask>]

The cask lives in our tap, github.com/little-browser/homebrew-tap, and people install it with
`brew install --cask little-browser/tap/little-browser`. publish-homebrew.sh rewrites it after
each macOS build is published. It offers what the updater offers (update_feed.py): for each
architecture, the newest release whose build has the updater (an `update` in releases.json), in
an on_arm or on_intel block with its own version and SHA-256; the cask requires the oldest of
their minimum macOS versions, as Homebrew asks. A download-only
build is never offered, so the cask can say `auto_updates true`: the browser updates itself
(Sparkle, docs/design.md §7.13) and `brew upgrade` leaves it to the browser. An architecture
with no such build yet is left out (`depends_on arch:`). The whole file is generated each time,
so an edit made in the tap is replaced by the next one. `brew uninstall --zap` also removes the
data folders the browser and macOS keep for it.

With a version and build (macos-arm64 or macos-x64), it reads releases.json again, every 30 s for
up to LB_RELEASES_WAIT seconds (900), until it lists that build: CloudFront can serve the
previous releases.json for a while after a publish. Given the tap's current cask, it also waits
until releases.json offers each of its architectures at least at the version the tap already
has, so a stale copy read by a late or retried job never takes the cask back.
Runs on Python 3.7 (the AWS CLI image's).
"""

from __future__ import annotations

import os
import re
import sys
import time
import urllib.error

# CI runs this with python3 -I, which leaves the script's own folder off the module path.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from gitlab_release import ReleaseError, fetch_releases, published  # noqa: E402
from update_feed import newest_first, update_file, version_key  # noqa: E402

TOKEN = "little-browser"
HOMEPAGE = "https://littlebrowser.app/"
BUNDLE_ID = "app.littlebrowser.LittleBrowser"
# Our architecture names (releases.json's) and the cask's, in the order the cask lists them.
ARCHS = (("arm64", "arm"), ("x64", "intel"))
# Homebrew's names for an architecture, for `depends_on arch:`.
BREW_CPU = {"arm": "arm64", "intel": "x86_64"}
# macOS major version -> Homebrew's name for it, for `depends_on macos:`.
MACOS = {11: "big_sur", 12: "monterey", 13: "ventura", 14: "sonoma", 15: "sequoia",
         26: "tahoe"}
# What the browser (its data folder, mac-data-folder.patch) and macOS keep for it outside the app.
ZAP = (
    "~/Library/Application Support/Little Browser",
    "~/Library/Caches/Little Browser",
    "~/Library/Caches/%s" % BUNDLE_ID,
    "~/Library/HTTPStorages/%s" % BUNDLE_ID,
    "~/Library/Preferences/%s.plist" % BUNDLE_ID,
    "~/Library/Saved Application State/%s.savedState" % BUNDLE_ID,
)


class CaskError(Exception):
    pass


def newest_builds(releases: dict) -> list:
    """[(our arch, Homebrew's arch, release, file)]: for each architecture that has one, the
    newest release whose build has the updater."""
    listed = newest_first(releases.get("releases", []))
    found = []
    for arch, brew_arch in ARCHS:
        for release in listed:
            f = update_file(release, "macos", arch)
            if f is not None:
                found.append((arch, brew_arch, release, f))
                break
    return found


def tap_versions(cask_text: str) -> dict:
    """{Homebrew's arch: version} that a cask this script wrote offers."""
    return dict(re.findall(r'(?m)^  on_(arm|intel) do\n    version "([^"]+)"$', cask_text))


def offers_at_least(releases: dict, current: dict) -> bool:
    """Whether releases.json offers each architecture in `current` at that version or newer."""
    offered = {brew_arch: release["version"] for _, brew_arch, release, _ in newest_builds(releases)}
    return all(brew_arch in offered and version_key(offered[brew_arch]) >= version_key(version)
               for brew_arch, version in current.items())


def _macos(minimum: str) -> str:
    try:
        major = int(minimum.split(".")[0])
    except ValueError:
        raise CaskError("minimum_system_version %r isn't a macOS version" % minimum)
    if major not in MACOS:
        raise CaskError("no Homebrew name for macOS %s; add it to MACOS in homebrew_cask.py"
                        % minimum)
    return MACOS[major]


def _ruby(text: str) -> str:
    """A Ruby double-quoted string."""
    return '"%s"' % text.replace("\\", "\\\\").replace('"', '\\"').replace("#", "\\#")


def cask(releases: dict, downloads_url: str) -> str:
    """The cask's Ruby source."""
    builds = newest_builds(releases)
    if not builds:
        raise CaskError("releases.json lists no macOS build with the updater")
    for _, _, release, f in builds:
        for key in ("url", "sha256"):
            if not f.get(key):
                raise CaskError("%s's macOS %s file has no %s" % (release["version"], f["arch"], key))
        if not f["update"].get("minimum_system_version"):
            raise CaskError("%s's macOS %s file has no minimum_system_version"
                            % (release["version"], f["arch"]))
        # The cask's url is written from the version and arch (Homebrew wants a versioned one),
        # so it has to be where publish-release.sh put the file.
        expected = "%s/%s/LittleBrowser-%s-macos-%s.dmg" % (
            downloads_url, release["version"], release["version"], f["arch"])
        if f["url"] != expected:
            raise CaskError("%s's macOS %s file is at %s, not %s"
                            % (release["version"], f["arch"], f["url"], expected))
    lines = [
        "# This Source Code Form is subject to the terms of the Mozilla Public",
        "# License, v. 2.0. If a copy of the MPL was not distributed with this",
        "# file, You can obtain one at https://mozilla.org/MPL/2.0/.",
        "#",
        "# Generated by Little Browser's release pipeline (desktop/scripts/homebrew_cask.py in",
        "# github.com/little-browser/little-browser) from %s/releases.json." % downloads_url,
        "# Each publish rewrites it: change the generator, not this file.",
        "cask %s do" % _ruby(TOKEN),
        "  arch %s" % ", ".join("%s: %s" % (b, _ruby(a)) for a, b in ARCHS),
        "",
    ]
    for _, brew_arch, release, f in builds:   # one group: no blank line between the blocks
        lines += [
            "  on_%s do" % brew_arch,
            "    version %s" % _ruby(release["version"]),
            "    sha256 %s" % _ruby(f["sha256"]),
            "  end",
        ]
    # Homebrew takes one macOS requirement for the whole cask, "the oldest macOS supported by any
    # version in the cask" (its Cask/NoOverrides rule), so an architecture whose release is a
    # Chromium version behind isn't kept from a Mac that runs it.
    oldest = min((f["update"]["minimum_system_version"] for _, _, _, f in builds),
                 key=lambda m: [int(p) for p in m.split(".") if p.isdigit()])
    lines += [
        "",
        '  url "%s/#{version}/LittleBrowser-#{version}-macos-#{arch}.dmg"'
        % _ruby(downloads_url)[1:-1],
        "  name \"Little Browser\"",
        "  desc \"Minimal, private web browser with a sidebar\"",
        "  homepage %s" % _ruby(HOMEPAGE),
        "",
        "  livecheck do",
        "    url %s" % _ruby(downloads_url + "/releases.json"),
        "    strategy :json do |json|",
        "      json[\"releases\"]&.map do |release|",
        "        next unless release[\"files\"]&.any? do |file|",
        "          file[\"platform\"] == \"macos\" && file[\"arch\"] == arch && file[\"update\"]",
        "        end",
        "",
        "        release[\"version\"]",
        "      end",
        "    end",
        "  end",
        "",
        "  auto_updates true",
    ]
    if len(builds) == 1:
        lines.append("  depends_on arch: :%s" % BREW_CPU[builds[0][1]])
    lines.append("  depends_on macos: :%s" % _macos(oldest))
    lines += [
        "",
        "  app \"Little Browser.app\"",
        "",
        "  zap trash: [",
        *["    %s," % _ruby(path) for path in sorted(ZAP, key=str.lower)],
        "  ]",
        "end",
    ]
    return "\n".join(lines) + "\n"


def main(argv: list, env=None, fetch=fetch_releases, sleep=time.sleep) -> int:
    env = os.environ if env is None else env
    if len(argv) not in (1, 3, 4):
        sys.exit("usage: homebrew_cask.py <downloads URL> [<version> <build> [<tap's cask>]]")
    downloads_url = argv[0]
    if not downloads_url.startswith(("https://", "http://", "file://")):
        sys.exit("homebrew_cask.py: %r is not the downloads address (is LB_DOWNLOADS_URL set?)"
                 % downloads_url)
    url = downloads_url + "/releases.json"
    try:
        if len(argv) == 1:
            releases = fetch(url)
        else:
            current = {}
            if len(argv) == 4 and os.path.exists(argv[3]):
                with open(argv[3], encoding="utf-8") as f:
                    current = tap_versions(f.read())
            releases = published(url, argv[1], argv[2], fetch,
                                 wait=float(env.get("LB_RELEASES_WAIT", "900")), sleep=sleep,
                                 also=lambda r: offers_at_least(r, current))
        sys.stdout.write(cask(releases, downloads_url))
    except (CaskError, ReleaseError) as e:
        sys.exit("homebrew_cask.py: %s" % e)
    except (urllib.error.URLError, OSError, ValueError) as e:   # network, timeout, bad JSON
        sys.exit("homebrew_cask.py: %s: %s" % (type(e).__name__, e))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
