// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/sidebar/sidebar_controller.h"

#include "build/build_config.h"

#include <algorithm>
#include <array>
#include <map>
#include <optional>
#include <set>
#include <utility>
#include <vector>

#include "base/auto_reset.h"
#include "base/command_line.h"
#include "base/containers/span.h"
#include "base/functional/bind.h"
#include "base/location.h"
#include "base/logging.h"
#include "base/no_destructor.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/single_thread_task_runner.h"
#include "base/time/time.h"
#include "base/token.h"
#include "base/uuid.h"
#include "base/values.h"
#include "chrome/app/chrome_command_ids.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/lifetime/browser_shutdown.h"
#include "chrome/browser/prefs/incognito_mode_prefs.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_attributes_entry.h"
#include "chrome/browser/profiles/profile_attributes_storage.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/browser/sessions/session_restore.h"
#include "chrome/browser/sessions/session_service.h"
#include "chrome/browser/sessions/session_service_factory.h"
#include "chrome/browser/tab_group_sync/tab_group_sync_service_factory.h"
#include "chrome/browser/ui/browser_commands.h"
#include "chrome/browser/ui/browser_tabrestore.h"
#include "chrome/browser/ui/browser_tabstrip.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface_iterator.h"
#include "chrome/browser/ui/browser_window/public/create_browser_window.h"
#include "chrome/browser/ui/tabs/saved_tab_groups/saved_tab_group_pref_names.h"
#include "chrome/browser/ui/tabs/saved_tab_groups/saved_tab_group_utils.h"
#include "chrome/browser/ui/tabs/split_tab_metrics.h"
#include "chrome/browser/ui/tabs/tab_enums.h"
#include "chrome/browser/ui/tabs/tab_group_model.h"
#include "chrome/browser/ui/tabs/tab_model.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/tabs/vertical_tab_strip_state.h"
#include "chrome/browser/ui/tabs/vertical_tab_strip_state_controller.h"
#include "chrome/browser/ui/toolbar/toolbar_actions_model.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "chrome/browser/ui/views/frame/browser_widget.h"
#include "chrome/browser/ui/views/tabs/common/tab_collection_node.h"
#include "chrome/browser/ui/views/tabs/common/tab_view.h"
#include "chrome/browser/ui/views/tabs/dragging/tab_drag_controller.h"
#include "chrome/browser/ui/views/tabs/tab/tab_close_button.h"
#include "chrome/common/chrome_constants.h"
#include "chrome/common/pref_names.h"
#include "chrome/common/webui_url_constants.h"
#include "components/policy/core/common/policy_pref_names.h"
#include "components/pref_registry/pref_registry_syncable.h"
#include "components/prefs/pref_registry_simple.h"
#include "components/prefs/pref_service.h"
#include "components/prefs/scoped_user_pref_update.h"
#include "components/saved_tab_groups/public/saved_tab_group.h"
#include "components/saved_tab_groups/public/tab_group_sync_service.h"
#include "components/saved_tab_groups/public/types.h"
#include "components/sessions/core/serialized_navigation_entry.h"
#include "components/sessions/core/serialized_user_agent_override.h"
#include "components/split_tabs/split_tab_id.h"
#include "components/split_tabs/split_tab_visual_data.h"
#include "components/tab_groups/tab_group_color.h"
#include "components/tab_groups/tab_group_id.h"
#include "components/tab_groups/tab_group_visual_data.h"
#include "components/tabs/public/split_tab_collection.h"
#include "components/tabs/public/split_tab_data.h"
#include "components/tabs/public/tab_group.h"
#include "components/tabs/public/tab_group_tab_collection.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/web_contents.h"
#include "content/public/common/referrer.h"
#include "lb/browser/adblock/ad_blocker.h"
#include "lb/browser/adblock/ad_blocker_demo.h"
#include "lb/browser/adblock/element_hiding_demo.h"
#include "lb/browser/command_bar/command_matching.h"
#include "lb/browser/command_bar/new_tab_rules.h"
#include "lb/browser/demo/demo_report.h"
#include "lb/browser/extensions/extension_icons.h"
#include "lb/browser/extensions/extensions_demo.h"
#include "lb/browser/importer/import_demo.h"
#include "lb/browser/media/widevine_demo.h"
#include "lb/browser/peek/peek_demo.h"
#include "lb/browser/privacy/tracking_params_demo.h"
#include "lb/browser/settings/settings_demo.h"
#include "lb/browser/spaces/archive_rules.h"
#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/spaces/space_keys.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/spaces/spaces_menu.h"
#include "lb/browser/sync/extension_sync.h"
#include "lb/browser/sync/pinned_records.h"
#include "lb/browser/sync/sync_demo.h"
#include "lb/browser/sync/sync_service.h"
#include "lb/browser/tabs/tab_names.h"
#include "lb/browser/tabs/window_save.h"
#include "lb/browser/ui/lb_command_ids.h"
#include "lb/browser/ui/tabs/pinned_tab_sleep.h"
#include "lb/browser/ui/tabs/tab_custom_data.h"
#include "lb/browser/ui/views/archive/archived_tabs_dialog.h"
#include "lb/browser/ui/views/importer/import_dialog.h"
#include "lb/browser/ui/views/little_window/little_window.h"
#if BUILDFLAG(IS_LINUX)
#include "lb/browser/lifetime/quit_warning.h"
#include "lb/browser/ui/views/lifetime/quit_dialog.h"
#endif
#include "lb/browser/ui/views/little_window/little_window_menu.h"
#include "lb/browser/ui/views/lock/lock_choice_dialog.h"
#include "lb/browser/ui/views/lock/lock_screen.h"
#include "lb/browser/ui/views/media/auto_pip_choice_dialog.h"
#include "lb/browser/ui/views/media/auto_pip_demo.h"
#include "lb/browser/ui/views/media/parked_pip.h"
#include "lb/browser/ui/views/password/password_manager_choice_dialog.h"
#include "lb/browser/ui/views/peek/peek.h"
#include "lb/browser/ui/views/profiles/space_avatar.h"
#include "lb/browser/ui/views/profiles/space_avatar_demo.h"
#include "lb/browser/ui/views/search/search_choice_dialog.h"
#include "lb/browser/ui/views/sidebar/group_keys.h"
#include "lb/browser/ui/views/sidebar/new_space_dialog.h"
#include "lb/browser/ui/views/sidebar/pinned_groups_demo.h"
#include "lb/browser/ui/views/sidebar/sidebar_edits_demo.h"
#include "lb/browser/ui/views/sidebar/sidebar_footer_view.h"
#if BUILDFLAG(IS_MAC)
#include "lb/browser/ui/views/sidebar/spaces_menu_mac.h"
#endif
#include "lb/browser/ui/views/sidebar/sidebar_header_view.h"
#include "lb/browser/ui/views/sidebar/tab_search_demo.h"
#include "lb/browser/ui/views/sync/sync_dialog.h"
#include "lb/browser/ui/views/sync/sync_notice_dialog.h"
#include "lb/browser/ui/webui/spaces_settings_handler.h"
#include "third_party/skia/include/core/SkColor.h"
#include "ui/base/accelerators/accelerator.h"
#include "ui/base/accelerators/accelerator_manager.h"
#include "ui/base/base_window.h"
#include "ui/base/models/list_selection_model.h"
#include "ui/base/page_transition_types.h"
#include "ui/events/event.h"
#include "ui/events/event_utils.h"
#include "ui/gfx/geometry/point.h"
#include "ui/views/accessibility/view_accessibility.h"
#include "ui/views/focus/focus_manager.h"
#include "ui/views/view.h"
#include "ui/views/view_utils.h"
#include "ui/views/widget/widget.h"
#include "url/url_constants.h"

namespace lb {

namespace {

// First run's questions after the import offer, each once the one before is answered: the search
// engine, how long unused tabs stay, auto-PiP, the browser lock, then the password manager (which
// may end in Chromium's install prompt, so it is last). Sync's notices may show after them.
void AskFirstRunQuestions(base::WeakPtr<BrowserWindowInterface> browser, size_t next) {
  using Question = void (*)(BrowserWindowInterface*, base::OnceClosure);
  static constexpr auto kQuestions = std::to_array<Question>(
      {&MaybeShowSearchChoice, &MaybeShowAutoArchiveChoice, &MaybeShowAutoPipChoice,
       &MaybeShowLockChoice, &MaybeShowPasswordManagerChoice});
  if (!browser) {
    return;
  }
  // A browser that locked meanwhile asks the rest once it is unlocked.
  if (IsBrowserLocked()) {
    RunWhenUnlocked(base::BindOnce(&AskFirstRunQuestions, browser, next));
    return;
  }
  if (next == kQuestions.size()) {
    StartSyncNotices(browser.get());
    return;
  }
  kQuestions[next](browser.get(), base::BindOnce(&AskFirstRunQuestions, browser, next + 1));
}

// A saved tab's name and link as session tab extra data, for chrome::AddRestoredTab.
std::map<std::string, std::string> TabCustomExtraData(const SavedTab& saved) {
  const std::string data =
      TabCustomToSessionData(SettleTabLink(saved.custom, saved.pinned, /*committed_url=*/GURL()));
  if (data.empty()) {
    return {};
  }
  return {{kTabCustomSessionKey, data}};
}

// Demo check (--lb-sidebar-demo=pinned-*): logs each pinned row's close button, which reads
// "Remove pinned tab" ("−") while the tab sleeps and "Close" ("✕") while it is awake.
void LogPinnedRows(BrowserWindowInterface* browser) {
  for (TabView* row : FindViewsForDemo<TabView>(WindowViewForDemo(browser))) {
    const tabs::TabInterface* tab = row->collection_node() ? row->GetTabInterface() : nullptr;
    if (tab && tab->IsPinned()) {
      VLOG(1) << "pinned row: " << tab->GetContents()->GetTitle() << " button="
              << row->close_button_for_testing()->GetViewAccessibility().GetCachedName();
    }
  }
}

// Logs the window's tabs after a drag-pins step: each title, with [P] when pinned and [G] when
// grouped.
void LogTabs(BrowserWindowInterface* browser, const char* step) {
  TabStripModel* model = browser->GetTabStripModel();
  std::string line;
  for (int i = 0; i < model->count(); ++i) {
    tabs::TabInterface* tab = model->GetTabAtIndex(i);
    line += base::UTF16ToUTF8(tab->GetContents()->GetTitle()) + (tab->IsPinned() ? "[P]" : "") +
            (tab->GetGroup() ? "[G]" : "") + " ";
  }
  VLOG(1) << "drag-pins " << step << ": " << line;
}

// Whether drag-pins' cancelled drag crossed the line, unpinning its tab, and Esc left the tabs as
// they were, in order and pin state.
bool& DragPinsCancelKeptTabs() {
  static bool kept = false;
  return kept;
}

// Favourite URLs and titles that profiles from earlier builds may still hold. Nothing reads
// them any more, so every profile has them cleared.
constexpr char kObsoleteFavouritesPref[] = "lb.favourites";
// Whether the profile's extensions installed before every icon showed have been pinned
// (ExtensionIconsToPin).
constexpr char kExtensionIconsPinnedPref[] = "lb.extension_icons_pinned";

// Pins, once per profile, every extension's icon that isn't pinned yet, so each shows at the end of
// the address (docs/ux.md §2); Chromium pins those installed since by default. It waits for the
// profile's toolbar actions model to be ready, and goes once it has pinned them, or with the model.
// The pinning itself is always a task of its own: pinning notifies every window's extensions
// toolbar, and one still being made (this window's), or not yet told the model is ready (the
// model announces that to its observers one after another), has no icons to reorder.
class ExtensionIconsPinner : public ToolbarActionsModel::Observer {
 public:
  static void Start(Profile* profile) {
    if (!profile || profile->IsOffTheRecord() ||
        profile->GetPrefs()->GetBoolean(kExtensionIconsPinnedPref)) {
      return;
    }
    ToolbarActionsModel* model = ToolbarActionsModel::Get(profile);
    if (!model) {
      return;
    }
    if (model->actions_initialized()) {
      PinSoon(profile);
      return;
    }
    auto& waiting = Waiting();
    if (!waiting.contains(model)) {
      waiting[model] = base::WrapUnique(new ExtensionIconsPinner(profile, model));
    }
  }

  ~ExtensionIconsPinner() override = default;

  // ToolbarActionsModel::Observer:
  void OnToolbarActionAdded(const ToolbarActionsModel::ActionId& id) override {}
  void OnToolbarActionRemoved(const ToolbarActionsModel::ActionId& id) override {}
  void OnToolbarActionUpdated(const ToolbarActionsModel::ActionId& id) override {}
  void OnToolbarPinnedActionsChanged() override {}
  void OnToolbarModelInitialized() override {
    PinSoon(profile_);
    Go();
  }
  void OnToolbarActionsModelShutdown() override { Go(); }

 private:
  ExtensionIconsPinner(Profile* profile, ToolbarActionsModel* model)
      : profile_(profile), model_(model) {
    model_->AddObserver(this);
  }

  static std::map<const ToolbarActionsModel*, std::unique_ptr<ExtensionIconsPinner>>& Waiting() {
    static base::NoDestructor<
        std::map<const ToolbarActionsModel*, std::unique_ptr<ExtensionIconsPinner>>>
        waiting;
    return *waiting;
  }

  static void PinSoon(Profile* profile) {
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(&ExtensionIconsPinner::Pin, profile->GetWeakPtr()));
  }

  // Pins them, in the order of their names, if the profile is still there and its model ready.
  static void Pin(base::WeakPtr<Profile> profile) {
    ToolbarActionsModel* model = profile ? ToolbarActionsModel::Get(profile.get()) : nullptr;
    if (!model || !model->actions_initialized()) {
      return;
    }
    std::vector<std::string> actions(model->action_ids().begin(), model->action_ids().end());
    std::ranges::stable_sort(actions, [model](const std::string& a, const std::string& b) {
      return model->GetExtensionName(a) < model->GetExtensionName(b);
    });
    const std::set<std::string> pinned(model->pinned_action_ids().begin(),
                                       model->pinned_action_ids().end());
    for (const std::string& id : ExtensionIconsToPin(
             actions, pinned, profile->GetPrefs()->GetBoolean(kExtensionIconsPinnedPref))) {
      model->SetActionVisibility(id, true);
    }
    profile->GetPrefs()->SetBoolean(kExtensionIconsPinnedPref, true);
  }

  // Stops watching now (the model may be going), and is deleted once the model is done notifying
  // its observers.
  void Go() {
    auto it = Waiting().find(model_);
    if (it == Waiting().end()) {
      return;
    }
    std::unique_ptr<ExtensionIconsPinner> self = std::move(it->second);
    Waiting().erase(it);
    model_->RemoveObserver(this);
    // The model and its profile may be freed before the deletion below runs.
    model_ = nullptr;
    profile_ = nullptr;
    base::SingleThreadTaskRunner::GetCurrentDefault()->DeleteSoon(FROM_HERE, std::move(self));
  }

  raw_ptr<Profile> profile_;
  raw_ptr<ToolbarActionsModel> model_;
};

// --lb-sidebar-demo[=<mode>] (kDemoSwitch) fills the sidebar with sample data and switches space
// once (manual testing and the --lb-ui-snapshot tour). chromium/lb/README.md ("Try it") lists the
// modes and what each must show.

std::map<BrowserWindowInterface*, SidebarController*>& Registry() {
  static base::NoDestructor<std::map<BrowserWindowInterface*, SidebarController*>> registry;
  return *registry;
}

// Space a window should start on, set before we create it: windows we open for a space in
// another profile (SwitchToOtherProfile).
std::map<std::string, std::string>& PendingByProfile() {
  static base::NoDestructor<std::map<std::string, std::string>> pending;
  return *pending;
}

// Tabs moved from another profile's window into a space no window had (MoveTabsToOtherProfile),
// by space: written into its saved tabs, and added again to the window that opens on it if
// Chromium restores the profile's last session there (FinishRestoredTabs), which replaces them.
std::map<std::string, std::vector<SavedTab>>& TabsMovedIn() {
  static base::NoDestructor<std::map<std::string, std::vector<SavedTab>>> moved;
  return *moved;
}

// A tab nobody has used yet: the new-tab page or a blank page, no history.
bool IsBlankTab(content::WebContents* contents) {
  return !contents->GetController().CanGoBack() && IsBlankTabUrl(contents->GetVisibleURL());
}

// The profile everyone starts with is "Personal", like its first space (Chromium would say
// "Your Little Browser").
constexpr char16_t kInitialProfileName[] = u"Personal";

bool IsUnnamedInitialProfile(const ProfileAttributesEntry& entry) {
  return entry.IsUsingDefaultName() &&
         entry.GetPath().BaseName().AsUTF8Unsafe() == chrome::kInitialProfile;
}

std::u16string DisplayName(const ProfileAttributesEntry& entry) {
  return IsUnnamedInitialProfile(entry) ? kInitialProfileName : entry.GetName();
}

// Gives the initial profile its name in Chromium's own list too (profile menu, picker,
// Settings), so every place says "Personal".
void NameInitialProfile(const base::FilePath& path) {
  ProfileManager* manager = g_browser_process->profile_manager();
  ProfileAttributesEntry* entry =
      manager ? manager->GetProfileAttributesStorage().GetProfileAttributesWithPath(path) : nullptr;
  if (entry && IsUnnamedInitialProfile(*entry)) {
    entry->SetLocalProfileName(kInitialProfileName, /*is_default_name=*/false);
  }
}

// Runs `done` once TabGroupSyncService has loaded and made the connections asked for until then
// (session restore connects each group it restores to its saved one), at once if there is no
// service. A group must not change id before then. Deletes itself.
class WhenTabGroupsReady : public tab_groups::TabGroupSyncService::Observer {
 public:
  static void Run(Profile* profile, base::OnceClosure done) {
    tab_groups::TabGroupSyncService* service =
        tab_groups::TabGroupSyncServiceFactory::GetForProfile(profile);
    if (!service) {
      std::move(done).Run();
      return;
    }
    // AddObserver calls OnInitialized at once if the service is ready already.
    service->AddObserver(new WhenTabGroupsReady(service, std::move(done)));
  }

  // tab_groups::TabGroupSyncService::Observer:
  void OnInitialized() override {
    // After the notification, as TabGroupSaver does.
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(&WhenTabGroupsReady::Finish, weak_factory_.GetWeakPtr(),
                                  /*run=*/true));
  }
  void OnWillBeDestroyed() override { Finish(/*run=*/false); }

 private:
  WhenTabGroupsReady(tab_groups::TabGroupSyncService* service, base::OnceClosure done)
      : service_(service), done_(std::move(done)) {}
  ~WhenTabGroupsReady() override = default;

  void Finish(bool run) {
    service_->RemoveObserver(this);
    base::OnceClosure done = std::move(done_);
    delete this;
    if (run && done) {
      std::move(done).Run();
    }
  }

  raw_ptr<tab_groups::TabGroupSyncService> service_;
  base::OnceClosure done_;
  base::WeakPtrFactory<WhenTabGroupsReady> weak_factory_{this};
};

// Saves tab groups in Chromium's saved tab groups once TabGroupSyncService is ready. A group whose
// earlier saved entry still exists and isn't open elsewhere reconnects to it, as session restore
// does, instead of being saved again as a new group. Deletes itself.
class TabGroupSaver : public tab_groups::TabGroupSyncService::Observer {
 public:
  using Group = std::pair<tab_groups::TabGroupId, std::string /*saved guid, may be empty*/>;

  static void Start(Profile* profile, std::vector<Group> groups) {
    tab_groups::TabGroupSyncService* service =
        tab_groups::TabGroupSyncServiceFactory::GetForProfile(profile);
    if (!service || groups.empty()) {
      return;
    }
    // Owned by itself until Finish(). AddObserver calls OnInitialized at once if the service is
    // ready already.
    service->AddObserver(new TabGroupSaver(service, std::move(groups)));
  }

  // tab_groups::TabGroupSyncService::Observer:
  void OnInitialized() override {
    // Not from inside the notification: saving and connecting notify the service's observers,
    // and its observer list doesn't allow that while it is notifying.
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(&TabGroupSaver::Save, weak_factory_.GetWeakPtr()));
  }
  void OnWillBeDestroyed() override { Finish(); }

 private:
  TabGroupSaver(tab_groups::TabGroupSyncService* service, std::vector<Group> groups)
      : service_(service), groups_(std::move(groups)) {}
  ~TabGroupSaver() override = default;

  void Save() {
    for (const auto& [local_id, guid] : groups_) {
      // Only groups still in a tab strip (not parked meanwhile) and not saved yet.
      BrowserWindowInterface* browser =
          tab_groups::SavedTabGroupUtils::GetBrowserWithTabGroupId(local_id);
      if (!browser || browser->GetTabStripModel()->IsEphemeralTabGroup(local_id) ||
          service_->GetGroup(local_id)) {
        continue;
      }
      const base::Uuid saved_guid = base::Uuid::ParseLowercase(guid);
      if (saved_guid.is_valid()) {
        // Connecting to a group that doesn't exist would close the local one, so check first.
        if (std::optional<tab_groups::SavedTabGroup> saved = service_->GetGroup(saved_guid);
            saved && !saved->local_group_id()) {
          VLOG(1) << "lb: tab group reconnected to its saved group";
          service_->ConnectLocalTabGroup(saved_guid, local_id,
                                         tab_groups::OpeningSource::kConnectOnSessionRestore);
          continue;
        }
      }
      VLOG(1) << "lb: tab group saved as a new group";
      service_->SaveGroup(tab_groups::SavedTabGroupUtils::CreateSavedTabGroupFromLocalId(local_id));
    }
    VLOG(1) << "lb: saved tab groups: " << service_->GetAllGroups().size();
    Finish();
  }

  void Finish() {
    service_->RemoveObserver(this);
    delete this;
  }

  raw_ptr<tab_groups::TabGroupSyncService> service_;
  const std::vector<Group> groups_;
  base::WeakPtrFactory<TabGroupSaver> weak_factory_{this};
};

// --lb-sidebar-demo=group-colour|group-close: the number of saved tab groups, for the log.
void LogSavedGroups(base::WeakPtr<SidebarController> self, const char* when) {
  if (!self) {
    return;
  }
  if (tab_groups::TabGroupSyncService* service =
          tab_groups::TabGroupSyncServiceFactory::GetForProfile(self->browser()->GetProfile())) {
    VLOG(1) << "lb demo: saved groups " << when << ": " << service->ReadAllGroups().size();
  }
}

// --lb-sidebar-demo=group-close: closes the group with its menu's Close group, then logs.
void DemoCloseGroup(base::WeakPtr<SidebarController> self, tab_groups::TabGroupId group) {
  if (!self) {
    return;
  }
  LogSavedGroups(self, "before closing");
  self->browser()->GetTabStripModel()->CloseAllTabsInGroup(group);
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
      FROM_HERE, base::BindOnce(&LogSavedGroups, self, "after closing"), base::Seconds(1));
}

// --lb-sidebar-demo=group-colour|group-close: groups the last tab without choosing a colour.
void DemoGroupColour(base::WeakPtr<SidebarController> self, bool close) {
  if (!self) {
    return;
  }
  TabStripModel* model = self->browser()->GetTabStripModel();
  if (!model->SupportsTabGroups() || model->count() < 2) {
    return;
  }
  const tab_groups::TabGroupId group = model->AddToNewGroup({model->count() - 1});
  const tab_groups::TabGroupColorId colour =
      model->group_model()->GetTabGroup(group)->visual_data()->color();
  VLOG(1) << "lb demo: new group colour " << static_cast<int>(colour) << " in a space of hue "
          << self->ActiveSpaceHue().value_or(-1);
  model->ChangeTabGroupVisuals(group, tab_groups::TabGroupVisualData(u"Research", colour));
  if (close) {
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
        FROM_HERE, base::BindOnce(&DemoCloseGroup, self, group), base::Seconds(3));
  }
}

// --lb-sidebar-demo=inactive-space-load: a page of an inactive space loads while its tab is parked
// (detached from every window, as an inactive space's tabs are). Chromium's tab helpers that look
// up a tab's window when a navigation finishes must cope with there being none.
constexpr char kInactiveSpaceLoadDemo[] = "inactive-space-load";

void LoadInParkedTab(base::WeakPtr<content::WebContents> page) {
  if (!page) {
    ReportDemo(kInactiveSpaceLoadDemo, false, "the parked tab is gone");
    return;
  }
  page->GetController().LoadURL(GURL("data:text/html,<title>loaded</title>loaded"),
                                content::Referrer(), ui::PAGE_TRANSITION_LINK, std::string());
  PostDemoTask(base::BindOnce(
                   [](base::WeakPtr<content::WebContents> page) {
                     const bool loaded =
                         page && !page->IsLoading() && page->GetTitle() == u"loaded";
                     ReportDemo(kInactiveSpaceLoadDemo, loaded,
                                loaded ? "a parked tab loaded a page"
                                       : "the parked tab didn't load the page");
                   },
                   page),
               base::Seconds(3));
}

}  // namespace

std::u16string ProfileDisplayName(const std::string& base_name) {
  ProfileManager* manager = g_browser_process->profile_manager();
  if (!manager) {
    return base::UTF8ToUTF16(base_name);
  }
  ProfileAttributesEntry* entry =
      manager->GetProfileAttributesStorage().GetProfileAttributesWithPath(
          manager->user_data_dir().AppendASCII(base_name));
  return entry ? DisplayName(*entry) : base::UTF8ToUTF16(base_name);
}

SkColor SpaceTint(int hue) {
  return SkColor{SpaceTintArgb(hue)};
}

SidebarController::ParkedSpace::ParkedSpace() = default;
SidebarController::ParkedSpace::ParkedSpace(ParkedSpace&&) = default;
SidebarController::ParkedSpace& SidebarController::ParkedSpace::operator=(ParkedSpace&&) = default;
SidebarController::ParkedSpace::~ParkedSpace() = default;

std::vector<tabs::TabInterface*> SidebarController::ParkedSpace::Tabs() const {
  std::vector<tabs::TabInterface*> result;
  for (const auto& item : items) {
    if (const auto* tab = std::get_if<std::unique_ptr<DetachedTab>>(&item)) {
      result.push_back((*tab)->tab.get());
    } else if (const auto* collection =
                   std::get_if<std::unique_ptr<DetachedTabCollection>>(&item)) {
      std::visit(
          [&](const auto& c) {
            for (tabs::TabInterface* t : c->GetTabsRecursive()) {
              result.push_back(t);
            }
          },
          (*collection)->collection_);
    }
  }
  return result;
}

SidebarController::SidebarController(BrowserWindowInterface* browser)
    : browser_(browser), is_private_(browser->GetProfile()->IsOffTheRecord()) {
  Registry()[browser_] = this;
  ConnectPinnedSync();
  ConnectSentTabs();
  ConnectProfileSync();
  StartExtensionSync();  // desktop only: Android has no extensions
  pinned_groups_ = std::make_unique<PinnedGroupTracker>(
      browser_, base::BindRepeating(
                    [](SidebarController* self) {
                      self->ScheduleSave();
                      self->ScheduleMirror();
                      for (Observer& observer : self->observers_) {
                        observer.OnPinnedGroupsChanged();
                      }
                    },
                    base::Unretained(this)));
  // Private windows have no spaces to save, but New Tab Group placeholders work there too.
  browser_->GetTabStripModel()->AddObserver(this);
  if (is_private_) {
    // A private window (⌘⇧N) opens on one blank tab: the first time it comes to the front, it
    // opens the command bar for a new tab, as ⌘T does, and the page picked opens in that tab.
    became_active_ = browser_->RegisterDidBecomeActive(base::BindRepeating(
        [](SidebarController* self, BrowserWindowInterface* browser) {
          // Coming to the front checks sync, as any window's does (docs/design.md §8.8).
          SyncService::Get().CameToFront();
          if (std::exchange(self->asked_for_first_tab_, true)) {
            return;
          }
          TabStripModel* model = browser->GetTabStripModel();
          tabs::TabInterface* first = model->count() ? model->GetTabAtIndex(0) : nullptr;
          if (!first || !OpensWithNewTabBar(/*is_private=*/true, model->count(),
                                            first->GetContents()->GetVisibleURL())) {
            return;
          }
          base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
              FROM_HERE, base::BindOnce(
                             [](base::WeakPtr<SidebarController> self) {
                               if (self) {
                                 self->ShowCommandBar(CommandBarMode::kNewTab);
                               }
                             },
                             self->weak_factory_.GetWeakPtr()));
        },
        base::Unretained(this)));
    return;
  }
  became_active_ = browser_->RegisterDidBecomeActive(base::BindRepeating(
      [](SidebarController* self, BrowserWindowInterface* browser) {
        // Coming to the front checks sync for what other devices sent (docs/design.md §8.8).
        SyncService::Get().CameToFront();
        if (tabs::TabInterface* tab = browser->GetTabStripModel()->GetActiveTab()) {
          base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
              FROM_HERE, base::BindOnce(&SidebarController::PullPage,
                                        self->weak_factory_.GetWeakPtr(), tab->GetHandle()));
        }
      },
      base::Unretained(this)));

  EnsureSpaceForProfile();
  prefs()->ClearPref(kObsoleteFavouritesPref);
  // Tab search is always in the strip (patches/lb/tab-search-always.patch): a stored "unpinned"
  // value, as an older profile may have, is cleared so its button shows.
  prefs()->ClearPref(prefs::kTabSearchPinnedToTabstrip);
  ExtensionIconsPinner::Start(browser_->GetProfile());
  // A window opened for a space the user picked (another profile's space, SwitchToOtherProfile).
  if (auto it = PendingByProfile().find(GetProfileBaseName()); it != PendingByProfile().end()) {
    active_id_ = it->second;
    explicit_space_ = true;
    PendingByProfile().erase(it);
  }
  const auto spaces = GetSpaces();
  if (active_id_.empty() || IsSpaceInUse(active_id_) ||
      std::ranges::none_of(spaces, [&](const Space& s) { return s.id == active_id_; })) {
    active_id_ = ChooseInitialSpace();
    explicit_space_ = false;
  }

  archive_timer_.Start(FROM_HERE, base::Minutes(10),
                       base::BindRepeating(&SidebarController::ArchiveUnusedTabs,
                                           base::Unretained(this)));
  local_registrar_.Init(local_state());
  local_registrar_.Add(
      kSpacesPref, base::BindRepeating(&SidebarController::NotifyChanged, base::Unretained(this)));
  if (ProfileManager* manager = g_browser_process->profile_manager()) {
    profile_names_.Observe(&manager->GetProfileAttributesStorage());
  }

  static bool demo_done = false;  // first window only: windows it opens don't repeat it
  if (!demo_done && base::CommandLine::ForCurrentProcess()->HasSwitch(kDemoSwitch)) {
    demo_done = true;
    SeedDemoData();
    const std::string mode =
        base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII(kDemoSwitch);
    // import-first-run(-close) are the import demos that need the first-run questions asked.
    if (mode == "ad-blocker" || mode == "peek" || mode == "space-avatar" ||
        mode.starts_with("sync") || mode == "tracking-params" || mode == "element-hiding" ||
        mode == "update-prompt" || mode == "archive" || mode == "auto-pip" || mode == "widevine" ||
        mode == "space-keys" || mode.starts_with("lock") ||
        (mode.starts_with("import") && !mode.starts_with("import-first-run"))) {
      SkipFirstRunQuestionsForDemo(browser_->GetProfile());  // before they are asked below
    }
  }

  // After the window's first tabs are in: fill a fresh window with the space's saved tabs,
  // record the window's space in the session, and ask the first-run questions (search engine,
  // auto-archive, auto-PiP, the lock, password manager).
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(
                     [](base::WeakPtr<SidebarController> self) {
                       if (self) {
                         self->LoadSavedTabs();
                         self->loaded_ = true;
                         // Tabs moved into its space came with its saved tabs, unless a session
                         // restore into this window is coming to replace them (AddTabsMovedIn).
                         if (!SessionRestore::IsRestoring(self->browser()->GetProfile())) {
                           TabsMovedIn().erase(self->active_id_);
                         }
                         self->SaveWindowSpace();
                         self->ApplyTint();
                       }
                     },
                     GetWeakPtr()));
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
      FROM_HERE,
      base::BindOnce(&RunWhenUnlocked,
                     base::BindOnce(
                         [](base::WeakPtr<SidebarController> self) {
                           if (self) {
                             // First-run questions, one after the other (docs/ux.md section 12):
                             // the import offer, the search engine, auto-archive, auto-PiP, the
                             // lock, the password manager.
                             MaybeShowImportOffer(
                                 self->browser(),
                                 base::BindOnce(&AskFirstRunQuestions,
                                                self->browser()->GetWeakPtr(), size_t{0}));
                           }
                         },
                         GetWeakPtr())),
      base::Seconds(1));
}

SidebarController::~SidebarController() {
  Registry().erase(browser_);
}

// static
SidebarController* SidebarController::FromTabStripModel(const TabStripModel* model) {
  for (const auto& [browser, controller] : Registry()) {
    if (browser->GetTabStripModel() == model) {
      return controller;
    }
  }
  return nullptr;
}

// static
std::vector<SidebarController*> SidebarController::All() {
  std::vector<SidebarController*> all;
  for (const auto& [browser, controller] : Registry()) {
    all.push_back(controller);
  }
  return all;
}

// static
SidebarController* SidebarController::FromBrowser(BrowserWindowInterface* browser) {
  auto it = Registry().find(browser);
  return it == Registry().end() ? nullptr : it->second;
}

void SidebarController::AddObserver(Observer* observer) {
  observers_.AddObserver(observer);
}

void SidebarController::RemoveObserver(Observer* observer) {
  observers_.RemoveObserver(observer);
}

base::WeakPtr<SidebarController> SidebarController::GetWeakPtr() {
  return weak_factory_.GetWeakPtr();
}

PrefService* SidebarController::prefs() const {
  // The original profile's prefs, also in private windows: an incognito profile's prefs are an
  // in-memory overlay, so a change made there would never reach the real profile.
  return browser_->GetProfile()->GetOriginalProfile()->GetPrefs();
}

PrefService* SidebarController::local_state() const {
  return g_browser_process->local_state();
}

std::string SidebarController::GetProfileBaseName() const {
  return browser_->GetProfile()->GetOriginalProfile()->GetBaseName().AsUTF8Unsafe();
}

void SidebarController::OnProfileNameChanged(const base::FilePath& profile_path,
                                             const std::u16string& old_profile_name) {
  NotifyChanged();  // the spaces' profile names (GetSpaces) follow
}

void SidebarController::NotifyChanged() {
  for (Observer& observer : observers_) {
    observer.OnSidebarModelChanged();
  }
  // The toolbar's profile button shows the space's emoji: redraw it when that changes.
  if (std::string icon = ActiveSpaceIcon(); icon != avatar_icon_) {
    avatar_icon_ = std::move(icon);
    UpdateSpaceAvatar(browser_);
  }
}

// ---------------------------------------------------------------- new tab group

void SidebarController::NewTabGroup() {
  TabStripModel* model = browser_->GetTabStripModel();
  if (!model->SupportsTabGroups()) {
    return;
  }
  chrome::ExecuteCommand(browser_, IDC_CREATE_NEW_TAB_GROUP);
  if (tabs::TabInterface* tab = model->GetActiveTab(); tab && tab->GetGroup()) {
    group_placeholders_.push_back(tab->GetHandle());
  }
}

void SidebarController::UpdateGroupPlaceholders() {
  placeholder_check_pending_ = false;
  // A tab dragged across a placeholder's group joins it only while the drag passes: look again
  // once the drag is over.
  if (TabDragController::IsActive()) {
    placeholder_check_pending_ = true;
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
        FROM_HERE,
        base::BindOnce(&SidebarController::UpdateGroupPlaceholders, weak_factory_.GetWeakPtr()),
        base::Milliseconds(200));
    return;
  }
  TabStripModel* model = browser_->GetTabStripModel();
  std::vector<tabs::TabHandle> keep;
  std::vector<tabs::TabInterface*> close;
  for (const tabs::TabHandle& handle : group_placeholders_) {
    tabs::TabInterface* tab = handle.Get();
    if (!tab || !tab->GetGroup() || !IsBlankTab(tab->GetContents())) {
      continue;  // gone, left its group or in use: an ordinary tab now
    }
    // Parked with its space, or moved to another window: check it again when it is back.
    if (tab->GetBrowserWindowInterface() != browser_ ||
        !model->group_model()->ContainsTabGroup(*tab->GetGroup())) {
      keep.push_back(handle);
      continue;
    }
    if (model->group_model()->GetTabGroup(*tab->GetGroup())->tab_count() > 1) {
      close.push_back(tab);
      continue;
    }
    keep.push_back(handle);
  }
  group_placeholders_ = std::move(keep);
  CloseTabs(close);
}

void SidebarController::OnTabClicked(const tabs::TabInterface& tab) {
  // A click on a placeholder that is still alone in its group opens the command bar there; the
  // chosen page opens in it, inside the group. After the click has made it the active tab.
  if (!std::ranges::contains(group_placeholders_, tab.GetHandle())) {
    return;
  }
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(
                     [](base::WeakPtr<SidebarController> self, tabs::TabHandle handle) {
                       tabs::TabInterface* placeholder = handle.Get();
                       if (!self || !placeholder ||
                           self->browser()->GetTabStripModel()->GetActiveTab() != placeholder ||
                           !placeholder->GetGroup() || !IsBlankTab(placeholder->GetContents())) {
                         return;
                       }
                       self->ShowCommandBar(CommandBarMode::kOpenHere);
                     },
                     weak_factory_.GetWeakPtr(), tab.GetHandle()));
}

// ---------------------------------------------------------------- spaces: storage

void SidebarController::AppendSpace(const Space& space) {
  lb::AppendSpace(*local_state(), space);
}

void SidebarController::EnsureSpaceForProfile() {
  NameInitialProfile(browser()->GetProfile()->GetOriginalProfile()->GetPath());
  const std::string profile = GetProfileBaseName();
  const auto spaces = GetSpaces();
  if (std::ranges::any_of(spaces, [&](const Space& s) { return s.profile == profile; })) {
    return;
  }
  // First space of a profile: "Personal" for the default profile, else the profile's name.
  const bool first_ever = spaces.empty();
  Space space{base::Uuid::GenerateRandomV4().AsLowercaseString(),
              first_ever ? "Personal" : base::UTF16ToUTF8(ProfileDisplayName(profile)),
              NextSpaceIcon(spaces),
              NextSpaceHue(spaces),
              profile,
              u""};
  AppendSpace(space);
}

std::string SidebarController::ChooseInitialSpace() {
  // The space of the window this one was opened from (New Window, a link's Open in New Window),
  // which the two then share; else the profile's last active space, else its first space that no
  // window shows, else a new one.
  const std::string profile = GetProfileBaseName();
  const auto spaces = GetSpaces();
  // The window used last, as the one a new window is opened from.
  std::string opener_space;
  ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* window) {
    SidebarController* other = window == browser_ ? nullptr : FromBrowser(window);
    if (other && !other->is_private_ && other->GetProfileBaseName() == profile) {
      opener_space = other->active_id_;
      return false;
    }
    return true;
  });
  if (std::optional<std::string> id = ChooseSpaceForWindow(
          spaces, profile, prefs()->GetString(kActiveSpacePref), opener_space,
          [this](const std::string& space_id) { return IsSpaceInUse(space_id); },
          browser_->CreatedBySessionRestore())) {
    return *id;
  }
  return CreateEmptySpace();
}

std::string SidebarController::CreateEmptySpace() {
  const auto spaces = GetSpaces();
  Space space{base::Uuid::GenerateRandomV4().AsLowercaseString(),
              NextSpaceName(spaces),
              NextSpaceIcon(spaces),
              NextSpaceHue(spaces),
              GetProfileBaseName(),
              u""};
  AppendSpace(space);
  return space.id;
}

bool SidebarController::IsSpaceInUse(const std::string& space_id) const {
  // Shown by another window, or its live tabs are parked in a window (this one included).
  if (OwnerOf(space_id)) {
    return true;
  }
  return std::ranges::any_of(
      Registry(), [&](const auto& entry) { return ParkedIn(entry.second, space_id) != nullptr; });
}

// static
const SidebarController::ParkedSpace* SidebarController::ParkedIn(
    const SidebarController* controller,
    const std::string& space_id) {
  const auto it = controller->detached_.find(space_id);
  return it != controller->detached_.end() && !it->second.items.empty() ? &it->second : nullptr;
}

std::vector<Space> SidebarController::GetSpaces() const {
  if (is_private_) {
    return {Space{"private", "Private", "\U0001F576️", 270, "", u""}};
  }
  std::vector<Space> result = ReadSpaces(*local_state(), chrome::kInitialProfile);
  for (Space& space : result) {
    space.profile_name = ProfileDisplayName(space.profile);
  }
  return result;
}

size_t SidebarController::GetActiveIndex() const {
  const auto spaces = GetSpaces();
  for (size_t i = 0; i < spaces.size(); ++i) {
    if (spaces[i].id == active_id_) {
      return i;
    }
  }
  return 0;
}

std::optional<int> SidebarController::ActiveSpaceHue() const {
  if (is_private_) {
    return std::nullopt;
  }
  const std::vector<Space> spaces = GetSpaces();
  const Space* space = FindActiveSpace(spaces, active_id_);
  return space ? std::optional<int>(space->hue) : std::nullopt;
}

std::string SidebarController::ActiveSpaceIcon() const {
  if (is_private_) {
    return std::string();
  }
  const std::vector<Space> spaces = GetSpaces();
  const Space* space = FindActiveSpace(spaces, active_id_);
  return space ? space->icon : std::string();
}

std::string SidebarController::GetActiveSpaceId() const {
  return is_private_ ? std::string() : active_id_;
}

SidebarController* SidebarController::OwnerOf(const std::string& space_id) const {
  for (const auto& [browser, controller] : Registry()) {
    if (controller != this && !controller->is_private_ && controller->active_id_ == space_id) {
      return controller;
    }
  }
  return nullptr;
}

SidebarController::ParkedSpace SidebarController::TakeParkedSpace(const std::string& space_id,
                                                                  bool only_own) {
  ParkedSpace taken;
  for (const auto& [browser, controller] : Registry()) {
    if (controller->is_private_ || controller->GetProfileBaseName() != GetProfileBaseName() ||
        (only_own && controller != this)) {
      continue;
    }
    auto it = controller->detached_.find(space_id);
    if (it == controller->detached_.end()) {
      continue;
    }
    ParkedSpace parked = std::move(it->second);
    controller->detached_.erase(it);
    // The tabs' pinned groups go with them to this window.
    if (controller != this) {
      pinned_groups_->Adopt(controller->pinned_groups_->Release(parked.Tabs()));
    }
    // Windows that shared the space each parked their own tabs of it: they come back together.
    if (!taken.active.Get()) {
      taken.active = parked.active;
    }
    for (auto& item : parked.items) {
      taken.items.push_back(std::move(item));
    }
  }
  return taken;
}

// ---------------------------------------------------------------- spaces: saving

void SidebarController::OnTabStripModelChanged(TabStripModel* tab_strip_model,
                                               const TabStripModelChange& change,
                                               const TabStripSelectionChange& selection) {
  ScheduleSave();
  // Shared spaces: the tabs' changes go to the windows sharing the space, a tab's page replaced by
  // a sleeping copy (or by its page again) is noted, and a tab shown here takes its page from the
  // window that has it open (sidebar_shared_space.cc).
  if (change.type() == TabStripModelChange::kReplaced) {
    NoteMirrorPage(change.GetReplace()->tab, !change.GetReplace()->new_contents->WasDiscarded());
  } else if (change.type() == TabStripModelChange::kInserted) {
    for (const auto& inserted : change.GetInsert()->contents) {
      NoteMirrorInserted(inserted.tab);
    }
  }
  ScheduleMirror();
  // Also with no window sharing the space: a copy shown loads its own page then.
  if (selection.active_tab_changed() && selection.new_tab) {
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(&SidebarController::PullPage, weak_factory_.GetWeakPtr(),
                                  selection.new_tab->GetHandle()));
  }
  // Keeps pinned groups unbroken; it changes no tabs, so it can run inside the notification.
  std::vector<tabs::TabInterface*> moved;
  if (change.type() == TabStripModelChange::kMoved) {
    moved.push_back(change.GetMove()->tab);
  } else if (change.type() == TabStripModelChange::kInserted) {
    for (const auto& inserted : change.GetInsert()->contents) {
      moved.push_back(inserted.tab);
    }
  }
  std::vector<tabs::TabInterface*> closed;
  std::vector<tabs::TabInterface*> left;
  if (change.type() == TabStripModelChange::kRemoved) {
    for (const auto& removed : change.GetRemove()->contents) {
      if (removed.remove_reason == TabRemovedReason::kDeleted ||
          removed.remove_reason == TabRemovedReason::kDeletedAndExpandSidePanel) {
        closed.push_back(removed.tab);
      } else if (!parking_) {
        left.push_back(removed.tab);  // to another window
      }
    }
  }
  pinned_groups_->Update(moved, closed, left);
  // A pinned tab closed away from its link loads its link as it is shown again. Not inside the
  // notification: it changes the tab's data (a tab change of its own) and starts a load, which
  // observers after this one must not see before the change that showed the tab.
  if (selection.active_tab_changed() && selection.new_tab) {
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(
                       [](tabs::TabHandle handle) {
                         // Still shown: a tab switched past at once wakes at its link later.
                         if (tabs::TabInterface* tab = handle.Get(); tab && tab->IsActivated()) {
                           OnTabShownForNames(tab);
                         }
                       },
                       selection.new_tab->GetHandle()));
  }
  if (!group_placeholders_.empty() && !placeholder_check_pending_) {
    // Not inside the notification: closing a tab here would change the strip being notified.
    // One check for a burst of changes (a space switch moves every tab).
    placeholder_check_pending_ = true;
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE,
        base::BindOnce(&SidebarController::UpdateGroupPlaceholders, weak_factory_.GetWeakPtr()));
  }
}

void SidebarController::OnTabChangedAt(tabs::TabInterface* tab, TabChangeType change_type) {
  OnTabChangedForNames(tab);
  ScheduleSave();
  ScheduleMirror();
}

void SidebarController::OnTabPinnedStateChanged(tabs::TabInterface* tab, int index) {
  OnTabPinnedChangedForNames(tab);
  ScheduleSave();
  ScheduleMirror();
  pinned_groups_->Update({tab});
}

void SidebarController::OnTabGroupAdded(const tab_groups::TabGroupId& group) {
  // A group the user (or an extension) just made starts in its space's colour. Restored groups
  // and groups moved between windows don't come through here, so they keep their own colour.
  const std::optional<int> hue = ActiveSpaceHue();
  TabStripModel* model = browser_->GetTabStripModel();
  const TabGroup* tab_group = model->group_model()->GetTabGroup(group);
  if (!hue || !tab_group) {
    return;
  }
  const tab_groups::TabGroupVisualData* visuals = tab_group->visual_data();
  model->ChangeTabGroupVisuals(
      group, tab_groups::TabGroupVisualData(visuals->title(), TabGroupColorForHue(*hue),
                                            visuals->is_collapsed()));
}

void SidebarController::OnTabGroupChanged(const TabGroupChange& change) {
  ScheduleSave();
  ScheduleMirror();
}

void SidebarController::OnSplitTabChanged(const SplitTabChange& change) {
  ScheduleSave();
  ScheduleMirror();
}

void SidebarController::OnTabGroupWillBeRemoved(const tab_groups::TabGroupId& group) {
  // Only the group's Close sends this. Chromium would keep the group as a closed saved group,
  // which nothing here shows or reopens (docs/ux.md §6.1), so delete its saved copy. Groups that
  // end any other way (last tab closed, ungrouped) are deleted by Chromium itself, and groups
  // closed with their window stay with their space. This observer was added before Chromium's
  // saved-group listener, so the group is still connected to its saved copy here.
  tab_groups::TabGroupSyncService* service =
      tab_groups::TabGroupSyncServiceFactory::GetForProfile(browser_->GetProfile());
  std::optional<tab_groups::SavedTabGroup> saved =
      service ? service->GetGroup(group) : std::nullopt;
  if (!saved || saved->is_shared_tab_group()) {
    return;
  }
  // Once the close is over: the listener disconnects the group during this notification.
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(&SidebarController::DeleteSavedGroup, weak_factory_.GetWeakPtr(),
                                saved->saved_guid()));
}

void SidebarController::DeleteSavedGroup(const base::Uuid& saved_guid) {
  tab_groups::TabGroupSyncService* service =
      tab_groups::TabGroupSyncServiceFactory::GetForProfile(browser_->GetProfile());
  if (!service) {
    return;
  }
  // Still closed (not opened again meanwhile).
  if (std::optional<tab_groups::SavedTabGroup> saved = service->GetGroup(saved_guid);
      saved && !saved->local_group_id()) {
    VLOG(1) << "lb: closed tab group deleted from saved groups";
    service->RemoveGroup(saved_guid);
  }
}

void SidebarController::ScheduleSave() {
  if (is_private_) {
    return;
  }
  save_timer_.Start(FROM_HERE, base::Seconds(1),
                    base::BindOnce(&SidebarController::SaveActiveTabs, base::Unretained(this)));
}

void SidebarController::WillCloseAllTabs(TabStripModel* tab_strip_model) {
  save_timer_.Stop();
  // A window closing while others show its space leaves its tabs to them (they have them all), and
  // the saving. When they are closing too (quitting), the first of them to close saves the space,
  // and the others leave it so.
  if (tab_strip_model->closing_all() && !Sharers().empty()) {
    ForgetSharedOnClose();
    if (const std::vector<SidebarController*> open = OpenSharers();
        !open.empty() && !browser_shutdown::IsTryingToQuit()) {
      for (SidebarController* sharer : open) {
        sharer->ScheduleSave();
      }
      return;
    }
    if (OpenSharers().size() != Sharers().size()) {
      return;  // another window of the space closed first and saved it
    }
  }
  if (tab_strip_model->closing_all()) {
    // The window is closing (or the app is quitting): the space keeps its tabs. Save now, as the
    // pending save would be lost with the window and a tab switched in the last second matters.
    SaveTabs(/*closing=*/true);
    return;
  }
  // The user closed every tab of the window: closing is final, so the space is left empty (other
  // windows showing it close those tabs too, and save it).
  if (const std::vector<SidebarController*> sharers = Sharers(); !sharers.empty()) {
    for (SidebarController* sharer : sharers) {
      sharer->ScheduleSave();
    }
    return;
  }
  if (!is_private_) {
    WriteSpaceTabs(*local_state(), active_id_, {});
  }
}

void SidebarController::CloseAllTabsStopped(TabStripModel* tab_strip_model,
                                            CloseAllStoppedReason reason) {
  // A page asked before it was left and the user stayed: its tabs are still here.
  if (reason == kCloseAllCanceled) {
    ScheduleSave();
  }
}

void SidebarController::SaveActiveTabs() {
  SaveTabs(/*closing=*/false);
}

std::vector<SavedTab> SidebarController::SavedTabsOf(const std::vector<tabs::TabInterface*>& tabs,
                                                     bool mark_active) const {
  TabStripModel* strip = browser_->GetTabStripModel();
  const tabs::TabInterface* const active = mark_active ? strip->GetActiveTab() : nullptr;
  tab_groups::TabGroupSyncService* group_service =
      tab_groups::TabGroupSyncServiceFactory::GetForProfile(browser_->GetProfile());
  std::map<tab_groups::TabGroupId, std::string> saved_guids;  // one lookup per group
  std::vector<SavedTab> saved;
  for (tabs::TabInterface* strip_tab : tabs) {
    content::WebContents* contents = strip_tab->GetContents();
    // A blank tab isn't kept, unless sync knows it: it went to a blank page, and is still the tab
    // the other devices have (pinned_records.h).
    if (IsBlankTab(contents) && GetTabCustom(strip_tab).sync_id.empty()) {
      continue;
    }
    // The page it is going to, for one that shows nothing yet.
    const GURL url = IsBlankTabUrl(contents->GetLastCommittedURL())
                         ? contents->GetVisibleURL()
                         : contents->GetLastCommittedURL();
    SavedTab tab{url, contents->GetTitle(), strip_tab->IsPinned(), strip_tab == active};
    tab.custom = GetTabCustom(strip_tab);
    // The later of this device's use and another's (pinned_records.h, LaterUse).
    tab.last_used = std::max(contents->GetLastActiveTime(), tab.custom.synced_use);
    if (const std::optional<tab_groups::TabGroupId> group = strip_tab->GetGroup()) {
      tab.group_id = GroupKeyOf(*group);
      if (const TabGroup* tab_group = strip->group_model()->GetTabGroup(*group)) {
        const tab_groups::TabGroupVisualData* visuals = tab_group->visual_data();
        tab.group_title = visuals->title();
        tab.group_color = static_cast<int>(visuals->color());
        tab.group_collapsed = visuals->is_collapsed();
      }
      auto [it, inserted] = saved_guids.try_emplace(*group);
      if (inserted && group_service) {
        if (std::optional<tab_groups::SavedTabGroup> saved_group =
                group_service->GetGroup(*group)) {
          it->second = saved_group->saved_guid().AsLowercaseString();
        }
      }
      tab.group_saved_guid = it->second;
    } else if (const PinnedGroup* pinned_group = pinned_groups_->GroupOf(strip_tab)) {
      // A pinned group is saved the same way, on pinned tabs.
      tab.group_id = pinned_group->id;
      tab.group_title = pinned_group->title;
      tab.group_color = pinned_group->color;
      tab.group_collapsed = pinned_group->collapsed;
    }
    if (const std::optional<split_tabs::SplitTabId> split = strip_tab->GetSplit()) {
      tab.split_id = split->ToString();
      if (const split_tabs::SplitTabData* data = strip->GetSplitData(*split)) {
        tab.split_layout = static_cast<int>(data->visual_data()->split_layout());
        tab.split_ratio = data->visual_data()->split_ratio();
      }
    }
    saved.push_back(std::move(tab));
  }
  return saved;
}

void SidebarController::GiveTodayTabsSyncIds() {
  std::vector<tabs::TabInterface*> today;
  std::vector<std::string> ids;
  for (tabs::TabInterface* tab : *browser_->GetTabStripModel()) {
    const GURL url = tab->GetContents()->GetVisibleURL();
    if (!tab->IsPinned() && !IsBlankTabUrl(url) && SyncsTodayTabAt(url)) {
      today.push_back(tab);
      ids.push_back(GetTabCustom(tab).sync_id);
    }
  }
  const std::vector<bool> needs = NeedsNewSyncId(ids);
  for (size_t i = 0; i < today.size(); ++i) {
    if (needs[i]) {
      TabCustom custom = GetTabCustom(today[i]);
      custom.sync_id = base::Uuid::GenerateRandomV4().AsLowercaseString();
      SetTabCustom(today[i], std::move(custom));
    }
  }
}

void SidebarController::SaveTabs(bool closing) {
  TabStripModel* model = browser_->GetTabStripModel();
  if (!SavesItsSpace({.is_private = is_private_,
                      .loaded = loaded_,
                      .empty = model->empty(),
                      .closing_all = model->closing_all(),
                      .closing = closing})) {
    return;
  }
  if (!model->closing_all()) {
    GiveTodayTabsSyncIds();
  }
  // From here on the saved tabs are what this window shows, sync's changes included.
  ClosedWhileUnshown(*local_state(), active_id_);
  // Every window sharing a space has all its tabs (docs/ux.md §5): any of them saves it whole.
  // Walk the tabs themselves: index lookups are linear in the tab tree.
  WriteSpaceTabs(*local_state(), active_id_,
                 SavedTabsOf(std::vector<tabs::TabInterface*>(model->begin(), model->end()),
                             /*mark_active=*/true));
}

const base::ListValue* SidebarController::SavedTabs(const std::string& space_id) const {
  return local_state()->GetDict(kSpaceTabsPref).FindList(space_id);
}

void SidebarController::SaveWindowSpace() {
  if (is_private_) {
    return;
  }
  prefs()->SetString(kActiveSpacePref, active_id_);
  if (SessionService* session =
          SessionServiceFactory::GetForProfileIfExisting(browser_->GetProfile())) {
    session->AddWindowExtraData(browser_->GetSessionID(), kWindowSpaceKey, active_id_);
  }
}

void SidebarController::LoadSavedTabs() {
  if (is_private_ || restored_ || browser_->CreatedBySessionRestore()) {
    return;
  }
  TabStripModel* model = browser_->GetTabStripModel();
  // A window opened on a space another window shows: its tabs come from there, and the tabs it
  // opened with join them (a new tab stays its own until it shows a page).
  if (!Sharers().empty()) {
    JoinSharedSpace();
    return;
  }
  for (tabs::TabInterface* tab : *model) {
    if (!IsBlankTab(tab->GetContents())) {
      // Opened with real tabs (a link, a dragged-out tab): keep them. They must not replace the
      // saved tabs of the space this window was put on, so such a space gives way to a free empty
      // one (a new one if there is none).
      if (const base::ListValue* saved = SavedTabs(active_id_); saved && !saved->empty()) {
        active_id_ = FreeEmptySpace();
        ApplyTint();
        NotifyChanged();
      }
      return;
    }
  }
  const std::vector<tabs::TabInterface*> blanks(model->begin(), model->end());
  const base::ListValue* list = SavedTabs(active_id_);
  const std::vector<SavedTab> saved = list ? SavedTabsFromList(*list) : std::vector<SavedTab>();
  if (saved.empty()) {
    return;
  }
  // Remember the copies opened here: a crash restore into this window replaces the ones still
  // untouched (FinishRestoredTabs).
  const std::vector<tabs::TabInterface*> added = AddSavedTabs(saved);
  for (size_t i = 0; i < added.size(); ++i) {
    if (added[i]) {
      loaded_copies_.emplace_back(added[i]->GetHandle(), saved[i].url);
    }
  }
  CloseTabs(blanks);
}

void SidebarController::ArchiveUnusedTabs() {
  if (is_private_) {
    return;
  }
  const base::Time now = base::Time::Now();
  // The spaces no window has, from their saved tabs.
  for (const Space& space : GetSpaces()) {
    const bool live = std::ranges::any_of(
        All(), [&](SidebarController* controller) { return controller->HasSpace(space.id); });
    if (!live) {
      ArchiveSavedTabs(*local_state(), space.id, now);
    }
  }
  TabStripModel* model = browser_->GetTabStripModel();
  if (model->closing_all() || model->empty() || !Sharers().empty()) {
    return;
  }
  tabs::TabInterface* const active = model->GetActiveTab();
  const std::optional<split_tabs::SplitTabId> active_split =
      active ? active->GetSplit() : std::nullopt;
  std::vector<tabs::TabInterface*> today;
  std::vector<TodayTabUse> uses;
  for (tabs::TabInterface* tab : *model) {
    content::WebContents* contents = tab->GetContents();
    if (tab->IsPinned() || IsBlankTab(contents)) {
      continue;
    }
    const bool in_use = TodayTabInUse({
        .shown = tab == active,
        .in_shown_split = active_split && tab->GetSplit() == active_split,
        .audible = contents->IsCurrentlyAudible(),
        .asks_before_leaving = contents->NeedToFireBeforeUnload(),
    });
    const std::optional<tab_groups::TabGroupId> group = tab->GetGroup();
    uses.push_back({group ? group->ToString() : std::string(),
                    std::max(contents->GetLastActiveTime(), GetTabCustom(tab).synced_use),
                    in_use});
    today.push_back(tab);
  }
  const std::vector<bool> go = TodayTabsToArchive(uses, now, AutoArchiveInEffect(*local_state()));
  std::vector<tabs::TabInterface*> leaving;
  for (size_t i = 0; i < go.size(); ++i) {
    if (go[i]) {
      leaving.push_back(today[i]);
    }
  }
  if (leaving.empty()) {
    return;
  }
  std::vector<ArchivedTab> archived;
  for (const SavedTab& tab : SavedTabsOf(leaving, /*mark_active=*/false)) {
    archived.push_back(ArchivedTabOf(tab, active_id_, GetProfileBaseName(), now));
  }
  AddToArchive(*local_state(), archived, now);
  CloseTabs(leaving);
  ScheduleSave();
}

void SidebarController::RestoreArchived(const std::vector<std::string>& ids) {
  if (is_private_ || ids.empty()) {
    return;
  }
  std::vector<ArchivedTab> restoring;
  for (ArchivedTab& tab : ReadArchive(*local_state(), base::Time::Now())) {
    if (std::ranges::contains(ids, tab.id)) {
      restoring.push_back(std::move(tab));
    }
  }
  if (restoring.empty()) {
    return;
  }
  // Their space, if this window's profile has it; else the shown one.
  const std::vector<Space> spaces = GetSpaces();
  const auto space = std::ranges::find(spaces, restoring.front().space, &Space::id);
  if (space != spaces.end() && space->profile == GetProfileBaseName() &&
      space->id != active_id_) {
    SwitchTo(static_cast<size_t>(space - spaces.begin()));
  }
  // New sync ids, and a group stays one group (RestoredTabsOf).
  std::vector<SavedTab> saved = RestoredTabsOf(restoring);
  for (SavedTab& tab : saved) {
    tab.last_used = base::Time::Now();  // used now: the next pass mustn't take it again
  }
  RemoveFromArchive(*local_state(), ids);
  const std::vector<tabs::TabInterface*> added = AddSavedTabs(saved, /*show_active=*/false);
  TabStripModel* model = browser_->GetTabStripModel();
  if (!added.empty() && added.front()) {
    if (const int index = model->GetIndexOfTab(added.front()); index != TabStripModel::kNoTab) {
      model->ActivateTabAt(index);
    }
  }
  ScheduleSave();
}

void SidebarController::AddTabsForDemo(const std::vector<SavedTab>& saved) {
  AddSavedTabs(saved, /*show_active=*/false);
}

void SidebarController::CloseTabs(const std::vector<tabs::TabInterface*>& tabs) {
  TabStripModel* model = browser_->GetTabStripModel();
  for (tabs::TabInterface* tab : tabs) {
    const int index = tab ? model->GetIndexOfTab(tab) : -1;
    if (index >= 0 && model->count() > 1) {  // never the last tab: that would close the window
      model->CloseWebContentsAt(index, TabCloseTypes::CLOSE_NONE);
    }
  }
}

std::string SidebarController::FreeEmptySpace() {
  for (const Space& s : GetSpaces()) {
    // A new space left on its welcome page counts as empty too.
    if (s.profile == GetProfileBaseName() && s.id != active_id_ && !IsSpaceInUse(s.id) &&
        AreUntouchedTabs(ReadSpaceTabs(*local_state(), s.id))) {
      return s.id;
    }
  }
  return CreateEmptySpace();
}

std::vector<tabs::TabInterface*> SidebarController::AddSavedTabs(const std::vector<SavedTab>& saved,
                                                                 bool show_active) {
  TabStripModel* model = browser_->GetTabStripModel();
  // Each saved group keeps its id, which sync knows a today group by, unless a window has a group
  // with it already (two copies of a space's tabs); then, and for an id that isn't one, it gets a
  // fresh id, as session restore gives each (crbug.com/40055647).
  std::vector<std::optional<tab_groups::TabGroupId>> group_of(saved.size());
  std::vector<tab_groups::TabGroupId> groups;
  const auto in_use = [&](const tab_groups::TabGroupId& id) {
    return std::ranges::contains(groups, id) ||
           std::ranges::any_of(All(), [&](SidebarController* controller) {
             TabStripModel* other = controller->browser_->GetTabStripModel();
             return (other->group_model() && other->group_model()->ContainsTabGroup(id)) ||
                    GroupWithKey(other, id.ToString());
           });
  };
  if (model->SupportsTabGroups()) {
    for (const std::vector<size_t>& run : SavedTabGroups(saved)) {
      const std::optional<base::Token> token = base::Token::FromString(saved[run[0]].group_id);
      const tab_groups::TabGroupId id =
          token && !in_use(tab_groups::TabGroupId::FromRawToken(*token))
              ? tab_groups::TabGroupId::FromRawToken(*token)
              : tab_groups::TabGroupId::GenerateNew();
      bool used = false;
      for (size_t i : run) {
        if (!saved[i].pinned) {  // Chromium can't group pinned tabs: pinned groups come below
          group_of[i] = id;
          used = true;
        }
      }
      if (used) {
        groups.push_back(id);
      }
    }
  }
  // As session restore does: the tabs are created hidden with their saved title and load when
  // first shown (one navigation entry each, no history). None is selected here, because selecting
  // would also bring the window to the front.
  std::vector<tabs::TabInterface*> added(saved.size(), nullptr);
  for (size_t i = 0; i < saved.size(); ++i) {
    sessions::SerializedNavigationEntry entry;
    entry.set_index(0);
    entry.set_virtual_url(saved[i].url);
    entry.set_original_request_url(saved[i].url);
    entry.set_title(saved[i].title);
    entry.set_transition_type(ui::PAGE_TRANSITION_AUTO_BOOKMARK);
    entry.set_timestamp(base::Time::Now());
    content::WebContents* contents = chrome::AddRestoredTab(
        browser_, base::span_from_ref(entry), model->count(), /*selected_navigation=*/0,
        /*extension_app_id=*/std::string(), group_of[i], /*select=*/false, saved[i].pinned,
        // Its last use, so auto-archive counts from it.
        base::TimeTicks(), saved[i].last_used, /*storage_namespace=*/nullptr,
        sessions::SerializedUserAgentOverride(),
        // Its name and link come back through lb::OnTabRestored, as in a session restore.
        TabCustomExtraData(saved[i]), /*from_session_restore=*/false,
        /*is_active_browser=*/std::nullopt);
    added[i] = contents ? tabs::TabInterface::GetFromContents(contents) : nullptr;
  }
  // Tab groups get their title, colour and collapsed state back, and are saved like any group.
  std::vector<std::pair<tab_groups::TabGroupId, std::string>> to_save;
  for (const tab_groups::TabGroupId& id : groups) {
    const size_t first = static_cast<size_t>(
        std::ranges::find(group_of, std::optional<tab_groups::TabGroupId>(id)) - group_of.begin());
    if (model->group_model()->ContainsTabGroup(id)) {
      // The uint32_t constructor maps an unknown colour (e.g. from a newer build) to grey.
      model->ChangeTabGroupVisuals(
          id, tab_groups::TabGroupVisualData(saved[first].group_title,
                                             static_cast<uint32_t>(saved[first].group_color),
                                             saved[first].group_collapsed));
    }
    to_save.emplace_back(id, saved[first].group_saved_guid);
  }
  TabGroupSaver::Start(browser_->GetProfile(), std::move(to_save));
  // Pinned groups: runs of pinned tabs with a group, each keeping its id (sync knows the group by
  // it) unless this window has a group with that id already.
  for (const std::vector<size_t>& run : SavedTabGroups(saved)) {
    std::vector<tabs::TabInterface*> members;
    for (size_t i : run) {
      if (saved[i].pinned && added[i]) {
        members.push_back(added[i]);
      }
    }
    if (!members.empty()) {
      const SavedTab& first = saved[run.front()];
      const bool taken = pinned_groups_->Find(first.group_id) != nullptr;
      pinned_groups_->Create(members, PinnedGroup{.id = taken ? std::string() : first.group_id,
                                                  .title = first.group_title,
                                                  .color = first.group_color,
                                                  .collapsed = first.group_collapsed});
    }
  }
  // Split views too (after the groups: a split can sit inside a group).
  for (const std::vector<size_t>& split : SavedTabSplits(saved)) {
    std::vector<int> indices;
    for (size_t i : split) {
      if (const int index = added[i] ? model->GetIndexOfTab(added[i]) : -1; index >= 0) {
        indices.push_back(index);
      }
    }
    if (indices.size() != 2 || model->IsTabPinned(indices[0]) != model->IsTabPinned(indices[1]) ||
        model->GetSplitForTab(indices[0]) || model->GetSplitForTab(indices[1])) {
      continue;
    }
    std::ranges::sort(indices);  // RestoreSplit CHECKs that they are sorted
    const SavedTab& first = saved[split.front()];
    const auto layout = first.split_layout == static_cast<int>(split_tabs::SplitTabLayout::kStacked)
                            ? split_tabs::SplitTabLayout::kStacked
                            : split_tabs::SplitTabLayout::kSideBySide;
    model->RestoreSplit(split_tabs::SplitTabId::GenerateNew(), indices,
                        split_tabs::SplitTabVisualData(layout, first.split_ratio));
  }
  if (!show_active) {
    return added;
  }
  // Show the space's active tab (this loads it).
  const size_t active = ActiveSavedTab(saved);
  tabs::TabInterface* show = active < added.size() && added[active] ? added[active] : nullptr;
  if (!show) {
    const auto it = std::ranges::find_if(added, [](tabs::TabInterface* t) { return t; });
    show = it == added.end() ? nullptr : *it;
  }
  if (show) {
    model->ActivateTab(show);
  }
  return added;
}

void SidebarController::UnsaveTabGroups(const std::set<tab_groups::TabGroupId>& groups) {
  tab_groups::TabGroupSyncService* service =
      tab_groups::TabGroupSyncServiceFactory::GetForProfile(browser_->GetProfile());
  if (!service) {
    return;
  }
  for (const tab_groups::TabGroupId& id : groups) {
    if (service->GetGroup(id)) {
      service->UnsaveGroup(id);
    }
  }
}

void SidebarController::ParkTabs(const std::string& space_id,
                                 const std::vector<tabs::TabInterface*>& tabs,
                                 tabs::TabInterface* active,
                                 bool active_shown) {
  TabStripModel* model = browser_->GetTabStripModel();
  std::vector<int> indices;
  std::set<tab_groups::TabGroupId> groups;
  for (tabs::TabInterface* tab : tabs) {
    if (const int index = tab ? model->GetIndexOfTab(tab) : -1; index >= 0) {
      indices.push_back(index);
      if (const std::optional<tab_groups::TabGroupId> group = tab->GetGroup()) {
        groups.insert(*group);
      }
    }
  }
  if (indices.empty()) {
    return;
  }
  std::ranges::sort(indices);
  // Chromium's saved tab groups expect every group they track to be in some window: a parked
  // group is unsaved, and saved again when it comes back (UnparkSpace).
  UnsaveTabGroups(groups);
  ParkedSpace& store = detached_[space_id];
  if (active && std::ranges::find(tabs, active) != tabs.end()) {
    store.active = active->GetHandle();
  }
  {
    base::AutoReset<bool> parking(&parking_, true);
    for (auto& item : model->DetachTabsAndCollectionsForInsertion(indices)) {
      store.items.push_back(std::move(item));
    }
  }
  // Inactive spaces sleep: frozen pages run no scripts or timers, so nothing in them can reach
  // code that expects the tab to be in a window. The shown tab stays awake while its playing
  // video pops out (auto-PiP, docs/design.md §7.10), as does a tab whose video already did, and
  // each sleeps once its video is back.
  for (tabs::TabInterface* tab : store.Tabs()) {
    if (KeepAwakeForAutoPip(tab, browser_, active_shown && tab == active)) {
      continue;
    }
    tab->GetContents()->SetPageFrozen(true);
  }
}

tabs::TabInterface* SidebarController::UnparkSpace(ParkedSpace parked) {
  TabStripModel* model = browser_->GetTabStripModel();
  const std::vector<tabs::TabInterface*> parked_tabs = parked.Tabs();
  for (tabs::TabInterface* tab : parked_tabs) {
    ForgetParkedPip(tab->GetContents());
    tab->GetContents()->SetPageFrozen(false);
  }
  // As Chromium's own "move tabs to another window" does (chrome::MoveTabsToExistingWindow).
  for (auto& item : parked.items) {
    if (auto* tab = std::get_if<std::unique_ptr<DetachedTab>>(&item)) {
      const bool pinned = (*tab)->was_pinned_at_time_of_removal;
      model->InsertDetachedTabAt(model->count(), std::move((*tab)->tab),
                                 pinned ? AddTabTypes::ADD_PINNED : AddTabTypes::ADD_NONE);
    } else if (auto* collection = std::get_if<std::unique_ptr<DetachedTabCollection>>(&item)) {
      if (std::holds_alternative<std::unique_ptr<tabs::TabGroupTabCollection>>(
              (*collection)->collection_)) {
        model->InsertDetachedTabGroupAt(std::move(*collection), model->count());
      } else {
        const bool pinned = (*collection)->pinned_;
        model->InsertDetachedSplitTabAt(std::move(*collection),
                                        pinned ? model->IndexOfFirstNonPinnedTab() : model->count(),
                                        pinned);
      }
    }
  }
  // Its groups were unsaved while parked (see ParkTabs): save them again.
  std::vector<std::pair<tab_groups::TabGroupId, std::string>> groups;
  for (tabs::TabInterface* tab : parked_tabs) {
    if (const std::optional<tab_groups::TabGroupId> group = tab->GetGroup();
        group && std::ranges::none_of(groups, [&](const auto& g) { return g.first == *group; })) {
      groups.emplace_back(*group, std::string());
    }
  }
  TabGroupSaver::Start(browser_->GetProfile(), std::move(groups));
  tabs::TabInterface* active = parked.active.Get();
  if ((!active || model->GetIndexOfTab(active) < 0) && !parked_tabs.empty()) {
    active = parked_tabs.front();
  }
  return active;
}

void SidebarController::PrepareForRestoredTabs(const std::string& space_id,
                                               int selected_tab_index) {
  if (is_private_) {
    return;
  }
  // The tabs here now belong to the window's current space: save them. Session restore adds the
  // saved window's tabs right after this; FinishRestoredTabs then sorts the two sets out.
  save_timer_.Stop();
  SaveActiveTabs();
  restored_ = true;
  TabStripModel* model = browser_->GetTabStripModel();
  std::vector<tabs::TabHandle> old_tabs;
  for (tabs::TabInterface* tab : *model) {
    old_tabs.push_back(tab->GetHandle());
  }
  tabs::TabInterface* old_active = model->GetActiveTab();
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(&SidebarController::FinishRestoredTabs, GetWeakPtr(), space_id,
                                selected_tab_index, std::move(old_tabs),
                                old_active ? old_active->GetHandle() : tabs::TabHandle()));
}

std::vector<SidebarController::RestoredGroup> SidebarController::RestoredGroupsOf(
    const std::vector<tabs::TabInterface*>& tabs) const {
  const TabGroupModel* groups = browser_->GetTabStripModel()->group_model();
  tab_groups::TabGroupSyncService* service =
      tab_groups::TabGroupSyncServiceFactory::GetForProfile(browser_->GetProfile());
  std::vector<RestoredGroup> found;
  for (tabs::TabInterface* tab : tabs) {
    const std::optional<tab_groups::TabGroupId> id = tab ? tab->GetGroup() : std::nullopt;
    if (!id || !groups || !groups->ContainsTabGroup(*id) ||
        std::ranges::any_of(found, [&](const RestoredGroup& g) { return g.id == *id; })) {
      continue;
    }
    RestoredGroup group{*id, groups->GetTabGroup(*id)->visual_data()->title()};
    if (const std::optional<tab_groups::SavedTabGroup> saved =
            service ? service->GetGroup(*id) : std::nullopt) {
      group.saved_guid = saved->saved_guid().AsLowercaseString();
    }
    found.push_back(std::move(group));
  }
  return found;
}

std::vector<SidebarController::RestoredGroup> SidebarController::SavedGroupsOf(
    const std::string& space_id) const {
  const std::vector<SavedTab> saved = ReadSpaceTabs(*local_state(), space_id);
  std::vector<RestoredGroup> found;
  for (const std::vector<size_t>& run : SavedTabGroups(saved)) {
    const SavedTab& first = saved[run[0]];
    const std::optional<base::Token> token = base::Token::FromString(first.group_id);
    if (first.pinned || !token) {
      continue;  // pinned groups aren't Chromium's groups
    }
    found.push_back({tab_groups::TabGroupId::FromRawToken(*token), first.group_title,
                     first.group_saved_guid});
  }
  return found;
}

// static
std::vector<std::u16string> SidebarController::TitlesOf(const std::vector<RestoredGroup>& groups) {
  std::vector<std::u16string> titles;
  for (const RestoredGroup& group : groups) {
    titles.push_back(group.title);
  }
  return titles;
}

void SidebarController::KeepRestoredGroupIdsSoon(
    std::vector<RestoredGroup> copies,
    const std::vector<tabs::TabInterface*>& restored) {
  // Until then they are saved by the ids they had: sync knows them by those.
  const std::vector<RestoredGroup> restored_groups = RestoredGroupsOf(restored);
  for (const auto& [c, r] : PairRestoredGroups(TitlesOf(copies), TitlesOf(restored_groups))) {
    SetGroupKey(restored_groups[r].id, copies[c].id.ToString());
  }
  std::vector<tabs::TabHandle> handles;
  for (tabs::TabInterface* tab : restored) {
    handles.push_back(tab->GetHandle());
  }
  WhenTabGroupsReady::Run(
      browser_->GetProfile(),
      base::BindOnce(
          [](base::WeakPtr<SidebarController> self, std::vector<RestoredGroup> copies,
             std::vector<tabs::TabHandle> handles) {
            std::vector<tabs::TabInterface*> tabs;
            for (const tabs::TabHandle& handle : handles) {
              if (tabs::TabInterface* tab = handle.Get();
                  tab && self && self->browser_->GetTabStripModel()->GetIndexOfTab(tab) !=
                                     TabStripModel::kNoTab) {
                tabs.push_back(tab);
              }
            }
            if (self) {
              self->KeepRestoredGroupIds(copies, tabs);
            }
          },
          GetWeakPtr(), std::move(copies), std::move(handles)));
}

void SidebarController::KeepRestoredGroupIds(const std::vector<RestoredGroup>& copies,
                                             const std::vector<tabs::TabInterface*>& restored) {
  TabStripModel* model = browser_->GetTabStripModel();
  TabGroupModel* groups = model->group_model();
  const std::vector<RestoredGroup> restored_groups = RestoredGroupsOf(restored);
  VLOG(1) << "lb: restored groups " << restored_groups.size() << ", copies' " << copies.size();
  std::vector<TabGroupSaver::Group> to_save;
  for (const auto& [c, r] : PairRestoredGroups(TitlesOf(copies), TitlesOf(restored_groups))) {
    const tab_groups::TabGroupId old_id = copies[c].id;
    const tab_groups::TabGroupId new_id = restored_groups[r].id;
    if (old_id == new_id) {
      continue;
    }
    if (std::ranges::any_of(All(), [&](SidebarController* controller) {
          const TabGroupModel* other = controller->browser_->GetTabStripModel()->group_model();
          return other && other->ContainsTabGroup(old_id);
        })) {
      SetGroupKey(new_id, new_id.ToString());
      continue;  // a tab of the copy was kept, so its group stays
    }
    const tab_groups::TabGroupVisualData visuals = *groups->GetTabGroup(new_id)->visual_data();
    std::vector<int> indices;
    for (tabs::TabInterface* tab : restored) {
      if (tab->GetGroup() == new_id) {
        indices.push_back(model->GetIndexOfTab(tab));
      }
    }
    std::ranges::sort(indices);
    model->AddToGroupForRestore(indices, old_id);
    if (groups->ContainsTabGroup(old_id)) {
      model->ChangeTabGroupVisuals(old_id, visuals);
      to_save.emplace_back(old_id, copies[c].saved_guid);
    }
  }
  TabGroupSaver::Start(browser_->GetProfile(), std::move(to_save));
}

void SidebarController::FinishRestoredTabs(const std::string& space_id,
                                           int selected_tab_index,
                                           std::vector<tabs::TabHandle> old_tabs,
                                           tabs::TabHandle old_active) {
  TabStripModel* model = browser_->GetTabStripModel();
  std::set<tabs::TabInterface*> old_set;
  for (const tabs::TabHandle& handle : old_tabs) {
    if (tabs::TabInterface* tab = handle.Get()) {
      old_set.insert(tab);
    }
  }
  std::vector<tabs::TabInterface*> old, restored;
  for (tabs::TabInterface* tab : *model) {
    (old_set.contains(tab) ? old : restored).push_back(tab);
  }
  VLOG(1) << "lb: restored " << restored.size() << " tabs into " << space_id << ", active "
          << active_id_ << ", copies " << loaded_copies_.size();
  if (restored.empty()) {
    return;
  }
  // Session restore selects none of the tabs it adds to a window that has tabs already.
  tabs::TabInterface* selected =
      selected_tab_index >= 0 && static_cast<size_t>(selected_tab_index) < restored.size()
          ? restored[static_cast<size_t>(selected_tab_index)]
          : restored.front();
  const auto spaces = GetSpaces();
  const bool known = !space_id.empty() && std::ranges::any_of(spaces, [&](const Space& s) {
    return s.id == space_id && s.profile == GetProfileBaseName();
  });

  // What sync changed there after the session that comes back: its saved tabs have it.
  const std::set<std::string>* const closed =
      known ? ClosedWhileUnshown(*local_state(), space_id) : nullptr;

  if (known && space_id == active_id_) {
    // Same space: the restored tabs replace the copies LoadSavedTabs opened, if untouched since.
    // Anything else (tabs opened or navigated meanwhile) stays.
    std::vector<tabs::TabInterface*> copies;
    for (const auto& [handle, url] : loaded_copies_) {
      tabs::TabInterface* tab = handle.Get();
      if (tab && old_set.contains(tab) &&
          tab->GetContents()->GetController().GetEntryCount() <= 1 &&
          tab->GetContents()->GetLastCommittedURL() == url) {
        copies.push_back(tab);
      }
    }
    model->ActivateTab(selected);
    // Session restore gave its groups new ids: each takes back the id of the copy it replaces.
    const std::vector<RestoredGroup> copy_groups = RestoredGroupsOf(copies);
    CloseTabs(copies);
    KeepRestoredGroupIdsSoon(copy_groups, restored);
    // Tabs moved into the space from another profile's window just before it opened were among
    // the copies; the session that replaced them predates them.
    AddTabsMovedIn();
    if (closed) {
      ShowSyncedTabs(closed);
    }
  } else if (known && !IsSpaceInUse(space_id) && !explicit_space_) {
    // Another free space: the window moves to it, and its previous space's tabs are parked (as on
    // a space switch), not closed.
    model->ActivateTab(selected);
    ParkTabs(active_id_, old, old_active.Get(), /*active_shown=*/true);
    active_id_ = space_id;
    if (closed) {
      ShowSyncedTabs(closed);
    }
    SaveWindowSpace();
    ApplyTint();
    NotifyChanged();
  } else if (known && !IsSpaceInUse(space_id)) {
    // The user picked this window's space (the window was opened for it): keep it, and park the
    // restored tabs as their own space instead.
    ParkTabs(space_id, restored, selected, /*active_shown=*/false);
    if (closed) {
      ParkedWhileUnshown(space_id, *closed);
    }
  } else {
    // The restored space is shown or parked elsewhere, or gone: keep the tabs here (as Chromium
    // does), so nothing is lost. They are tabs of their own: sync knows the space's.
    model->ActivateTab(selected);
    for (tabs::TabInterface* tab : restored) {
      ForgetSyncId(tab);
    }
  }
  loaded_copies_.clear();
  if (SessionService* session =
          SessionServiceFactory::GetForProfileIfExisting(browser_->GetProfile())) {
    session->ResetFromCurrentBrowsers();
  }
}

// ---------------------------------------------------------------- spaces: switching

void SidebarController::RestoreSpace(const std::string& space_id) {
  if (is_private_) {
    return;
  }
  restored_ = true;
  const bool known = std::ranges::any_of(GetSpaces(), [&](const Space& s) {
    return s.id == space_id && s.profile == GetProfileBaseName();
  });
  // Shown by another window, and parked in none: the two shared it before (docs/ux.md §5), and
  // share it again once this window's tabs are in.
  const bool shared = known && OwnerOf(space_id) &&
                      OwnerOf(space_id)->GetProfileBaseName() == GetProfileBaseName() &&
                      std::ranges::none_of(All(), [&](const SidebarController* other) {
                        return ParkedIn(other, space_id) != nullptr;
                      });
  if (shared) {
    active_id_ = space_id;
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(
                       [](base::WeakPtr<SidebarController> self, std::string space_id) {
                         if (self && self->active_id_ == space_id) {
                           self->JoinSharedSpace();
                         }
                       },
                       GetWeakPtr(), space_id));
  } else if (known && !IsSpaceInUse(space_id)) {
    active_id_ = space_id;
    // Once the window's tabs are in, its groups take back their saved ids: session restore gave
    // each a new one, and sync knows a today group by its id.
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(
                       [](base::WeakPtr<SidebarController> self, std::string space_id) {
                         if (!self || self->active_id_ != space_id) {
                           return;
                         }
                         std::vector<tabs::TabInterface*> tabs;
                         for (tabs::TabInterface* tab : *self->browser_->GetTabStripModel()) {
                           tabs.push_back(tab);
                         }
                         self->KeepRestoredGroupIdsSoon(self->SavedGroupsOf(space_id), tabs);
                         // What sync changed since the session was saved, before the window saves
                         // its tabs over it.
                         if (const std::set<std::string>* closed =
                                 ClosedWhileUnshown(*self->local_state(), space_id)) {
                           self->ShowSyncedTabs(closed);
                         }
                       },
                       GetWeakPtr(), space_id));
  } else if (IsSpaceInUse(active_id_)) {
    // The saved space is shown or parked elsewhere, and so is the one picked for this window:
    // the restored tabs get a space of their own rather than doubling up another window's.
    active_id_ = FreeEmptySpace();
  } else {
    return;
  }
  VLOG(1) << "lb: restored window on space " << active_id_ << " (saved on " << space_id << ")";
  ApplyTint();
  NotifyChanged();
  SaveWindowSpace();
}

void SidebarController::ShowInPlaceOf(SidebarController* other) {
  ui::BaseWindow* window = browser_->GetWindow();
  if (other) {
    window->SetBounds(other->browser()->GetWindow()->GetBounds());
  }
  window->Show();
  window->Activate();
  if (other && other->GetProfileBaseName() != GetProfileBaseName()) {
    other->browser()->GetWindow()->Hide();
  }
}

void SidebarController::SwitchToOtherProfile(const Space& space) {
  // A window of the other profile that shows the space already.
  if (SidebarController* owner = OwnerOf(space.id)) {
    owner->ShowInPlaceOf(this);
    return;
  }
  // A window of that profile that holds the space's live tabs parked: switch it to the space.
  for (const auto& [browser, controller] : Registry()) {
    if (!controller->is_private_ && controller->GetProfileBaseName() == space.profile &&
        controller->detached_.contains(space.id)) {
      const auto spaces = controller->GetSpaces();
      const auto it =
          std::ranges::find_if(spaces, [&](const Space& s) { return s.id == space.id; });
      if (it != spaces.end()) {
        controller->ShowInPlaceOf(this);
        controller->SwitchTo(static_cast<size_t>(it - spaces.begin()));
        return;
      }
    }
  }
  ProfileManager* manager = g_browser_process->profile_manager();
  const base::FilePath path = manager->user_data_dir().AppendASCII(space.profile);
  auto open = base::BindOnce(
      [](base::WeakPtr<SidebarController> self, std::string space_id, std::string profile_name,
         Profile* profile) {
        if (!self || !profile) {
          return;
        }
        // Asked for twice while the profile loaded: the first opened its window.
        if (SidebarController* owner = self->OwnerOf(space_id)) {
          owner->ShowInPlaceOf(self.get());
          return;
        }
        PendingByProfile()[profile_name] = space_id;
        BrowserWindowCreateParams params(profile, /*from_user_gesture=*/true);
        params.initial_bounds = self->browser()->GetWindow()->GetBounds();
        BrowserWindowInterface* window = CreateBrowserWindow(std::move(params));
        if (!window) {
          PendingByProfile().erase(profile_name);
          return;
        }
        // A window needs a tab; LoadSavedTabs replaces it with the space's tabs.
        chrome::AddTabAt(window, GURL(), -1, /*foreground=*/true);
        if (SidebarController* controller = SidebarController::FromBrowser(window)) {
          controller->ShowInPlaceOf(self.get());
        } else {
          window->GetWindow()->Show();
        }
      },
      GetWeakPtr(), space.id, space.profile);
  if (Profile* profile = manager->GetProfileByPath(path)) {
    std::move(open).Run(profile);
  } else {
    manager->LoadProfileByPath(path, /*incognito=*/false, std::move(open));
  }
}

void SidebarController::SwitchTo(size_t index) {
  const auto spaces = GetSpaces();
  if (is_private_ || index >= spaces.size() || spaces[index].id == active_id_) {
    return;
  }
  const Space& target = spaces[index];
  if (target.profile != GetProfileBaseName()) {
    SwitchToOtherProfile(target);
    return;
  }
  // Another window of this profile shows it: this one shares it (its pinned tabs come from there).
  const bool target_shared = OwnerOf(target.id) != nullptr;
  const std::string target_id = target.id;
  TabStripModel* model = browser_->GetTabStripModel();
  save_timer_.Stop();
  SaveActiveTabs();

  // 1. Remember the outgoing tabs.
  std::vector<tabs::TabInterface*> outgoing;
  std::vector<tabs::TabHandle> outgoing_handles;
  for (int i = 0; i < model->count(); ++i) {
    outgoing.push_back(model->GetTabAtIndex(i));
    outgoing_handles.push_back(outgoing.back()->GetHandle());
  }

  // 2. Bring in the target space's tabs first: Chromium closes a window whose tab strip
  //    becomes empty, so the strip must never be empty in between. The space's last active tab
  //    is shown again (docs/ux.md §5).
  tabs::TabInterface* const outgoing_active = model->GetActiveTab();
  tabs::TabInterface* to_activate = nullptr;
  if (ParkedSpace parked = TakeParkedSpace(target_id, /*only_own=*/target_shared);
      !parked.items.empty()) {
    to_activate = UnparkSpace(std::move(parked));
  } else if (target_shared) {
    // Only its pinned tabs, which come below: a new tab to start with.
  } else if (const base::ListValue* list = SavedTabs(target_id)) {
    const std::vector<SavedTab> saved = SavedTabsFromList(*list);
    if (std::ranges::any_of(AddSavedTabs(saved), [](tabs::TabInterface* t) { return t; })) {
      to_activate = model->GetActiveTab();
    }
  }
  if (!to_activate) {
    content::WebContents* contents =
        chrome::AddAndReturnTabAt(browser_, GURL(), -1, /*foreground=*/true);
    to_activate = contents ? tabs::TabInterface::GetFromContents(contents) : nullptr;
  }
  if (to_activate) {
    model->ActivateTab(to_activate);
  }

  // 3. Park the outgoing tabs; they stay alive in this window until we come back. A space other
  //    windows still show keeps its tabs there instead (their pages go there).
  const tabs::TabHandle outgoing_active_handle =
      outgoing_active ? outgoing_active->GetHandle() : tabs::TabHandle();
  const bool shared = LeaveSharedSpace(outgoing_handles);
  if (shared) {
    outgoing.clear();
    for (const tabs::TabHandle& handle : outgoing_handles) {
      if (tabs::TabInterface* tab = handle.Get();
          tab && model->GetIndexOfTab(tab) != TabStripModel::kNoTab) {
        outgoing.push_back(tab);
      }
    }
  }
  ParkTabs(active_id_, outgoing, outgoing_active_handle.Get(), /*active_shown=*/true);

  const int direction = index > GetActiveIndex() ? 1 : -1;
  active_id_ = target_id;
  if (target_shared) {
    JoinSharedSpace();
  } else {
    ShowTabsSyncedWhileParked();
    ArchiveUnusedTabs();
  }
  SaveWindowSpace();
  // Chromium's session file still lists the tabs we detached (it expects a detached tab to land
  // in another window); rebuild it from the tab strips as they are now.
  if (SessionService* session =
          SessionServiceFactory::GetForProfileIfExisting(browser_->GetProfile())) {
    session->ResetFromCurrentBrowsers();
  }
  ApplyTint();
  NotifyChanged();
  for (Observer& observer : observers_) {
    observer.OnSpaceSwitched(direction);
  }
}

void SidebarController::SwitchBy(int step) {
  SwitchByKey({.step = step});
}

void SidebarController::SwitchByKey(const SpaceKey& key) {
  if (const std::optional<size_t> index = SpaceForKey(key, GetActiveIndex(), GetSpaces().size())) {
    SwitchTo(*index);
  }
}

void SidebarController::UpdateSpace(size_t index, const char* key, base::Value value) {
  if (is_private_) {
    return;
  }
  // `index` is into GetSpaces(), which skips malformed entries: find the entry by id.
  const auto spaces = GetSpaces();
  if (index >= spaces.size()) {
    return;
  }
  SetSpaceField(*local_state(), spaces[index].id, key, std::move(value));
}

void SidebarController::RenameSpace(size_t index, const std::string& name) {
  if (!name.empty()) {
    UpdateSpace(index, "name", base::Value(name));
  }
}

void SidebarController::MoveSpace(size_t from, size_t to) {
  if (is_private_) {
    return;
  }
  const auto spaces = GetSpaces();
  if (from < spaces.size()) {
    lb::MoveSpace(*local_state(), spaces[from].id, to);
  }
}

void SidebarController::SetSpaceIcon(size_t index, const std::string& icon) {
  UpdateSpace(index, "icon", base::Value(icon));
}

void SidebarController::SetSpaceHue(size_t index, int hue) {
  UpdateSpace(index, "hue", base::Value(hue));
  for (const auto& [browser, controller] : Registry()) {
    if (!controller->is_private_ && controller->GetActiveIndex() == index) {
      controller->ApplyTint();
    }
  }
}

void SidebarController::ApplyTint() {
  if (is_private_) {
    return;
  }
  // This window only: the profile's theme (and any installed theme extension) stays as it is.
  BrowserView* view = BrowserView::GetBrowserViewForBrowser(browser_);
  BrowserWidget* widget = view ? view->browser_widget() : nullptr;
  const std::optional<int> hue = ActiveSpaceHue();
  if (!widget || !hue) {
    return;  // the window isn't up yet; the constructor's posted task tints it
  }
  const SkColor colour = SpaceTint(*hue);
  if (widget->user_color_override() != colour) {
    widget->SetUserColorOverride(colour);
  }
}

std::vector<TabEntry> SidebarController::GetAllTabs() const {
  std::vector<TabEntry> result;
  auto add_live = [&](size_t space, tabs::TabInterface* tab, bool in_active_space) {
    content::WebContents* contents = tab->GetContents();
    result.push_back({space, TabRowTitle(tab, contents->GetTitle()), contents->GetTitle(),
                      contents->GetLastCommittedURL(), in_active_space, tab->GetHandle(),
                      std::nullopt});
  };
  const size_t active = GetActiveIndex();
  for (tabs::TabInterface* tab : *browser_->GetTabStripModel()) {
    add_live(active, tab, true);
  }
  if (is_private_) {
    return result;
  }

  const auto spaces = GetSpaces();
  const std::string profile = GetProfileBaseName();
  for (size_t s = 0; s < spaces.size(); ++s) {
    // Another profile's spaces' tabs aren't listed: they stay as separate as its history.
    if (s == active || !ListsSpaceTabs(profile, spaces[s].profile)) {
      continue;
    }
    // Live tabs: in a window that shows the space (each has all of them), or parked in any window.
    bool live = false;
    bool listed = false;
    for (const auto& [browser, controller] : Registry()) {
      if (controller->is_private_ || controller->GetProfileBaseName() != profile) {
        continue;
      }
      if (controller->active_id_ == spaces[s].id && !listed) {
        for (tabs::TabInterface* tab : *controller->browser()->GetTabStripModel()) {
          add_live(s, tab, false);
        }
        listed = true;
        live = true;
      }
      if (const ParkedSpace* parked = ParkedIn(controller, spaces[s].id)) {
        for (tabs::TabInterface* tab : parked->Tabs()) {
          add_live(s, tab, false);
        }
        live = true;
      }
    }
    if (live) {
      continue;
    }
    if (const base::ListValue* list = SavedTabs(spaces[s].id)) {
      const std::vector<SavedTab> saved = SavedTabsFromList(*list);
      for (size_t i = 0; i < saved.size(); ++i) {
        result.push_back({s,
                          // Saved, not loaded: asleep.
                          TabTitleToShow(SettleTabLink(saved[i].custom, saved[i].pinned, GURL()),
                                         saved[i].title, /*asleep=*/true),
                          saved[i].title, saved[i].url, false, tabs::TabHandle(), i});
      }
    }
  }
  return result;
}

void SidebarController::GoToTab(const TabEntry& entry) {
  // A live tab in another window (one showing its space): that window comes up on it.
  if (tabs::TabInterface* tab = entry.tab.Get()) {
    BrowserWindowInterface* window = tab->GetBrowserWindowInterface();
    if (window && window != browser_ &&
        window->GetTabStripModel()->GetIndexOfTab(tab) != TabStripModel::kNoTab) {
      window->GetTabStripModel()->ActivateTab(tab);
      window->GetWindow()->Activate();
      return;
    }
  }
  if (entry.space_index != GetActiveIndex()) {
    const auto spaces = GetSpaces();
    if (entry.space_index >= spaces.size()) {
      return;
    }
    const Space space = spaces[entry.space_index];
    SwitchTo(entry.space_index);
    if (active_id_ != space.id) {
      return;  // it opens in another profile's window, maybe only once that profile has loaded
    }
  }
  TabStripModel* model = browser_->GetTabStripModel();
  // A live tab: exactly that one (two tabs may show the same page).
  if (tabs::TabInterface* tab = entry.tab.Get(); tab && model->GetIndexOfTab(tab) >= 0) {
    model->ActivateTab(tab);
    return;
  }
  // A saved tab: the space's tabs come back in their saved order.
  if (entry.saved_index && static_cast<int>(*entry.saved_index) < model->count() &&
      model->GetWebContentsAt(static_cast<int>(*entry.saved_index))->GetLastCommittedURL() ==
          entry.url) {
    model->ActivateTabAt(static_cast<int>(*entry.saved_index));
    return;
  }
  for (tabs::TabInterface* tab : *model) {
    if (tab->GetContents()->GetLastCommittedURL() == entry.url) {
      model->ActivateTab(tab);
      return;
    }
  }
}

void SidebarController::SetShowCommandBarCallback(
    base::RepeatingCallback<void(CommandBarMode)> callback) {
  show_command_bar_ = std::move(callback);
}

bool SidebarController::ShowCommandBar(CommandBarMode mode) {
  command_bar_tab_ = tabs::TabHandle();  // a bar for no tab in particular
  return ShowCommandBarWithTab(mode);
}

bool SidebarController::ShowCommandBarWithTab(CommandBarMode mode) {
  if (!show_command_bar_) {
    return false;
  }
  show_command_bar_.Run(mode);
  return true;
}

bool SidebarController::ShowCommandBarForTab(CommandBarMode mode, tabs::TabInterface* tab) {
  if (!tab) {
    return false;
  }
  command_bar_tab_ = tab->GetHandle();
  return ShowCommandBarWithTab(mode);
}

// ---------------------------------------------------------------- spaces: create, delete

std::vector<ProfileChoice> SidebarController::GetProfiles() const {
  std::vector<ProfileChoice> result;
  ProfileManager* manager = g_browser_process->profile_manager();
  if (!manager) {
    return result;
  }
  for (ProfileAttributesEntry* entry :
       manager->GetProfileAttributesStorage().GetAllProfilesAttributesSortedForDisplay()) {
    result.push_back({entry->GetPath().BaseName().AsUTF8Unsafe(), DisplayName(*entry)});
  }
  return result;
}

void SidebarController::NewSpace() {
  if (!is_private_) {
    ShowNewSpaceDialog(this);
  }
}

// static
std::vector<std::pair<Space, bool>> SidebarController::GetSpacesForImport() {
  std::vector<std::pair<Space, bool>> result;
  PrefService* local_state = g_browser_process->local_state();
  for (Space space : ReadSpaces(*local_state, chrome::kInitialProfile)) {
    space.profile_name = ProfileDisplayName(space.profile);
    bool empty = true;
    bool shown = false;
    for (const auto& [browser, controller] : Registry()) {
      if (controller->is_private_) {
        continue;
      }
      if (controller->active_id_ == space.id) {
        shown = true;
        for (tabs::TabInterface* tab : *browser->GetTabStripModel()) {
          // First run's welcome page leaves the first space empty too (docs/ux.md §13).
          content::WebContents* contents = tab->GetContents();
          empty = empty && !contents->GetController().CanGoBack() &&
                  IsUntouchedTabUrl(contents->GetVisibleURL());
        }
      } else if (auto it = controller->detached_.find(space.id);
                 it != controller->detached_.end() && !it->second.items.empty()) {
        empty = false;
      }
    }
    if (!shown) {
      empty = empty && AreUntouchedTabs(ReadSpaceTabs(*local_state, space.id));
    }
    result.emplace_back(std::move(space), empty);
  }
  return result;
}

// static
void SidebarController::AddImportedSpace(const Space& space, const std::vector<SavedTab>& tabs) {
  PrefService* local_state = g_browser_process->local_state();
  lb::AppendSpace(*local_state, space);
  WriteSpaceTabs(*local_state, space.id, tabs);
}

// static
void SidebarController::AddImportedTabs(const std::string& space_id,
                                        const std::vector<SavedTab>& tabs) {
  for (const auto& [browser, controller] : Registry()) {
    if (!controller->is_private_ && controller->active_id_ == space_id) {
      // Pinned tabs land after the pinned ones, today tabs at the end: the tab strip keeps
      // pinned tabs first. None is shown, so none loads.
      controller->AddSavedTabs(tabs, /*show_active=*/false);
      controller->ScheduleSave();
      return;
    }
  }
  AddSpaceTabs(*g_browser_process->local_state(), space_id, tabs);
}

void SidebarController::MoveTabsToSpace(const std::vector<tabs::TabInterface*>& tabs,
                                        const std::string& space_id) {
  const std::vector<Space> spaces = GetSpaces();
  const auto space =
      std::ranges::find_if(spaces, [&](const Space& s) { return s.id == space_id; });
  if (is_private_ || space_id == active_id_ || space == spaces.end()) {
    return;
  }
  TabStripModel* model = browser_->GetTabStripModel();
  std::vector<tabs::TabInterface*> moving;
  for (tabs::TabInterface* tab : tabs) {
    if (tab && model->GetIndexOfTab(tab) != TabStripModel::kNoTab) {
      moving.push_back(tab);
    }
  }
  if (moving.empty()) {
    return;
  }
  // The one the space shows once they are there: the first of them.
  const tabs::TabHandle first = moving.front()->GetHandle();
  const GURL first_url = moving.front()->GetContents()->GetLastCommittedURL();
  save_timer_.Stop();
  // A tab of a shared space that holds only a copy takes its page from the window that has it
  // open: the page goes with it, rather than closing there.
  TakePagesHere(moving);
  // They leave their split views, tab groups and pinned groups.
  std::set<split_tabs::SplitTabId> splits;
  std::vector<int> grouped;
  for (tabs::TabInterface* tab : moving) {
    if (const std::optional<split_tabs::SplitTabId> split = tab->GetSplit()) {
      splits.insert(*split);
    }
    if (tab->GetGroup()) {
      grouped.push_back(model->GetIndexOfTab(tab));
    }
  }
  for (const split_tabs::SplitTabId& split : splits) {
    if (model->ContainsSplit(split)) {
      model->RemoveSplit(split);
    }
  }
  if (!grouped.empty()) {
    model->RemoveFromGroup(grouped);
  }
  pinned_groups_->RemoveFromGroups(moving);
  // The window keeps a tab: Chromium closes a window whose strip empties.
  if (moving.size() == static_cast<size_t>(model->count())) {
    chrome::AddTabAt(browser_, GURL(), -1, /*foreground=*/true);
  }
  if (space->profile != GetProfileBaseName()) {
    MoveTabsToOtherProfile(moving, *space);
    return;
  }

  SidebarController* owner = OwnerOf(space_id);
  if (owner && owner->GetProfileBaseName() != GetProfileBaseName()) {
    owner = nullptr;
  }
  // A window with the space's tabs parked; else this one parks them: the tabs stay alive, as
  // they are, and nothing has to close (a page asking before it is left could keep it here too).
  SidebarController* holder = this;
  for (const auto& [browser, controller] : Registry()) {
    if (!controller->is_private_ && controller->GetProfileBaseName() == GetProfileBaseName() &&
        ParkedIn(controller, space_id)) {
      holder = controller;
      break;
    }
  }
  switch (MoveDestinationFor(owner != nullptr)) {
    case MoveDestination::kWindow: {
      // A window shows the space: the tabs move into it, alive.
      TabStripModel* target = owner->browser()->GetTabStripModel();
      for (tabs::TabInterface* tab : moving) {
        const bool pinned = tab->IsPinned();
        std::unique_ptr<tabs::TabModel> detached =
            model->DetachTabAtForInsertion(model->GetIndexOfTab(tab));
        target->InsertDetachedTabAt(pinned ? target->IndexOfFirstNonPinnedTab() : target->count(),
                                    std::move(detached),
                                    pinned ? AddTabTypes::ADD_PINNED : AddTabTypes::ADD_NONE);
      }
      owner->ScheduleSave();
      break;
    }
    case MoveDestination::kParked: {
      // No window shows the space: the tabs join its parked tabs, frozen, and are written into
      // its saved tabs, as parking a space writes them, so a restart keeps them there.
      // Their records, before they leave the strip (and before the saved tabs below are read).
      const std::vector<SavedTab> records = SavedTabsOf(moving, /*mark_active=*/false);
      // A space only saved is parked here first with its saved tabs (unloaded, as a switch to it
      // and back would leave it), so they still come back with it.
      if (holder == this && !ParkedIn(this, space_id)) {
        if (const base::ListValue* list = SavedTabs(space_id)) {
          const std::vector<SavedTab> saved = SavedTabsFromList(*list);
          const std::vector<tabs::TabInterface*> added = AddSavedTabs(saved, /*show_active=*/false);
          std::vector<tabs::TabInterface*> opened;
          std::ranges::copy_if(added, std::back_inserter(opened),
                               [](tabs::TabInterface* tab) { return tab != nullptr; });
          const size_t active = ActiveSavedTab(saved);
          ParkTabs(space_id, opened, active < added.size() ? added[active] : nullptr,
                   /*active_shown=*/false);
        }
      }
      ParkedSpace& parked = holder->detached_[space_id];
      // Parked pinned tabs come first, as the strip keeps them when the space comes back.
      std::ranges::stable_sort(moving, [](tabs::TabInterface* a, tabs::TabInterface* b) {
        return a->IsPinned() && !b->IsPinned();
      });
      for (tabs::TabInterface* tab : moving) {
        std::vector<
            std::variant<std::unique_ptr<DetachedTab>, std::unique_ptr<DetachedTabCollection>>>
            items;
        {
          base::AutoReset<bool> parking(&parking_, true);
          items = model->DetachTabsAndCollectionsForInsertion({model->GetIndexOfTab(tab)});
        }
        for (auto& item : items) {
          parked.items.push_back(std::move(item));
        }
        tab->GetContents()->SetPageFrozen(true);
      }
      AddSpaceTabs(*local_state(), space_id, records);
      // Chromium's session file still lists the detached tabs in this window (see SwitchTo).
      if (SessionService* session =
              SessionServiceFactory::GetForProfileIfExisting(browser_->GetProfile())) {
        session->ResetFromCurrentBrowsers();
      }
      break;
    }
  }
  ScheduleSave();
  // The space opens on the first of them: the window showing it comes up on it, or this one
  // switches to the space (GoToTab).
  const std::vector<Space> now = GetSpaces();
  for (size_t i = 0; i < now.size(); ++i) {
    if (now[i].id == space_id) {
      TabEntry entry;
      entry.space_index = i;
      entry.url = first_url;
      entry.in_active_space = false;
      entry.tab = first;
      GoToTab(entry);
      break;
    }
  }
}

void SidebarController::MoveTabsToOtherProfile(const std::vector<tabs::TabInterface*>& tabs,
                                               const Space& space) {
  TabStripModel* model = browser_->GetTabStripModel();
  // A page can't change profile: the tabs go from here at once, with no leave-page question that
  // could keep one here as well, and open there from their addresses.
  const std::vector<SavedTab> records = SavedTabsOf(tabs, /*mark_active=*/false);
  for (tabs::TabInterface* tab : tabs) {
    if (const int index = model->GetIndexOfTab(tab); index != TabStripModel::kNoTab) {
      model->DetachAndDeleteWebContentsAt(index);
    }
  }
  ScheduleSave();
  const std::vector<Space> spaces = GetSpaces();
  const auto it = std::ranges::find_if(spaces, [&](const Space& s) { return s.id == space.id; });
  if (it == spaces.end()) {
    return;
  }
  const size_t index = static_cast<size_t>(it - spaces.begin());
  // Into its saved tabs, the first as its active tab, for the window that opens on it; and kept
  // for that window in case Chromium restores the profile's last session into it, which replaces
  // what it opened from the saved tabs (FinishRestoredTabs).
  const auto save_for_window = [&] {
    MoveIntoSpaceTabs(*local_state(), space.id, records);
    auto& moved = TabsMovedIn()[space.id];
    moved.insert(moved.end(), records.begin(), records.end());
  };
  // A window of that profile that shows the space, or holds its tabs parked, takes them: switch to
  // it first (which shows the parked ones), then add them there and show the first.
  const bool live = std::ranges::any_of(Registry(), [&](const auto& entry) {
    return !entry.second->is_private_ && entry.second->GetProfileBaseName() == space.profile &&
           entry.second->HasSpace(space.id);
  });
  if (!live) {
    save_for_window();
    SwitchTo(index);
    return;
  }
  SwitchTo(index);
  SidebarController* owner = OwnerOf(space.id);
  if (!owner || owner->GetProfileBaseName() != space.profile) {
    save_for_window();  // nothing may be lost, whatever the switch did
    return;
  }
  const std::vector<tabs::TabInterface*> added =
      owner->AddSavedTabs(records, /*show_active=*/false);
  TabStripModel* theirs = owner->browser()->GetTabStripModel();
  if (!added.empty() && added.front()) {
    theirs->ActivateTabAt(theirs->GetIndexOfTab(added.front()));
  }
  owner->ScheduleSave();
}

void SidebarController::AddTabsMovedIn() {
  const auto it = TabsMovedIn().find(active_id_);
  if (it == TabsMovedIn().end()) {
    return;
  }
  const std::vector<SavedTab> moved = std::move(it->second);
  TabsMovedIn().erase(it);
  const std::vector<tabs::TabInterface*> added = AddSavedTabs(moved, /*show_active=*/false);
  TabStripModel* model = browser_->GetTabStripModel();
  if (!added.empty() && added.front()) {
    model->ActivateTabAt(model->GetIndexOfTab(added.front()));
  }
  ScheduleSave();
}

bool SidebarController::HasSpace(const std::string& space_id) const {
  return active_id_ == space_id || ParkedIn(this, space_id);
}

void SidebarController::CreateSpace(const std::string& name,
                                    const std::string& icon,
                                    int hue,
                                    const std::string& profile,
                                    const std::u16string& new_profile_name) {
  if (is_private_ || name.empty()) {
    return;
  }
  auto add = [](base::WeakPtr<SidebarController> self, Space space) {
    if (!self) {
      return;
    }
    self->AppendSpace(space);
    // It opens on the welcome page, as the first window does (docs/ux.md §5).
    WriteSpaceTabs(*g_browser_process->local_state(), space.id, NewSpaceTabs());
    const auto spaces = self->GetSpaces();
    for (size_t i = 0; i < spaces.size(); ++i) {
      if (spaces[i].id == space.id) {
        self->SwitchTo(i);
      }
    }
  };
  Space space{base::Uuid::GenerateRandomV4().AsLowercaseString(), name, icon, hue, profile, u""};
  if (!profile.empty()) {
    add(GetWeakPtr(), std::move(space));
    return;
  }
  // A new profile first; the space goes into it once it exists.
  ProfileManager* manager = g_browser_process->profile_manager();
  ProfileManager::CreateMultiProfileAsync(
      new_profile_name.empty() ? base::UTF8ToUTF16(name) : new_profile_name,
      manager->GetProfileAttributesStorage().ChooseAvatarIconIndexForNewProfile(),
      /*is_hidden=*/false,
      base::BindOnce(
          [](decltype(add) add, base::WeakPtr<SidebarController> self, Space space,
             Profile* created) {
            if (!created) {
              LOG(ERROR) << "lb: could not create a profile for the new space";
              return;
            }
            space.profile = created->GetBaseName().AsUTF8Unsafe();
            add(self, std::move(space));
          },
          add, GetWeakPtr(), std::move(space)));
}

std::optional<std::vector<std::pair<SidebarController*, size_t>>>
SidebarController::MovesForDeleting(size_t index) const {
  const auto spaces = GetSpaces();
  if (is_private_ || spaces.size() < 2 || index >= spaces.size()) {
    return std::nullopt;
  }
  // Every window showing the space moves to another space of the same profile: the first one no
  // window shows, else the first one (the windows then share it, docs/ux.md §5).
  auto shown = [](const std::string& space_id) {
    return std::ranges::any_of(Registry(), [&](const auto& entry) {
      return !entry.second->is_private_ && entry.second->active_id_ == space_id;
    });
  };
  std::optional<size_t> target;
  for (size_t i = 0; i < spaces.size(); ++i) {
    if (i == index || spaces[i].profile != spaces[index].profile) {
      continue;
    }
    if (!shown(spaces[i].id)) {
      target = i;
      break;
    }
    if (!target) {
      target = i;
    }
  }
  std::vector<std::pair<SidebarController*, size_t>> moves;
  for (const auto& [browser, controller] : Registry()) {
    if (!controller->is_private_ && controller->active_id_ == spaces[index].id) {
      if (!target) {
        return std::nullopt;  // nowhere to move this window
      }
      moves.emplace_back(controller, *target);
    }
  }
  return moves;
}

void SidebarController::StartRename(size_t index) {
  const auto spaces = GetSpaces();
  if (is_private_ || index >= spaces.size()) {
    return;
  }
  const std::string id = spaces[index].id;
  // Another window of this profile shows it: renamed there, without moving this window.
  if (SidebarController* owner = OwnerOf(id);
      id != active_id_ && owner && owner->GetProfileBaseName() == GetProfileBaseName()) {
    owner->browser()->GetWindow()->Activate();
    owner->ShowCommandBar(CommandBarMode::kRenameSpace);
    return;
  }
  SwitchTo(index);
  if (active_id_ == id) {
    ShowCommandBar(CommandBarMode::kRenameSpace);
  }
  // A space of another profile opens in that profile's window, maybe only once the profile has
  // loaded; rename it there.
}

bool SidebarController::CanDeleteSpace(size_t index) const {
  return MovesForDeleting(index).has_value();
}

void SidebarController::DeleteSpace(size_t index) {
  const std::optional<std::vector<std::pair<SidebarController*, size_t>>> moves =
      MovesForDeleting(index);
  if (!moves) {
    return;
  }
  const std::string id = GetSpaces()[index].id;
  // The deleted space's tabs end up detached in those windows and are dropped below.
  for (const auto& [controller, target] : *moves) {
    controller->SwitchTo(target);
  }
  for (const auto& [browser, controller] : Registry()) {
    controller->detached_.erase(id);
  }
  lb::RemoveSpace(*local_state(), id);
}

// ---------------------------------------------------------------- demo data

void SidebarController::SeedDemoData() {
  // A second space to switch to, except for the import demos, which start from a fresh
  // profile's one space.
  const bool import_demo = base::CommandLine::ForCurrentProcess()
                               ->GetSwitchValueASCII(kDemoSwitch)
                               .starts_with("import");
  if (GetSpaces().size() == 1 && !import_demo) {
    Space work{base::Uuid::GenerateRandomV4().AsLowercaseString(),
               "Work",
               SpaceIcons()[1],
               28,
               GetProfileBaseName(),
               u""};
    AppendSpace(work);
    base::ListValue tabs;
    tabs.Append(SavedTabToDict({GURL("https://news.ycombinator.com/"), u"Hacker News", true}));
    tabs.Append(SavedTabToDict({GURL("https://example.org/"), u"Example", false}));
    ScopedDictPrefUpdate(*local_state(), kSpaceTabsPref)->Set(work.id, std::move(tabs));
  }
  // Switch to the second space once, so a snapshot shows a real switch; then run the mode's demo
  // (modes: chromium/lb/README.md).
  const std::string demo = base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII(kDemoSwitch);
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
      FROM_HERE,
      base::BindOnce(
          [](base::WeakPtr<SidebarController> self, std::string demo) {
            if (!self) {
              return;
            }
            if (demo == "restore-after-crash") {
              // What the crash bubble's Restore button does.
              SessionRestore::RestoreSessionAfterCrash(self->browser());
              return;
            }
            // These demos run in the space the window opened with: they open their own tabs.
            if (demo == "ad-blocker") {
              RunAdBlockerDemo(self->browser());
              return;
            }
            if (demo == "peek") {
              RunPeekDemo(self->browser());
              return;
            }
            if (demo == "sync") {
              RunSyncDemo(self->browser()->GetProfile());
              return;
            }
            if (demo == "lock" || demo == "lock-start") {
              RunLockDemo(self->browser(), /*locked_at_start=*/demo == "lock-start");
              return;
            }
            if (demo == "sync-notice") {
              RunSyncNoticeDemo(self->browser());
              return;
            }
            if (demo == "sync-pins") {
              RunPinnedSyncDemo(self->browser());
              return;
            }
            if (demo == "sync-profiles") {
              RunProfileSyncDemo();
              return;
            }
            if (demo == "sync-settings") {
              RunSettingsSyncDemo(self->browser()->GetProfile());
              return;
            }
            if (demo == "sync-send") {
              RunSendSyncDemo(self->browser());
              return;
            }
            if (demo == "sync-tabs") {
              RunTabsSyncDemo(self->browser());
              return;
            }
            if (demo == "sync-kinds") {
              RunKindsSyncDemo(self->browser());
              return;
            }
            if (demo == "sync-dialog" || demo == "sync-pairing" || demo == "sync-join" ||
                demo == "sync-type" || demo == "sync-offer" || demo == "sync-phrase" ||
                demo == "sync-restore" || demo == "sync-data" || demo == "sync-turn-on" ||
                demo == "sync-remove") {
              RunSyncDialogDemo(self->browser(), demo == "sync-pairing" ? SyncDialogDemo::kAddDevice
                                                 : demo == "sync-join"  ? SyncDialogDemo::kJoin
                                                 : demo == "sync-type"  ? SyncDialogDemo::kType
                                                 : demo == "sync-offer" ? SyncDialogDemo::kOffer
                                                 : demo == "sync-phrase" ? SyncDialogDemo::kPhrase
                                                 : demo == "sync-restore"
                                                     ? SyncDialogDemo::kRestore
                                                 : demo == "sync-data" ? SyncDialogDemo::kData
                                                 : demo == "sync-turn-on"
                                                     ? SyncDialogDemo::kTurnOn
                                                 : demo == "sync-remove" ? SyncDialogDemo::kRemove
                                                     : SyncDialogDemo::kOpen);
              return;
            }
            if (MaybeRunExtensionsDemo(self->browser(), demo)) {
              return;  // Modes: lb/browser/extensions/extensions_demo.h.
            }
            if (MaybeRunSettingsDemo(self->browser(), demo)) {
              return;  // Modes: lb/browser/settings/settings_demo.h.
            }
            if (MaybeRunImportDemo(self->browser(), demo)) {
              return;  // Modes: lb/browser/importer/import_demo.h.
            }
            if (MaybeRunPinnedGroupsDemo(self->browser(), demo)) {
              return;  // Modes: lb/browser/ui/views/sidebar/pinned_groups_demo.h.
            }
            if (MaybeRunSidebarEditsDemo(self->browser(), demo)) {
              return;  // Modes: lb/browser/ui/views/sidebar/sidebar_edits_demo.h.
            }
            if (demo == "archive") {
              RunArchiveDemo(self->browser());
              return;
            }
            if (demo == "tab-search") {
              RunTabSearchDemo(self->browser());
              return;
            }
#if BUILDFLAG(IS_MAC)
            if (demo == "spaces-menu") {
              RunSpacesMenuDemo(self->browser());
              return;
            }
            if (demo == "space-keys") {
              RunSpaceKeysDemo(self->browser());
              return;
            }
#endif
            if (demo == "space-order") {
              RunSpaceOrderDemo(self->browser());
              return;
            }
            if (demo == "sidebar-header") {
              RunSidebarHeaderDemo(self->browser());
              return;
            }
            if (demo == "little-window-menu") {
              RunLittleWindowMenuDemo(self->browser());
              return;
            }
#if BUILDFLAG(IS_LINUX)
            if (demo == "quit-warning") {
              RunQuitWarningDemo(self->browser());
              return;
            }
#endif
            if (demo == "element-hiding") {
              RunElementHidingDemo(self->browser());
              return;
            }
            if (demo == "widevine") {
              RunWidevineDemo(self->browser());
              return;
            }
            if (demo == "tracking-params") {
              RunTrackingParamsDemo(self->browser());
              return;
            }
            if (demo == "auto-pip") {
              RunAutoPipDemo(self->browser());
              return;
            }
            if (demo == "space-avatar") {
              RunSpaceAvatarDemo(self->browser());
              return;
            }
            self->SwitchTo(1);
            if (demo == "command-bar") {
              chrome::ExecuteCommand(self->browser(), IDC_NEW_TAB);
            } else if (demo == "collapsed") {
              if (auto* strip = tabs::VerticalTabStripStateController::From(self->browser())) {
                strip->RequestCollapse(true);
              }
            } else if (demo == "new-space") {
              self->NewSpace();
            } else if (demo == "new-profile") {
              // What the dialog's Create does with "New profile…": a new profile and a space in
              // it, which opens that profile's window in place of this one.
              self->CreateSpace("Client", SpaceIcons()[2], 330, std::string(), u"Client");
            } else if (demo == "reopen-window") {
              // Open a second window (it shares the first window's space), give it a page, close
              // it and reopen it through tab restore, as an extension can: it must come back on
              // that space, not on a new one.
              BrowserWindowInterface* other = chrome::OpenEmptyWindow(
                  self->browser()->GetProfile(), /*should_trigger_session_restore=*/false);
              if (!other) {
                return;
              }
              chrome::AddAndReturnTabAt(other, GURL("https://example.com/"), -1, true);
              base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                  FROM_HERE,
                  base::BindOnce(
                      [](base::WeakPtr<SidebarController> self,
                         base::WeakPtr<SidebarController> other) {
                        if (!self || !other) {
                          return;
                        }
                        VLOG(1) << "lb: closing the window on space " << other->GetActiveSpaceId();
                        other->browser()->GetWindow()->Close();
                        base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                            FROM_HERE,
                            base::BindOnce(
                                [](base::WeakPtr<SidebarController> self) {
                                  if (self) {
                                    chrome::ExecuteCommand(self->browser(), IDC_RESTORE_TAB);
                                  }
                                },
                                self),
                            base::Seconds(2));
                      },
                      self,
                      SidebarController::FromBrowser(other)
                          ? SidebarController::FromBrowser(other)->GetWeakPtr()
                          : base::WeakPtr<SidebarController>()),
                  base::Seconds(3));
            } else if (demo == "tab-group") {
              // Group the Work space's last tab, leave the space and come back: the group must
              // survive (parked whole) and be saved with the space's tabs.
              base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                  FROM_HERE,
                  base::BindOnce(
                      [](base::WeakPtr<SidebarController> self) {
                        if (!self) {
                          return;
                        }
                        TabStripModel* model = self->browser()->GetTabStripModel();
                        if (!model->SupportsTabGroups() || model->count() < 1) {
                          return;
                        }
                        const tab_groups::TabGroupId group =
                            model->AddToNewGroup({model->count() - 1});
                        model->ChangeTabGroupVisuals(
                            group, tab_groups::TabGroupVisualData(
                                       u"Research", tab_groups::TabGroupColorId::kGreen));
                        self->SwitchTo(0);
                        self->SwitchTo(1);
                      },
                      self),
                  base::Seconds(2));
            } else if (demo == "group-colour" || demo == "group-close") {
              // A new group must take the space's colour; "group-close" then closes it, which
              // must leave no saved group behind (the log shows the count before and after).
              base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                  FROM_HERE, base::BindOnce(&DemoGroupColour, self, demo == "group-close"),
                  base::Seconds(2));
            } else if (demo == "split") {
              // Put Work's last tab side by side with a new page, leave the space and come
              // back: the split must survive and be saved with the space's tabs.
              base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                  FROM_HERE,
                  base::BindOnce(
                      [](base::WeakPtr<SidebarController> self) {
                        if (!self) {
                          return;
                        }
                        TabStripModel* model = self->browser()->GetTabStripModel();
                        const int last = model->count() - 1;
                        content::WebContents* added =
                            chrome::AddAndReturnTabAt(self->browser(), GURL("https://example.com/"),
                                                      -1, /*foreground=*/false);
                        const int other = added ? model->GetIndexOfWebContents(added) : -1;
                        if (last < 0 || other < 0 || model->IsTabPinned(last)) {
                          return;
                        }
                        model->ActivateTabAt(last);
                        model->AddToNewSplit({last, other},
                                             split_tabs::SplitTabVisualData(
                                                 split_tabs::SplitTabLayout::kSideBySide, 0.5),
                                             split_tabs::SplitTabCreatedSource::kTabContextMenu);
                        self->SwitchTo(0);
                        self->SwitchTo(1);
                      },
                      self),
                  base::Seconds(2));
            } else if (demo == "pinned-sleep" || demo == "pinned-remove" || demo == "pinned-wake") {
              // Pin Work's last tab, show it and press Cmd+W: it must stay pinned and in place,
              // asleep, with another tab shown. "pinned-remove" then closes the sleeping tab
              // (its "−" button), which must remove it. With --lb-demo-url=<url> the tab is a
              // new one showing <url> (for example a page playing media), given time to load.
              const std::string demo_url =
                  base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII("lb-demo-url");
              if (!demo_url.empty()) {
                chrome::AddAndReturnTabAt(self->browser(), GURL(demo_url), -1,
                                          /*foreground=*/true);
              }
              base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                  FROM_HERE,
                  base::BindOnce(
                      [](base::WeakPtr<SidebarController> self, int mode) {
                        if (!self) {
                          return;
                        }
                        TabStripModel* model = self->browser()->GetTabStripModel();
                        if (model->count() < 2) {
                          return;
                        }
                        const int index = model->SetTabPinned(model->count() - 1, true);
                        model->ActivateTabAt(index);
                        tabs::TabInterface* tab = model->GetTabAtIndex(index);
                        const int count = model->count();
                        chrome::ExecuteCommand(self->browser(), IDC_CLOSE_TAB);
                        base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                            FROM_HERE,
                            base::BindOnce(
                                [](base::WeakPtr<SidebarController> self,
                                   tabs::TabInterface::Handle handle, int count, int mode) {
                                  if (!self) {
                                    return;
                                  }
                                  TabStripModel* model = self->browser()->GetTabStripModel();
                                  tabs::TabInterface* tab = handle.Get();
                                  VLOG(1) << "pinned-sleep: kept=" << (tab != nullptr)
                                          << " pinned=" << (tab && tab->IsPinned())
                                          << " count_same=" << (model->count() == count)
                                          << " shown_other=" << (model->GetActiveTab() != tab)
                                          << " discarded="
                                          << (tab && tab->GetContents()->WasDiscarded());
                                  LogPinnedRows(self->browser());
                                  if (!tab || mode == 0) {
                                    return;
                                  }
                                  if (mode == 2) {
                                    // Click the sleeping tab: it must load again.
                                    model->ActivateTabAt(model->GetIndexOfTab(tab));
                                    base::SingleThreadTaskRunner::GetCurrentDefault()
                                        ->PostDelayedTask(
                                            FROM_HERE,
                                            base::BindOnce(
                                                [](base::WeakPtr<SidebarController> self,
                                                   tabs::TabInterface::Handle handle) {
                                                  tabs::TabInterface* tab = handle.Get();
                                                  if (!self || !tab) {
                                                    return;
                                                  }
                                                  content::WebContents* contents =
                                                      tab->GetContents();
                                                  VLOG(1) << "pinned-wake: loaded="
                                                          << (!contents->WasDiscarded() &&
                                                              contents->GetPrimaryMainFrame()
                                                                  ->IsRenderFrameLive())
                                                          << " committed="
                                                          << contents->GetLastCommittedURL().spec();
                                                  LogPinnedRows(self->browser());
                                                },
                                                self, handle),
                                            base::Seconds(2));
                                    return;
                                  }
                                  model->CloseWebContentsAt(
                                      model->GetIndexOfTab(tab),
                                      TabCloseTypes::CLOSE_USER_GESTURE |
                                          TabCloseTypes::CLOSE_CREATE_HISTORICAL_TAB);
                                  VLOG(1) << "pinned-remove: removed=" << !handle.Get()
                                          << " count_one_less=" << (model->count() == count - 1);
                                },
                                self, tab->GetHandle(), count, mode),
                            base::Seconds(1));
                      },
                      self,
                      demo == "pinned-remove" ? 1
                      : demo == "pinned-wake" ? 2
                                              : 0),
                  base::Seconds(demo_url.empty() ? 2 : 6));
            } else if (demo == "drag-pins") {
              // Drag tabs across the "Tabs" heading both ways, into and out of a tab group,
              // and cancel one drag, each as one quick move; log the tabs after each step.
              TabStripModel* model = self->browser()->GetTabStripModel();
              for (const char* url : {"https://example.com/?a", "https://example.com/?b"}) {
                chrome::AddAndReturnTabAt(self->browser(), GURL(url), -1, /*foreground=*/false);
              }
              if (model->SupportsTabGroups() && model->count() >= 4) {
                model->AddToNewGroup({model->count() - 2, model->count() - 1});
              }
              auto step = [](base::WeakPtr<SidebarController> self, int which) {
                if (!self) {
                  return;
                }
                BrowserWindowInterface* browser = self->browser();
                TabStripModel* model = browser->GetTabStripModel();
                auto center_y = [&](int index) {
                  TabView* row = FindTabViewForDemo(browser, model->GetTabAtIndex(index));
                  return row ? row->GetBoundsInScreen().CenterPoint().y() : 0;
                };
                const int first_unpinned = model->IndexOfFirstNonPinnedTab();
                const int last = model->count() - 1;
                switch (which) {
                  case 0: {  // An unpinned tab up onto the first pinned row.
                    LogTabs(browser, "start");
                    SimulateTabDragForDemo(browser, model->GetTabAtIndex(first_unpinned),
                                           DragPathForDemo(center_y(first_unpinned), center_y(0)),
                                           true);
                    LogTabs(browser, "unpinned->pinned");
                    break;
                  }
                  case 1: {  // The last pinned tab down onto the last tab (in the group).
                    SimulateTabDragForDemo(
                        browser, model->GetTabAtIndex(first_unpinned - 1),
                        DragPathForDemo(center_y(first_unpinned - 1), center_y(last)), true);
                    LogTabs(browser, "pinned->group");
                    break;
                  }
                  case 2: {  // A grouped tab up onto the first pinned row.
                    SimulateTabDragForDemo(browser, model->GetTabAtIndex(last),
                                           DragPathForDemo(center_y(last), center_y(0)), true);
                    LogTabs(browser, "group->pinned");
                    break;
                  }
                  case 3: {  // A pinned tab down to the bottom, then Esc: nothing changes.
                    LogTabs(browser, "before the cancelled drag");
                    std::vector<std::pair<const tabs::TabInterface*, bool>> before;
                    for (int i = 0; i < model->count(); ++i) {
                      before.emplace_back(model->GetTabAtIndex(i),
                                          model->GetTabAtIndex(i)->IsPinned());
                    }
                    tabs::TabInterface* const dragged = model->GetTabAtIndex(0);
                    TabView* const row = FindTabViewForDemo(browser, dragged);
                    // The drag crosses the line, unpinning the tab, so Esc has a pin to put back.
                    const bool crossed =
                        row &&
                        StartViewDragForDemo(row,
                                             DragPathForDemo(center_y(0), center_y(last) + 40)) &&
                        !dragged->IsPinned();
                    if (row) {
                      EndTabDragForDemo(browser, /*drop=*/false);
                    }
                    LogTabs(browser, "pinned->down, cancelled");
                    std::vector<std::pair<const tabs::TabInterface*, bool>> after;
                    for (int i = 0; i < model->count(); ++i) {
                      after.emplace_back(model->GetTabAtIndex(i),
                                         model->GetTabAtIndex(i)->IsPinned());
                    }
                    DragPinsCancelKeptTabs() = crossed && after == before;
                    break;
                  }
                  case 4: {  // The first pinned tab down to the bottom.
                    SimulateTabDragForDemo(browser, model->GetTabAtIndex(0),
                                           DragPathForDemo(center_y(0), center_y(last) + 40), true);
                    LogTabs(browser, "pinned->bottom");
                    break;
                  }
                  case 5: {  // One jump: an unpinned tab straight onto the first pinned row.
                    SimulateTabDragForDemo(browser, model->GetTabAtIndex(last), {center_y(0)},
                                           true);
                    LogTabs(browser, "jump unpinned->pinned");
                    break;
                  }
                  case 6: {  // One jump: a pinned tab straight onto the last row.
                    SimulateTabDragForDemo(browser, model->GetTabAtIndex(0), {center_y(last)},
                                           true);
                    LogTabs(browser, "jump pinned->last");
                    break;
                  }
                  case 7: {  // One jump: a grouped tab straight onto the first pinned row.
                    for (int i = last; i >= 0; --i) {
                      if (model->GetTabAtIndex(i)->GetGroup()) {
                        SimulateTabDragForDemo(browser, model->GetTabAtIndex(i), {center_y(0)},
                                               true);
                        break;
                      }
                    }
                    LogTabs(browser, "jump group->pinned");
                    // The last step: every drag ran (a crash would leave no result).
                    ReportDemo("drag-pins", DragPinsCancelKeptTabs(),
                               std::string("cancelled_drag_kept_tabs=") +
                                   (DragPinsCancelKeptTabs() ? "1" : "0"));
                    break;
                  }
                }
              };
              FailDemoAfter("drag-pins", base::Seconds(30));
              for (int which = 0; which < 8; ++which) {
                base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                    FROM_HERE, base::BindOnce(step, self, which), base::Seconds(3 + which));
              }
            } else if (demo == "pinned-close-all") {
              // Pin every tab, select them all and press Cmd+W: all must sleep and a new tab must
              // be shown. Then close a pinned tab twice in a row (a double click): it must sleep,
              // not go.
              base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                  FROM_HERE,
                  base::BindOnce(
                      [](base::WeakPtr<SidebarController> self) {
                        if (!self) {
                          return;
                        }
                        TabStripModel* model = self->browser()->GetTabStripModel();
                        for (int i = 0; i < model->count(); ++i) {
                          model->SetTabPinned(i, true);
                        }
                        ui::ListSelectionModel all;
                        for (int i = 0; i < model->count(); ++i) {
                          all.AddIndexToSelection(i);
                        }
                        all.set_active(0);
                        all.set_anchor(0);
                        model->SetSelectionFromModel(all);
                        const int count = model->count();
                        chrome::ExecuteCommand(self->browser(), IDC_CLOSE_TAB);
                        base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                            FROM_HERE,
                            base::BindOnce(
                                [](base::WeakPtr<SidebarController> self, int count) {
                                  if (!self) {
                                    return;
                                  }
                                  TabStripModel* model = self->browser()->GetTabStripModel();
                                  int pinned = 0;
                                  int asleep = 0;
                                  for (tabs::TabInterface* tab : *model) {
                                    pinned += tab->IsPinned();
                                    asleep += tab->IsPinned() && IsAsleep(*tab);
                                  }
                                  VLOG(1) << "pinned-close-all: pinned_asleep=" << asleep << "/"
                                          << pinned << " shown_tab_unpinned="
                                          << !model->GetActiveTab()->IsPinned()
                                          << " closed_before=" << count;
                                  // A double click on the first pinned tab's close, once awake.
                                  model->ActivateTabAt(0);
                                },
                                self, count),
                            base::Seconds(1));
                        base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                            FROM_HERE,
                            base::BindOnce(
                                [](base::WeakPtr<SidebarController> self, int count) {
                                  if (!self) {
                                    return;
                                  }
                                  TabStripModel* model = self->browser()->GetTabStripModel();
                                  tabs::TabInterface* tab = model->GetTabAtIndex(0);
                                  const bool awake = !IsAsleep(*tab);
                                  for (int click = 0; click < 2; ++click) {
                                    if (const int index = model->GetIndexOfTab(tab); index >= 0) {
                                      model->CloseWebContentsAt(
                                          index, TabCloseTypes::CLOSE_USER_GESTURE |
                                                     TabCloseTypes::CLOSE_CREATE_HISTORICAL_TAB);
                                    }
                                  }
                                  base::SingleThreadTaskRunner::GetCurrentDefault()
                                      ->PostDelayedTask(
                                          FROM_HERE,
                                          base::BindOnce(
                                              [](tabs::TabInterface::Handle handle, bool awake) {
                                                VLOG(1)
                                                    << "pinned-close-all: double close "
                                                    << "awake_before=" << awake
                                                    << " kept=" << !!handle.Get() << " asleep="
                                                    << (handle.Get() && IsAsleep(*handle.Get()));
                                              },
                                              tab->GetHandle(), awake),
                                          base::Seconds(1));
                                },
                                self, 0),
                            base::Seconds(4));
                      },
                      self),
                  base::Seconds(2));
            } else if (demo == "pinned-unloaded") {
              // Pin Work's last tab without showing it: it hasn't loaded since the space switch,
              // so it must look asleep (faded, "−") like a tab after a restart.
              base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                  FROM_HERE,
                  base::BindOnce(
                      [](base::WeakPtr<SidebarController> self) {
                        if (!self) {
                          return;
                        }
                        TabStripModel* model = self->browser()->GetTabStripModel();
                        if (model->count() < 2 ||
                            model->GetActiveTab() == model->GetTabAtIndex(model->count() - 1)) {
                          return;
                        }
                        model->SetTabPinned(model->count() - 1, true);
                        base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                            FROM_HERE,
                            base::BindOnce(
                                [](base::WeakPtr<SidebarController> self) {
                                  if (self) {
                                    LogPinnedRows(self->browser());
                                  }
                                },
                                self),
                            base::Seconds(1));
                      },
                      self),
                  base::Seconds(2));
            } else if (demo == "pinned-restart") {
              // Run on a profile that =pinned-close-all left (every pinned tab asleep, a new tab
              // shown): after the restart, every pinned tab must still be asleep and the new tab
              // shown.
              base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                  FROM_HERE,
                  base::BindOnce(
                      [](base::WeakPtr<SidebarController> self) {
                        if (!self) {
                          return;
                        }
                        TabStripModel* model = self->browser()->GetTabStripModel();
                        int pinned = 0;
                        int asleep = 0;
                        for (tabs::TabInterface* tab : *model) {
                          pinned += tab->IsPinned();
                          asleep += tab->IsPinned() && IsAsleep(*tab);
                        }
                        VLOG(1) << "pinned-restart: pinned_asleep=" << asleep << "/" << pinned
                                << " shown_tab_unpinned=" << !model->GetActiveTab()->IsPinned();
                        LogPinnedRows(self->browser());
                      },
                      self),
                  base::Seconds(2));
            } else if (demo == kInactiveSpaceLoadDemo) {
              // A page in this space; then back to the first space, which parks it.
              content::WebContents* page = chrome::AddAndReturnTabAt(
                  self->browser(), GURL("data:text/html,<title>parked</title>parked"), -1,
                  /*foreground=*/false);
              base::WeakPtr<content::WebContents> weak_page = page->GetWeakPtr();
              self->SwitchTo(0);
              PostDemoTask(base::BindOnce(&LoadInParkedTab, weak_page), base::Seconds(2));
            } else if (demo == "search-again") {
              // "Not now", then a search: the choice must come back.
              ShowSearchChoice(self->browser(), base::OnceClosure());
              base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                  FROM_HERE, base::BindOnce([] { CloseSearchChoiceForTesting(); }),
                  base::Seconds(1));
              base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
                  FROM_HERE,
                  base::BindOnce(
                      [](base::WeakPtr<SidebarController> self) {
                        if (self) {
                          ShowSearchChoice(self->browser(), base::OnceClosure());
                        }
                      },
                      self),
                  base::Seconds(3));
            }
          },
          GetWeakPtr(), demo),
      base::Seconds(2));
}

bool IsSidebarCompact(BrowserWindowInterface* browser, int width) {
  const tabs::VerticalTabStripStateController* state =
      browser ? tabs::VerticalTabStripStateController::From(browser) : nullptr;
  return state && state->GetCollapseState() != tabs::VerticalTabStripCollapseState::kExpanded &&
         width <= tabs::kVerticalTabStripCollapsedWidth;
}

void OnTabClicked(const tabs::TabInterface* tab) {
  BrowserWindowInterface* browser =
      tab ? const_cast<tabs::TabInterface*>(tab)->GetBrowserWindowInterface() : nullptr;
  if (SidebarController* controller = SidebarController::FromBrowser(browser)) {
    controller->OnTabClicked(*tab);
  }
}

bool HandleCommandFirst(BrowserWindowInterface* browser, int command_id) {
  if (!CommandWorksNow(command_id)) {
    return true;  // the browser is locked
  }
  if (command_id == IDC_NEW_LITTLE_WINDOW) {
    return ShowLittleWindowCommandBar(browser);
  }
#if BUILDFLAG(IS_LINUX)
  if (command_id == IDC_EXIT) {
    // Ctrl+Shift+Q and the ⋮ menu's Exit: asks first while the warning is on (macOS asks in
    // AppController, confirm-every-quit.patch).
    QuitAskingFirst(browser);
    return true;
  }
#endif
  if (command_id == IDC_IMPORT_SETTINGS) {
    // The app menu's "Import Bookmarks and Settings…", the command bar and Settings' row: our
    // import dialog, always over a normal window of the original profile (what is imported is
    // kept, and open tabs need a space). Guest and forced-incognito windows import nothing, as
    // in Chromium.
    Profile* profile = browser->GetProfile();
    if (profile->IsGuestSession() ||
        IncognitoModePrefs::GetAvailability(profile->GetOriginalProfile()) ==
            policy::IncognitoModeAvailability::kForced) {
      return true;
    }
    if (profile->IsOffTheRecord()) {
      Profile* original = profile->GetOriginalProfile();
      BrowserWindowInterface* normal = nullptr;
      for (const auto& [window, controller] : Registry()) {
        if (!controller->IsPrivate() && window->GetProfile() == original) {
          normal = window;
        }
      }
      if (!normal) {
        normal = chrome::OpenEmptyWindow(original, /*should_trigger_session_restore=*/false);
      }
      if (normal) {
        base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
            FROM_HERE, base::BindOnce(
                           [](base::WeakPtr<BrowserWindowInterface> window) {
                             if (window) {
                               ShowImportDialog(window.get());
                             }
                           },
                           normal->GetWeakPtr()));
      }
      return true;
    }
    ShowImportDialog(browser);
    return true;
  }
  return HandlePeekCommand(browser, command_id);
}

bool HandleCommand(BrowserWindowInterface* browser, int command_id) {
  SidebarController* controller = SidebarController::FromBrowser(browser);
  if (!controller) {
    // ⌘L in a little window: the command bar on its address, as a click on it.
    return command_id == IDC_FOCUS_LOCATION && ShowLittleWindowAddressBar(browser);
  }
  switch (command_id) {
    case IDC_NEW_TAB:
      return controller->ShowCommandBar(CommandBarMode::kNewTab);
    case IDC_FOCUS_LOCATION:
      return controller->ShowCommandBar(CommandBarMode::kEditAddress);
    case IDC_SHOW_AVATAR_MENU:
      // Cmd+Shift+M: the toolbar has no profile button (profiles are managed in Settings), so the
      // ⋮ menu opens, with its Spaces submenu.
      chrome::ShowAppMenu(browser);
      return true;
    case IDC_CLOSE_TAB: {
      // Chromium asks for a second ⌘W before closing pinned tabs. Here closing a pinned tab
      // only puts it to sleep (pinned_tab_sleep.h), so close straight away.
      TabStripModel* model = browser->GetTabStripModel();
      const auto& selected = model->selection_model().selected_tabs();
      tabs::TabInterface* active = model->GetActiveTab();
      if (selected.empty() || !active || active->IsSplit() ||
          !std::ranges::all_of(selected,
                               [](const tabs::TabInterface* tab) { return tab->IsPinned(); })) {
        return false;
      }
      model->CloseSelectedTabs();
      return true;
    }
    default:
      return false;
  }
}

void RegisterSpaceKeys(views::FocusManager* focus, ui::AcceleratorTarget* target) {
  for (const ui::Accelerator& key : SpaceKeyAccelerators()) {
    focus->RegisterAccelerator(key, ui::AcceleratorManager::kNormalPriority, target);
  }
}

bool CanTakeSpaceKeys(const views::View& view) {
  const views::Widget* widget = view.GetWidget();
  if (!widget || !widget->IsVisible() || !view.GetEnabledInViewsSubtree()) {
    return false;
  }
#if BUILDFLAG(IS_MAC)
  return true;
#else
  // As views::View does: there the focused view sees keys for a window that isn't active too.
  return widget->GetTopLevelWidget()->IsActive();
#endif
}

bool HandleSpaceKey(BrowserWindowInterface* browser, const ui::Accelerator& accelerator) {
  const std::optional<SpaceKey> key = SpaceKeyFor(accelerator);
  if (!key) {
    return false;
  }
  if (IsBrowserLocked()) {
    return true;
  }
  SidebarController* controller = SidebarController::FromBrowser(browser);
  if (!controller) {
    return SwitchSpaceFromLittleWindow(browser, *key);
  }
  controller->SwitchByKey(*key);
  return true;
}

void OnWindowWillCloseTabs(BrowserWindowInterface* browser) {
  if (SidebarController* controller = SidebarController::FromBrowser(browser)) {
    controller->WillCloseSharedWindow();
  }
}

bool HandleNewTab(BrowserWindowInterface* browser) {
  SidebarController* controller = SidebarController::FromBrowser(browser);
  return controller && controller->ShowCommandBar(CommandBarMode::kNewTab);
}

void RegisterDesktopProfilePrefs(user_prefs::PrefRegistrySyncable* registry) {
  registry->RegisterListPref(kObsoleteFavouritesPref);
  registry->RegisterBooleanPref(kExtensionIconsPinnedPref, false);
  // Chromium keeps every tab group as a saved group and asks before ungrouping, closing or
  // removing the last tab of one "deletes" it. Nothing here shows saved groups, so don't ask.
  for (const char* pref :
       {tab_groups::saved_tab_groups::prefs::kTabGroupsDeletionSkipDialogOnDelete,
        tab_groups::saved_tab_groups::prefs::kTabGroupsDeletionSkipDialogOnUngroup,
        tab_groups::saved_tab_groups::prefs::kTabGroupsDeletionSkipDialogOnRemoveTab,
        tab_groups::saved_tab_groups::prefs::kTabGroupsDeletionSkipDialogOnCloseTab}) {
    registry->SetDefaultPrefValue(pref, base::Value(true));
  }
}

void RegisterDesktopLocalStatePrefs(PrefRegistrySimple* registry) {
  RegisterImportLocalStatePrefs(registry);
#if BUILDFLAG(IS_LINUX)
  RegisterQuitWarningPrefs(registry);
#endif
}

std::string GetWindowSpaceId(BrowserWindowInterface* browser) {
  SidebarController* controller = SidebarController::FromBrowser(browser);
  return controller ? controller->GetActiveSpaceId() : std::string();
}

void OnWindowRestored(BrowserWindowInterface* browser,
                      const std::map<std::string, std::string>& extra_data) {
  auto it = extra_data.find(kWindowSpaceKey);
  if (!browser || it == extra_data.end() || it->second.empty()) {
    return;
  }
  // The controller exists by now: it is built with the window's BrowserView.
  if (SidebarController* controller = SidebarController::FromBrowser(browser)) {
    controller->RestoreSpace(it->second);
  }
}

void OnRestoringIntoWindow(BrowserWindowInterface* browser,
                           const std::map<std::string, std::string>& extra_data,
                           int selected_tab_index) {
  SidebarController* controller = browser ? SidebarController::FromBrowser(browser) : nullptr;
  if (!controller) {
    return;
  }
  auto it = extra_data.find(kWindowSpaceKey);
  controller->PrepareForRestoredTabs(it == extra_data.end() ? std::string() : it->second,
                                     selected_tab_index);
}

}  // namespace lb
