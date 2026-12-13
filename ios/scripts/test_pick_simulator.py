# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for pick_simulator.py."""

import io
import json
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import pick_simulator  # noqa: E402

RUNTIME = "com.apple.CoreSimulator.SimRuntime.iOS-{}"


def device(name, udid, available=True):
    return {"name": name, "udid": udid, "isAvailable": available, "state": "Shutdown"}


class PickSimulatorTest(unittest.TestCase):
    def test_takes_the_newest_runtime_whatever_the_order(self):
        listing = {"devices": {
            RUNTIME.format("18-6"): [device("iPhone 16 Pro", "OLD")],
            RUNTIME.format("26-5"): [device("iPhone 17 Pro", "NEW")],
            RUNTIME.format("26-10"): [device("iPhone 17e", "NEWEST")],
        }}
        self.assertEqual(pick_simulator.pick(listing), ("NEWEST", "iPhone 17e"))

    def test_keeps_a_name_with_parentheses_whole(self):
        listing = {"devices": {RUNTIME.format("18-0"): [device("iPhone SE (3rd generation)", "SE")]}}
        self.assertEqual(pick_simulator.pick(listing), ("SE", "iPhone SE (3rd generation)"))

    def test_skips_runtimes_older_than_the_app(self):
        listing = {"devices": {RUNTIME.format("17-5"): [device("iPhone 15", "IOS17")]}}
        self.assertIsNone(pick_simulator.pick(listing))

    def test_skips_ipads_watches_and_unavailable_devices(self):
        listing = {"devices": {
            RUNTIME.format("26-5"): [
                device("iPad Pro 13-inch (M5)", "IPAD"),
                device("iPhone 17 Pro", "GONE", available=False),
                device("iPhone Air", "AIR"),
            ],
            "com.apple.CoreSimulator.SimRuntime.watchOS-26-0": [device("Apple Watch Ultra 3", "W")],
        }}
        self.assertEqual(pick_simulator.pick(listing), ("AIR", "iPhone Air"))

    def test_reads_a_patch_version(self):
        listing = {"devices": {
            RUNTIME.format("26-5"): [device("iPhone 17", "A")],
            RUNTIME.format("26-5-1"): [device("iPhone 17", "B")],
        }}
        self.assertEqual(pick_simulator.pick(listing), ("B", "iPhone 17"))

    def test_main_prints_the_udid_and_name_or_fails(self):
        listing = {"devices": {RUNTIME.format("26-5"): [device("iPhone 17 Pro", "U")]}}
        with mock.patch("sys.stdin", io.StringIO(json.dumps(listing))), \
                mock.patch("sys.stdout", new_callable=io.StringIO) as out:
            self.assertEqual(pick_simulator.main(), 0)
        self.assertEqual(out.getvalue(), "U\tiPhone 17 Pro\n")
        with mock.patch("sys.stdin", io.StringIO('{"devices": {}}')):
            self.assertEqual(pick_simulator.main(), 1)


if __name__ == "__main__":
    unittest.main()
