# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for check_ios_tests.py."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_ios_tests  # noqa: E402


class CheckIosTestsTest(unittest.TestCase):
    def setUp(self):
        self._dir = tempfile.TemporaryDirectory()
        self.ios = Path(self._dir.name)
        for folder in [
            "LBRules/Sources/LBRules",
            "LBRules/Tests/LBRulesTests",
            "LittleBrowser",
            "LittleBrowserTests",
        ]:
            (self.ios / folder).mkdir(parents=True)
        for name in check_ios_tests.UNTESTED:
            self.write(f"LittleBrowser/{name}", "")

    def tearDown(self):
        self._dir.cleanup()

    def write(self, path: str, text: str):
        (self.ios / path).write_text(text, encoding="utf-8")

    def test_sources_with_tests_pass(self):
        self.write("LBRules/Sources/LBRules/Rule.swift", "struct Rule {}")
        self.write("LBRules/Tests/LBRulesTests/RuleTests.swift", "@Suite struct T {\n  @Test func a() {}\n}")
        self.write("LittleBrowser/View.swift", "class View {}")
        self.write("LittleBrowserTests/ViewTests.swift", "class T: XCTestCase {\n  func testA() {}\n}")
        self.assertEqual(check_ios_tests.check(self.ios), [])

    def test_a_rule_without_a_test_file_fails(self):
        self.write("LBRules/Sources/LBRules/Rule.swift", "struct Rule {}")
        self.assertEqual(
            check_ios_tests.check(self.ios),
            ["LBRules/Rule.swift: no RuleTests.swift in LBRulesTests"],
        )

    def test_a_test_file_without_a_test_fails(self):
        self.write("LBRules/Sources/LBRules/Rule.swift", "struct Rule {}")
        self.write("LBRules/Tests/LBRulesTests/RuleTests.swift", "// @Test later\nfunc helper() {}")
        self.write("LittleBrowser/View.swift", "class View {}")
        self.write("LittleBrowserTests/ViewTests.swift", "class T: XCTestCase {\n  func helper() {}\n}")
        self.assertEqual(
            check_ios_tests.check(self.ios),
            [
                "LBRules/Tests/LBRulesTests/RuleTests.swift: no test in it",
                "LittleBrowserTests/ViewTests.swift: no test in it",
            ],
        )

    def test_tests_after_attributes_count(self):
        self.write("LBRules/Sources/LBRules/Rule.swift", "struct Rule {}")
        self.write("LBRules/Tests/LBRulesTests/RuleTests.swift", '@Suite struct T {\n  @MainActor @Test("a") func a() {}\n}')
        self.write("LittleBrowser/View.swift", "class View {}")
        self.write("LittleBrowserTests/ViewTests.swift", "class T: XCTestCase {\n  @MainActor func testA() async throws {}\n}")
        self.assertEqual(check_ios_tests.check(self.ios), [])

    def test_a_test_method_with_arguments_is_no_test(self):
        # XCTest runs only test methods that take no arguments.
        self.write("LittleBrowser/View.swift", "class View {}")
        self.write("LittleBrowserTests/ViewTests.swift", "class T: XCTestCase {\n  func testHelper(x: Int) {}\n}")
        self.assertEqual(
            check_ios_tests.check(self.ios),
            ["LittleBrowserTests/ViewTests.swift: no test in it"],
        )

    def test_an_app_source_without_tests_fails(self):
        self.write("LittleBrowser/View.swift", "class View {}")
        self.assertEqual(
            check_ios_tests.check(self.ios),
            ["LittleBrowser/View.swift: no ViewTests.swift in LittleBrowserTests"],
        )

    def test_an_untested_name_without_its_source_fails(self):
        (self.ios / "LittleBrowser" / "SceneDelegate.swift").unlink()
        self.assertEqual(
            check_ios_tests.check(self.ios),
            ["UNTESTED lists SceneDelegate.swift, which LittleBrowser doesn't have"],
        )


if __name__ == "__main__":
    unittest.main()
