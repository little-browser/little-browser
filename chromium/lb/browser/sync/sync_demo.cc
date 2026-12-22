// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_demo.h"

#include <algorithm>
#include <memory>
#include <string>
#include <vector>

#include "base/command_line.h"
#include "base/functional/bind.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/utf_string_conversions.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "base/task/cancelable_task_tracker.h"
#include "base/uuid.h"
#include "chrome/browser/bookmarks/bookmark_model_factory.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/autofill/personal_data_manager_factory.h"
#include "chrome/browser/content_settings/host_content_settings_map_factory.h"
#include "chrome/browser/history/history_service_factory.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_attributes_entry.h"
#include "chrome/browser/profiles/profile_attributes_storage.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/browser/search_engines/template_url_service_factory.h"
#include "chrome/app/chrome_command_ids.h"
#include "chrome/browser/ui/browser_commands.h"
#include "chrome/browser/ui/browser_tabstrip.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/tabs/tab_group_model.h"
#include "chrome/browser/ui/tabs/tab_enums.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "components/autofill/core/browser/data_manager/addresses/address_data_manager.h"
#include "components/autofill/core/browser/data_manager/personal_data_manager.h"
#include "components/autofill/core/browser/data_model/addresses/autofill_profile.h"
#include "components/autofill/core/common/autofill_prefs.h"
#include "components/history/core/browser/history_service.h"
#include "components/keyed_service/core/service_access_type.h"
#include "components/tab_groups/tab_group_visual_data.h"
#include "components/bookmarks/browser/bookmark_model.h"
#include "components/content_settings/core/browser/host_content_settings_map.h"
#include "components/content_settings/core/common/content_settings.h"
#include "components/prefs/pref_service.h"
#include "components/search_engines/template_url.h"
#include "components/search_engines/template_url_service.h"
#include "components/tabs/public/tab_group.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/web_contents.h"
#include "lb/browser/demo/demo_log.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/sync/profile_sync.h"
#include "lb/browser/sync/sent_tabs.h"
#include "lb/browser/sync/sync_data.h"
#include "lb/browser/sync/sync_profiles.h"
#include "lb/browser/sync/sync_service.h"
#include "lb/browser/ui/tabs/tab_custom_data.h"
#include "lb/browser/ui/views/peek/peek.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "url/gurl.h"

namespace lb {
namespace {

constexpr char kMode[] = "sync";
constexpr char kDemoUrl[] = "https://example.com/lb-sync-demo";

class SyncDemo : public SyncObserver {
 public:
  explicit SyncDemo(Profile* profile) : profile_(profile) {
    SyncService::Get().AddObserver(this);
    FailDemoAfter(kMode, base::Minutes(2));
    Step();
  }

  ~SyncDemo() override { SyncService::Get().RemoveObserver(this); }

 private:
  void OnSyncStateChanged() override { Step(); }

  void Step() {
    SyncService& sync = SyncService::Get();
    switch (sync.state()) {
      case SyncState::kLoading:
        return;
      case SyncState::kOff:
        sync.TurnOn("Sync demo");
        return;
      case SyncState::kRemoved:
        Finish(false, "this device was removed");
        return;
      case SyncState::kGroupGone:
        Finish(false, "the group is gone");
        return;
      case SyncState::kOn:
        break;
    }
    switch (sync.last_check()) {
      case SyncCheckNote::kUnreachable:
        Finish(false, "the store can't be reached");
        return;
      case SyncCheckNote::kFull:
        Finish(false, "the store has no room for the group");
        return;
      case SyncCheckNote::kNone:
        break;
    }
    if (!bookmarked_) {
      bookmarks::BookmarkModel* model = BookmarkModelFactory::GetForBrowserContext(profile_);
      if (!model || !model->loaded()) {
        return;
      }
      model->AddURL(model->bookmark_bar_node(), 0, u"Sync demo", GURL(kDemoUrl));
      bookmarked_ = true;
      return;
    }
    // Each finished check notifies once.
    if (++checks_ < 2) {
      return;
    }
    sync.RecordsJson("bookmark", base::BindOnce(&SyncDemo::OnRecords, weak_.GetWeakPtr()));
  }

  void OnRecords(std::string json) {
    if (json.find(kDemoUrl) == std::string::npos) {
      // Not exported yet: wait for the next check.
      checks_ = 1;
      return;
    }
    SyncService::Get().Devices(base::BindOnce(&SyncDemo::OnDevices, weak_.GetWeakPtr()));
  }

  void OnDevices(std::vector<SyncDeviceInfo> devices) {
    const bool pass = devices.size() == 1 && devices[0].this_device;
    Finish(pass, pass ? "bookmark synced; 1 device" : "unexpected device list");
  }

  void Finish(bool pass, const std::string& detail) {
    if (done_) {
      return;
    }
    done_ = true;
    ReportDemo(kMode, pass, detail);
  }

  const raw_ptr<Profile> profile_;
  bool bookmarked_ = false;
  bool done_ = false;
  int checks_ = 0;
  base::WeakPtrFactory<SyncDemo> weak_{this};
};

constexpr char kPinsMode[] = "sync-pins";

class PinnedSyncDemo {
 public:
  explicit PinnedSyncDemo(BrowserWindowInterface* browser) : browser_(browser) {
    const base::CommandLine& command_line = *base::CommandLine::ForCurrentProcess();
    space_ = command_line.GetSwitchValueASCII(kSyncDemoSpaceSwitch);
    pin_ = GURL(command_line.GetSwitchValueASCII(kSyncDemoPinSwitch));
    expect_ = GURL(command_line.GetSwitchValueASCII(kSyncDemoExpectSwitch));
    FailDemoAfter(kPinsMode, base::Minutes(2));
    timer_.Start(FROM_HERE, base::Milliseconds(500),
                 base::BindRepeating(&PinnedSyncDemo::Step, base::Unretained(this)));
  }

 private:
  // The window's pinned tabs' links.
  std::vector<GURL> PinnedLinks() {
    TabStripModel* model = browser_->GetTabStripModel();
    std::vector<GURL> links;
    for (int i = 0; i < model->IndexOfFirstNonPinnedTab(); ++i) {
      tabs::TabInterface* tab = model->GetTabAtIndex(i);
      const GURL pinned = GetTabCustom(tab).pinned_url;
      links.push_back(pinned.is_valid() ? pinned : tab->GetContents()->GetVisibleURL());
    }
    return links;
  }

  void Step() {
    SidebarController* sidebar = SidebarController::FromBrowser(browser_);
    if (!sidebar || SyncService::Get().state() != SyncState::kOn) {
      return;
    }
    if (sidebar->GetActiveSpaceId() != space_) {
      const std::vector<Space> spaces = sidebar->GetSpaces();
      for (size_t i = 0; i < spaces.size(); ++i) {
        if (spaces[i].id == space_) {
          sidebar->SwitchTo(i);
        }
      }
      return;  // until space sync brings it
    }
    std::vector<GURL> links = PinnedLinks();
    if (!pinned_) {
      pinned_ = true;
      if (!std::ranges::contains(links, pin_)) {
        TabStripModel* model = browser_->GetTabStripModel();
        chrome::AddTabAt(browser_, pin_, -1, /*foreground=*/false);
        model->SetTabPinned(model->count() - 1, true);
      }
      return;
    }
    if (!std::ranges::contains(links, expect_)) {
      return;
    }
    timer_.Stop();
    std::string list;
    for (const GURL& link : links) {
      list += (list.empty() ? "" : ", ") + link.spec();
    }
    ReportDemo(kPinsMode, true, "pinned tabs here: " + list);
  }

  const raw_ptr<BrowserWindowInterface> browser_;
  std::string space_;
  GURL pin_;
  GURL expect_;
  bool pinned_ = false;
  base::RepeatingTimer timer_;
};

constexpr char kProfilesMode[] = "sync-profiles";

class ProfileSyncDemo {
 public:
  ProfileSyncDemo() {
    const base::CommandLine& command_line = *base::CommandLine::ForCurrentProcess();
    make_ = base::UTF8ToUTF16(command_line.GetSwitchValueASCII(kSyncDemoProfileSwitch));
    expect_ = base::UTF8ToUTF16(command_line.GetSwitchValueASCII(kSyncDemoExpectSwitch));
    FailDemoAfter(kProfilesMode, base::Minutes(2));
    timer_.Start(FROM_HERE, base::Milliseconds(500),
                 base::BindRepeating(&ProfileSyncDemo::Step, base::Unretained(this)));
  }

 private:
  std::vector<ProfileAttributesEntry*> Entries() {
    std::vector<ProfileAttributesEntry*> entries;
    for (ProfileAttributesEntry* entry : g_browser_process->profile_manager()
                                             ->GetProfileAttributesStorage()
                                             .GetAllProfilesAttributes()) {
      if (!entry->IsOmitted()) {
        entries.push_back(entry);
      }
    }
    std::ranges::sort(entries, {}, [](const ProfileAttributesEntry* entry) {
      return SyncedProfileName(*entry);
    });
    return entries;
  }

  bool Has(const std::u16string& name) {
    return std::ranges::any_of(Entries(), [&](const ProfileAttributesEntry* entry) {
      return SyncedProfileName(*entry) == name;
    });
  }

  void Step() {
    if (!SyncService::Get().ready()) {
      return;
    }
    // The other device's profile comes at a check: ask for one every few seconds, as the device
    // that sent its profile up first would otherwise see the other's only at its next check.
    if (++steps_ % 10 == 0) {
      SyncService::Get().CheckNow();
    }
    if (!made_) {
      made_ = true;
      if (!make_.empty() && !Has(make_)) {
        ProfileManager* manager = g_browser_process->profile_manager();
        ProfileManager::CreateMultiProfileAsync(
            make_, manager->GetProfileAttributesStorage().ChooseAvatarIconIndexForNewProfile(),
            /*is_hidden=*/false, base::DoNothing());
      }
      return;
    }
    if (!Has(expect_)) {
      return;
    }
    timer_.Stop();
    PrefService& local_state = *g_browser_process->local_state();
    const std::vector<Space> spaces = ReadSpaces(local_state, std::string());
    std::string list;
    for (const ProfileAttributesEntry* entry : Entries()) {
      const std::string dir = entry->GetPath().BaseName().AsUTF8Unsafe();
      std::string names;
      for (const Space& space : spaces) {
        if (space.profile == dir) {
          names += (names.empty() ? "" : ", ") + space.name;
        }
      }
      list += (list.empty() ? "" : "; ") + base::UTF16ToUTF8(SyncedProfileName(*entry)) + " " +
              SyncProfileId(local_state, dir) + " (spaces: " + names + ")";
    }
    // The other device's profile was made here by sync and set up there: sync answers its
    // first-run questions (everything syncs by default). This device's own profile is asked.
    bool answered = false;
    bool own_asked = true;
    for (const ProfileAttributesEntry* entry : Entries()) {
      const std::string dir = entry->GetPath().BaseName().AsUTF8Unsafe();
      if (SyncedProfileName(*entry) == expect_) {
        answered = ProfileMadeBySync(local_state, dir) &&
                   SyncAnswersSearchChoice(local_state, dir) &&
                   SyncAnswersPasswordManagerChoice(local_state, dir);
      } else if (SyncedProfileName(*entry) == make_) {
        own_asked = !ProfileMadeBySync(local_state, dir);
      }
    }
    list += answered ? " sync_answers_its_questions=1" : " sync_answers_its_questions=0";
    list += own_asked ? " own_profile_asked=1" : " own_profile_asked=0";
    ReportDemo(kProfilesMode, answered && own_asked, "profiles here: " + list);
  }

  std::u16string make_;
  std::u16string expect_;
  bool made_ = false;
  int steps_ = 0;
  base::RepeatingTimer timer_;
};

constexpr char kSettingsMode[] = "sync-settings";

class SettingsSyncDemo {
 public:
  explicit SettingsSyncDemo(Profile* profile) : profile_(profile) {
    const base::CommandLine& command_line = *base::CommandLine::ForCurrentProcess();
    site_ = GURL(command_line.GetSwitchValueASCII(kSyncDemoAdsSiteSwitch));
    expect_ = GURL(command_line.GetSwitchValueASCII(kSyncDemoExpectSwitch));
    search_ = base::UTF8ToUTF16(command_line.GetSwitchValueASCII(kSyncDemoSearchSwitch));
    expect_search_ =
        base::UTF8ToUTF16(command_line.GetSwitchValueASCII(kSyncDemoExpectSearchSwitch));
    FailDemoAfter(kSettingsMode, base::Minutes(4));  // the other's change comes at a check
    timer_.Start(FROM_HERE, base::Milliseconds(500),
                 base::BindRepeating(&SettingsSyncDemo::Step, base::Unretained(this)));
  }

 private:
  HostContentSettingsMap* map() { return HostContentSettingsMapFactory::GetForProfile(profile_); }
  TemplateURLService* templates() { return TemplateURLServiceFactory::GetForProfile(profile_); }

  bool AdsAllowed(const GURL& url) {
    return map()->GetContentSetting(url, GURL(), ContentSettingsType::ADS) ==
           CONTENT_SETTING_ALLOW;
  }

  std::u16string DefaultKeyword() {
    const TemplateURL* engine = templates()->GetDefaultSearchProvider();
    return engine ? engine->keyword() : std::u16string();
  }

  void Step() {
    if (!SyncService::Get().ready() || !templates()->loaded()) {
      return;
    }
    if (!made_) {
      made_ = true;
      if (site_.is_valid()) {
        map()->SetContentSettingDefaultScope(site_, GURL(), ContentSettingsType::ADS,
                                             CONTENT_SETTING_ALLOW);
      }
      if (!search_.empty()) {
        TemplateURL* engine = templates()->GetTemplateURLForKeyword(search_);
        if (!engine) {
          // One the user adds: the other device has none like it, and adds it from the record.
          TemplateURLData data;
          data.SetShortName(search_);
          data.SetKeyword(search_);
          data.SetURL("https://" + base::UTF16ToUTF8(search_) + "/search?q={searchTerms}");
          engine = templates()->Add(std::make_unique<TemplateURL>(data));
        }
        if (engine != templates()->GetDefaultSearchProvider()) {
          if (!engine || !templates()->CanMakeDefault(engine)) {
            timer_.Stop();
            ReportDemo(kSettingsMode, false,
                       "can't make " + base::UTF16ToUTF8(search_) + " default");
            return;
          }
          templates()->SetUserSelectedDefaultSearchProvider(engine);
        }
        SetAutoArchive(*g_browser_process->local_state(), AutoArchive::kMonth);
      }
      return;
    }
    const AutoArchive archive = GetAutoArchive(*g_browser_process->local_state());
    if (!AdsAllowed(expect_) || (!expect_search_.empty() && (DefaultKeyword() != expect_search_ ||
                                                             archive != AutoArchive::kMonth))) {
      return;
    }
    timer_.Stop();
    std::string sites;
    for (const ContentSettingPatternSource& entry :
         map()->GetSettingsForOneType(ContentSettingsType::ADS)) {
      if (entry.source == content_settings::ProviderType::kPrefProvider &&
          entry.GetContentSetting() == CONTENT_SETTING_ALLOW) {
        sites += (sites.empty() ? "" : ", ") + entry.primary_pattern.ToString();
      }
    }
    ReportDemo(kSettingsMode, true,
               "search " + base::UTF16ToUTF8(DefaultKeyword()) + "; ads allowed on " + sites +
                   "; auto-archive " + base::NumberToString(static_cast<int>(archive)));
  }

  const raw_ptr<Profile> profile_;
  GURL site_;
  GURL expect_;
  std::u16string search_;
  std::u16string expect_search_;
  bool made_ = false;
  base::RepeatingTimer timer_;
};

constexpr char kTabsMode[] = "sync-tabs";

class TabsSyncDemo {
 public:
  explicit TabsSyncDemo(BrowserWindowInterface* browser) : browser_(browser) {
    const base::CommandLine& command_line = *base::CommandLine::ForCurrentProcess();
    space_ = command_line.GetSwitchValueASCII(kSyncDemoSpaceSwitch);
    tab_ = GURL(command_line.GetSwitchValueASCII(kSyncDemoTabSwitch));
    expect_ = GURL(command_line.GetSwitchValueASCII(kSyncDemoExpectSwitch));
    close_ = command_line.HasSwitch(kSyncDemoCloseSwitch);
    FailDemoAfter(kTabsMode, base::Minutes(4));
    timer_.Start(FROM_HERE, base::Milliseconds(500),
                 base::BindRepeating(&TabsSyncDemo::Step, base::Unretained(this)));
  }

 private:
  // The window's today tabs' addresses.
  std::vector<GURL> TodayLinks() {
    TabStripModel* model = browser_->GetTabStripModel();
    std::vector<GURL> links;
    for (int i = model->IndexOfFirstNonPinnedTab(); i < model->count(); ++i) {
      links.push_back(model->GetTabAtIndex(i)->GetContents()->GetVisibleURL());
    }
    return links;
  }

  std::string List() {
    std::string list;
    for (const GURL& link : TodayLinks()) {
      list += (list.empty() ? "" : ", ") + link.spec();
    }
    return list;
  }

  void Step() {
    SidebarController* sidebar = SidebarController::FromBrowser(browser_);
    if (!sidebar || !SyncService::Get().ready()) {
      return;
    }
    if (sidebar->GetActiveSpaceId() != space_) {
      const std::vector<Space> spaces = sidebar->GetSpaces();
      for (size_t i = 0; i < spaces.size(); ++i) {
        if (spaces[i].id == space_) {
          sidebar->SwitchTo(i);
        }
      }
      return;  // until space sync brings it
    }
    // The other device's changes come at a check: ask for one every few seconds.
    if (++steps_ % 10 == 0) {
      SyncService::Get().CheckNow();
    }
    if (done_) {
      return;  // still checking, so what this device did goes up
    }
    if (!opened_) {
      opened_ = true;
      chrome::AddTabAt(browser_, tab_, -1, /*foreground=*/false);
      return;
    }
    const std::vector<GURL> links = TodayLinks();
    // Its own tab's absence only counts once it was here: never seeing it isn't sync closing it.
    seen_own_ = seen_own_ || std::ranges::contains(links, tab_);
    if (!seen_) {
      seen_ = std::ranges::contains(links, expect_);
      if (seen_ && close_) {
        // Closing the other device's tab here closes it there.
        TabStripModel* model = browser_->GetTabStripModel();
        const std::string here = List();
        for (int i = model->IndexOfFirstNonPinnedTab(); i < model->count(); ++i) {
          if (model->GetTabAtIndex(i)->GetContents()->GetVisibleURL() == expect_) {
            model->CloseWebContentsAt(i, TabCloseTypes::CLOSE_USER_GESTURE);
            break;
          }
        }
        done_ = true;
        ReportDemo(kTabsMode, true, "today tabs here: " + here + "; closed " + expect_.spec());
      }
      return;
    }
    if (!close_ && seen_own_ && !std::ranges::contains(links, tab_)) {
      done_ = true;
      ReportDemo(kTabsMode, true,
                 "today tabs here: " + List() + "; the other device closed " + tab_.spec());
    }
  }

  const raw_ptr<BrowserWindowInterface> browser_;
  std::string space_;
  GURL tab_;
  GURL expect_;
  bool close_ = false;
  bool opened_ = false;
  bool seen_ = false;
  bool seen_own_ = false;
  bool done_ = false;
  int steps_ = 0;
  base::RepeatingTimer timer_;
};

constexpr char kSendMode[] = "sync-send";

class SendSyncDemo {
 public:
  explicit SendSyncDemo(BrowserWindowInterface* browser) : browser_(browser) {
    const base::CommandLine& command_line = *base::CommandLine::ForCurrentProcess();
    space_ = command_line.GetSwitchValueASCII(kSyncDemoSpaceSwitch);
    send_ = GURL(command_line.GetSwitchValueASCII(kSyncDemoTabSwitch));
    expect_ = GURL(command_line.GetSwitchValueASCII(kSyncDemoExpectSwitch));
    FailDemoAfter(kSendMode, base::Minutes(4));
    timer_.Start(FROM_HERE, base::Milliseconds(500),
                 base::BindRepeating(&SendSyncDemo::Step, base::Unretained(this)));
  }

 private:
  void Step() {
    SidebarController* sidebar = SidebarController::FromBrowser(browser_);
    if (!sidebar || !SyncService::Get().ready()) {
      return;
    }
    // While the space is parked (below), the window stays on the other one until the notice's
    // click brings the space back.
    if (sidebar->GetActiveSpaceId() != space_ && !away_) {
      const std::vector<Space> spaces = sidebar->GetSpaces();
      for (size_t i = 0; i < spaces.size(); ++i) {
        if (spaces[i].id == space_) {
          sidebar->SwitchTo(i);
        }
      }
      return;  // until space sync brings it
    }
    if (++steps_ % 10 == 0) {
      SyncService::Get().CheckNow();
    }
    if (done_) {
      return;  // still checking, so what this device did goes up
    }
    TabStripModel* model = browser_->GetTabStripModel();
    const std::vector<SendTarget> targets = SendTargets();
    if (!sent_ && !targets.empty()) {
      if (!opened_) {
        opened_ = true;
        chrome::AddTabAt(browser_, send_, -1, /*foreground=*/true);
        return;
      }
      tabs::TabInterface* active = model->GetActiveTab();
      if (!active || active->GetContents()->GetLastCommittedURL() != send_) {
        return;  // until it loaded
      }
      // As the tab menu's Send to ‹device› does.
      SendTabToDevice(active, targets.front().id);
      sent_ = true;
      LOG(WARNING) << "lb demo " << kSendMode << ": sent " << send_ << " to "
                   << targets.front().name;
      SyncService::Get().CheckNow();
      Park(sidebar);
      return;
    }
    // The other device's page: its notice, whose click brings up a tab showing it (bringing the
    // parked space back first).
    if (const std::optional<std::u16string> notice = BackgroundTabNoticeForTesting(browser_);
        notice && notice->starts_with(u"From ") && !clicked_) {
      notice_ = *notice;
      clicked_ = ClickBackgroundTabNoticeForTesting(browser_);
      away_ = false;
      return;
    }
    tabs::TabInterface* active = model->GetActiveTab();
    if (clicked_ && sent_ && active && active->GetContents()->GetVisibleURL() == expect_) {
      done_ = true;
      ReportDemo(kSendMode, true,
                 "sent " + send_.spec() + "; \"" + base::UTF16ToUTF8(notice_) + "\" showed " +
                     expect_.spec() +
                     (came_while_parked_ ? ", which came while its space was parked"
                                         : ", which came before its space was parked"));
    }
  }

  // Shows another space of the profile (a new one if there is none), so this window keeps space_
  // parked: the other device's page, coming now, must still be in it when it shows again.
  void Park(SidebarController* sidebar) {
    const std::vector<Space> spaces = sidebar->GetSpaces();
    const std::string profile = sidebar->GetProfileBaseName();
    TabStripModel* model = browser_->GetTabStripModel();
    came_while_parked_ = true;
    for (int i = model->IndexOfFirstNonPinnedTab(); i < model->count(); ++i) {
      if (model->GetTabAtIndex(i)->GetContents()->GetVisibleURL() == expect_) {
        came_while_parked_ = false;  // here already
      }
    }
    away_ = true;
    for (size_t i = 0; i < spaces.size(); ++i) {
      if (spaces[i].id != space_ && spaces[i].profile == profile) {
        sidebar->SwitchTo(i);
        return;
      }
    }
    sidebar->CreateSpace("Send demo", SpaceIcons().front(), FirstSpaceHue(), profile, u"");
  }

  const raw_ptr<BrowserWindowInterface> browser_;
  std::string space_;
  GURL send_;
  GURL expect_;
  std::u16string notice_;
  bool opened_ = false;
  bool sent_ = false;
  // Space_ is parked here, waiting for the other device's page (Park).
  bool away_ = false;
  bool came_while_parked_ = false;
  bool clicked_ = false;
  bool done_ = false;
  int steps_ = 0;
  base::RepeatingTimer timer_;
};

constexpr char kKindsMode[] = "sync-kinds";

class KindsSyncDemo {
 public:
  explicit KindsSyncDemo(BrowserWindowInterface* browser) : browser_(browser) {
    const base::CommandLine& command_line = *base::CommandLine::ForCurrentProcess();
    space_ = command_line.GetSwitchValueASCII(kSyncDemoSpaceSwitch);
    name_ = base::UTF8ToUTF16(command_line.GetSwitchValueASCII(kSyncDemoNameSwitch));
    expect_name_ = base::UTF8ToUTF16(command_line.GetSwitchValueASCII(kSyncDemoExpectNameSwitch));
    visit_ = GURL(command_line.GetSwitchValueASCII(kSyncDemoTabSwitch));
    expect_visit_ = GURL(command_line.GetSwitchValueASCII(kSyncDemoExpectSwitch));
    group_ = base::UTF8ToUTF16(command_line.GetSwitchValueASCII(kSyncDemoGroupSwitch));
    expect_group_ = base::UTF8ToUTF16(command_line.GetSwitchValueASCII(kSyncDemoExpectGroupSwitch));
    FailDemoAfter(kKindsMode, base::Minutes(4));  // the other's records come at a check
    timer_.Start(FROM_HERE, base::Milliseconds(500),
                 base::BindRepeating(&KindsSyncDemo::Step, base::Unretained(this)));
  }

 private:
  Profile* profile() { return browser_->GetProfile(); }
  autofill::AddressDataManager& addresses() {
    return autofill::PersonalDataManagerFactory::GetForBrowserContext(profile())
        ->address_data_manager();
  }
  history::HistoryService* history() {
    return HistoryServiceFactory::GetForProfile(profile(), ServiceAccessType::EXPLICIT_ACCESS);
  }

  bool HasAddress(const std::u16string& name) {
    return std::ranges::any_of(addresses().GetProfiles(), [&](const autofill::AutofillProfile* a) {
      return a->GetRawInfo(autofill::NAME_FIRST) == name;
    });
  }

  static std::u16string ArchivedTitle(const std::u16string& name) { return u"Archived by " + name; }

  bool Archived(const std::u16string& name) {
    return std::ranges::any_of(
        ReadArchive(*g_browser_process->local_state(), base::Time::Now()),
        [&](const ArchivedTab& tab) { return tab.title == ArchivedTitle(name); });
  }

  bool HasGroup(const std::u16string& title) {
    TabStripModel* model = browser_->GetTabStripModel();
    for (const tab_groups::TabGroupId& id : model->group_model()->ListTabGroups()) {
      if (model->group_model()->GetTabGroup(id)->visual_data()->title() == title) {
        return true;
      }
    }
    return false;
  }

  void Step() {
    SidebarController* sidebar = SidebarController::FromBrowser(browser_);
    if (!sidebar || !SyncService::Get().ready() || !addresses().has_initial_load_finished()) {
      return;
    }
    if (sidebar->GetActiveSpaceId() != space_) {
      const std::vector<Space> spaces = sidebar->GetSpaces();
      for (size_t i = 0; i < spaces.size(); ++i) {
        if (spaces[i].id == space_) {
          sidebar->SwitchTo(i);
        }
      }
      return;  // until space sync brings it
    }
    if (!made_) {
      made_ = true;
      PrefService& local_state = *g_browser_process->local_state();
      SetSyncsData(local_state, SyncData::kAddresses, true);
      SetSyncsData(local_state, SyncData::kHistory, true);
      // Addresses sync while the profile saves and fills them, off in Little Browser by default.
      profile()->GetPrefs()->SetBoolean(autofill::prefs::kAutofillProfileEnabled, true);
      if (!HasAddress(name_)) {
        autofill::AutofillProfile address(base::Uuid::GenerateRandomV4().AsLowercaseString(),
                                          autofill::AutofillProfile::RecordType::kLocalOrSyncable,
                                          autofill::AddressCountryCode("DE"));
        address.SetRawInfoWithVerificationStatus(autofill::NAME_FIRST, name_,
                                                 autofill::VerificationStatus::kUserVerified);
        address.SetRawInfoWithVerificationStatus(autofill::ADDRESS_HOME_CITY, u"Berlin",
                                                 autofill::VerificationStatus::kUserVerified);
        address.FinalizeAfterImport();
        addresses().AddProfile(address);
      }
      history()->AddPage(visit_, base::Time::Now(), history::SOURCE_BROWSED);
      if (!HasGroup(group_)) {
        TabStripModel* model = browser_->GetTabStripModel();
        chrome::AddTabAt(browser_, visit_, -1, /*foreground=*/false);
        const tab_groups::TabGroupId group = model->AddToNewGroup({model->count() - 1});
        model->ChangeTabGroupVisuals(
            group, tab_groups::TabGroupVisualData(
                       group_, model->group_model()->GetTabGroup(group)->visual_data()->color()));
      }
      if (!Archived(name_)) {
        ArchivedTab tab;
        tab.id = base::Uuid::GenerateRandomV4().AsLowercaseString();
        tab.url = visit_;
        tab.title = ArchivedTitle(name_);
        tab.space = space_;
        tab.archived = base::Time::Now();
        AddToArchive(*g_browser_process->local_state(), {tab}, base::Time::Now());
      }
      return;
    }
    if (querying_) {
      return;
    }
    querying_ = true;
    history()->QueryURL(expect_visit_,
                        base::BindOnce(&KindsSyncDemo::Visited, base::Unretained(this)),
                        &tracker_);
  }

  void Visited(history::QueryURLResult result) {
    querying_ = false;
    const bool address = HasAddress(expect_name_);
    const bool group = HasGroup(expect_group_);
    const bool archived = Archived(expect_name_);
    if (!result.success || !address || !group || !archived) {
      VLOG(1) << "sync-kinds: visit " << result.success << " address " << address << " group "
              << group << " archived " << archived;
      return;
    }
    timer_.Stop();
    std::string names;
    for (const autofill::AutofillProfile* a : addresses().GetProfiles()) {
      names += (names.empty() ? "" : ", ") + base::UTF16ToUTF8(a->GetRawInfo(autofill::NAME_FIRST));
    }
    std::string groups;
    TabStripModel* model = browser_->GetTabStripModel();
    for (const tab_groups::TabGroupId& id : model->group_model()->ListTabGroups()) {
      groups += (groups.empty() ? "" : ", ") +
                base::UTF16ToUTF8(model->group_model()->GetTabGroup(id)->visual_data()->title());
    }
    std::string archive;
    for (const ArchivedTab& tab :
         ReadArchive(*g_browser_process->local_state(), base::Time::Now())) {
      archive += (archive.empty() ? "" : ", ") + base::UTF16ToUTF8(tab.title);
    }
    ReportDemo(kKindsMode, true,
               "addresses " + names + "; visited " + result.row.url().spec() + "; today groups " +
                   groups + "; archived " + archive);
  }

  const raw_ptr<BrowserWindowInterface> browser_;
  std::string space_;
  std::u16string name_;
  std::u16string expect_name_;
  GURL visit_;
  GURL expect_visit_;
  std::u16string group_;
  std::u16string expect_group_;
  bool made_ = false;
  bool querying_ = false;
  base::CancelableTaskTracker tracker_;
  base::RepeatingTimer timer_;
};

}  // namespace

void RunSyncDemo(Profile* profile) {
  // Runs once per launch, for as long as the browser does.
  new SyncDemo(profile);
}

void RunPinnedSyncDemo(BrowserWindowInterface* browser) {
  new PinnedSyncDemo(browser);
}

void RunProfileSyncDemo() {
  static bool running = false;  // once per launch, whichever window asks
  if (!running) {
    running = true;
    new ProfileSyncDemo();
  }
}

void RunTabsSyncDemo(BrowserWindowInterface* browser) {
  new TabsSyncDemo(browser);
}

void RunSendSyncDemo(BrowserWindowInterface* browser) {
  new SendSyncDemo(browser);
}

void RunKindsSyncDemo(BrowserWindowInterface* browser) {
  new KindsSyncDemo(browser);
}

void RunSettingsSyncDemo(Profile* profile) {
  new SettingsSyncDemo(profile);
}

}  // namespace lb
