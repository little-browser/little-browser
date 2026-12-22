// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_SIDEBAR_SIDEBAR_CONTROLLER_H_
#define LB_BROWSER_UI_VIEWS_SIDEBAR_SIDEBAR_CONTROLLER_H_

#include <map>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <utility>
#include <variant>
#include <vector>

#include "base/callback_list.h"
#include "base/functional/callback.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "components/tab_groups/tab_group_id.h"
#include "base/observer_list.h"
#include "base/observer_list_types.h"
#include "base/scoped_observation.h"
#include "base/timer/timer.h"
#include "base/uuid.h"
#include "base/values.h"
#include "chrome/browser/profiles/profile_attributes_storage.h"
#include "chrome/browser/profiles/profile_attributes_storage_observer.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/tabs/tab_strip_model_observer.h"
#include "components/prefs/pref_change_registrar.h"
#include "lb/browser/command_bar/command_matching.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/tabs/tab_mirror.h"
#include "lb/browser/ui/tabs/pinned_group_tracker.h"
#include "third_party/skia/include/core/SkColor.h"
#include "url/gurl.h"

class BrowserWindowInterface;
class PrefRegistrySimple;
class PrefService;
class Profile;

namespace ui {
class Accelerator;
class AcceleratorTarget;
}  // namespace ui

namespace user_prefs {
class PrefRegistrySyncable;
}  // namespace user_prefs

namespace views {
class FocusManager;
class View;
}  // namespace views

namespace lb {

struct SpaceKey;

// A space colour as the window tint and the colour swatches show it.
SkColor SpaceTint(int hue);

// A profile's name as the sidebar and Chromium's profile menu show it, from its folder name
// ("Profile 1"); the first profile, never named, is "Personal". The folder name if it isn't known.
std::u16string ProfileDisplayName(const std::string& base_name);

// A tab in any space of this window (for the command bar).
struct TabEntry {
  size_t space_index;
  std::u16string title;       // as its row shows it: the user's name for it, or the page's title
  std::u16string page_title;  // the page's own title, which the command bar also matches
  GURL url;
  bool in_active_space;
  tabs::TabHandle tab;                // a live tab, or null for a saved one
  std::optional<size_t> saved_index;  // a saved tab: its place in the space's saved tabs
};

// A profile that a new space can use.
struct ProfileChoice {
  std::string base_name;  // directory name
  std::u16string name;
};

// Session-restore key for the space a window shows (window extra data).
inline constexpr char kWindowSpaceKey[] = "lb_space";

// The sidebar's model for one browser window: spaces (Local State, browser-wide) and switching
// between spaces.
//
// Switching within a profile detaches the current space's tabs from the window (pages stay
// alive and frozen, so scroll position and forms survive) and inserts the target space's tabs.
// Switching to a space in another profile brings up that profile's window in the same place
// (a Chromium window belongs to one profile).
//
// Every space's tabs are also written down (the active one continuously), so they come back
// after a restart or after its window is closed. Each window's space is saved in Chromium's
// session, so restored windows return to their space.
//
// A private (incognito) window has one unsaved "Private" space.
//
// Storage is C++ prefs (Local State and profile prefs).
// Leaves `tab` without a sync id: a tab of its own, which takes a new one as it is saved.
void ForgetSyncId(tabs::TabInterface* tab);

class SidebarController : public TabStripModelObserver, public ProfileAttributesStorageObserver {
 public:
  class Observer : public base::CheckedObserver {
   public:
    virtual void OnSidebarModelChanged() = 0;
    // After a space switch; `direction` is +1 (to a later space) or -1.
    virtual void OnSpaceSwitched(int direction) {}
    // After any change to the window's pinned groups, or to which tabs are in them.
    virtual void OnPinnedGroupsChanged() {}
  };

  // The controller of a window, or null (pop-ups, apps). Normal windows have one even with tabs
  // on top, when the sidebar is hidden; the command bar and shortcuts work the same there
  // (docs/ux.md §3).
  static SidebarController* FromBrowser(BrowserWindowInterface* browser);
  // The controller of the window whose tab strip is `model`, or null.
  static SidebarController* FromTabStripModel(const TabStripModel* model);
  // Every window's controller.
  static std::vector<SidebarController*> All();

  explicit SidebarController(BrowserWindowInterface* browser);
  SidebarController(const SidebarController&) = delete;
  SidebarController& operator=(const SidebarController&) = delete;
  ~SidebarController() override;

  void AddObserver(Observer* observer);
  void RemoveObserver(Observer* observer);
  base::WeakPtr<SidebarController> GetWeakPtr();

  BrowserWindowInterface* browser() { return browser_; }
  // The window's pinned groups (docs/ux.md §6.1).
  PinnedGroupTracker& pinned_groups() { return *pinned_groups_; }

  // Creates a tab group holding a blank placeholder tab (see `group_placeholders_`).
  void NewTabGroup();
  // Spaces.
  std::vector<Space> GetSpaces() const;
  size_t GetActiveIndex() const;
  void SwitchTo(size_t index);
  void SwitchBy(int step);
  void SwitchByKey(const SpaceKey& key);
  // Brings this window up exactly where `other`'s is, which hides if it is another profile's (it
  // keeps its space); with null, where this one was.
  void ShowInPlaceOf(SidebarController* other);
  // Auto-archive (docs/ux.md §6): the shown space's today tabs that are due go to the archive,
  // and so do those of the spaces no window has (a space parked in a window waits until it is
  // shown). Runs every 10 minutes and when a space is shown; not while another window shows the
  // same space.
  void ArchiveUnusedTabs();
  // Brings the archived tabs with `ids` (a row of Archived tabs) back into their space as today
  // tabs, in their group if they had one, switching this window to it, and shows the first.
  void RestoreArchived(const std::vector<std::string>& ids);
  // --lb-sidebar-demo=archive: opens `saved` at the end of the strip, as restoring does.
  void AddTabsForDemo(const std::vector<SavedTab>& saved);
  // Opens the new-space dialog (name, profile, colour, icon).
  void NewSpace();
  // Import (docs/ux.md §13): every space, browser-wide, and whether it has no tabs (none shown
  // in a window, saved or parked).
  static std::vector<std::pair<Space, bool>> GetSpacesForImport();
  // Appends `space` with `tabs` as its saved tabs; sidebars show it at once.
  static void AddImportedSpace(const Space& space, const std::vector<SavedTab>& tabs);
  // Adds `tabs` to the space `space_id`: pinned ones after its pinned tabs, the rest after its
  // today tabs. In a window showing it they open as tabs that load when first shown (the shown
  // tab stays); otherwise they go into its saved tabs.
  static void AddImportedTabs(const std::string& space_id, const std::vector<SavedTab>& tabs);

  // Creates a space and switches to it. Empty `profile` = create a new profile named
  // `new_profile_name`.
  void CreateSpace(const std::string& name,
                   const std::string& icon,
                   int hue,
                   const std::string& profile,
                   const std::u16string& new_profile_name);
  std::vector<ProfileChoice> GetProfiles() const;
  std::string GetProfileBaseName() const;
  bool IsPrivate() const { return is_private_; }
  bool CanDeleteSpace(size_t index) const;
  void DeleteSpace(size_t index);
  // Shows space `index` and opens the rename bar in the window that shows it.
  void StartRename(size_t index);
  void RenameSpace(size_t index, const std::string& name);
  void SetSpaceIcon(size_t index, const std::string& icon);
  void SetSpaceHue(size_t index, int hue);
  // Moves space `from` to `to` in the spaces' order (docs/ux.md §5), in every window.
  void MoveSpace(size_t from, size_t to);

  // The tab menu's Move Tab to Space (docs/ux.md §5): `tabs` of this window go to space
  // `space_id`, leaving their groups and split views, pinned ones after its pinned tabs and the
  // others after its today tabs. For a space of this profile they move alive: into the window
  // showing that space if there is one, which comes up, else among its parked tabs, else into
  // its saved tabs, and this window switches to the space. For another profile's space they
  // close here and open there from their addresses (MoveTabsToOtherProfile). Either way the
  // first of them is shown. A window left without tabs gets a new one.
  void MoveTabsToSpace(const std::vector<tabs::TabInterface*>& tabs, const std::string& space_id);

  // All tabs of this window, in every space of its profile (ListsSpaceTabs); and going to one
  // (switches space if needed).
  std::vector<TabEntry> GetAllTabs() const;
  void GoToTab(const TabEntry& entry);
  // Brings up the tab whose sync id is `sync_id`: in the window that has it open, or, when no
  // window shows its space, in this window switched to that space (Send to device's notice).
  // False when there is no such tab.
  bool ShowTabWithSyncId(const std::string& sync_id);

  // Command bar, shown by the sidebar view that registered the callback.
  void SetShowCommandBarCallback(base::RepeatingCallback<void(CommandBarMode)> callback);
  bool ShowCommandBar(CommandBarMode mode);
  // The command bar for one tab: renaming it, or editing its pinned link (CommandBarMode).
  bool ShowCommandBarForTab(CommandBarMode mode, tabs::TabInterface* tab);
  // The tab the bar opened by ShowCommandBarForTab acts on, or null if it went away.
  tabs::TabInterface* command_bar_tab() const { return command_bar_tab_.Get(); }

  // The space this window shows (empty for private windows).
  std::string GetActiveSpaceId() const;
  // The colour (hue) of the space this window shows; null for private windows.
  std::optional<int> ActiveSpaceHue() const;
  // The icon (emoji) of the space this window shows; empty for private windows. The window's
  // profile button and profile menu show it (lb/browser/ui/views/profiles/space_avatar.h).
  std::string ActiveSpaceIcon() const;
  // A tab row was clicked (lb::OnTabClicked): a click on a New Tab Group placeholder opens the
  // command bar.
  void OnTabClicked(const tabs::TabInterface& tab);
  // Session restore: the window was saved showing `space_id`.
  void RestoreSpace(const std::string& space_id);
  // See lb::OnRestoringIntoWindow().
  void PrepareForRestoredTabs(const std::string& space_id, int selected_tab_index);

  // Shared spaces (docs/ux.md §5): windows of one profile that show the same space show the same
  // tabs (lb/browser/tabs/tab_mirror.h), pinned and today tabs, groups and split views. Each window
  // has its own tab for each, and a tab's page is open in at most one of them: the others show it
  // asleep, and showing it there brings its page over. A new tab that has shown no page yet is each
  // window's own until it does.
  //
  // The other windows that show this window's space.
  std::vector<SidebarController*> Sharers() const;
  // Sends this window's changes to its tabs (order, pinning, names and links, groups, split views)
  // to the windows it shares its space with, once the current changes are over. A tab drag sends
  // them when it ends.
  void ScheduleMirror();

  // The window is about to close its tabs (lb::OnWindowWillCloseTabs): while other windows share
  // its space, its tabs' open pages go to their copies there.
  void WillCloseSharedWindow();

  // ProfileAttributesStorageObserver: a profile renamed (in Settings) renames it in the sidebar.
  void OnProfileNameChanged(const base::FilePath& profile_path,
                            const std::u16string& old_profile_name) override;

  // TabStripModelObserver:
  void OnTabStripModelChanged(TabStripModel* tab_strip_model,
                              const TabStripModelChange& change,
                              const TabStripSelectionChange& selection) override;
  void OnTabChangedAt(tabs::TabInterface* tab, TabChangeType change_type) override;
  // A new group starts in the space's colour.
  void OnTabGroupAdded(const tab_groups::TabGroupId& group) override;
  // A group's name, colour or collapsed state, or a split view, changed: saved, and sent to the
  // windows sharing the space.
  void OnTabGroupChanged(const TabGroupChange& change) override;
  void OnSplitTabChanged(const SplitTabChange& change) override;
  // A group closed with its Close is gone: its saved copy in Chromium's saved tab groups too.
  void OnTabGroupWillBeRemoved(const tab_groups::TabGroupId& group) override;
  // A pin or unpin that leaves the tab where it is (no move is reported): it leaves its pinned
  // group, or takes the group of where it is.
  void OnTabPinnedStateChanged(tabs::TabInterface* tab, int index) override;
  // Before the window empties its strip: a closing window saves its tabs, active one included,
  // with the space; closing every tab leaves the space empty.
  void WillCloseAllTabs(TabStripModel* tab_strip_model) override;
  void CloseAllTabsStopped(TabStripModel* tab_strip_model, CloseAllStoppedReason reason) override;

 private:
  // Shared spaces (sidebar_shared_space.cc).
  // This window's tabs that the windows sharing its space share: all but new tabs that have shown
  // no page yet.
  std::vector<tabs::TabInterface*> SharedTabsHere() const;
  // Those tabs as the windows sharing the space compare them.
  std::vector<MirroredTab> MirrorState() const;
  void PushMirror();
  // The other windows' sleeping copies of pages open in this window take their current address
  // and title.
  void RefreshCopies();
  // Makes this window's shared tabs `wanted`, new ones as sleeping copies of `source`'s.
  void MakeTabsLike(const std::vector<MirroredTab>& wanted, SidebarController* source);
  // This window has just come to show a space other windows show: its tabs become theirs, with its
  // own added for them.
  void JoinSharedSpace();
  // This window is about to leave a space other windows still show: their copies of its tabs among
  // `outgoing` (the space's tabs here) take the pages it has open, and those tabs close here.
  // Returns whether it shared.
  bool LeaveSharedSpace(const std::vector<tabs::TabHandle>& outgoing);
  // Pinned tab sync's desktop shell (lb/browser/sync/pinned_sync.h), set once by the first window.
  class PinnedSyncHooks;
  static void ConnectPinnedSync();
  // Send to device: pages other devices send open in their space here (sent_tabs.h).
  class SentTabsHooks;
  static void ConnectSentTabs();
  // Sync changed the saved tabs of this window's space: its tabs become those. One pinned or
  // unpinned moves, then the pinned tabs take their order, a new one asleep at its link, and the
  // today tabs and groups theirs, a new tab asleep at its address, one gone closed; a blank tab
  // stays. The windows sharing the space follow. With `closed`, only the tabs with those sync ids
  // close: those a session restore brought back, though sync had closed them (the others here may
  // be newer than the saved tabs).
  void ShowSyncedTabs(const std::set<std::string>* closed = nullptr);
  void ShowSyncedPinnedTabs(const std::set<std::string>* closed);
  void ShowSyncedTodayTabs(const std::set<std::string>* closed);
  // The sync ids of the tabs sync closed in space `space_id` while no window had it, for a window
  // that comes back with the tabs of an older session; null if sync changed nothing meanwhile.
  static const std::set<std::string>* ClosedWhileUnshown(PrefService& local_state,
                                                         const std::string& space_id);
  // Such a space's restored tabs were parked: they take what sync changed when it is shown.
  static void ParkedWhileUnshown(const std::string& space_id, const std::set<std::string>& closed);
  // The same once this window shows a space again whose tabs sync changed while it was parked.
  void ShowTabsSyncedWhileParked();
  // Space `id` took the id `new_id` (it met another device's space): this window shows or keeps
  // it under the new id.
  void FollowSpace(const std::string& id, const std::string& new_id);
  // The windows sharing this window's space that aren't closing.
  std::vector<SidebarController*> OpenSharers() const;
  // Hands the pages `tabs` (tabs of this window) have open to `other`'s copies of them.
  void HandPagesTo(const std::vector<tabs::TabInterface*>& tabs, SidebarController* other);
  // `tabs` of this window are about to go (to another space): those that hold only a copy take
  // their page from the window that has it open, so it goes with them.
  void TakePagesHere(const std::vector<tabs::TabInterface*>& tabs);
  // This window is closing: forgets what the windows sharing its space agreed on if one is left.
  void ForgetSharedOnClose();
  // A tab came into this window: one that stands for a tab this window has a copy of gets a mirror
  // id of its own.
  static void NoteMirrorInserted(tabs::TabInterface* tab);
  // `tab`, a tab of this window, is shown: if it holds only a sleeping copy while another window
  // sharing the space has its page open, the page comes over (both of a split view's); else it
  // loads its own.
  void PullPage(tabs::TabHandle tab);
  // A tab's page was replaced (`has_page`: by a page, not by a sleeping copy, as a sleep or a page
  // going to another window leaves one): whether it holds a page of its own.
  static void NoteMirrorPage(tabs::TabInterface* tab, bool has_page);
  bool mirror_pending_ = false;

  // Closes placeholders of groups that gained a real tab.
  void UpdateGroupPlaceholders();
  // Deletes a saved tab group that is still closed (see OnTabGroupWillBeRemoved).
  void DeleteSavedGroup(const base::Uuid& saved_guid);

  // A space's tabs while the window shows another space. Groups and splits are kept whole, so
  // their members, titles and colours survive the switch.
  struct ParkedSpace {
    ParkedSpace();
    ParkedSpace(ParkedSpace&&);
    ParkedSpace& operator=(ParkedSpace&&);
    ~ParkedSpace();
    // Every tab, also those inside groups and splits.
    std::vector<tabs::TabInterface*> Tabs() const;

    std::vector<std::variant<std::unique_ptr<DetachedTab>, std::unique_ptr<DetachedTabCollection>>>
        items;
    tabs::TabHandle active;  // the space's active tab when it was left
  };

  // `controller`'s parked tabs of `space_id`, or null when it has none.
  static const ParkedSpace* ParkedIn(const SidebarController* controller,
                                     const std::string& space_id);
  PrefService* prefs() const;
  PrefService* local_state() const;
  void EnsureSpaceForProfile();
  std::string ChooseInitialSpace();
  // Adds a new, empty space of this window's profile and returns its id.
  std::string CreateEmptySpace();
  // Whether another window shows the space, or any window holds its live tabs.
  bool IsSpaceInUse(const std::string& space_id) const;
  // The windows that must move away before space `index` can be deleted, each with the space it
  // moves to; null when some window has nowhere to go.
  std::optional<std::vector<std::pair<SidebarController*, size_t>>> MovesForDeleting(
      size_t index) const;
  // Another window showing `space_id`, if any.
  SidebarController* OwnerOf(const std::string& space_id) const;
  // Takes the live (detached) tabs of `space_id`: from every window of this profile that has some,
  // or, when `only_own`, from this window alone (a space another window shows, whose pinned tabs
  // come from there).
  ParkedSpace TakeParkedSpace(const std::string& space_id, bool only_own = false);
  void SwitchToOtherProfile(const Space& space);
  // Move Tab to Space into another profile's space: `tabs` close here, at once, and open in the
  // window of that profile that shows or holds the space, else in its saved tabs, and the space
  // opens on the first.
  void MoveTabsToOtherProfile(const std::vector<tabs::TabInterface*>& tabs, const Space& space);
  // Adds the tabs moved into this window's space before a session restore replaced them
  // (MoveTabsToOtherProfile), showing the first.
  void AddTabsMovedIn();
  // Whether this window shows the space or holds its tabs parked.
  bool HasSpace(const std::string& space_id) const;
  // Replaces a window's only blank tab with the space's saved tabs (new windows, startup).
  void LoadSavedTabs();
  // Opens saved tabs at the end of the strip (lazily: only the active one loads) and activates
  // the one saved as active. Returns the tab opened for each saved tab (null if it failed).
  std::vector<tabs::TabInterface*> AddSavedTabs(const std::vector<SavedTab>& saved,
                                                bool show_active = true);
  // Tab groups and Chromium's saved groups (TabGroupSyncService): a parked group must not stay
  // saved, as it is in no tab strip. A group that comes back is saved again (TabGroupSaver).
  void UnsaveTabGroups(const std::set<tab_groups::TabGroupId>& groups);
  // Detaches `tabs` (with their groups and splits) into the parked tabs of `space_id`, frozen.
  // `active` is the one to show when the space comes back; `active_shown` when the window was
  // showing it (a space switch), so its playing video may pop out (KeepAwakeForAutoPip).
  void ParkTabs(const std::string& space_id,
                const std::vector<tabs::TabInterface*>& tabs,
                tabs::TabInterface* active,
                bool active_shown);
  // Inserts a parked space's tabs at the end of the strip; returns the one to activate.
  tabs::TabInterface* UnparkSpace(ParkedSpace parked);
  // Closes tabs without history; never the window's last tab.
  void CloseTabs(const std::vector<tabs::TabInterface*>& tabs);
  // A space of this profile that no window uses and that has no saved tabs (made if needed).
  std::string FreeEmptySpace();
  // Second half of PrepareForRestoredTabs, once the restored tabs are in.
  void FinishRestoredTabs(const std::string& space_id,
                          int selected_tab_index,
                          std::vector<tabs::TabHandle> old_tabs,
                          tabs::TabHandle old_active);
  // A tab group among some tabs: its id, title, and saved group's guid (empty if none).
  struct RestoredGroup {
    tab_groups::TabGroupId id;
    std::u16string title;
    std::string saved_guid;
  };
  // The groups of `tabs`, in order.
  std::vector<RestoredGroup> RestoredGroupsOf(const std::vector<tabs::TabInterface*>& tabs) const;
  // The today groups of space `space_id`'s saved tabs, in order, with their saved ids.
  std::vector<RestoredGroup> SavedGroupsOf(const std::string& space_id) const;
  static std::vector<std::u16string> TitlesOf(const std::vector<RestoredGroup>& groups);
  // Session restore gave the groups of `restored` new ids: each takes back the id of the group it
  // replaces (a copy closed now, or the saved one), as PairRestoredGroups pairs them, so sync
  // still knows it.
  void KeepRestoredGroupIds(const std::vector<RestoredGroup>& copies,
                            const std::vector<tabs::TabInterface*>& restored);
  // The same, once Chromium's saved tab groups have loaded and connected the restored groups; until
  // then the groups are saved by those ids (group_keys.h).
  void KeepRestoredGroupIdsSoon(std::vector<RestoredGroup> copies,
                                const std::vector<tabs::TabInterface*>& restored);
  // Gives each today tab here without a sync id (or with an earlier tab's) a new one
  // (NeedsNewSyncId), before the space is saved.
  void GiveTodayTabsSyncIds();
  void ScheduleSave();
  void SaveActiveTabs();
  void SaveTabs(bool closing);
  // The saved records of `tabs` of this window (the shown one marked active, if `mark_active`).
  std::vector<SavedTab> SavedTabsOf(const std::vector<tabs::TabInterface*>& tabs,
                                    bool mark_active) const;
  // The saved tabs of a space in Local State, or null.
  const base::ListValue* SavedTabs(const std::string& space_id) const;
  void SaveWindowSpace();
  void AppendSpace(const Space& space);
  void NotifyChanged();
  void SeedDemoData();
  void UpdateSpace(size_t index, const char* key, base::Value value);
  // Space colour tints this window's UI (BrowserWidget::SetUserColorOverride).
  void ApplyTint();

  base::RepeatingCallback<void(CommandBarMode)> show_command_bar_;
  tabs::TabHandle command_bar_tab_;
  // Shows the command bar for `command_bar_tab_` as it is.
  bool ShowCommandBarWithTab(CommandBarMode mode);

  raw_ptr<BrowserWindowInterface> browser_;
  std::unique_ptr<PinnedGroupTracker> pinned_groups_;
  const bool is_private_;
  bool restored_ = false;
  // The space's saved tabs are in (LoadSavedTabs): the strip is saved from then on.
  bool loaded_ = false;
  // ParkTabs is detaching a space's tabs: they stay in this window, parked, with their pinned
  // groups (other tabs leaving for another window leave their groups).
  bool parking_ = false;
  // The window was opened for a chosen space (not one picked by ChooseInitialSpace).
  bool explicit_space_ = false;
  // Tabs LoadSavedTabs opened, with their saved URL: a crash restore that lands in this window
  // closes those still untouched, as the restored tabs replace them.
  std::vector<std::pair<tabs::TabHandle, GURL>> loaded_copies_;
  base::OneShotTimer save_timer_;
  base::RepeatingTimer archive_timer_;
  // A page shown here while it was in use in another window comes over once this window is used
  // (PullPage).
  base::CallbackListSubscription became_active_;
  // A private window has opened the command bar for its first tab (or found it needn't).
  bool asked_for_first_tab_ = false;
  // Active space of this window (each window has its own; new windows start on the profile's
  // last active space).
  std::string active_id_;
  // The emoji the window's profile button last showed (see NotifyChanged).
  std::string avatar_icon_;
  // Live tabs of inactive spaces in this window, by space id.
  std::map<std::string, ParkedSpace> detached_;
  // The blank tabs a new tab group starts with. One goes away once another tab joins its group
  // and is forgotten once it is used; clicking one opens the command bar.
  std::vector<tabs::TabHandle> group_placeholders_;
  // An UpdateGroupPlaceholders() is posted and hasn't run yet.
  bool placeholder_check_pending_ = false;
  PrefChangeRegistrar local_registrar_;
  base::ScopedObservation<ProfileAttributesStorage, ProfileAttributesStorageObserver>
      profile_names_{this};
  base::ObserverList<Observer> observers_;
  base::WeakPtrFactory<SidebarController> weak_factory_{this};
};

// Whether a sidebar view `width` wide in `browser`'s window should show its compact, icons-only
// form: the strip is collapsed and not expanded on hover. An expanded strip dragged narrow keeps
// the full form, as its tabs do.
bool IsSidebarCompact(BrowserWindowInterface* browser, int width);

// Little Browser's hooks into Chromium's command dispatch (desktop/patches/lb/command-hooks.patch),
// for commands from the keyboard, the menus and the command bar. Return true if handled.
//
// Before Chromium looks the command up, in any window: our own commands, which its command table
// doesn't list (Cmd+Option+N: the command bar for a little window), and, while the window shows a
// Peek, the commands that would act on the page under it (HandlePeekCommand).
bool HandleCommandFirst(BrowserWindowInterface* browser, int command_id);
// For enabled commands, in windows with our sidebar: Cmd+T / Cmd+L open the command bar, Cmd+W
// closes a pinned tab straight away.
bool HandleCommand(BrowserWindowInterface* browser, int command_id);

// The keys that switch spaces (lb/browser/spaces/space_keys.h). A window that takes the keyboard
// registers them for itself, with RegisterSpaceKeys: a window with our sidebar, a little window and
// a Peek, as macOS gives a key only to the window in front.
void RegisterSpaceKeys(views::FocusManager* focus, ui::AcceleratorTarget* target);
// Whether `view`, registered for them, takes them now (its CanHandleAccelerators): while its window
// is on screen, also when the view isn't: with tabs on top, in fullscreen, in a narrow window.
bool CanTakeSpaceKeys(const views::View& view);
// `accelerator` pressed in `browser`'s window, or in its Peek: switches its space, or for a little
// window the space of the window its page would open in (SwitchSpaceFromLittleWindow). False if it
// isn't one of those keys, or the window is neither.
bool HandleSpaceKey(BrowserWindowInterface* browser, const ui::Accelerator& accelerator);

// Little Browser's hook into the new-tab action (kActionNewTab: buttons, menus): opens the
// command bar.
// Returns true if handled.
bool HandleNewTab(BrowserWindowInterface* browser);

// Little Browser's hook into tab clicks (desktop/patches/lb/tab-click-hook.patch): `tab`'s row
// was clicked, whether or not it was the active tab already.
void OnTabClicked(const tabs::TabInterface* tab);

// RegisterDesktopProfilePrefs and RegisterDesktopLocalStatePrefs, declared in
// lb/browser/prefs/lb_prefs.h, are defined here.

// Little Browser's hook into a window's close (desktop/patches/lb/shared-space-close.patch): the
// window is about to close its tabs.
void OnWindowWillCloseTabs(BrowserWindowInterface* browser);

// Session hooks (desktop/patches/lb/session-spaces.patch): the space a window shows, for
// saving; and putting a restored window back on its space.
std::string GetWindowSpaceId(BrowserWindowInterface* browser);
void OnWindowRestored(BrowserWindowInterface* browser,
                      const std::map<std::string, std::string>& extra_data);
// Session restore is about to add a saved window's tabs to an existing window (the crash
// bubble's Restore): puts the window on that saved window's space, and closes the tabs it had
// once the restored ones are in.
void OnRestoringIntoWindow(BrowserWindowInterface* browser,
                           const std::map<std::string, std::string>& extra_data,
                           int selected_tab_index);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_SIDEBAR_SIDEBAR_CONTROLLER_H_
