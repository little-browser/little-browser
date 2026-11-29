# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""The Linux-only patches say what they change: Little Browser's own data, cache, policy,
native-messaging and packaged-extensions folders (linux-data-folder.patch), and its own secret in
the desktop's keyring (linux-secret-name.patch), each replacing Chromium's value, for Linux only.
Whether they still apply is check_patches.py's (patch-check in CI); that the built browser uses
them, the Linux build's."""

import os
import re
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
PATCHES = os.path.join(os.path.dirname(SCRIPTS), "patches")


def changes(name):
    """{file: (removed lines, added lines)} of a patch, without the +/- markers."""
    files, current = {}, None
    with open(os.path.join(PATCHES, "lb", name)) as f:
        for line in f.read().splitlines():
            if line.startswith("+++ b/"):
                current = files.setdefault(line[6:], ([], []))
            elif line.startswith(("--- ", "+++ ")) or current is None:
                continue
            elif line.startswith("-"):
                current[0].append(line[1:].strip())
            elif line.startswith("+"):
                current[1].append(line[1:].strip())
    return files


class LinuxPatchesTest(unittest.TestCase):
    def test_both_are_in_the_series_for_linux_only(self):
        with open(os.path.join(PATCHES, "series")) as f:
            series = f.read()
        for name in ("linux-data-folder.patch", "linux-secret-name.patch"):
            with self.subTest(patch=name):
                self.assertRegex(series, rf"(?m)^lb/{re.escape(name)}\s+# \[linux\] ")

    def test_data_folders_are_little_browsers(self):
        c = changes("linux-data-folder.patch")
        self.assertEqual(c["chrome/common/chrome_paths_linux.cc"],
                         (['std::string data_dir_basename = "chromium";'],
                          ["// Little Browser: its own folder, not real Chromium's.",
                           'std::string data_dir_basename = "little-browser";']))
        self.assertEqual(c["components/policy/core/common/policy_paths.cc"][1][-1],
                         'const char kPolicyPath[] = "/etc/little-browser/policies";')
        self.assertIn('const char kPolicyPath[] = "/etc/chromium/policies";',
                      c["components/policy/core/common/policy_paths.cc"][0])
        removed, added = c["chrome/common/chrome_paths.cc"]
        for chromium, ours in (('FILE_PATH_LITERAL("/etc/chromium/native-messaging-hosts"));',
                                'FILE_PATH_LITERAL("/etc/little-browser/native-messaging-hosts"));'),
                               ('FILE_PATH_LITERAL("/usr/share/chromium/extensions");',
                                'FILE_PATH_LITERAL("/usr/share/little-browser/extensions");')):
            with self.subTest(path=ours):
                self.assertIn(chromium, removed)
                self.assertIn(ours, added)

    def test_no_chromium_folder_is_left_in_what_it_adds(self):
        for file, (_, added) in changes("linux-data-folder.patch").items():
            for line in added:
                self.assertNotRegex(line, r'"/[^"]*\bchromium\b', f"{file}: {line}")

    def test_the_keyring_secret_is_little_browsers(self):
        removed, added = changes("linux-secret-name.patch")[
            "components/os_crypt/async/browser/freedesktop_secret_key_provider.h"]
        self.assertEqual(removed, ['static constexpr char kKWalletFolder[] = "Chromium Keys";',
                                   'static constexpr char kKeyName[] = "Chromium Safe Storage";',
                                   'static constexpr char kAppName[] = "chromium";'])
        self.assertEqual([line for line in added if not line.startswith("//")],
                         ['static constexpr char kKWalletFolder[] = "Little Browser Keys";',
                          'static constexpr char kKeyName[] = "Little Browser Safe Storage";',
                          'static constexpr char kAppName[] = "little-browser";'])


if __name__ == "__main__":
    unittest.main()
