// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// lb-core reaches C++ through the cxx bridge (lb/core_bridge/lib.rs for import, rules.rs for the
// browser rules). The rules are tested in lb-core; these tests check that the bridge links and
// carries the values across. The rules wrapped by //lb:model are also checked through their
// wrappers' tests (spaces, command bar, filter lists, site ads).

#include <algorithm>
#include <cstdint>
#include <initializer_list>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/check.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/values.h"
#include "lb/browser/rust_strings.h"
#include "lb/core_bridge/lib.rs.h"
#include "lb/core_bridge/rules.rs.h"
#include "lb/core_bridge/sync.rs.h"
#include "lb/core_bridge/tabs.rs.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

std::vector<std::string> ToStrings(const rust::Vec<rust::String>& v) {
  std::vector<std::string> out;
  for (const rust::String& s : v) {
    out.emplace_back(s);
  }
  return out;
}

TEST(CoreBridgeTest, BrowserSources) {
  rust::Vec<core::BrowserSource> sources = core::browser_sources();
  ASSERT_FALSE(sources.empty());
  bool found_arc = false;
  bool found_chrome = false;
  for (const core::BrowserSource& b : sources) {
    EXPECT_FALSE(std::string(b.mac_user_data).empty()) << std::string(b.id);
    if (std::string(b.id) == "arc") {
      found_arc = true;
      EXPECT_TRUE(b.is_arc);
      EXPECT_EQ(std::string(b.mac_user_data), "Arc/User Data");
    }
    if (std::string(b.id) == "chrome") {
      found_chrome = true;
      EXPECT_FALSE(b.is_arc);
      EXPECT_EQ(std::string(b.name), "Chrome");
      EXPECT_EQ(std::string(b.mac_bundle_id), "com.google.Chrome");
      EXPECT_EQ(std::string(b.mac_keychain_service), "Chrome Safe Storage");
      EXPECT_EQ(std::string(b.mac_keychain_account), "Chrome");
    }
  }
  EXPECT_TRUE(found_arc);
  EXPECT_TRUE(found_chrome);
  EXPECT_EQ(std::string(core::arc_sidebar_file()), "Arc/StorableSidebar.json");
}

TEST(CoreBridgeTest, DefaultFirst) {
  rust::Vec<rust::String> ids;
  rust::Vec<rust::String> app_ids;
  for (const auto& [id, app] : std::vector<std::pair<const char*, const char*>>{
           {"arc", "company.thebrowser.Browser"},
           {"chrome", "google-chrome.desktop"},
           {"file", ""}}) {
    ids.push_back(rust::String(id));
    app_ids.push_back(rust::String(app));
  }
  EXPECT_EQ(ToStrings(core::default_first(ids, app_ids, "Google-Chrome.desktop")),
            (std::vector<std::string>{"chrome", "arc", "file"}));
  EXPECT_EQ(ToStrings(core::default_first(ids, app_ids, "")),
            (std::vector<std::string>{"arc", "chrome", "file"}));
}

TEST(CoreBridgeTest, LinuxSources) {
  // Every install's folder is one lb-core looks for; Arc has none.
  std::vector<std::string> folders = ToStrings(core::linux_user_data_folders());
  EXPECT_TRUE(std::ranges::contains(folders, ".config/google-chrome"));
  EXPECT_TRUE(std::ranges::contains(folders, "snap/chromium/common/chromium"));
  rust::Vec<rust::String> present;
  present.push_back(rust::String(".config/google-chrome"));
  present.push_back(rust::String(".var/app/com.google.Chrome/config/google-chrome"));
  rust::Vec<core::LinuxBrowserSource> found = core::linux_sources(present);
  ASSERT_EQ(found.size(), 2u);
  EXPECT_EQ(std::string(found[0].id), "chrome");
  EXPECT_EQ(std::string(found[0].name), "Chrome");
  EXPECT_EQ(std::string(found[0].browser_id), "chrome");
  EXPECT_EQ(std::string(found[0].secret_application), "chrome");
  EXPECT_EQ(std::string(found[1].id), "chrome-flatpak");
  EXPECT_EQ(std::string(found[1].name), "Chrome (Flatpak)");
  EXPECT_EQ(std::string(found[1].user_data), ".var/app/com.google.Chrome/config/google-chrome");
  EXPECT_EQ(ToStrings(found[1].desktop_ids),
            (std::vector<std::string>{"com.google.Chrome.desktop"}));

  rust::Vec<rust::String> chromium;
  chromium.push_back(rust::String("chromium-browser.desktop"));
  chromium.push_back(rust::String("chromium.desktop"));
  EXPECT_EQ(std::string(core::linux_app_id(chromium, "chromium.desktop")), "chromium.desktop");
  EXPECT_EQ(std::string(core::linux_app_id(chromium, "")), "chromium-browser.desktop");
  EXPECT_TRUE(std::ranges::contains(ToStrings(core::firefox_linux_desktop_ids()),
                                    "firefox.desktop"));
}

TEST(CoreBridgeTest, LinuxAppIcons) {
  rust::Vec<rust::String> dirs = core::linux_data_dirs("/home/ana", "", "");
  ASSERT_FALSE(dirs.empty());
  EXPECT_EQ(std::string(dirs[0]), "/home/ana/.local/share");
  EXPECT_EQ(std::string(core::linux_desktop_files("vivaldi-stable.desktop", dirs)[0]),
            "/home/ana/.local/share/applications/vivaldi-stable.desktop");
  EXPECT_EQ(std::string(core::linux_desktop_entry_icon("[Desktop Entry]\nIcon=vivaldi\n")),
            "vivaldi");
  EXPECT_EQ(std::string(core::linux_desktop_entry_icon("[Desktop Entry]\nName=x\n")), "");
  EXPECT_EQ(std::string(core::linux_icon_files("vivaldi", dirs)[0]),
            "/home/ana/.local/share/icons/hicolor/256x256/apps/vivaldi.png");
}

TEST(CoreBridgeTest, Profiles) {
  core::ProfilesResult ok = core::chromium_profiles(
      R"({"profile": {"info_cache": {"Default": {"name": "Me"}, "Profile 1": {"name": "Work"}}}})");
  EXPECT_TRUE(std::string(ok.error).empty());
  ASSERT_EQ(ok.profiles.size(), 2u);
  EXPECT_EQ(std::string(ok.profiles[1].dir), "Profile 1");
  EXPECT_EQ(std::string(ok.profiles[1].name), "Work");

  core::ProfilesResult bad = core::chromium_profiles("not json");
  EXPECT_TRUE(bad.profiles.empty());
  EXPECT_EQ(std::string(bad.error).rfind("not valid JSON", 0), 0u);
}

core::FlatBookmark Flat(uint8_t place,
                        size_t depth,
                        bool folder,
                        const char* title,
                        const char* url) {
  return core::FlatBookmark{place, depth, folder, title, url};
}

TEST(CoreBridgeTest, BookmarksCrossFlatAndMerge) {
  core::BookmarksResult read = core::chromium_bookmarks(R"({"roots": {
      "bookmark_bar": {"children": [
        {"type": "folder", "name": "Work", "children": [
          {"type": "url", "name": "CI", "url": "https://ci.example/"}]}]},
      "synced": {"children": [{"type": "url", "name": "P", "url": "https://p.example/"}]}}})");
  ASSERT_TRUE(std::string(read.error).empty());
  ASSERT_EQ(read.bookmarks.size(), 3u);
  EXPECT_TRUE(read.bookmarks[0].is_folder);
  EXPECT_EQ(std::string(read.bookmarks[0].title), "Work");
  EXPECT_TRUE(std::string(read.bookmarks[0].url).empty());
  EXPECT_EQ(read.bookmarks[1].depth, 1u);
  EXPECT_EQ(std::string(read.bookmarks[1].url), "https://ci.example/");
  EXPECT_EQ(read.bookmarks[2].place, 2);

  // Existing: the Work folder with CI already in it.
  rust::Vec<core::FlatBookmark> existing;
  existing.push_back(Flat(0, 0, true, "Work", ""));
  existing.push_back(Flat(0, 1, false, "CI", "https://ci.example/"));
  rust::Vec<core::FlatBookmark> added = core::merge_bookmarks(existing, read.bookmarks);
  ASSERT_EQ(added.size(), 1u);
  EXPECT_EQ(added[0].place, 2);
  EXPECT_EQ(std::string(added[0].url), "https://p.example/");

  EXPECT_FALSE(std::string(core::chromium_bookmarks("{}").error).empty());
}

TEST(CoreBridgeTest, BookmarksFileCrossesWithItsKeywords) {
  core::BookmarksFileResult file = core::bookmarks_html(R"(<DL><p>
      <DT><H3 PERSONAL_TOOLBAR_FOLDER="true">Bar</H3><DL><p>
        <DT><A HREF="https://a.example/">A</A></DL><p>
      <DT><A HREF="https://s.example/?q=%s" SHORTCUTURL="s">Search</A>
    </DL>)");
  ASSERT_TRUE(std::string(file.error).empty());
  ASSERT_EQ(file.bookmarks.size(), 1u);
  EXPECT_EQ(file.bookmarks[0].place, 0);
  EXPECT_EQ(std::string(file.bookmarks[0].url), "https://a.example/");
  ASSERT_EQ(file.search_shortcuts.size(), 1u);
  EXPECT_EQ(std::string(file.search_shortcuts[0].keyword), "s");
  EXPECT_EQ(std::string(file.search_shortcuts[0].url), "https://s.example/?q={searchTerms}");

  EXPECT_FALSE(std::string(core::bookmarks_html("<p>no list</p>").error).empty());
}

TEST(CoreBridgeTest, HistorySearchAndAddresses) {
  rust::Vec<core::HistoryRow> history;
  history.push_back(core::HistoryRow{"https://a.example/", "A", 2, 1, 11644473600000001, false});
  history.push_back(core::HistoryRow{"chrome://flags/", "Flags", 1, 0, 11644473600000001, false});
  rust::Vec<core::HistoryPage> pages = core::history_pages(std::move(history), 0);
  ASSERT_EQ(pages.size(), 1u);
  EXPECT_EQ(pages[0].last_visit_unix_micros, 1);
  EXPECT_EQ(pages[0].visit_count, 2);

  rust::Vec<core::KeywordRow> keywords;
  keywords.push_back(
      core::KeywordRow{"Wiki", "w", "https://w.example/?q={searchTerms}", 0, 0, 0, 0, 0});
  keywords.push_back(
      core::KeywordRow{"Built in", "g", "https://g.example/?q={searchTerms}", 0, 1, 0, 0, 0});
  rust::Vec<core::SearchShortcut> shortcuts = core::search_shortcuts(std::move(keywords));
  ASSERT_EQ(shortcuts.size(), 1u);
  EXPECT_EQ(std::string(shortcuts[0].keyword), "w");

  rust::Vec<core::AddressFieldRow> fields;
  fields.push_back(core::AddressFieldRow{"g", 7, "Ana Lee"});
  fields.push_back(core::AddressFieldRow{"g", 33, "Porto"});
  rust::Vec<core::Address> addresses = core::addresses(std::move(fields));
  ASSERT_EQ(addresses.size(), 1u);
  ASSERT_EQ(addresses[0].fields.size(), 2u);
  EXPECT_EQ(addresses[0].fields[1].field_type, 33);
  EXPECT_EQ(std::string(addresses[0].fields[1].value), "Porto");

  rust::Vec<int64_t> types = core::address_field_types();
  EXPECT_NE(std::find(types.begin(), types.end(), 7), types.end());  // NAME_FULL

  rust::Vec<core::Address> existing;
  existing.push_back(core::Address{});
  existing[0].fields.push_back(core::AddressField{7, "ana lee"});
  existing[0].fields.push_back(core::AddressField{33, "porto"});
  EXPECT_TRUE(core::new_addresses(existing, std::move(addresses)).empty());
}

TEST(CoreBridgeTest, Extensions) {
  const std::string id(32, 'a');
  const std::string secure = R"({"extensions": {"settings": {")" + id +
                             R"(": {"location": 1, "creation_flags": 8, "manifest": {
                               "name": "__MSG_name__", "default_locale": "en"}}}}})";
  rust::Vec<rust::String> installed;
  core::ExtensionsResult list = core::extensions("", secure, installed);
  ASSERT_TRUE(std::string(list.error).empty());
  ASSERT_EQ(list.store.size(), 1u);
  EXPECT_EQ(std::string(list.store[0].id), id);
  EXPECT_TRUE(std::string(list.store[0].name).empty());
  EXPECT_EQ(std::string(list.store[0].name_message), "name");
  EXPECT_EQ(std::string(list.store[0].default_locale), "en");
  EXPECT_TRUE(std::string(list.store[0].path).empty());

  installed.push_back(rust::String(id));
  EXPECT_TRUE(core::extensions("", secure, installed).store.empty());
  EXPECT_FALSE(std::string(core::extensions("{", "", installed).error).empty());

  EXPECT_EQ(std::string(core::localized_message(R"({"Name": {"message": "Reader"}})", "name")),
            "Reader");
  EXPECT_TRUE(std::string(core::localized_message("{}", "name")).empty());
}

TEST(CoreBridgeTest, TrackingParams) {
  EXPECT_EQ(std::string(core::strip_tracking_params("https://example.com/?a=1&utm_source=x")),
            "https://example.com/?a=1");
  // Nothing to strip is empty.
  EXPECT_TRUE(std::string(core::strip_tracking_params("https://example.com/?a=1")).empty());
}

TEST(CoreBridgeTest, ElementHiding) {
  EXPECT_TRUE(core::is_element_hiding_line("example.com##.slot"));
  EXPECT_FALSE(core::is_element_hiding_line("||ads.example^"));
  rust::Box<core::ElementHiding> rules = core::element_hiding(
      "example.com##.slot\n##[data-ad]\n##.ad\ngoogle.*##.promo\n@@||quiet.example^$elemhide");
  EXPECT_EQ(rules->site_rule_count(), 2u);
  EXPECT_EQ(rules->generic_rule_count(), 2u);
  auto frames = [](std::initializer_list<std::pair<const char*, const char*>> list) {
    rust::Vec<core::HidingFrame> frames;
    for (const auto& [host, suffix] : list) {
      frames.push_back(core::HidingFrame{rust::String(host), rust::String(suffix)});
    }
    return frames;
  };
  const core::PageStyle page = rules->page_style(frames({{"example.com", "com"}}));
  EXPECT_EQ(std::string(page.css),
            ".slot{display:none!important}\n[data-ad]{display:none!important}\n");
  EXPECT_TRUE(page.generic);
  rust::Vec<rust::String> classes;
  classes.push_back("ad");
  EXPECT_EQ(std::string(rules->generic_style(frames({{"example.com", "com"}}), classes, {})),
            ".ad{display:none!important}\n");
  // The public suffix decides what google.* matches.
  EXPECT_EQ(std::string(rules->page_style(frames({{"www.google.co.uk", "co.uk"}})).css),
            ".promo{display:none!important}\n[data-ad]{display:none!important}\n");
  EXPECT_EQ(std::string(rules->page_style(frames({{"google.evil.com", "com"}})).css),
            "[data-ad]{display:none!important}\n");
  // A frame on a page with hiding off gets nothing.
  EXPECT_TRUE(std::string(rules->page_style(frames({{"quiet.example", "example"}})).css).empty());
  EXPECT_TRUE(
      std::string(
          rules->page_style(frames({{"ads.test", "test"}, {"quiet.example", "example"}})).css)
          .empty());
}

TEST(CoreBridgeTest, Cookies) {
  std::vector<uint8_t> plaintext(32, 7);
  for (char c : std::string("abc")) {
    plaintext.push_back(static_cast<uint8_t>(c));
  }
  const std::vector<uint8_t> hash(32, 7);
  const rust::Slice<const uint8_t> domain_hash(hash.data(), hash.size());
  rust::String value;
  EXPECT_TRUE(core::decrypted_cookie_value(
      rust::Slice<const uint8_t>(plaintext.data(), plaintext.size()), 24, domain_hash, value));
  EXPECT_EQ(std::string(value), "abc");
  const uint8_t short_value[] = {1, 2};
  EXPECT_FALSE(core::decrypted_cookie_value(rust::Slice<const uint8_t>(short_value, 2), 24,
                                            domain_hash, value));
  // Another host's hash: a wrong key's padding that happened to check out.
  const std::vector<uint8_t> other(32, 9);
  EXPECT_FALSE(core::decrypted_cookie_value(
      rust::Slice<const uint8_t>(plaintext.data(), plaintext.size()), 24,
      rust::Slice<const uint8_t>(other.data(), other.size()), value));
  EXPECT_EQ(std::string(core::kwallet_folder("chrome")), "Chrome Keys");
  EXPECT_EQ(std::string(core::kwallet_entry("brave")), "Brave Safe Storage");

  rust::Vec<core::CookieRow> rows;
  core::CookieRow row{".a.example",
                      "sid",
                      "v",
                      "/",
                      11644473600000001,
                      0,
                      11644473600000001,
                      true,
                      true,
                      false,
                      false,
                      1,
                      1,
                      "",
                      2,
                      443};
  rows.push_back(row);
  row.top_frame_site_key = "https://b.example";
  rows.push_back(row);
  rust::Vec<core::Cookie> cookies = core::importable_cookies(std::move(rows), 5);
  ASSERT_EQ(cookies.size(), 1u);
  EXPECT_EQ(cookies[0].expires_unix_micros, 0);
  EXPECT_EQ(cookies[0].creation_unix_micros, 5);  // imported cookies count as created now
  EXPECT_EQ(cookies[0].source_port, 443);
}

TEST(CoreBridgeTest, ArcSidebar) {
  core::ArcResult arc = core::arc_sidebar(R"({"sidebar": {"containers": [{
      "spaces": ["s", {"id": "s", "title": "Home", "containerIDs": ["pinned", "p", "unpinned", "u"],
                       "profile": {"custom": {"_0": {"directoryBasename": "Profile 1"}}},
                       "customInfo": {"iconType": {"emoji_v2": "🏠"}}}],
      "items": ["p", {"id": "p", "childrenIds": ["d"]},
                "d", {"id": "d", "title": "Docs", "childrenIds": ["t"], "data": {"list": {}}},
                "t", {"id": "t", "data": {"tab": {"savedURL": "https://a.example/",
                                                  "savedTitle": "A"}}},
                "u", {"id": "u", "childrenIds": []},
                "f", {"id": "f", "childrenIds": ["t2"]},
                "t2", {"id": "t2", "data": {"tab": {"savedURL": "https://fav.example/"}}}],
      "topAppsContainerIDs": [{"custom": {"_0": {"directoryBasename": "Profile 1"}}}, "f"]}]}})");
  ASSERT_TRUE(std::string(arc.error).empty());
  ASSERT_EQ(arc.spaces.size(), 1u);
  const core::ArcSpace& home = arc.spaces[0];
  EXPECT_EQ(std::string(home.id), "s");
  EXPECT_EQ(std::string(home.name), "Home");
  EXPECT_EQ(std::string(home.emoji), "🏠");
  EXPECT_EQ(home.hue, -1);
  EXPECT_EQ(std::string(home.profile_dir), "Profile 1");
  ASSERT_EQ(home.pinned.size(), 2u);
  EXPECT_EQ(std::string(home.pinned[0].url), "https://fav.example/");
  EXPECT_EQ(home.pinned[0].folder, -1);
  EXPECT_EQ(std::string(home.pinned[1].title), "A");
  EXPECT_EQ(home.pinned[1].folder, 0);
  EXPECT_EQ(std::string(home.pinned[1].folder_name), "Docs");
  EXPECT_TRUE(home.unpinned.empty());

  EXPECT_FALSE(std::string(core::arc_sidebar("[]").error).empty());
}

TEST(CoreBridgeTest, ChosenArcSpaces) {
  const char kSidebar[] = R"({"sidebar": {"containers": [{
      "spaces": ["a", {"id": "a", "title": "A"}, "b", {"id": "b", "title": "B"}],
      "items": []}]}})";
  rust::Vec<rust::String> chosen;
  chosen.push_back("b");
  core::ArcResult arc = core::chosen_arc_spaces(kSidebar, chosen);
  ASSERT_TRUE(std::string(arc.error).empty());
  ASSERT_EQ(arc.spaces.size(), 1u);
  EXPECT_EQ(std::string(arc.spaces[0].name), "B");
  EXPECT_EQ(core::arc_sidebar(kSidebar).spaces.size(), 2u);
  EXPECT_FALSE(std::string(core::chosen_arc_spaces("[]", chosen).error).empty());
}

TEST(CoreBridgeTest, PlacesSpacesAndProfiles) {
  rust::Vec<core::ExistingSpace> existing;
  existing.push_back(core::ExistingSpace{"Personal", "Default", true});
  rust::Vec<core::SpaceToPlace> imported;
  imported.push_back(core::SpaceToPlace{"Personal", "Default"});
  imported.push_back(core::SpaceToPlace{"Personal", "Default"});
  rust::Vec<core::SpaceTarget> targets = core::place_spaces(existing, imported, "Arc");
  ASSERT_EQ(targets.size(), 2u);
  EXPECT_EQ(targets[0].fill_index, 0);
  EXPECT_EQ(targets[1].fill_index, -1);
  EXPECT_EQ(std::string(targets[1].new_name), "Personal 2");

  rust::Vec<core::ExistingProfile> profiles;
  profiles.push_back(core::ExistingProfile{"Profile 2", "Work"});
  rust::Vec<core::ProfileName> source;
  source.push_back(core::ProfileName{"", "Main"});
  source.push_back(core::ProfileName{"Profile 1", "work"});
  source.push_back(core::ProfileName{"Profile 3", "Side"});
  rust::Vec<core::ProfileTarget> mapped = core::map_profiles(profiles, "Default", source);
  ASSERT_EQ(mapped.size(), 3u);
  EXPECT_EQ(std::string(mapped[0].existing_id), "Default");
  EXPECT_EQ(std::string(mapped[1].existing_id), "Profile 2");
  EXPECT_TRUE(std::string(mapped[2].existing_id).empty());
  EXPECT_EQ(std::string(mapped[2].new_name), "Side");
}

TEST(CoreBridgeTest, SearchChoiceStep) {
  core::SearchChoiceState first_run{.off_the_record = false,
                                    .open = false,
                                    .offered_before = false,
                                    .has_engines = true,
                                    .engines_loaded = true,
                                    .no_search_engine = true};
  EXPECT_EQ(core::search_choice_step(first_run), core::SearchChoiceStep::Ask);
  core::SearchChoiceState offered = first_run;
  offered.offered_before = true;
  EXPECT_EQ(core::search_choice_step(offered), core::SearchChoiceStep::Skip);
  core::SearchChoiceState loading = first_run;
  loading.engines_loaded = false;
  EXPECT_EQ(core::search_choice_step(loading), core::SearchChoiceStep::WaitForEngines);
  core::SearchChoiceState open = first_run;
  open.open = true;
  EXPECT_EQ(core::search_choice_step(open), core::SearchChoiceStep::WaitForOpenChoice);
}

TEST(CoreBridgeTest, SearchChoiceEngines) {
  rust::Vec<core::ChoiceEngine> engines = core::search_choice_engines();
  ASSERT_EQ(engines.size(), 7u);
  EXPECT_EQ(std::string(engines[0].id), "brave");
  EXPECT_EQ(std::string(engines[0].name), "Brave Search");
  EXPECT_EQ(std::string(engines[3].id), "google");
  EXPECT_EQ(std::string(core::google_keyword()), "google.com");
  EXPECT_NE(std::string(core::google_search_url()).find("{searchTerms}"), std::string::npos);
}

TEST(CoreBridgeTest, SpaceRules) {
  // More icons to pick from than colours; new spaces cycle through the first eight icons.
  EXPECT_EQ(core::space_icons().size(), 32u);
  EXPECT_EQ(core::space_colours().size(), 8u);
  EXPECT_EQ(std::string(core::next_space_icon(8)), std::string(core::space_icons()[0]));
  rust::Vec<rust::String> profiles;
  profiles.push_back("Personal");
  EXPECT_EQ(std::string(core::next_profile_name(profiles)), "Profile 2");
  EXPECT_EQ(core::first_space_hue(), 222);
  EXPECT_EQ(core::next_space_hue(false, 0), 222);
  EXPECT_EQ(std::string(core::next_space_name(2)), "Space 3");
  rust::Vec<core::WindowSpace> spaces;
  spaces.push_back({"a", "P", true});
  spaces.push_back({"b", "P", false});
  EXPECT_EQ(std::string(core::choose_space_for_window(spaces, "P", "a", "", false)), "b");
  EXPECT_EQ(std::string(core::choose_space_for_window(spaces, "P", "b", "a", false)), "a");
  EXPECT_EQ(std::string(core::choose_space_for_window(spaces, "Q", "", "", true)), "");
  const std::vector<int32_t> hues = {0, 120, 240};
  EXPECT_EQ(core::nearest_hue(rust::Slice<const int32_t>(hues.data(), hues.size()), 200), 2);
  EXPECT_EQ(core::nearest_hue(rust::Slice<const int32_t>(), 200), -1);
}

TEST(CoreBridgeTest, FilterListRules) {
  EXPECT_EQ(core::filter_lists().size(), 4u);
  EXPECT_TRUE(core::filter_condition_holds("env_chromium"));
  EXPECT_FALSE(core::filter_condition_holds("env_mobile"));
  core::NormalizedFilterRule rule = core::normalize_filter_rule("||a.com^$xhr,badfilter");
  EXPECT_EQ(std::string(rule.text), "||a.com^$xmlhttprequest");
  EXPECT_TRUE(rule.badfilter);
  EXPECT_EQ(std::string(core::filter_ruleset_version(0)), "lb-1970-01-01-000000");
  const core::DownloadedFilterRules in_use{.on_disk = true, .indexed = true, .hiding_loaded = true};
  EXPECT_TRUE(core::filter_lists_need_update(false, 0, 0, in_use));
  EXPECT_FALSE(core::filter_lists_need_update(true, 1000, 1000, in_use));
  EXPECT_TRUE(
      core::decide_filter_lists_update(false, true, core::DownloadedFilterRules{}).forget_stamp);
  const core::FilterHidingRules hiding =
      core::filter_hiding_rules(rust::Vec<rust::String>{rust::String("##.ad\n||a.com^\n")});
  EXPECT_EQ(std::string(hiding.text), "##.ad\n");
  EXPECT_EQ(hiding.count, 1u);
  EXPECT_EQ(core::site_ads_exception(true, false), core::SiteAdsException::Allow);
}

TEST(CoreBridgeTest, CommandBarRules) {
  EXPECT_FALSE(core::command_bar_offers_result(core::CommandBarMode::LittleWindow,
                                               core::CommandBarResult::OpenTab));
  EXPECT_DOUBLE_EQ(core::command_bar_match_score("git", "GitHub"), 3.5);
  EXPECT_EQ(core::command_bar_max_bookmark_results(), 6u);
}

// Sync's primitives are BoringSSL's: they give the standards' test vectors.
TEST(CoreBridgeTest, SyncCryptoGivesTheKnownAnswers) {
  EXPECT_EQ(std::string(core::sync_crypto_known_answers()), "");
}

// Requests to the store name the client; those to an upload or download address elsewhere
// don't.
TEST(CoreBridgeTest, SyncClientHeaderGoesToTheStoreOnly) {
  const core::SyncHeader to_store =
      core::sync_client_header("v1/groups/g/head", "macos", "159.0.8154.112-1");
  EXPECT_EQ(std::string(to_store.name), "x-sync-client");
  EXPECT_EQ(std::string(to_store.value), "macos/159.0.8154.112-1");
  EXPECT_TRUE(
      std::string(core::sync_client_header("https://s3.example/x", "macos", "159.0").name)
          .empty());
  EXPECT_TRUE(std::string(core::sync_client_header("v1/head", "macos", "1 2").name).empty());
}

// A store with no room for the group: the check ends as full, not as unreachable, so the Sync
// page says why its changes wait.
TEST(CoreBridgeTest, SyncSessionSaysWhenTheGroupIsFull) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  rust::Box<core::SyncSession> session = core::sync_start_group("laptop", "MacBook", "macos", kNow);
  session->start_check();
  auto answer = [](uint16_t status, const std::string& json) {
    return std::pair<uint16_t, std::vector<uint8_t>>(status,
                                                     std::vector<uint8_t>(json.begin(), json.end()));
  };
  core::SyncStep step = session->next_step(false, 0, rust::Vec<core::SyncHeader>(), {}, kNow, true, 0);
  int uploads = 0;
  for (int i = 0; i < 50 && step.kind == core::SyncStepKind::Send; ++i) {
    const std::string method(step.request.method);
    const std::string path(step.request.path);
    std::pair<uint16_t, std::vector<uint8_t>> reply;
    if (path.starts_with("v1/challenge")) {
      // 43 bytes of 7, and no work to do.
      reply = answer(200, R"({"challenge":"BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBw",)"
                          R"("difficulty":0,"expires":1})");
    } else if (method == "POST" && path == "v1/groups") {
      reply = answer(201, "{}");
    } else if (path.ends_with("/head")) {
      reply = answer(200, R"({"cursor":0,"bytes":0,"max_bytes":1})");
    } else if (method == "GET" && path.find("/files?") != std::string::npos) {
      reply = answer(200, R"({"files":[],"more":false})");
    } else if (method == "PUT" || path.ends_with("/upload")) {
      ++uploads;
      reply = answer(507, R"({"error":"group_full"})");
    } else {
      reply = answer(204, "{}");
    }
    step = session->next_step(true, reply.first, rust::Vec<core::SyncHeader>(),
                              rust::Slice<const uint8_t>(reply.second.data(), reply.second.size()),
                              kNow, true, 0);
  }
  EXPECT_GE(uploads, 1);
  ASSERT_EQ(step.kind, core::SyncStepKind::Done);
  EXPECT_TRUE(step.full);
  EXPECT_FALSE(step.unreachable);
  // Like an idle check: room comes back when the group's other devices delete what they can.
  EXPECT_EQ(step.next_check_ms, 30u * 60 * 1000);
}

// Each check in a row that can't reach the store waits longer before the next: 15 seconds, a
// minute, 5 minutes, then 30 minutes; one that goes through starts the count again.
TEST(CoreBridgeTest, SyncSessionWaitsLongerAfterEachUnreachableCheck) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  rust::Box<core::SyncSession> session = core::sync_start_group("laptop", "MacBook", "macos", kNow);
  auto unreachable_check = [&] {
    session->start_check();
    core::SyncStep step =
        session->next_step(false, 0, rust::Vec<core::SyncHeader>(), {}, kNow, true, 0);
    EXPECT_EQ(step.kind, core::SyncStepKind::Send);
    step = session->next_step(false, 0, rust::Vec<core::SyncHeader>(), {}, kNow, true, 0);
    EXPECT_EQ(step.kind, core::SyncStepKind::Done);
    EXPECT_TRUE(step.unreachable);
    return step.next_check_ms;
  };
  EXPECT_EQ(unreachable_check(), 15u * 1000);
  EXPECT_EQ(unreachable_check(), 60u * 1000);
  EXPECT_EQ(unreachable_check(), 5u * 60 * 1000);
  EXPECT_EQ(unreachable_check(), 30u * 60 * 1000);
  EXPECT_EQ(unreachable_check(), 30u * 60 * 1000);

  // The store answers, if only to ask for a wait: the next failure is tried again soon.
  session->start_check();
  core::SyncStep step =
      session->next_step(false, 0, rust::Vec<core::SyncHeader>(), {}, kNow, true, 0);
  ASSERT_EQ(step.kind, core::SyncStepKind::Send);
  rust::Vec<core::SyncHeader> wait;
  wait.push_back(core::SyncHeader{rust::String("Retry-After"), rust::String("600")});
  const std::string limited = R"({"error":"rate_limited"})";
  step = session->next_step(
      true, 429, wait,
      rust::Slice<const uint8_t>(reinterpret_cast<const uint8_t*>(limited.data()), limited.size()),
      kNow, true, 0);
  ASSERT_EQ(step.kind, core::SyncStepKind::Done);
  EXPECT_FALSE(step.unreachable);
  EXPECT_EQ(step.next_check_ms, 10u * 60 * 1000);
  EXPECT_EQ(unreachable_check(), 15u * 1000);
}

TEST(CoreBridgeTest, SyncComingToTheFrontChecksUnlessOneJustEnded) {
  EXPECT_TRUE(core::sync_check_on_front(false, -1));
  EXPECT_FALSE(core::sync_check_on_front(false, 0));
  EXPECT_FALSE(core::sync_check_on_front(false, 29'999));
  EXPECT_TRUE(core::sync_check_on_front(false, 30'000));
  EXPECT_FALSE(core::sync_check_on_front(true, -1));
}

// The status card as lb-core's rule draws it, through the bridge: each stage, the bar's fill and
// the notes about the last check.
TEST(CoreBridgeTest, SyncStatusFollowsTheCheck) {
  core::SyncStatus s = core::sync_status(core::SyncStage::Idle, 0, 0, true, true, false, false);
  EXPECT_EQ(s.look, core::SyncLook::UpToDate);
  EXPECT_EQ(s.line, core::SyncLine::LastSynced);
  EXPECT_EQ(s.percent, -1);
  EXPECT_FALSE(s.first);
  s = core::sync_status(core::SyncStage::Connecting, 0, 0, true, true, false, false);
  EXPECT_EQ(s.look, core::SyncLook::Syncing);
  EXPECT_EQ(s.line, core::SyncLine::Connecting);
  s = core::sync_status(core::SyncStage::Receiving, 12, 40, true, true, false, false);
  EXPECT_EQ(s.line, core::SyncLine::Receiving);
  EXPECT_EQ(s.percent, 30);
  EXPECT_EQ(s.done, 12u);
  EXPECT_EQ(s.total, 40u);
  s = core::sync_status(core::SyncStage::Sending, 0, 0, true, true, false, false);
  EXPECT_EQ(s.line, core::SyncLine::Sending);
  EXPECT_EQ(s.percent, -2);
  s = core::sync_status(core::SyncStage::Finishing, 0, 0, true, true, false, false);
  EXPECT_EQ(s.line, core::SyncLine::Finishing);
  // Between checks, what went wrong with the last.
  s = core::sync_status(core::SyncStage::Idle, 0, 0, true, true, true, false);
  EXPECT_EQ(s.look, core::SyncLook::Problem);
  EXPECT_EQ(s.line, core::SyncLine::Unreachable);
  s = core::sync_status(core::SyncStage::Idle, 0, 0, true, true, false, true);
  EXPECT_EQ(s.line, core::SyncLine::Full);
  // Never synced: the first check is on its way, with the first sync's note.
  s = core::sync_status(core::SyncStage::Idle, 0, 0, false, false, false, false);
  EXPECT_EQ(s.look, core::SyncLook::Syncing);
  EXPECT_EQ(s.line, core::SyncLine::NotSyncedYet);
  EXPECT_TRUE(s.first);
}

TEST(CoreBridgeTest, SyncSessionStartsAGroupAndSavesWithoutSecrets) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  rust::Box<core::SyncSession> session = core::sync_start_group("laptop", "MacBook", "macos", kNow);
  EXPECT_EQ(std::string(session->load_error()), "");

  // The first check makes the group on the store: it asks for a proof-of-work challenge.
  session->start_check();
  core::SyncStep step = session->next_step(false, 0, rust::Vec<core::SyncHeader>(), {}, kNow, true, 0);
  ASSERT_EQ(step.kind, core::SyncStepKind::Send);
  EXPECT_EQ(std::string(step.request.method), "GET");
  EXPECT_EQ(std::string(step.request.path), "v1/challenge?for=group");
  // The step says how far the check has got, for the status card.
  EXPECT_EQ(step.stage, core::SyncStage::Connecting);
  // No answer: the store can't be reached, so try again in 15 seconds.
  step = session->next_step(true, 0, rust::Vec<core::SyncHeader>(), {}, kNow, true, 0);
  EXPECT_EQ(step.kind, core::SyncStepKind::Done);
  EXPECT_EQ(step.next_check_ms, 15u * 1000);
  EXPECT_TRUE(step.unreachable);
  EXPECT_FALSE(step.full);

  EXPECT_TRUE(session->edit("b1", "bookmark", "title", "\"Hello\"", kNow));
  EXPECT_FALSE(session->edit("b1", "bookmark", "title", "not json", kNow));
  EXPECT_EQ(std::string(session->records_json("bookmark")),
            R"([{"id":"b1","fields":{"title":"Hello"}}])");
  rust::Vec<core::SyncDevice> devices = session->devices(kNow);
  ASSERT_EQ(devices.size(), 1u);
  EXPECT_TRUE(devices[0].this_device);
  EXPECT_EQ(std::string(devices[0].name), "MacBook");
  EXPECT_EQ(devices[0].last_synced, -1);
  EXPECT_EQ(std::string(session->remove_device("laptop", kNow)), "");

  // Saved without its secrets, then loaded back with them.
  const std::string saved(session->save());
  core::SyncSecrets secrets = session->secrets();
  ASSERT_EQ(secrets.token.size(), 32u);
  ASSERT_EQ(secrets.keys.size(), 1u);
  const std::string token(secrets.token.begin(), secrets.token.end());
  EXPECT_EQ(saved.find(token), std::string::npos);
  rust::Box<core::SyncSession> loaded = core::sync_load(saved, secrets);
  EXPECT_EQ(std::string(loaded->load_error()), "");
  EXPECT_EQ(std::string(loaded->records_json("bookmark")),
            std::string(session->records_json("bookmark")));
  EXPECT_TRUE(loaded->delete_record("b1", "bookmark", kNow));
  EXPECT_EQ(std::string(loaded->records_json("bookmark")), "[]");
  EXPECT_FALSE(loaded->take_changed());

  core::SyncSecrets broken = session->secrets();
  broken.token.clear();
  EXPECT_EQ(std::string(core::sync_load(saved, broken)->load_error()), "secrets");
  EXPECT_EQ(std::string(core::sync_load("nope", session->secrets())->load_error()), "not JSON");
}

TEST(CoreBridgeTest, SyncSessionSavesABaseOnceItsModelIsWritten) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  rust::Box<core::SyncSession> session = core::sync_start_group("laptop", "MacBook", "macos", kNow);
  static constexpr char kKinds[] = "bookmark,bookmark_folder";
  constexpr char kNodes[] =
      R"([{"id":"b1","kind":"bookmark","parent":null,"fields":{"title":"One"}}])";
  const auto saved_base = [&session] {
    return std::string(
        core::sync_load(session->save(), session->secrets())->mirror_base(kKinds, "", ""));
  };
  EXPECT_TRUE(session->mirror_local(kKinds, "", "", kNodes, /*applied=*/false, kNow));
  // Applied as it is: nothing to save now.
  EXPECT_FALSE(session->mirror_local(kKinds, "", "", kNodes, /*applied=*/true, kNow));
  EXPECT_EQ(saved_base(), "null");
  core::SyncSettled settled = session->settle_bases(/*written=*/false);
  EXPECT_FALSE(settled.save);
  EXPECT_TRUE(settled.again);
  settled = session->settle_bases(/*written=*/false);
  EXPECT_TRUE(settled.save);
  EXPECT_FALSE(settled.again);
  EXPECT_EQ(saved_base(), std::string(session->mirror_base(kKinds, "", "")));
  EXPECT_NE(saved_base(), "null");
  // Forgotten, from the saved state too.
  EXPECT_TRUE(session->forget_base(kKinds, "", ""));
  EXPECT_FALSE(session->forget_base(kKinds, "", ""));
  EXPECT_EQ(saved_base(), "null");
  // Quitting writes every model.
  session->mirror_local(kKinds, "", "", kNodes, /*applied=*/true, kNow);
  EXPECT_TRUE(session->settle_bases(/*written=*/true).save);
  EXPECT_NE(saved_base(), "null");
  EXPECT_TRUE(session->forget_bases());
  EXPECT_EQ(saved_base(), "null");
}

TEST(CoreBridgeTest, SyncItemsAModelTakesLaterAreNotGone) {
  const std::string known = R"({"a":{"name":"A"},"new":{"name":"N"}})";
  const std::string model = R"({"a":{"name":"A"}})";
  EXPECT_EQ(std::string(core::sync_keyed_in_model(known, model)), model);
  const std::string awaited(core::sync_keyed_awaited(known, model));
  EXPECT_EQ(awaited, R"({"new":null})");
  // It never came: nothing is gone. It came: it joins the base.
  core::SyncSettingsChanged changed =
      core::sync_keyed_changed("extension", known, model, model, awaited, /*now_ms=*/0);
  EXPECT_EQ(std::string(changed.set_json), "{}");
  EXPECT_TRUE(changed.gone.empty());
  changed = core::sync_keyed_changed("extension", known, known, known, awaited, /*now_ms=*/0);
  EXPECT_EQ(std::string(changed.set_json), R"({"new":{"name":"N"}})");
  EXPECT_TRUE(changed.gone.empty());
  // Removed here once it was there: gone.
  changed = core::sync_keyed_changed("extension", known, model, model, "{}", /*now_ms=*/0);
  ASSERT_EQ(changed.gone.size(), 1u);
  EXPECT_EQ(std::string(changed.gone[0]), "new");
}

TEST(CoreBridgeTest, SyncVisitsPastTheirTimeAreNotGone) {
  constexpr int64_t kDayMs = 24 * 3'600'000;
  constexpr int64_t kNow = 1'800'000'000'000;
  const std::string old_key(core::sync_history_key("https://a.example/", kNow - 31 * kDayMs));
  const std::string new_key(core::sync_history_key("https://a.example/", kNow - kDayMs));
  const auto visit = [](const std::string& key, int64_t time) {
    return "\"" + key + "\":{\"url\":\"https://a.example/\",\"time\":" + std::to_string(time) +
           "}";
  };
  const std::string known = "{" + visit(old_key, kNow - 31 * kDayMs) + "," +
                            visit(new_key, kNow - kDayMs) + "}";
  const core::SyncSettingsChanged changed =
      core::sync_keyed_changed("history_visit", known, "{}", "{}", "{}", kNow);
  ASSERT_EQ(changed.gone.size(), 1u);
  EXPECT_EQ(std::string(changed.gone[0]), new_key);
}

TEST(CoreBridgeTest, SyncItemsOfALostStoreAndEqualAddresses) {
  EXPECT_TRUE(core::sync_keyed_lost("extension", R"({"a":1})", "{}"));
  EXPECT_TRUE(core::sync_keyed_lost("history_visit", R"({"a":1})", "{}"));
  EXPECT_FALSE(core::sync_keyed_lost("archived_tab", R"({"a":1})", "{}"));
  // This device's own address takes the id the group has it under.
  const std::string node(core::sync_keyed_nodes("address", "p", R"({"a1":{"NAME_FULL":["Ann",4]}})"));
  const core::SyncKeyedPlan plan = core::sync_keyed_plan(
      "address", R"({"b1":{"NAME_FULL":["Ann",4]}})", node, /*meeting=*/true, /*now_ms=*/0);
  EXPECT_EQ(std::string(plan.apply_json), R"({"a1":{"NAME_FULL":["Ann",4]}})");
  ASSERT_EQ(plan.remove.size(), 1u);
  EXPECT_EQ(std::string(plan.remove[0]), "b1");
  EXPECT_EQ(std::string(plan.upload_json), "{}");
  EXPECT_TRUE(plan.twins.empty());
}

namespace {

rust::Vec<rust::String> Strings(std::initializer_list<const char*> strings) {
  rust::Vec<rust::String> list;
  for (const char* s : strings) {
    list.push_back(s);
  }
  return list;
}

}  // namespace

TEST(CoreBridgeTest, SyncSessionMirrorsATreeBothWays) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  rust::Box<core::SyncSession> session = core::sync_start_group("laptop", "MacBook", "macos", kNow);
  static constexpr char kKinds[] = "bookmark,bookmark_folder";
  constexpr char kScope[] = "\"p1\"";
  constexpr char kNodes[] =
      R"([{"id":"b1","kind":"bookmark","parent":null,"fields":{"profile":"p1","title":"One"}}])";
  EXPECT_TRUE(session->mirror_local(kKinds, "profile", kScope, kNodes, /*applied=*/false, kNow));
  EXPECT_NE(std::string(session->mirror_target(kKinds, "profile", kScope)).find("\"One\""),
            std::string::npos);
  // Another profile's tree is its own.
  EXPECT_EQ(std::string(session->mirror_target(kKinds, "profile", "\"p2\"")), "[]");
  // Reported without it, it is deleted.
  EXPECT_TRUE(session->mirror_local(kKinds, "profile", kScope, "[]", /*applied=*/false, kNow + 1));
  EXPECT_EQ(std::string(session->mirror_target(kKinds, "profile", kScope)), "[]");
  EXPECT_EQ(std::string(session->records_json("bookmark")), "[]");
}

TEST(CoreBridgeTest, SyncSessionMirrorsBothTabPartsAtOnce) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  rust::Box<core::SyncSession> session = core::sync_start_group("laptop", "MacBook", "macos", kNow);
  constexpr char kTab[] = R"([{"id":"","link":"https://a.example/","title":"A"}])";
  core::SyncTabsMirrored sent =
      session->mirror_tabs("s1", "[]", kTab, Strings({}), /*applied=*/false, kNow);
  EXPECT_TRUE(sent.changed);
  EXPECT_EQ(std::string(sent.pinned_json), "[]");
  const std::string today(sent.today_json);
  EXPECT_EQ(today.find("\"id\":\"\""), std::string::npos);  // it got its id
  EXPECT_EQ(std::string(session->tabs_target("s1", /*pinned=*/true)), "[]");
  EXPECT_NE(std::string(session->tabs_target("s1", /*pinned=*/false)).find("https://a.example/"),
            std::string::npos);
  // Pinned: the same tab, in the other part, under the same id.
  sent = session->mirror_tabs("s1", today, "[]", Strings({}), /*applied=*/false, kNow + 1);
  EXPECT_TRUE(sent.changed);
  EXPECT_EQ(std::string(session->tabs_target("s1", /*pinned=*/false)), "[]");
  const std::string pinned(session->tabs_target("s1", /*pinned=*/true));
  const size_t id = today.find("\"id\":\"") + 6;
  EXPECT_NE(pinned.find(today.substr(id, 20)), std::string::npos);
  // A part that is off says nothing, and its tabs stay.
  sent = session->mirror_tabs("s1", "", "[]", Strings({}), /*applied=*/false, kNow + 2);
  EXPECT_FALSE(sent.changed);
  EXPECT_EQ(std::string(sent.pinned_json), "");
  EXPECT_EQ(std::string(session->tabs_target("s1", /*pinned=*/true)), pinned);
}

TEST(CoreBridgeTest, SyncSessionConfirmsOrRenewsADeletedProfile) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  rust::Box<core::SyncSession> session = core::sync_start_group("laptop", "MacBook", "macos", kNow);
  const rust::Vec<rust::String> ids = Strings({"p1", "p2"});
  const rust::Vec<rust::String> names = Strings({"Personal", "Work"});
  const core::SyncProfilesMet met = session->meet_profiles(ids, names, kNow);
  ASSERT_EQ(met.ids.size(), 2u);
  EXPECT_EQ(std::string(met.ids[0]), "p1");
  EXPECT_EQ(std::string(met.ids[1]), "p2");
  EXPECT_TRUE(session->mirror_local("profile", "", "", core::sync_profile_nodes(ids, names),
                                    /*applied=*/false, kNow));
  EXPECT_TRUE(session->unconfirmed_profiles().empty());
  EXPECT_EQ(std::string(session->renew_profile("p2", kNow)), "");  // it isn't deleted
  ASSERT_TRUE(session->delete_record("p2", "profile", kNow + 1));
  ASSERT_EQ(session->unconfirmed_profiles().size(), 1u);
  EXPECT_EQ(std::string(session->unconfirmed_profiles()[0]), "p2");
  // Kept here: under a new id, the same whichever way it is asked for.
  const std::string renewed(session->renew_profile("p2", kNow + 2));
  EXPECT_FALSE(renewed.empty());
  EXPECT_NE(renewed, "p2");
  EXPECT_TRUE(session->unconfirmed_profiles().empty());
  // Deleted here too: confirmed.
  ASSERT_TRUE(session->delete_record("p1", "profile", kNow + 3));
  EXPECT_TRUE(session->confirm_profile_gone("p1", kNow + 4));
  EXPECT_TRUE(session->unconfirmed_profiles().empty());
}

TEST(CoreBridgeTest, SyncSessionOfANewGroupReplacesNothing) {
  rust::Box<core::SyncSession> session =
      core::sync_start_group("laptop", "MacBook", "macos", 1'800'000'000'000);
  EXPECT_FALSE(session->group_gone());
  EXPECT_FALSE(session->replaced_after_away());
  EXPECT_FALSE(session->replacement_noted());
}

TEST(CoreBridgeTest, SyncReplacingThisDevicesCopy) {
  // Not replacing: every mirror sends its copy, and there is nothing to keep.
  EXPECT_TRUE(core::sync_own_copy_sends("", "bookmark:p1", "p1", ""));
  EXPECT_EQ(std::string(core::sync_own_copy_took("", "bookmark:p1")), "");
  EXPECT_EQ(std::string(core::sync_own_copy_met_spaces("", Strings({"s1"}))), "");
  // Replacing: not in a profile the group had, until the mirror has taken the group's copy.
  std::string state(core::sync_own_copy_met_profiles(
      "{}", core::sync_profile_nodes(Strings({"p1"}), Strings({"Personal"}))));
  state = std::string(core::sync_own_copy_met_spaces(state, Strings({"s1"})));
  EXPECT_FALSE(core::sync_own_copy_sends(state, "bookmark:p1", "p1", ""));
  EXPECT_TRUE(core::sync_own_copy_sends(state, "bookmark:p2", "p2", ""));
  EXPECT_FALSE(core::sync_own_copy_sends(state, "tabs:s1", "p1", "s1"));
  EXPECT_TRUE(core::sync_own_copy_sends(state, "tabs:s2", "p1", "s2"));  // made since
  EXPECT_FALSE(core::sync_own_copy_sends(state, "bookmark:p1", "p1", ""));  // only asked before
  state = std::string(core::sync_own_copy_took(state, "bookmark:p1"));
  EXPECT_TRUE(core::sync_own_copy_sends(state, "bookmark:p1", "p1", ""));
  EXPECT_FALSE(core::sync_own_copy_sends(state, "tabs:s1", "p1", "s1"));
}

TEST(CoreBridgeTest, SyncSettingsNobodyChose) {
  const std::string node(core::sync_setting_nodes("p1", R"({"ads":"block"})"));
  // The group has none: a setting nobody chose here stays here, a chosen one goes up.
  core::SyncSettingsPlan plan = core::sync_settings_plan(R"({"ads":"allow"})", "[]",
                                                         /*meeting=*/true, Strings({"ads"}));
  EXPECT_EQ(std::string(plan.upload_json), "{}");
  plan = core::sync_settings_plan(R"({"ads":"allow"})", "[]", /*meeting=*/true, Strings({}));
  EXPECT_EQ(std::string(plan.upload_json), R"({"ads":"allow"})");
  // The group's value comes here either way.
  plan = core::sync_settings_plan(R"({"ads":"allow"})", node, /*meeting=*/true, Strings({"ads"}));
  EXPECT_EQ(std::string(plan.apply_json), R"({"ads":"block"})");
  // A search engine an extension or a policy sets isn't the user's: it never goes up, and the
  // user's meets the group's once it shows again.
  const std::string held = "{\"search_engine\":" + std::string(core::sync_setting_held()) + "}";
  constexpr char kEngine[] = R"({"search_engine":{"keyword":"k","name":"K","url":"https://k.example/?q=%s"}})";
  const core::SyncSettingsChanged changed =
      core::sync_settings_changed(kEngine, held, Strings({}));
  EXPECT_EQ(std::string(changed.set_json), "{}");
  EXPECT_TRUE(changed.gone.empty());
  EXPECT_TRUE(core::sync_settings_show_again(held, kEngine));
  EXPECT_FALSE(core::sync_settings_show_again(kEngine, kEngine));
}

TEST(CoreBridgeTest, SyncSessionRemovesTokens) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  rust::Box<core::SyncSession> session = core::sync_start_group("laptop", "MacBook", "macos", kNow);
  EXPECT_TRUE(session->only_device(kNow));

  // Turning sync off takes this device's own token off the store.
  core::SyncRequest off = session->remove_token_request("");
  EXPECT_EQ(std::string(off.method), "DELETE");
  EXPECT_NE(std::string(off.path).find("/tokens/"), std::string::npos);
  core::SyncRequest other = session->remove_token_request("abc");
  EXPECT_TRUE(std::string(other.path).ends_with("/tokens/abc"));
}

rust::Slice<const uint8_t> Bytes(const std::string& s) {
  return rust::Slice<const uint8_t>(reinterpret_cast<const uint8_t*>(s.data()), s.size());
}

bool HasPhrase(const core::SyncSession& session) {
  return !session.phrase(1'800'000'000'000).key.empty();
}

TEST(CoreBridgeTest, SyncSessionMakesAndRemovesARecoveryPhrase) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  const rust::Vec<core::SyncHeader> no_headers;
  rust::Box<core::SyncSession> session = core::sync_start_group("laptop", "MacBook", "macos", kNow);
  EXPECT_FALSE(HasPhrase(*session));
  // An answer with no phrase being made.
  EXPECT_EQ(std::string(session->recovery_added(true, 204, no_headers, {}, kNow).failure),
            "refused");

  // Its token goes in first; no answer, or a refusal, makes no phrase.
  core::SyncRequest add = session->recovery_start();
  EXPECT_EQ(std::string(add.method), "POST");
  EXPECT_TRUE(std::string(add.path).ends_with("/tokens"));
  core::SyncRecovery none = session->recovery_added(false, 0, no_headers, {}, kNow);
  EXPECT_EQ(std::string(none.failure), "unreachable");
  EXPECT_TRUE(none.words.empty());
  session->recovery_start();
  EXPECT_EQ(std::string(session
                            ->recovery_added(true, 403, no_headers,
                                             Bytes(std::string(R"({"error":"wrong_token"})")), kNow)
                            .failure),
            "refused");
  session->recovery_start();
  EXPECT_EQ(std::string(session
                            ->recovery_added(true, 503, no_headers,
                                             Bytes(std::string(R"({"error":"busy"})")), kNow)
                            .failure),
            "unreachable");
  EXPECT_FALSE(HasPhrase(*session));

  // Let in: 24 words, and the group has a phrase.
  session->recovery_start();
  core::SyncRecovery made = session->recovery_added(true, 204, no_headers, {}, kNow);
  EXPECT_EQ(std::string(made.failure), "");
  ASSERT_EQ(made.words.size(), 24u);
  EXPECT_EQ(std::string(made.remove_token.method), "");
  EXPECT_TRUE(HasPhrase(*session));

  // A new one takes the old one's token off.
  session->recovery_start();
  core::SyncRecovery again = session->recovery_added(true, 204, no_headers, {}, kNow + 1);
  ASSERT_EQ(again.words.size(), 24u);
  EXPECT_EQ(std::string(again.remove_token.method), "DELETE");
  EXPECT_NE(std::string(again.remove_token.path).find("/tokens/"), std::string::npos);

  // Removing it: its token comes off, once.
  core::SyncRequest removed = session->recovery_remove("", kNow + 2);
  EXPECT_EQ(std::string(removed.method), "DELETE");
  EXPECT_FALSE(HasPhrase(*session));
  EXPECT_EQ(std::string(session->recovery_remove("", kNow + 2).method), "");

  // Restoring from the words: its token in with the phrase's, on the phrase's group.
  std::string words;
  for (const rust::String& w : again.words) {
    words += (words.empty() ? "" : " ") + std::string(w);
  }
  EXPECT_EQ(std::string(core::sync_restore("not a phrase", "https://sync.example/", "p", "Pixel",
                                           "android")
                            ->load_error()),
            "not_a_phrase");
  rust::Box<core::SyncSession> back =
      core::sync_restore(words, "https://sync.example/", "p", "Pixel", "android");
  EXPECT_EQ(std::string(back->load_error()), "");
  EXPECT_EQ(std::string(back->join_route()), "https://sync.example/");
  core::SyncJoinStep step = back->join_step(false, 0, no_headers, {}, kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Send);
  EXPECT_EQ(std::string(step.request.method), "POST");
  EXPECT_EQ(std::string(step.request.path), std::string(add.path));
  // No answer: the token may have gone in, so it comes off again before restoring fails.
  step = back->join_step(false, 0, no_headers, {}, kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Send);
  EXPECT_EQ(std::string(step.request.method), "DELETE");
  EXPECT_TRUE(std::string(step.request.path).find("/tokens/") != std::string::npos);
  step = back->join_step(false, 0, no_headers, {}, kNow);
  EXPECT_EQ(step.kind, core::SyncJoinKind::Failed);
  EXPECT_EQ(std::string(step.failure), "unreachable");
  EXPECT_EQ(back->join_step(false, 0, no_headers, {}, kNow).kind, core::SyncJoinKind::Failed);

  // Cancelled once its token was sent: the token comes off again, and restoring is over.
  rust::Box<core::SyncSession> cancelled =
      core::sync_restore(words, "https://sync.example/", "p", "Pixel", "android");
  EXPECT_EQ(std::string(cancelled->restore_cancel().method), "");
  cancelled = core::sync_restore(words, "https://sync.example/", "p", "Pixel", "android");
  ASSERT_EQ(cancelled->join_step(false, 0, no_headers, {}, kNow).kind, core::SyncJoinKind::Send);
  core::SyncRequest take_off = cancelled->restore_cancel();
  EXPECT_EQ(std::string(take_off.method), "DELETE");
  EXPECT_NE(std::string(take_off.path).find("/tokens/"), std::string::npos);
  EXPECT_EQ(std::string(cancelled->restore_cancel().method), "");
  EXPECT_EQ(cancelled->join_step(false, 0, no_headers, {}, kNow).kind,
            core::SyncJoinKind::Failed);
}

// The Mac shows a typed code for `kStore`: answers its slot's path, the code and what the Mac wrote
// to the slot.
struct ShownCode {
  std::string slot;
  std::string code;
  std::string offer;
};

ShownCode ShowCode(core::SyncSession& mac, const std::string& store, uint64_t now) {
  const rust::Vec<core::SyncHeader> no_headers;
  const std::string challenge =
      R"({"challenge":"BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBw",)"
      R"("difficulty":1,"expires":1})";
  ShownCode shown;
  EXPECT_TRUE(mac.offer_start(store, now));
  core::SyncJoinStep step = mac.offer_step(false, 0, no_headers, {}, now);
  shown.slot = std::string(step.request.path);
  mac.offer_step(true, 404, no_headers, Bytes(std::string(R"({"error":"no_slot"})")), now);
  step = mac.offer_step(true, 200, no_headers, Bytes(challenge), now);
  shown.offer = std::string(step.request.body.begin(), step.request.body.end());
  step = mac.offer_step(true, 201, no_headers, Bytes(std::string("{}")), now);
  EXPECT_EQ(step.kind, core::SyncJoinKind::Show);
  shown.code = std::string(step.code);
  return shown;
}

// Lets the device `id` into `mac`'s group: it types the code that `mac` shows, the slot's messages
// passed by hand. Answers its session.
rust::Box<core::SyncSession> LetIn(core::SyncSession& mac, const std::string& id, uint64_t now) {
  const std::string store = "https://sync.example/";
  const rust::Vec<core::SyncHeader> no_headers;
  const ShownCode shown = ShowCode(mac, store, now);
  rust::Box<core::SyncSession> joining =
      core::sync_join_typed(shown.code, store, id, id, "linux", now);
  joining->join_step(false, 0, no_headers, {}, now);
  core::SyncJoinStep step = joining->join_step(true, 200, no_headers, Bytes(shown.offer), now);
  const std::string typed(step.request.body.begin(), step.request.body.end());
  joining->join_step(true, 204, no_headers, {}, now);
  mac.offer_step(false, 0, no_headers, {}, now);
  mac.offer_step(true, 200, no_headers, Bytes(typed), now);
  mac.offer_approve();
  mac.offer_step(false, 0, no_headers, {}, now);
  step = mac.offer_step(true, 200, no_headers, Bytes(std::string("{}")), now);
  const std::string welcome(step.request.body.begin(), step.request.body.end());
  EXPECT_EQ(mac.offer_step(true, 204, no_headers, {}, now).kind, core::SyncJoinKind::Joined);
  joining->join_step(false, 0, no_headers, {}, now);
  joining->join_step(true, 200, no_headers, Bytes(welcome), now);
  EXPECT_EQ(joining->join_step(true, 204, no_headers, {}, now).kind, core::SyncJoinKind::Joined);
  return joining;
}

TEST(CoreBridgeTest, SyncSessionKnowsWhetherWordsAreStillTheGroupsPhrase) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  rust::Box<core::SyncSession> mac = core::sync_start_group("mac", "MacBook", "macos", kNow);
  const auto make = [&mac](uint64_t now) {
    mac->recovery_start();
    return mac->recovery_added(true, 204, rust::Vec<core::SyncHeader>(), {}, now).words;
  };
  EXPECT_FALSE(mac->is_the_groups_phrase(rust::Vec<rust::String>()));
  const rust::Vec<rust::String> first = make(kNow);
  ASSERT_EQ(first.size(), 24u);
  EXPECT_TRUE(mac->is_the_groups_phrase(first));

  // A newer phrase takes its place, and that one is removed.
  const rust::Vec<rust::String> second = make(kNow + 1);
  EXPECT_FALSE(mac->is_the_groups_phrase(first));
  EXPECT_TRUE(mac->is_the_groups_phrase(second));
  mac->recovery_remove("", kNow + 2);
  EXPECT_FALSE(mac->is_the_groups_phrase(second));

  // Removing a device ends the phrase; letting one in doesn't.
  const rust::Vec<rust::String> third = make(kNow + 3);
  rust::Box<core::SyncSession> laptop = LetIn(*mac, "laptop", kNow + 4);
  EXPECT_TRUE(mac->is_the_groups_phrase(third));
  EXPECT_NE(std::string(mac->remove_device("laptop", kNow + 5)), "");
  EXPECT_FALSE(mac->is_the_groups_phrase(third));
  EXPECT_FALSE(HasPhrase(*mac));

  // Nor is it the phrase of a device that is in no group.
  rust::Box<core::SyncSession> off =
      core::sync_join_typed("1234 5678", "https://sync.example/", "l", "L", "linux", kNow);
  EXPECT_FALSE(off->is_the_groups_phrase(third));
  EXPECT_FALSE(off->is_leaving());
}

// `saved`, a session's state, as if its user had been told of nothing and nothing was made there.
std::string ToldNothing(const std::string& saved) {
  // Without it, a large whole number would come back with a fraction.
  constexpr int kWhole = base::OPTIONS_OMIT_DOUBLE_TYPE_PRESERVATION;
  std::optional<base::DictValue> state = base::JSONReader::ReadDict(saved, base::JSON_PARSE_RFC);
  CHECK(state);
  std::optional<base::DictValue> engine =
      base::JSONReader::ReadDict(*state->FindString("engine"), base::JSON_PARSE_RFC);
  CHECK(engine);
  for (const char* field : {"told", "made_here"}) {
    CHECK(engine->contains(field));
    engine->Set(field, base::DictValue()
                           .Set("devices", base::ListValue())
                           .Set("phrase", base::Value()));
  }
  state->Set("engine", base::WriteJsonWithOptions(*engine, kWhole).value());
  return base::WriteJsonWithOptions(*state, kWhole).value();
}

// Where the phrase and the devices came from, and what this device's user hasn't been told of.
TEST(CoreBridgeTest, SyncSessionSaysWhereThingsCameFrom) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  rust::Box<core::SyncSession> mac = core::sync_start_group("mac", "MacBook", "macos", kNow);
  EXPECT_TRUE(mac->phrase(kNow).key.empty());
  EXPECT_EQ(mac->phrase(kNow).came.at, -1);
  mac->recovery_start();
  mac->recovery_added(true, 204, rust::Vec<core::SyncHeader>(), {}, kNow);
  const std::string key(mac->phrase(kNow).key);
  EXPECT_FALSE(key.empty());
  EXPECT_EQ(mac->phrase(kNow).came.at, static_cast<int64_t>(kNow));

  rust::Box<core::SyncSession> laptop = LetIn(*mac, "laptop", kNow + 1);
  for (const core::SyncDevice& device : mac->devices(kNow + 2)) {
    if (!device.this_device) {
      EXPECT_EQ(device.added.by, core::SyncMaker::ThisDevice);
      EXPECT_EQ(device.added.at, static_cast<int64_t>(kNow + 1));
    }
  }
  // Made and let in here: nothing to tell, and telling changes nothing.
  const core::SyncNews news = mac->news(kNow + 2);
  EXPECT_TRUE(news.phrase.key.empty());
  EXPECT_TRUE(news.devices.empty());
  EXPECT_FALSE(mac->tell_phrase("another"));
  EXPECT_FALSE(mac->tell_devices(ToRustStrings({"nobody"})));

  // With none of that known here, both are news until the user is told, which is saved.
  const std::string saved = ToldNothing(std::string(mac->save()));
  rust::Box<core::SyncSession> other = core::sync_load(saved, mac->secrets());
  ASSERT_EQ(std::string(other->load_error()), "");
  const core::SyncNews due = other->news(kNow + 2);
  EXPECT_EQ(std::string(due.phrase.key), key);
  ASSERT_EQ(due.devices.size(), 1u);
  EXPECT_EQ(std::string(due.devices[0].id), "laptop");
  other->take_changed();
  EXPECT_FALSE(other->tell_phrase("another"));
  EXPECT_FALSE(other->take_changed());
  EXPECT_TRUE(other->tell_phrase(key));
  EXPECT_TRUE(other->tell_devices(ToRustStrings({"laptop"})));
  other = core::sync_load(other->save(), other->secrets());
  EXPECT_TRUE(other->news(kNow + 2).phrase.key.empty());
  EXPECT_TRUE(other->news(kNow + 2).devices.empty());

  // Removing a phrase by name: only that one.
  EXPECT_EQ(std::string(mac->recovery_remove("another", kNow + 3).method), "");
  EXPECT_FALSE(mac->phrase(kNow + 3).key.empty());
  EXPECT_EQ(std::string(mac->recovery_remove(key, kNow + 3).method), "DELETE");
  EXPECT_TRUE(mac->phrase(kNow + 3).key.empty());

  rust::Box<core::SyncSession> off =
      core::sync_join_typed("1234 5678", "https://sync.example/", "l", "L", "linux", kNow);
  EXPECT_TRUE(off->phrase(kNow).key.empty());
  EXPECT_TRUE(off->news(kNow).devices.empty());
  EXPECT_FALSE(off->tell_phrase(key));
}

// The browser lock's rule: its values, and which way it answers.
TEST(CoreBridgeTest, BrowserLock) {
  EXPECT_EQ(core::browser_lock_setting(0), 0);
  EXPECT_EQ(core::browser_lock_setting(99), core::browser_lock_offered());
  EXPECT_EQ(core::browser_lock_away_ms(0), -1);
  EXPECT_EQ(core::browser_lock_away_ms(2), 60'000);
  EXPECT_FALSE(core::browser_locked(2, true, true, -1));
  EXPECT_FALSE(core::browser_locked(2, true, true, 59'999));
  EXPECT_TRUE(core::browser_locked(2, true, true, 60'000));
  EXPECT_TRUE(core::browser_locked(2, true, false, -1));
  EXPECT_FALSE(core::browser_locked(2, false, false, -1));
}

TEST(CoreBridgeTest, SyncSessionStillLeavesOnceLoadedAgain) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  rust::Box<core::SyncSession> session = core::sync_start_group("laptop", "MacBook", "macos", kNow);
  EXPECT_FALSE(session->is_leaving());
  EXPECT_FALSE(core::sync_load(session->save(), session->secrets())->is_leaving());
  session->leave(kNow);
  EXPECT_TRUE(session->is_leaving());
  EXPECT_TRUE(core::sync_load(session->save(), session->secrets())->is_leaving());
}

TEST(CoreBridgeTest, SyncJoinFailsWhenTheSlotIsGone) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  const std::string kStore = "https://sync.example/";
  const rust::Vec<core::SyncHeader> no_headers;
  rust::Box<core::SyncSession> mac = core::sync_start_group("mac", "MacBook", "macos", kNow);
  const ShownCode shown = ShowCode(*mac, kStore, kNow);
  rust::Box<core::SyncSession> laptop =
      core::sync_join_typed(shown.code, kStore, "laptop", "ThinkPad", "linux", kNow);
  laptop->join_step(false, 0, no_headers, {}, kNow);
  laptop->join_step(true, 200, no_headers, Bytes(shown.offer), kNow);
  ASSERT_EQ(laptop->join_step(true, 204, no_headers, {}, kNow).kind, core::SyncJoinKind::Wait);
  ASSERT_EQ(laptop->join_step(false, 0, no_headers, {}, kNow).kind, core::SyncJoinKind::Send);
  // The Mac said no, or cancelled: its slot is gone.
  core::SyncJoinStep step =
      laptop->join_step(true, 404, no_headers, Bytes(std::string(R"({"error":"no_slot"})")), kNow);
  EXPECT_EQ(step.kind, core::SyncJoinKind::Failed);
  EXPECT_EQ(std::string(step.failure), "expired");
}

// A Mac of a group shows 8 digits; a laptop's user types them and the Mac lets it in, through
// BoringSSL's CPace, the slot's messages passed by hand between the two sessions.
TEST(CoreBridgeTest, SyncSessionLetsInADeviceThatTypedItsCode) {
  constexpr uint64_t kNow = 1'800'000'000'000;
  const std::string kStore = "https://sync.example/";
  const rust::Vec<core::SyncHeader> no_headers;
  const std::string done = "{}";
  const std::string no_slot = R"({"error":"no_slot"})";
  const std::string challenge =
      R"({"challenge":"BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBw",)"
      R"("difficulty":1,"expires":1})";
  rust::Box<core::SyncSession> mac = core::sync_start_group("mac", "MacBook", "macos", kNow);
  EXPECT_EQ(std::string(core::sync_join_typed("1234", kStore, "l", "L", "linux", kNow)
                            ->load_error()),
            "not_a_code");
  // Showing a code needs sync on.
  rust::Box<core::SyncSession> off = core::sync_join_typed("1234 5678", kStore, "l", "L", "linux",
                                                           kNow);
  EXPECT_FALSE(off->offer_start(kStore, kNow));
  EXPECT_EQ(std::string(off->offer_cancel(kNow).method), "");

  // The Mac finds a free slot, makes it with its CPace message and shows the code.
  ASSERT_TRUE(mac->offer_start(kStore, kNow));
  core::SyncJoinStep step = mac->offer_step(false, 0, no_headers, {}, kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Send);
  const std::string slot(step.request.path);
  step = mac->offer_step(true, 404, no_headers, Bytes(no_slot), kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Send);
  step = mac->offer_step(true, 200, no_headers, Bytes(challenge), kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Send);
  EXPECT_EQ(std::string(step.request.method), "PUT");
  const std::string offer(step.request.body.begin(), step.request.body.end());
  step = mac->offer_step(true, 201, no_headers, Bytes(done), kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Show);
  const std::string code(step.code);
  EXPECT_EQ(code.size(), 9u);
  EXPECT_EQ(code[4], ' ');

  // The laptop's user types it: it reads the slot and answers there.
  rust::Box<core::SyncSession> laptop =
      core::sync_join_typed(code, kStore, "laptop", "ThinkPad", "linux", kNow);
  ASSERT_EQ(std::string(laptop->load_error()), "");
  EXPECT_EQ(std::string(laptop->join_route()), kStore);
  step = laptop->join_step(false, 0, no_headers, {}, kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Send);
  EXPECT_EQ(std::string(step.request.path), slot);
  step = laptop->join_step(true, 200, no_headers, Bytes(offer), kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Send);
  const std::string typed(step.request.body.begin(), step.request.body.end());
  EXPECT_EQ(laptop->join_step(true, 204, no_headers, {}, kNow).kind, core::SyncJoinKind::Wait);

  // The Mac reads the answer and asks; on yes, the laptop's token, then the welcome.
  ASSERT_EQ(mac->offer_step(false, 0, no_headers, {}, kNow).kind, core::SyncJoinKind::Send);
  step = mac->offer_step(true, 200, no_headers, Bytes(typed), kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Ask);
  EXPECT_EQ(std::string(mac->offer_name()), "ThinkPad");
  EXPECT_EQ(std::string(mac->offer_platform()), "linux");
  mac->offer_approve();
  step = mac->offer_step(false, 0, no_headers, {}, kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Send);
  EXPECT_TRUE(std::string(step.request.path).ends_with("/tokens"));
  step = mac->offer_step(true, 200, no_headers, Bytes(done), kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Send);
  EXPECT_EQ(std::string(step.request.path), slot);
  const std::string welcome(step.request.body.begin(), step.request.body.end());
  // To save before the welcome goes out: quitting then doesn't lose the laptop.
  EXPECT_TRUE(mac->is_letting_in());
  EXPECT_EQ(mac->offer_step(true, 204, no_headers, {}, kNow).kind, core::SyncJoinKind::Joined);
  EXPECT_FALSE(mac->is_letting_in());

  // The laptop reads the welcome, clears the slot and is in the group.
  ASSERT_EQ(laptop->join_step(false, 0, no_headers, {}, kNow).kind, core::SyncJoinKind::Send);
  step = laptop->join_step(true, 200, no_headers, Bytes(welcome), kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Send);
  EXPECT_EQ(std::string(step.request.method), "DELETE");
  EXPECT_EQ(laptop->join_step(true, 204, no_headers, {}, kNow).kind, core::SyncJoinKind::Joined);
  // A device of the group now: itself among the devices, and saved with its secrets.
  rust::Vec<core::SyncDevice> devices = laptop->devices(kNow);
  ASSERT_EQ(devices.size(), 1u);
  EXPECT_EQ(std::string(devices[0].name), "ThinkPad");
  EXPECT_EQ(std::string(laptop->join_route()), kStore);
  EXPECT_EQ(laptop->secrets().token.size(), 32u);
  EXPECT_EQ(std::string(core::sync_load(laptop->save(), laptop->secrets())->load_error()), "");
  // Nothing more to join.
  EXPECT_EQ(laptop->join_step(false, 0, no_headers, {}, kNow).kind, core::SyncJoinKind::Failed);

  // A wrong code: the Mac can't open the hello, says so in the slot and stops.
  ASSERT_TRUE(mac->offer_start(kStore, kNow));
  mac->offer_step(false, 0, no_headers, {}, kNow);
  mac->offer_step(true, 404, no_headers, Bytes(no_slot), kNow);
  step = mac->offer_step(true, 200, no_headers, Bytes(challenge), kNow);
  const std::string offer2(step.request.body.begin(), step.request.body.end());
  step = mac->offer_step(true, 201, no_headers, Bytes(done), kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Show);
  std::string wrong(step.code);
  wrong.back() = wrong.back() == '0' ? '1' : '0';
  rust::Box<core::SyncSession> guess =
      core::sync_join_typed(wrong, kStore, "g", "Guess", "linux", kNow);
  guess->join_step(false, 0, no_headers, {}, kNow);
  step = guess->join_step(true, 200, no_headers, Bytes(offer2), kNow);
  const std::string guessed(step.request.body.begin(), step.request.body.end());
  mac->offer_step(false, 0, no_headers, {}, kNow);
  step = mac->offer_step(true, 200, no_headers, Bytes(guessed), kNow);
  ASSERT_EQ(step.kind, core::SyncJoinKind::Send);
  EXPECT_EQ(std::string(step.request.body.begin(), step.request.body.end()), "X");
  step = mac->offer_step(true, 204, no_headers, {}, kNow);
  EXPECT_EQ(step.kind, core::SyncJoinKind::Failed);
  EXPECT_EQ(std::string(step.failure), "wrong_code");

  // Cancelling a shown code clears its slot.
  ASSERT_TRUE(mac->offer_start(kStore, kNow));
  mac->offer_step(false, 0, no_headers, {}, kNow);
  mac->offer_step(true, 404, no_headers, Bytes(no_slot), kNow);
  mac->offer_step(true, 200, no_headers, Bytes(challenge), kNow);
  ASSERT_EQ(mac->offer_step(true, 201, no_headers, Bytes(done), kNow).kind,
            core::SyncJoinKind::Show);
  EXPECT_EQ(std::string(mac->offer_cancel(kNow).method), "DELETE");
  EXPECT_EQ(mac->offer_step(false, 0, no_headers, {}, kNow).kind, core::SyncJoinKind::Failed);
}

}  // namespace
}  // namespace lb
