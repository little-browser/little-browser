# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

import contextlib
import io
import json
import os
import shutil
import tarfile
import tempfile
import unittest

import java_classpath


def write(path, text=""):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


class JavaClasspathTest(unittest.TestCase):
    def setUp(self):
        # A source root with the out dir two levels down, as src/out/arm64.
        self.tmp = tempfile.mkdtemp(prefix="lb-java-classpath-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.src = os.path.join(self.tmp, "src")
        self.archive = os.path.join(self.tmp, "cp.tar.gz")
        self.out = os.path.join(self.src, "out", "arm64")
        write(os.path.join(self.out, java_classpath.CONFIGS[0]), json.dumps({"deps_info": {
            # The key names change between Chromium versions: every .jar counts.
            "javac_full_interface_classpath": ["obj/base/base_java.turbine.jar",
                                               "obj/gone.turbine.jar"],
            "name": "chrome_java.javac.jar.info",
        }, "android": {"sdk_jars": ["../../third_party/android_sdk/android.jar"]},
            "outside": ["../../../elsewhere.jar"]}))
        write(os.path.join(self.out, java_classpath.CONFIGS[1]), json.dumps({"deps_info": {
            "javac_full_interface_classpath": ["obj/base/base_java.turbine.jar"],
        }}))
        write(os.path.join(self.out, java_classpath.CONFIGS[2]), "{}")
        for jar in ("out/arm64/obj/chrome/android/chrome_java.turbine.jar",
                    "out/arm64/obj/base/base_java.turbine.jar",
                    "third_party/android_sdk/android.jar", "../elsewhere.jar"):
            write(os.path.join(self.src, jar), "jar")
        write(os.path.join(self.out, "gen/chrome/android/chrome_java__R.srcjar"), "R")
        write(os.path.join(self.out, "gen/chrome/android/notes.txt"), "not a srcjar")

    def test_the_classpath_is_every_jar_the_configs_name_once_in_order(self):
        self.assertEqual(java_classpath.classpath(self.out), [
            "obj/chrome/android/chrome_java.turbine.jar",
            "obj/base/base_java.turbine.jar",
            "obj/gone.turbine.jar",
            "../../third_party/android_sdk/android.jar",
            "../../../elsewhere.jar",
            *java_classpath.OTHER_JARS,
        ])

    def test_another_jar_the_configs_name_too_is_there_once(self):
        write(os.path.join(self.out, java_classpath.CONFIGS[2]), json.dumps(java_classpath.OTHER_JARS[:1]))
        jars = java_classpath.classpath(self.out)
        self.assertEqual(sorted(jars), sorted(set(jars)))

    # GN writes a library's plain .build_config.json only for a bytecode rewriter, which our args
    # turn off; .javac.build_config.json it writes for every library compiled from source.
    def test_the_configs_are_the_ones_every_compiled_library_has(self):
        for config in java_classpath.CONFIGS:
            self.assertTrue(config.endswith(".javac.build_config.json"), config)

    # Named differently in a new Chromium, say: an archive without jars is no use, so none is made
    # and the log says why (the CI step ignores the exit status).
    def test_a_missing_config_packs_nothing(self):
        for config in java_classpath.CONFIGS:
            with self.subTest(config):
                path = os.path.join(self.out, config)
                os.rename(path, path + ".gone")
                with self.assertRaises(SystemExit) as stop:
                    java_classpath.main(self.out, self.archive)
                self.assertIn(config, str(stop.exception))
                self.assertFalse(os.path.exists(self.archive))
                os.rename(path + ".gone", path)

    def test_no_jars_packs_nothing(self):
        for config in java_classpath.CONFIGS:
            write(os.path.join(self.out, config), "{}")
        os.remove(os.path.join(self.out, java_classpath.OWN_JAR))
        with self.assertRaises(SystemExit):
            java_classpath.main(self.out, self.archive)
        self.assertFalse(os.path.exists(self.archive))

    # Paths are relative to the source root, so nothing in the archive climbs out of it; jars
    # outside the root, and missing ones, are left out.
    def test_the_archive_holds_paths_under_the_source_root(self):
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            java_classpath.main(self.out, self.archive)
        # A build that failed partway: the log says what the archive lacks.
        self.assertIn(f"{1 + len(java_classpath.OTHER_JARS)} of {5 + len(java_classpath.OTHER_JARS)} "
                      "jars weren't built", err.getvalue())
        with tarfile.open(self.archive) as tar:
            names = set(tar.getnames())
            listing = tar.extractfile("classpath.txt").read().decode().split()
        self.assertEqual(names, {
            "out/arm64/obj/chrome/android/chrome_java.turbine.jar",
            "out/arm64/obj/base/base_java.turbine.jar",
            "third_party/android_sdk/android.jar",
            "out/arm64/gen/chrome/android/chrome_java__R.srcjar",
            "out/arm64/" + java_classpath.CONFIGS[0],
            "out/arm64/" + java_classpath.CONFIGS[1],
            "out/arm64/" + java_classpath.CONFIGS[2],
            "classpath.txt",
        })
        self.assertFalse(any(name.startswith("..") for name in names))
        self.assertEqual(listing, [
            "out/arm64/obj/chrome/android/chrome_java.turbine.jar",
            "out/arm64/obj/base/base_java.turbine.jar",
            "third_party/android_sdk/android.jar",
        ])


if __name__ == "__main__":
    unittest.main()
