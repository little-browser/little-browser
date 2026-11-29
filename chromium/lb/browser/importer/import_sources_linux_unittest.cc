// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include <optional>
#include <string>
#include <vector>

#include "base/files/file_util.h"
#include "base/files/scoped_temp_dir.h"
#include "base/scoped_environment_variable_override.h"
#include "lb/browser/importer/import_sources_platform.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb::import_platform {
namespace {

// A data folder (as XDG_DATA_HOME or XDG_DATA_DIRS names one) with a .desktop file.
void WriteDesktopFile(const base::FilePath& data_dir, const std::string& id,
                      const std::string& text) {
  ASSERT_TRUE(base::CreateDirectory(data_dir.Append("applications")));
  ASSERT_TRUE(base::WriteFile(data_dir.Append("applications").Append(id), text));
}

std::string AsText(const std::vector<uint8_t>& bytes) {
  return std::string(bytes.begin(), bytes.end());
}

class ImportSourcesLinuxTest : public testing::Test {
 protected:
  void SetUp() override {
    ASSERT_TRUE(dir_.CreateUniqueTempDir());
    user_ = dir_.GetPath().Append("user");
    system_ = dir_.GetPath().Append("system");
    png_ = dir_.GetPath().Append("firefox.png");
    ASSERT_TRUE(base::WriteFile(png_, "png bytes"));
    home_.emplace("XDG_DATA_HOME", user_.value());
    dirs_.emplace("XDG_DATA_DIRS", system_.value());
  }

  base::ScopedTempDir dir_;
  base::FilePath user_;
  base::FilePath system_;
  base::FilePath png_;
  std::optional<base::ScopedEnvironmentVariableOverride> home_;
  std::optional<base::ScopedEnvironmentVariableOverride> dirs_;
};

TEST_F(ImportSourcesLinuxTest, AFileWhoseIconIsMissingFallsBackToTheNextFile) {
  WriteDesktopFile(user_, "firefox.desktop",
                   "[Desktop Entry]\nName=Firefox\nIcon=" +
                       dir_.GetPath().Append("missing.png").value() + "\n");
  WriteDesktopFile(system_, "firefox.desktop",
                   "[Desktop Entry]\nName=Firefox\nIcon=" + png_.value() + "\n");
  EXPECT_EQ(AsText(FirefoxIconPng("firefox.desktop")), "png bytes");
}

TEST_F(ImportSourcesLinuxTest, ADesktopFileThatIsNotUtf8IsStillRead) {
  // lb-core takes only UTF-8, and cxx aborts the browser on anything else.
  WriteDesktopFile(system_, "firefox.desktop",
                   "[Desktop Entry]\nName[fr]=Navigateur \xe9\xff\nIcon=" + png_.value() + "\n");
  EXPECT_EQ(AsText(FirefoxIconPng("firefox.desktop")), "png bytes");
}

TEST_F(ImportSourcesLinuxTest, DataFoldersThatAreNotUtf8AreLeftOut) {
  // Neither folder can be read, so only the system's own are looked in; the test is that the
  // browser doesn't abort.
  base::ScopedEnvironmentVariableOverride home("XDG_DATA_HOME", "/nonexistent/\xff\xfe");
  base::ScopedEnvironmentVariableOverride dirs("XDG_DATA_DIRS", "/nonexistent/\xc3");
  WriteDesktopFile(system_, "firefox.desktop",
                   "[Desktop Entry]\nIcon=" + png_.value() + "\n");
  EXPECT_NE(AsText(FirefoxIconPng("firefox.desktop")), "png bytes");
}

}  // namespace
}  // namespace lb::import_platform
