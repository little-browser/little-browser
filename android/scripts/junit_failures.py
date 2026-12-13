#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""The output of each lb_junit_tests test that didn't pass, for build.sh after a failed run.

    android/scripts/junit_failures.py <runner-output>

build.sh runs the tests quietly (-q), since every passing test's Robolectric logging and stack
traces would fill CI's job log past its limit. The runner's output names its raw log ("RAW LOGS:
file://..."), which holds every test's output between "[ RUN      ] <test>" and "[       OK ]" or
"[  FAILED  ] <test>". This prints the block of each test that failed or never finished (a crash),
at most MAX_LINES lines of it, and nothing when the output names no raw log.
"""

import re
import sys

MAX_LINES = 300
RAW_LOGS = re.compile(r"RAW LOGS: file://(\S+)")
RUN = "[ RUN      ] "
OK = "[       OK ] "


def raw_log(runner_output):
    """The raw log's path that the runner's output names, or None."""
    found = RAW_LOGS.findall(runner_output)
    return found[-1] if found else None


def failed_blocks(lines):
    """Each block, from its RUN line, of a test that didn't end OK."""
    blocks, block = [], None
    for line in lines:
        if line.startswith(RUN):
            if block:
                blocks.append(block)  # the test before it never finished
            block = [line]
        elif block is not None:
            if line.startswith(OK):
                block = None
            else:
                block.append(line)
                if line.startswith("[  FAILED  ] "):
                    blocks.append(block)
                    block = None
    if block:
        blocks.append(block)
    return blocks


def main(argv):
    if len(argv) != 2:
        print("usage: junit_failures.py <runner-output>", file=sys.stderr)
        return 2
    with open(argv[1], errors="replace") as f:
        path = raw_log(f.read())
    if not path:
        return 0
    try:
        with open(path, errors="replace") as f:
            blocks = failed_blocks(line.rstrip("\n") for line in f)
    except OSError as e:
        print(f"junit_failures.py: {e}", file=sys.stderr)
        return 0
    for block in blocks:
        print("\n".join(block[:MAX_LINES]))
        if len(block) > MAX_LINES:
            print(f"... {len(block) - MAX_LINES} more lines in {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
