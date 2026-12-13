#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Checks that every Swift source of the iOS app has tests (docs/ios-ui.md, "Testing").

    ios/scripts/check_ios_tests.py

Every .swift file in ios/LBRules/Sources/LBRules needs a <Name>Tests.swift under
ios/LBRules/Tests/LBRulesTests with at least one @Test, and every .swift file in
ios/LittleBrowser a <Name>Tests.swift under ios/LittleBrowserTests with at least one XCTest
`func test…()`, but the scene delegate (UNTESTED), which only makes the window the UI tests use.
CI runs this on every push; the tests themselves run in the ios-arm64 job (ios/scripts/test.sh).
"""

import re
import sys
from pathlib import Path

IOS = Path(__file__).resolve().parent.parent
# Sources with nothing to unit test: the scene delegate, which only makes the window.
UNTESTED = {"SceneDelegate.swift"}

# A test may follow attributes (`@MainActor @Test func`); XCTest runs only `test…` methods that
# take no arguments.
ATTRIBUTES = r"(?:@\w+(?:\([^)\n]*\))?\s+)*"
SWIFT_TESTING = re.compile(rf"^\s*{ATTRIBUTES}@Test\b", re.MULTILINE)
XCTEST = re.compile(
    rf"^\s*{ATTRIBUTES}(?:(?:override|final|public|internal|nonisolated)\s+)*func\s+test\w*\s*\(\s*\)",
    re.MULTILINE,
)


def missing_tests(
    ios: Path, sources: Path, tests: Path, has_test: re.Pattern, untested=frozenset()
) -> list[str]:
    """What's wrong: a source without a <Name>Tests.swift holding a test, or an UNTESTED name
    with no source (it went, so it must go from the list too)."""
    problems = []
    names = {path.name for path in sources.rglob("*.swift")}
    for name in sorted(names - untested):
        found = list(tests.rglob(name.removesuffix(".swift") + "Tests.swift"))
        if not found:
            problems.append(f"{sources.name}/{name}: no {name.removesuffix('.swift')}Tests.swift in {tests.name}")
        elif not any(has_test.search(path.read_text(encoding="utf-8")) for path in found):
            problems.append(f"{found[0].relative_to(ios)}: no test in it")
    for name in sorted(untested - names):
        problems.append(f"UNTESTED lists {name}, which {sources.name} doesn't have")
    return problems


def check(ios: Path = IOS) -> list[str]:
    return missing_tests(
        ios,
        ios / "LBRules" / "Sources" / "LBRules",
        ios / "LBRules" / "Tests" / "LBRulesTests",
        SWIFT_TESTING,
    ) + missing_tests(
        ios, ios / "LittleBrowser", ios / "LittleBrowserTests", XCTEST, frozenset(UNTESTED))


def main() -> int:
    problems = check()
    for problem in problems:
        print(problem, file=sys.stderr)
    if problems:
        print(f"{len(problems)} iOS source(s) without tests", file=sys.stderr)
        return 1
    print("Every iOS source has tests")
    return 0


if __name__ == "__main__":
    sys.exit(main())
