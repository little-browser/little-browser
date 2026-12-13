#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Picks the iPhone simulator ios/scripts/test.sh tests on: the first available iPhone of the
newest iOS runtime the app runs on, read from `xcrun simctl list -j devices available` on stdin.
Prints its UDID and name, tab-separated, or exits 1 when there is none.

    xcrun simctl list -j devices available | ios/scripts/pick_simulator.py
"""

import json
import re
import sys

# The oldest iOS the app runs on (docs/ios-ui.md); project.pbxproj says the same.
MINIMUM = (18, 0)
RUNTIME = re.compile(r"\.SimRuntime\.iOS-(\d+)-(\d+)(?:-(\d+))?$")


def pick(listing: dict) -> tuple[str, str] | None:
    """The (UDID, name) of the first available iPhone on the newest iOS runtime at or above
    MINIMUM, or None."""
    runtimes = []
    for runtime, devices in listing.get("devices", {}).items():
        match = RUNTIME.search(runtime)
        if match:
            version = tuple(int(part or 0) for part in match.groups())
            if version[:2] >= MINIMUM:
                runtimes.append((version, devices))
    for _, devices in sorted(runtimes, key=lambda entry: entry[0], reverse=True):
        for device in devices:
            if device.get("isAvailable", True) and device.get("name", "").startswith("iPhone"):
                return device["udid"], device["name"]
    return None


def main() -> int:
    found = pick(json.load(sys.stdin))
    if found is None:
        return 1
    print("\t".join(found))
    return 0


if __name__ == "__main__":
    sys.exit(main())
