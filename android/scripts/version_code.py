#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""The Android version code of a release build: what Google Play, F-Droid and Android compare to
tell which build is newer.

  version_code.py <release> <cpu>    e.g. 158.0.8127.107-3 arm64  ->  812710724

Chromium's own (build/util/android_chrome_version.py) is {build}{3-digit patch}{package digit}{ABI
digit}. We ship one package, Chromium's ChromePublic, so its package digit carries our release
revision less one: -1 to -10 (release_revision in chromium/scripts/lib.sh takes no other) is 0 to
9. The ABI digit is 4 for arm64 and 9 for x64, the digits Chromium gives its CHROME_HIGH builds of
those CPUs: x64's build is above arm64's of the same release, so an Intel or AMD Chromebook, which
runs either, gets x64's; a later release's arm64 build is above an earlier one's x64 build,
though (play.py says when that happens on a track). A build without a release has ChromePublic's
own code, whose ABI digits are 2 and 8, so it is below every release on its Chromium version.
Play takes codes up to 2100000000, which this form reaches at Chromium build 21000.
"""

import re
import sys

ABI_DIGIT = {"arm64": 4, "x64": 9}
MAX_VERSION_CODE = 2100000000


def version_code(release, cpu):
    """<release>'s version code on <cpu>: <release> is <Chromium version>-<revision>, the
    revision 1 to 10."""
    m = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)\.(\d+)-([1-9]|10)", release)
    if not m:
        raise ValueError(f"release {release} is not <Chromium version>-<revision 1 to 10>")
    if cpu not in ABI_DIGIT:
        raise ValueError(f"cpu {cpu} is not one of {', '.join(ABI_DIGIT)}")
    build, patch, revision = int(m.group(3)), int(m.group(4)), int(m.group(5))
    if patch > 999:
        raise ValueError(f"Chromium patch {patch} has more than three digits")
    code = build * 100000 + patch * 100 + (revision - 1) * 10 + ABI_DIGIT[cpu]
    if code > MAX_VERSION_CODE:
        raise ValueError(f"version code {code} is above Google Play's {MAX_VERSION_CODE}")
    return code


def main(argv):
    if len(argv) != 3:
        print("usage: version_code.py <release> <cpu>", file=sys.stderr)
        return 2
    try:
        print(version_code(argv[1], argv[2]))
    except ValueError as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
