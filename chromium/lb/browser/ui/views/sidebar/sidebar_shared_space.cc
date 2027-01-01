// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Shared spaces: windows of one profile that show the same space share its tabs (docs/ux.md §5,
// docs/desktop-ui.md "Shared spaces"). The rules are lb/browser/tabs/tab_mirror.h.

#include <algorithm>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <utility>
#include <vector>

#include "base/auto_reset.h"
#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "base/strings/utf_string_conversions.h"
#include "base/token.h"
#include "base/uuid.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface_iterator.h"
#include "base/task/single_thread_task_runner.h"
#include "chrome/browser/lifetime/browser_shutdown.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/tabs/tab_enums.h"
#include "chrome/browser/ui/tabs/tab_group_model.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/tabs/tab_strip_model_delegate.h"
#include "chrome/browser/ui/views/tabs/dragging/tab_drag_controller.h"
#include "chrome/common/chrome_constants.h"
#include "components/split_tabs/split_tab_id.h"
#include "components/split_tabs/split_tab_visual_data.h"
#include "components/tab_groups/tab_group_id.h"
#include "components/tab_groups/tab_group_visual_data.h"
#include "components/tabs/public/split_tab_data.h"
#include "components/tabs/public/tab_group.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/invalidate_type.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/navigation_entry.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"
#include "ui/base/base_window.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/sync/pinned_records.h"
#include "lb/browser/sync/pinned_sync.h"
#include "lb/browser/sync/send_to_device.h"
#include "lb/browser/sync/sent_tabs.h"
#include "lb/browser/tabs/tab_mirror.h"
#include "lb/browser/tabs/tab_names.h"
#include "lb/browser/ui/tabs/pinned_group_tracker.h"
#include "lb/browser/ui/tabs/pinned_tab_sleep.h"
#include "lb/browser/ui/tabs/tab_custom_data.h"
#include "lb/browser/ui/views/peek/peek.h"
#include "lb/browser/ui/views/sidebar/group_keys.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"

namespace lb {

namespace {

// The mirror id of each tab that stands for a tab of a shared space (tab_mirror.h).
std::map<tabs::TabHandle, uint64_t>& MirrorIds() {
  static base::NoDestructor<std::map<tabs::TabHandle, uint64_t>> ids;
  return *ids;
}

uint64_t MirrorIdOf(const tabs::TabInterface* tab) {
  static uint64_t next = 1;
  std::erase_if(MirrorIds(), [](const auto& entry) { return !entry.first.Get(); });
  auto [it, inserted] = MirrorIds().try_emplace(tab->GetHandle(), next);
  if (inserted) {
    ++next;
  }
  return it->second;
}

// Gives `tab` a mirror id of its own: a tab new to the space's shared list.
void NewMirrorId(const tabs::TabInterface* tab) {
  MirrorIds().erase(tab->GetHandle());
  MirrorIdOf(tab);
}

// The key the windows share for each window's split view, as group_keys.h's for a tab group: the
// first window's id, taken by the splits made for it elsewhere.
std::map<split_tabs::SplitTabId, std::string>& SplitKeys() {
  static base::NoDestructor<std::map<split_tabs::SplitTabId, std::string>> keys;
  return *keys;
}
std::string KeyOf(const split_tabs::SplitTabId& split) {
  auto [it, inserted] = SplitKeys().try_emplace(split, split.ToString());
  return it->second;
}

// The tabs of shared spaces that hold only a sleeping copy of their page: made as one, given one
// when their page went to another window, or put to sleep. Shown, such a tab takes the page from
// the window that has it open (PullPage), else loads its own. Kept here because Chromium forgets
// that a tab slept as soon as it starts to load it again.
std::set<tabs::TabHandle>& Copies() {
  static base::NoDestructor<std::set<tabs::TabHandle>> copies;
  return *copies;
}

bool HasOwnPage(const tabs::TabInterface* tab) {
  return !IsAsleep(*tab) && !Copies().contains(tab->GetHandle());
}

// A new tab that has shown no page yet: each window's own, not shared until it shows one. A
// sleeping copy never is one, even while it is blank (made while its page was still loading its
// first address; it takes that page once it has).
bool IsUnusedTab(const tabs::TabInterface* tab) {
  content::WebContents* contents = tab->GetContents();
  return !tab->IsPinned() && !Copies().contains(tab->GetHandle()) &&
         !contents->GetController().CanGoBack() && IsBlankTabUrl(contents->GetVisibleURL());
}

// What the windows showing each shared space last agreed on, by space id: a window's change is
// where it differs from this (DiffMirror).
std::map<std::string, std::vector<MirroredTab>>& Shared() {
  static base::NoDestructor<std::map<std::string, std::vector<MirroredTab>>> shared;
  return *shared;
}

// Changes made to send a change on (closing, adding and moving tabs) are not changes of their
// own: while this is above zero, nothing is sent.
int g_applying = 0;

// `controller`'s tab with mirror id `id`, or null.
tabs::TabInterface* TabWithMirrorId(SidebarController* controller, uint64_t id) {
  for (tabs::TabInterface* tab : *controller->browser()->GetTabStripModel()) {
    if (const auto it = MirrorIds().find(tab->GetHandle());
        it != MirrorIds().end() && it->second == id) {
      return tab;
    }
  }
  return nullptr;
}

// A sleeping copy of `contents`: its history and title, no page (as Chromium's own discard makes
// one), and the mute of its tab. It doesn't load by itself when it is shown: the page comes over
// from the window that has it open, or it loads its own then (PullPage), so it never loads a page
// only to drop it.
std::unique_ptr<content::WebContents> SleepingCopyOf(content::WebContents* contents) {
  content::WebContents::CreateParams params(contents->GetBrowserContext());
  params.initially_hidden = true;
  params.desired_renderer_state = content::WebContents::CreateParams::kNoRendererProcess;
  params.last_active_time = contents->GetLastActiveTime();
  params.last_active_time_ticks = contents->GetLastActiveTimeTicks();
  std::unique_ptr<content::WebContents> copy = content::WebContents::Create(params);
  copy->GetController().CopyStateFrom(&contents->GetController(), /*needs_reload=*/false);
  copy->SetWasDiscarded(true);
  if (contents->IsAudioMuted()) {
    copy->SetAudioMuted(true);
  }
  return copy;
}

// Loads `tab`'s own page: a sleeping copy shown while its page is open nowhere else (unless it
// loads already: a tab Chromium itself put to sleep loads again as it is shown).
void LoadOwnPage(tabs::TabInterface* tab) {
  Copies().erase(tab->GetHandle());
  content::WebContents* contents = tab->GetContents();
  if (contents->IsLoading() || contents->GetPrimaryMainFrame()->IsRenderFrameLive()) {
    return;
  }
  content::NavigationController& controller = contents->GetController();
  if (!controller.NeedsReload()) {
    controller.SetNeedsReload();
  }
  controller.LoadIfNecessary();
}

// Closes `tab` of `model` without history; a tab is added first if no other is to stay, as
// Chromium closes a window whose strip empties. One that is closing may still be there, for its
// page to be left.
void CloseKeepingWindow(TabStripModel* model, tabs::TabInterface* tab) {
  bool another_stays = false;
  for (const tabs::TabInterface* other : *model) {
    another_stays = another_stays || (other != tab && !IsClosing(*other));
  }
  if (!another_stays) {
    model->delegate()->AddTabAt(GURL(), -1, /*foreground=*/true);
  }
  if (const int index = model->GetIndexOfTab(tab); index != TabStripModel::kNoTab) {
    model->CloseWebContentsAt(index, TabCloseTypes::CLOSE_NONE);
  }
}

// Whether `controller`'s window is in use: the window in front, of this app.
bool IsWindowInUse(SidebarController* controller) {
  return controller->browser()->IsActive();
}

// Moves the open page of `from` (in one window) into `to` (another window's tab for the same tab),
// which gives up its sleeping copy; `from` keeps a sleeping copy of the page. A window showing
// `from` (or the split view it is in) shows another tab first.
void HandOverPage(tabs::TabInterface* from, tabs::TabInterface* to) {
  BrowserWindowInterface* from_window = from->GetBrowserWindowInterface();
  BrowserWindowInterface* to_window = to->GetBrowserWindowInterface();
  if (!from_window || !to_window || from_window == to_window || !HasOwnPage(from)) {
    return;
  }
  TabStripModel* from_model = from_window->GetTabStripModel();
  TabStripModel* to_model = to_window->GetTabStripModel();
  // Shown there, alone or in its split view: another tab is shown instead. The page doesn't move
  // while that window still shows it.
  const auto shows_from = [from, from_model] {
    const tabs::TabInterface* shown = from_model->GetActiveTab();
    return shown == from || (from->IsSplit() && shown && shown->GetSplit() == from->GetSplit());
  };
  if (shows_from() &&
      (!ShowAnotherTabInstead(*from_model, from_model->GetActiveTab()) || shows_from())) {
    return;
  }
  base::AutoReset<int> applying(&g_applying, g_applying + 1);
  content::WebContents* page = from->GetContents();
  std::unique_ptr<content::WebContents> live =
      from_model->DiscardWebContents(page, SleepingCopyOf(page));
  // The copy `to` had goes; the page takes its place.
  std::unique_ptr<content::WebContents> old =
      to_model->DiscardWebContents(to->GetContents(), std::move(live));
  from_model->UpdateWebContentsState(from->GetContents(), TabChangeType::kAll);
  to_model->UpdateWebContentsState(to->GetContents(), TabChangeType::kAll);
}

// Adds a sleeping copy of `source` (a tab of another window) to `browser`, pinned or not, at the
// end of its area, with `source`'s history, title, name, link and mirror id.
tabs::TabInterface* AddSleepingCopy(BrowserWindowInterface* browser,
                                    tabs::TabInterface* source,
                                    bool pinned) {
  TabStripModel* model = browser->GetTabStripModel();
  const int at =
      model->InsertWebContentsAt(pinned ? model->IndexOfFirstNonPinnedTab() : model->count(),
                                 SleepingCopyOf(source->GetContents()),
                                 pinned ? AddTabTypes::ADD_PINNED : AddTabTypes::ADD_NONE);
  tabs::TabInterface* tab = model->GetTabAtIndex(at);
  if (tab) {
    Copies().insert(tab->GetHandle());
    MirrorIds()[tab->GetHandle()] = MirrorIdOf(source);
    SetTabCustom(tab, GetTabCustom(source));
  }
  return tab;
}

// Forgets what the windows showing `space_id` agreed on once fewer than two show it: a window that
// comes to it later starts from the one that shows it then.
void ForgetSharedIfAlone(const std::string& space_id, const SidebarController* leaving) {
  int windows = 0;
  for (SidebarController* controller : SidebarController::All()) {
    if (controller != leaving && !controller->IsPrivate() &&
        controller->GetActiveSpaceId() == space_id &&
        !controller->browser()->GetTabStripModel()->closing_all()) {
      ++windows;
    }
  }
  if (windows < 2) {
    Shared().erase(space_id);
  }
}

// Closes `tab` of `model`, which sync closed. One whose page asks first may stay: it is a tab of
// its own then, with an id of its own.
void CloseSyncedTab(TabStripModel* model, tabs::TabInterface* tab) {
  const tabs::TabHandle handle = tab->GetHandle();
  CloseKeepingWindow(model, tab);
  if (tabs::TabInterface* left = handle.Get();
      left && model->GetIndexOfTab(left) != TabStripModel::kNoTab) {
    ForgetSyncId(left);
  }
}

// Spaces parked in some window whose saved tabs sync changed: they take them when shown. With a
// set, only the tabs with those sync ids close then (ShowSyncedTabs).
std::map<std::string, std::optional<std::set<std::string>>>& SyncedParkedSpaces() {
  static base::NoDestructor<std::map<std::string, std::optional<std::set<std::string>>>> spaces;
  return *spaces;
}

}  // namespace

void ForgetSyncId(tabs::TabInterface* tab) {
  TabCustom custom = GetTabCustom(tab);
  custom.sync_id.clear();
  SetTabCustom(tab, std::move(custom));
}

std::vector<SidebarController*> SidebarController::Sharers() const {
  std::vector<SidebarController*> sharers;
  if (is_private_) {
    return sharers;
  }
  for (SidebarController* other : All()) {
    if (other != this && !other->is_private_ && other->active_id_ == active_id_ &&
        other->GetProfileBaseName() == GetProfileBaseName()) {
      sharers.push_back(other);
    }
  }
  return sharers;
}

std::vector<SidebarController*> SidebarController::OpenSharers() const {
  std::vector<SidebarController*> open = Sharers();
  std::erase_if(open, [](SidebarController* sharer) {
    return sharer->browser()->GetTabStripModel()->closing_all();
  });
  return open;
}

std::vector<tabs::TabInterface*> SidebarController::SharedTabsHere() const {
  std::vector<tabs::TabInterface*> shared;
  for (tabs::TabInterface* tab : *browser_->GetTabStripModel()) {
    if (!IsUnusedTab(tab)) {
      shared.push_back(tab);
    }
  }
  return shared;
}

std::vector<MirroredTab> SidebarController::MirrorState() const {
  TabStripModel* model = browser_->GetTabStripModel();
  std::vector<MirroredTab> state;
  for (tabs::TabInterface* tab : SharedTabsHere()) {
    MirroredTab mirrored{
        .id = MirrorIdOf(tab), .pinned = tab->IsPinned(), .custom = GetTabCustom(tab)};
    if (tab->IsPinned()) {
      if (const PinnedGroup* group = pinned_groups_->GroupOf(tab)) {
        mirrored.group = *group;
      }
    } else if (const std::optional<tab_groups::TabGroupId> group = tab->GetGroup()) {
      PinnedGroup shared{.id = GroupKeyOf(*group)};
      if (const TabGroup* tab_group = model->group_model()->GetTabGroup(*group)) {
        shared.title = tab_group->visual_data()->title();
        shared.color = static_cast<int>(tab_group->visual_data()->color());
        shared.collapsed = tab_group->visual_data()->is_collapsed();
      }
      mirrored.group = shared;
    }
    if (const std::optional<split_tabs::SplitTabId> split = tab->GetSplit()) {
      MirroredSplit shared{.key = KeyOf(*split)};
      if (const split_tabs::SplitTabData* data = model->GetSplitData(*split)) {
        shared.layout = static_cast<int>(data->visual_data()->split_layout());
        shared.ratio = data->visual_data()->split_ratio();
      }
      mirrored.split = shared;
    }
    state.push_back(std::move(mirrored));
  }
  return state;
}

void SidebarController::ScheduleMirror() {
  if (is_private_ || g_applying > 0 || mirror_pending_ || Sharers().empty()) {
    return;
  }
  mirror_pending_ = true;
  base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(
                     [](base::WeakPtr<SidebarController> self) {
                       if (self) {
                         self->mirror_pending_ = false;
                         self->PushMirror();
                       }
                     },
                     GetWeakPtr()));
}

void SidebarController::RefreshCopies() {
  base::AutoReset<int> applying(&g_applying, g_applying + 1);
  for (SidebarController* sharer : Sharers()) {
    TabStripModel* model = sharer->browser()->GetTabStripModel();
    if (model->closing_all()) {
      continue;
    }
    for (tabs::TabInterface* copy : sharer->SharedTabsHere()) {
      if (!Copies().contains(copy->GetHandle()) || copy->IsActivated()) {
        continue;
      }
      tabs::TabInterface* original = TabWithMirrorId(this, MirrorIdOf(copy));
      if (!original || !HasOwnPage(original)) {
        continue;
      }
      content::WebContents* page = original->GetContents();
      content::WebContents* old = copy->GetContents();
      content::NavigationEntry* entry = page->GetController().GetLastCommittedEntry();
      if (!entry || entry->IsInitialEntry()) {
        continue;  // nothing of its own to show yet
      }
      if (page->GetLastCommittedURL() == old->GetLastCommittedURL()) {
        // The same page with a new title (a count, a clock): the copy's entry takes it.
        content::NavigationEntry* copied = old->GetController().GetLastCommittedEntry();
        if (copied && copied->GetTitle() != page->GetTitle()) {
          copied->SetTitle(page->GetTitle());
          old->NotifyNavigationStateChanged(content::INVALIDATE_TYPE_TITLE);
          model->UpdateWebContentsState(old, TabChangeType::kAll);
        }
        continue;
      }
      // Another page: a new copy, with its history.
      std::unique_ptr<content::WebContents> replaced =
          model->DiscardWebContents(old, SleepingCopyOf(page));
      model->UpdateWebContentsState(copy->GetContents(), TabChangeType::kAll);
    }
  }
}

void SidebarController::PushMirror() {
  TabStripModel* model = browser_->GetTabStripModel();
  // A closing window's tabs are leaving, not being removed; a drag sends its change at its end.
  if (g_applying > 0 || model->closing_all() || TabDragController::IsActive()) {
    return;
  }
  const std::vector<SidebarController*> sharers = Sharers();
  if (sharers.empty()) {
    Shared().erase(active_id_);
    return;
  }
  // The other windows' sleeping copies of the pages open here follow them: their rows show what
  // the page shows.
  RefreshCopies();
  const std::vector<MirroredTab> window = MirrorState();
  auto [it, inserted] = Shared().try_emplace(active_id_, window);
  const MirrorChange change = DiffMirror(it->second, window);
  if (change.empty()) {
    return;
  }
  it->second = ApplyMirrorChange(it->second, change, window);
  for (SidebarController* sharer : sharers) {
    sharer->MakeTabsLike(ApplyMirrorChange(sharer->MirrorState(), change, window), this);
  }
}

void SidebarController::MakeTabsLike(const std::vector<MirroredTab>& wanted,
                                     SidebarController* source) {
  TabStripModel* model = browser_->GetTabStripModel();
  if (model->closing_all()) {
    return;
  }
  base::AutoReset<int> applying(&g_applying, g_applying + 1);
  const std::vector<tabs::TabInterface*> current = SharedTabsHere();
  std::vector<uint64_t> ids;
  std::vector<bool> open;
  for (tabs::TabInterface* tab : current) {
    ids.push_back(MirrorIdOf(tab));
    open.push_back(HasOwnPage(tab));
  }
  std::vector<uint64_t> wanted_ids;
  for (const MirroredTab& tab : wanted) {
    wanted_ids.push_back(tab.id);
  }
  const MirrorPlan plan = PlanMirror(ids, open, wanted_ids);

  // New tabs first, so the window never runs out of tabs.
  std::vector<tabs::TabInterface*> slots;
  std::vector<const MirroredTab*> wanted_of;  // for each of `slots`
  for (size_t i = 0; i < plan.slots.size(); ++i) {
    tabs::TabInterface* tab = plan.slots[i] ? current[*plan.slots[i]] : nullptr;
    if (!tab) {
      if (tabs::TabInterface* original = TabWithMirrorId(source, wanted[i].id)) {
        tab = AddSleepingCopy(browser_, original, wanted[i].pinned);
      }
    }
    if (tab) {
      slots.push_back(tab);
      wanted_of.push_back(&wanted[i]);
    }
  }
  for (size_t i : plan.close) {
    tabs::TabInterface* tab = current[i];
    // A page open here whose tab the other window still has (it went from the shared list some
    // other way) goes to that tab.
    if (HasOwnPage(tab)) {
      if (tabs::TabInterface* there = TabWithMirrorId(source, ids[i]);
          there && !HasOwnPage(there)) {
        HandOverPage(tab, there);
      }
    }
    CloseKeepingWindow(model, tab);
  }

  // Split views come apart first when they change, or when tabs pin, unpin or move (a split view's
  // tabs move and pin together); the wanted ones are made again below.
  const auto index_of = [&](tabs::TabInterface* tab) { return model->GetIndexOfTab(tab); };
  bool reorders = false;
  for (size_t i = 0; i < slots.size(); ++i) {
    reorders |=
        index_of(slots[i]) != static_cast<int>(i) || slots[i]->IsPinned() != wanted_of[i]->pinned;
  }
  for (size_t i = 0; i < slots.size(); ++i) {
    tabs::TabInterface* tab = slots[i];
    const std::optional<split_tabs::SplitTabId> split = tab->GetSplit();
    if (split && model->ContainsSplit(*split) &&
        (reorders || !wanted_of[i]->split || wanted_of[i]->split->key != KeyOf(*split))) {
      model->RemoveSplit(*split);
    }
  }
  // Pinned or not, as wanted.
  for (size_t i = 0; i < slots.size(); ++i) {
    if (slots[i]->IsPinned() != wanted_of[i]->pinned) {
      model->SetTabPinned(index_of(slots[i]), wanted_of[i]->pinned);
    }
  }
  // In the wanted order.
  for (size_t i = 0; i < slots.size(); ++i) {
    const int index = index_of(slots[i]);
    if (index != TabStripModel::kNoTab && index != static_cast<int>(i)) {
      model->MoveWebContentsAt(index, static_cast<int>(i), /*select_after_move=*/false);
    }
  }
  // Today tabs' groups: each shared key a group of this window's, with its name and colour.
  if (model->SupportsTabGroups()) {
    std::map<std::string, std::vector<tabs::TabInterface*>> members;
    std::map<std::string, const PinnedGroup*> visuals;
    std::vector<int> ungroup;
    for (size_t i = 0; i < slots.size(); ++i) {
      tabs::TabInterface* tab = slots[i];
      if (tab->IsPinned()) {
        continue;
      }
      if (wanted_of[i]->group) {
        members[wanted_of[i]->group->id].push_back(tab);
        visuals[wanted_of[i]->group->id] = &*wanted_of[i]->group;
      } else if (tab->GetGroup()) {
        ungroup.push_back(index_of(tab));
      }
    }
    if (!ungroup.empty()) {
      std::ranges::sort(ungroup);
      model->RemoveFromGroup(ungroup);
    }
    for (const auto& [key, tabs] : members) {
      std::optional<tab_groups::TabGroupId> group = GroupWithKey(model, key);
      std::vector<int> joining;
      for (tabs::TabInterface* tab : tabs) {
        if (tab->GetGroup() != group || !group) {
          joining.push_back(index_of(tab));
        }
      }
      std::ranges::sort(joining);
      if (!group && !joining.empty()) {
        group = model->AddToNewGroup(joining);
        SetGroupKey(*group, key);
      } else if (group && !joining.empty()) {
        model->AddToExistingGroup(joining, *group);
      }
      const PinnedGroup* want = visuals[key];
      if (group && model->group_model()->ContainsTabGroup(*group)) {
        const tab_groups::TabGroupVisualData* now =
            model->group_model()->GetTabGroup(*group)->visual_data();
        if (now->title() != want->title || static_cast<int>(now->color()) != want->color ||
            now->is_collapsed() != want->collapsed) {
          model->ChangeTabGroupVisuals(
              *group, tab_groups::TabGroupVisualData(
                          want->title, static_cast<uint32_t>(want->color), want->collapsed));
        }
      }
    }
  }
  // Split views: each pair with a shared key, side by side, one split view here.
  for (size_t i = 0; i + 1 < slots.size(); ++i) {
    const MirroredTab* left = wanted_of[i];
    const MirroredTab* right = wanted_of[i + 1];
    if (!left->split || !right->split || left->split->key != right->split->key) {
      continue;
    }
    tabs::TabInterface* a = slots[i];
    tabs::TabInterface* b = slots[i + 1];
    if (a->IsSplit() && a->GetSplit() == b->GetSplit()) {
      ++i;
      continue;
    }
    std::vector<int> indices = {index_of(a), index_of(b)};
    std::ranges::sort(indices);
    if (a->IsSplit() || b->IsSplit() || a->IsPinned() != b->IsPinned() ||
        indices[1] != indices[0] + 1 || a->GetGroup() != b->GetGroup()) {
      continue;
    }
    const split_tabs::SplitTabId split = split_tabs::SplitTabId::GenerateNew();
    SplitKeys()[split] = left->split->key;
    model->RestoreSplit(
        split, indices,
        split_tabs::SplitTabVisualData(
            left->split->layout == static_cast<int>(split_tabs::SplitTabLayout::kStacked)
                ? split_tabs::SplitTabLayout::kStacked
                : split_tabs::SplitTabLayout::kSideBySide,
            left->split->ratio));
    ++i;
  }
  // Names, links and pinned groups.
  std::vector<std::pair<tabs::TabInterface*, std::optional<PinnedGroup>>> pinned_groups;
  for (size_t i = 0; i < slots.size(); ++i) {
    SetTabCustom(slots[i], wanted_of[i]->custom);
    if (slots[i]->IsPinned()) {
      pinned_groups.emplace_back(slots[i], wanted_of[i]->group);
    }
  }
  pinned_groups_->Mirror(pinned_groups);
  ScheduleSave();
}

void SidebarController::JoinSharedSpace() {
  const std::vector<SidebarController*> sharers = Sharers();
  if (sharers.empty()) {
    return;
  }
  SidebarController* other = sharers.front();
  const std::vector<MirroredTab> theirs = other->MirrorState();
  // With one other window, it is what that window shows now; windows that share already keep
  // what they agreed on, so a change one of them hasn't sent yet still goes out.
  if (sharers.size() == 1) {
    Shared().insert_or_assign(active_id_, theirs);
  } else {
    Shared().try_emplace(active_id_, theirs);
  }
  // Its own tabs stand for theirs by link (after a restart, both windows come back with their own
  // copies); the others are tabs of its own, which the other windows then get too.
  const std::vector<tabs::TabInterface*> own = SharedTabsHere();
  const std::vector<tabs::TabInterface*> their_tabs = other->SharedTabsHere();
  const auto link = [](const tabs::TabInterface* tab) {
    return tab->IsPinned() ? PinnedUrlOf(tab) : CurrentUrlOf(tab);
  };
  std::vector<GURL> own_links;
  std::vector<GURL> their_links;
  std::ranges::transform(own, std::back_inserter(own_links), link);
  std::ranges::transform(their_tabs, std::back_inserter(their_links), link);
  const std::vector<std::optional<size_t>> match = MatchTabsByLink(own_links, their_links);
  for (size_t i = 0; i < own.size(); ++i) {
    if (match[i]) {
      MirrorIds()[own[i]->GetHandle()] = MirrorIdOf(their_tabs[*match[i]]);
    } else {
      NewMirrorId(own[i]);
    }
  }
  // Tabs not loaded yet (after a restart) hold no page of their own: shown, they take it from the
  // window that has it open.
  for (SidebarController* window : {static_cast<SidebarController*>(this), other}) {
    for (tabs::TabInterface* tab : window->SharedTabsHere()) {
      if (IsAsleep(*tab)) {
        Copies().insert(tab->GetHandle());
      }
    }
  }
  // The shared tabs, with its own after them (pinned ones after the pinned tabs).
  std::vector<MirroredTab> wanted = Shared()[active_id_];
  const std::vector<MirroredTab> mine = MirrorState();
  for (size_t i = 0; i < own.size(); ++i) {
    if (!match[i]) {
      wanted.push_back(mine[i]);
    }
  }
  std::ranges::stable_partition(wanted, &MirroredTab::pinned);
  MakeTabsLike(wanted, other);
  ScheduleMirror();  // its own tabs go to the others
}

bool SidebarController::LeaveSharedSpace(const std::vector<tabs::TabHandle>& outgoing) {
  const std::vector<SidebarController*> sharers = OpenSharers();
  if (sharers.empty()) {
    Shared().erase(active_id_);
    return false;
  }
  // The space's tabs among the tabs leaving, not those of the space this window goes to: the
  // others have them all, so they close here once their open pages are there.
  std::vector<tabs::TabInterface*> leaving;
  for (const tabs::TabHandle& handle : outgoing) {
    if (tabs::TabInterface* tab = handle.Get();
        tab && tab->GetBrowserWindowInterface() == browser_) {
      leaving.push_back(tab);
    }
  }
  HandPagesTo(leaving, sharers.front());
  ForgetSharedIfAlone(active_id_, this);
  base::AutoReset<int> applying(&g_applying, g_applying + 1);
  TabStripModel* model = browser_->GetTabStripModel();
  for (tabs::TabInterface* tab : leaving) {
    CloseKeepingWindow(model, tab);
  }
  return true;
}

void SidebarController::HandPagesTo(const std::vector<tabs::TabInterface*>& tabs,
                                    SidebarController* other) {
  for (tabs::TabInterface* tab : tabs) {
    if (IsUnusedTab(tab) || !HasOwnPage(tab)) {
      continue;
    }
    if (tabs::TabInterface* there = TabWithMirrorId(other, MirrorIdOf(tab));
        there && !HasOwnPage(there)) {
      HandOverPage(tab, there);
    }
  }
}

void SidebarController::ForgetSharedOnClose() {
  ForgetSharedIfAlone(active_id_, this);
}

void SidebarController::WillCloseSharedWindow() {
  // Quitting closes every window: the pages close with the app.
  if (browser_shutdown::IsTryingToQuit()) {
    return;
  }
  const std::vector<SidebarController*> sharers = OpenSharers();
  if (sharers.empty()) {
    return;
  }
  const std::vector<tabs::TabInterface*> tabs = SharedTabsHere();
  HandPagesTo(tabs, sharers.front());
}

void SidebarController::TakePagesHere(const std::vector<tabs::TabInterface*>& tabs) {
  for (tabs::TabInterface* tab : tabs) {
    if (!tab || HasOwnPage(tab)) {
      continue;
    }
    for (SidebarController* sharer : OpenSharers()) {
      if (tabs::TabInterface* there = TabWithMirrorId(sharer, MirrorIdOf(tab));
          there && HasOwnPage(there)) {
        HandOverPage(there, tab);
        break;
      }
    }
  }
}

void SidebarController::PullPage(tabs::TabHandle handle) {
  tabs::TabInterface* tab = handle.Get();
  if (!tab || tab->GetBrowserWindowInterface() != browser_ || !Copies().contains(handle)) {
    return;
  }
  // Shown with its split view: both of its tabs.
  std::vector<tabs::TabInterface*> shown = {tab};
  if (const std::optional<split_tabs::SplitTabId> split = tab->GetSplit()) {
    for (tabs::TabInterface* other : *browser_->GetTabStripModel()) {
      if (other != tab && other->GetSplit() == split) {
        shown.push_back(other);
      }
    }
  }
  if (!tab->IsActivated()) {
    // Shown and left before this ran: if it loaded a page of its own meanwhile, it holds it.
    if (!IsAsleep(*tab)) {
      Copies().erase(handle);
    }
    return;
  }
  for (tabs::TabInterface* each : shown) {
    if (!Copies().contains(each->GetHandle())) {
      continue;
    }
    const uint64_t id = MirrorIdOf(each);
    bool pulled = false;
    bool waits = false;
    for (SidebarController* sharer : OpenSharers()) {
      tabs::TabInterface* there = TabWithMirrorId(sharer, id);
      if (!there || !HasOwnPage(there)) {
        continue;
      }
      // Not out of the window in use, unless this one is used: then it comes once this one is.
      tabs::TabInterface* shown_tab = sharer->browser()->GetTabStripModel()->GetActiveTab();
      const bool shown_there = there->IsActivated() || (there->IsSplit() && shown_tab &&
                                                        shown_tab->GetSplit() == there->GetSplit());
      if (!ShouldPullPage(IsWindowInUse(this), shown_there, IsWindowInUse(sharer))) {
        waits = true;
        break;
      }
      HandOverPage(there, each);
      pulled = true;
      break;
    }
    if (!pulled && !waits) {
      // Open nowhere else: it loads its own page.
      LoadOwnPage(each);
    }
  }
}

// static
void SidebarController::NoteMirrorInserted(tabs::TabInterface* tab) {
  // A tab that came from another window showing the space, beside this window's copy of it (a
  // drag), is a tab of its own here: the window it left gives the old one up.
  const auto it = MirrorIds().find(tab->GetHandle());
  BrowserWindowInterface* window = tab->GetBrowserWindowInterface();
  if (it == MirrorIds().end() || !window) {
    return;
  }
  for (tabs::TabInterface* other : *window->GetTabStripModel()) {
    if (other != tab) {
      if (const auto other_id = MirrorIds().find(other->GetHandle());
          other_id != MirrorIds().end() && other_id->second == it->second) {
        NewMirrorId(tab);
        return;
      }
    }
  }
}

// static
void SidebarController::NoteMirrorPage(tabs::TabInterface* tab, bool has_page) {
  std::erase_if(Copies(), [](const tabs::TabHandle& handle) { return !handle.Get(); });
  if (has_page) {
    Copies().erase(tab->GetHandle());
  } else {
    Copies().insert(tab->GetHandle());
  }
}

class SidebarController::PinnedSyncHooks : public PinnedSyncShell {
 public:
  void SaveShownSpaces() override {
    for (SidebarController* controller : SidebarController::All()) {
      if (controller->save_timer_.IsRunning()) {
        controller->save_timer_.Stop();
        controller->SaveActiveTabs();
      }
    }
  }

  // The window showing `space_id` shows what sync changed (the windows sharing it follow it);
  // a window keeping it parked shows it when it shows the space again.
  bool ShowSyncedTabs(const std::string& space_id) override {
    const std::vector<SidebarController*> all = SidebarController::All();
    for (SidebarController* controller : all) {
      // Not one that is closing, whose tabs are going: another may show the space too.
      if (!controller->is_private_ && controller->active_id_ == space_id &&
          !controller->browser_->GetTabStripModel()->closing_all()) {
        controller->ShowSyncedTabs();
        return true;
      }
    }
    if (std::ranges::any_of(all, [&](const SidebarController* controller) {
          return ParkedIn(controller, space_id) != nullptr;
        })) {
      SyncedParkedSpaces().try_emplace(space_id);
      return true;
    }
    return false;
  }

  void FollowSpace(const std::string& space_id, const std::string& new_id) override {
    for (SidebarController* controller : SidebarController::All()) {
      controller->FollowSpace(space_id, new_id);
    }
    if (auto parked = SyncedParkedSpaces().extract(space_id)) {
      parked.key() = new_id;
      SyncedParkedSpaces().insert(std::move(parked));
    }
  }
};

// static
void SidebarController::ConnectPinnedSync() {
  static base::NoDestructor<PinnedSyncHooks> hooks;
  SetPinnedSyncShell(hooks.get());
}

// What a click on a sent page's notice does, for the tooltip and screen readers.
constexpr char16_t kShowSentTab[] = u"Show the tab";

class SidebarController::SentTabsHooks : public SentTabsShell {
 public:
  void OpenSentTab(const SyncSentTab& sent) override {
    const GURL url(sent.url);
    if (!url.is_valid()) {
      return;
    }
    SidebarController* front = Front();
    std::string sync_id = sent.tab;
    // A tab here that mirrors the one it was sent from, showing that page, only comes up from the
    // notice.
    if (sync_id.empty() || !SentPageHasItsTab(MirrorUrl(sync_id), url)) {
      SavedTab saved;
      saved.url = url;
      saved.title = base::UTF8ToUTF16(sent.title);
      saved.custom.sync_id = sync_id = base::Uuid::GenerateRandomV4().AsLowercaseString();
      const std::string space = SpaceFor(sent.space, front);
      if (space.empty()) {
        return;
      }
      // At the end of the space's today tabs, asleep: in the window showing it, or in its saved
      // tabs for when one does. A window keeping the space parked takes it from there when it
      // shows the space again, as it takes today tabs sync changed meanwhile.
      AddImportedTabs(space, {saved});
      const std::vector<SidebarController*> all = All();
      if (std::ranges::none_of(all,
                               [&](const SidebarController* controller) {
                                 return !controller->is_private_ &&
                                        controller->active_id_ == space;
                               }) &&
          std::ranges::any_of(all, [&](const SidebarController* controller) {
            return ParkedIn(controller, space) != nullptr;
          })) {
        SyncedParkedSpaces().try_emplace(space);
      }
    }
    if (front) {
      // The tab it opened in, or the sender's that tab took over (SentNoticeTabs).
      ShowNotice(front->browser_, SentFromNotice(sent.from), kShowSentTab,
                 base::BindOnce(
                     [](base::WeakPtr<SidebarController> front, const std::string& sync_id,
                        const std::string& sender, const GURL& url) {
                       for (const std::string& id :
                            SentNoticeTabs(sync_id, sender, MirrorUrl(sender), url)) {
                         if (!front || front->ShowTabWithSyncId(id)) {
                           return;
                         }
                       }
                     },
                     front->GetWeakPtr(), sync_id, std::string(sent.tab), url));
    }
  }

 private:
  // The window the notice shows in: the last one used, else any, with spaces.
  static SidebarController* Front() {
    SidebarController* front =
        FromBrowser(GetLastActiveBrowserWindowInterfaceWithAnyProfile());
    if (front && !front->is_private_) {
      return front;
    }
    for (SidebarController* controller : All()) {
      if (!controller->is_private_) {
        return controller;
      }
    }
    return nullptr;
  }

  // The page the tab here with `sync_id` shows, open in a window or saved in a space, if there is
  // one.
  static std::optional<GURL> MirrorUrl(const std::string& sync_id) {
    for (SidebarController* controller : All()) {
      for (tabs::TabInterface* tab : *controller->browser_->GetTabStripModel()) {
        if (GetTabCustom(tab).sync_id == sync_id) {
          return tab->GetContents()->GetVisibleURL();
        }
      }
    }
    const PrefService& local_state = *g_browser_process->local_state();
    for (const Space& space : ReadSpaces(local_state, std::string())) {
      for (const SavedTab& tab : ReadSpaceTabs(local_state, space.id)) {
        if (tab.custom.sync_id == sync_id) {
          return tab.url;
        }
      }
    }
    return std::nullopt;
  }

  // The space it opens in (SentTabSpace): the one it was sent from, if this device has it; else
  // the one the front window shows; else the first profile's first.
  static std::string SpaceFor(const std::string& sent_space, SidebarController* front) {
    return SentTabSpace(ReadSpaces(*g_browser_process->local_state(), chrome::kInitialProfile),
                        sent_space, front ? front->GetActiveSpaceId() : std::string(),
                        chrome::kInitialProfile);
  }
};

void SidebarController::ConnectSentTabs() {
  static base::NoDestructor<SentTabsHooks> hooks;
  SetSentTabsShell(hooks.get());
}

bool SidebarController::ShowTabWithSyncId(const std::string& sync_id) {
  if (sync_id.empty() || is_private_) {
    return false;
  }
  // Open in a window: that one comes up on it.
  for (SidebarController* controller : All()) {
    if (controller->is_private_) {
      continue;
    }
    TabStripModel* model = controller->browser_->GetTabStripModel();
    for (tabs::TabInterface* tab : *model) {
      if (GetTabCustom(tab).sync_id == sync_id) {
        model->ActivateTab(tab);
        controller->browser_->GetWindow()->Activate();
        return true;
      }
    }
  }
  // Saved in a space no window shows: this window switches to it.
  const std::vector<Space> spaces = GetSpaces();
  for (size_t i = 0; i < spaces.size(); ++i) {
    const std::vector<SavedTab> saved = ReadSpaceTabs(*local_state(), spaces[i].id);
    if (std::ranges::none_of(saved,
                             [&](const SavedTab& t) { return t.custom.sync_id == sync_id; })) {
      continue;
    }
    SwitchTo(i);
    for (SidebarController* controller : All()) {
      if (controller->active_id_ == spaces[i].id && !controller->is_private_) {
        TabStripModel* model = controller->browser_->GetTabStripModel();
        for (tabs::TabInterface* tab : *model) {
          if (GetTabCustom(tab).sync_id == sync_id) {
            model->ActivateTab(tab);
            return true;
          }
        }
      }
    }
    return false;
  }
  return false;
}

void SidebarController::FollowSpace(const std::string& id, const std::string& new_id) {
  if (is_private_) {
    return;
  }
  if (auto parked = detached_.extract(id)) {
    parked.key() = new_id;
    detached_.insert(std::move(parked));
  }
  if (active_id_ == id) {
    active_id_ = new_id;
    SaveWindowSpace();
  }
}

void SidebarController::ShowTabsSyncedWhileParked() {
  if (const auto it = SyncedParkedSpaces().find(active_id_); it != SyncedParkedSpaces().end()) {
    const std::optional<std::set<std::string>> closed = it->second;
    ShowSyncedTabs(closed ? &*closed : nullptr);
  }
}

// static
const std::set<std::string>* SidebarController::ClosedWhileUnshown(PrefService& local_state,
                                                                   const std::string& space_id) {
  static base::NoDestructor<std::map<std::string, std::set<std::string>>> closed;
  if (std::optional<std::set<std::string>> noted = TakeSyncedUnshown(local_state, space_id)) {
    (*closed)[space_id].merge(*noted);
  }
  const auto it = closed->find(space_id);
  return it == closed->end() ? nullptr : &it->second;
}

void SidebarController::ParkedWhileUnshown(const std::string& space_id,
                                           const std::set<std::string>& closed) {
  SyncedParkedSpaces().insert_or_assign(space_id, closed);
}

void SidebarController::ShowSyncedTabs(const std::set<std::string>* closed) {
  TabStripModel* model = browser_->GetTabStripModel();
  if (is_private_ || model->closing_all()) {
    return;
  }
  SyncedParkedSpaces().erase(active_id_);
  // One pinned or unpinned on another device is still this tab: it moves, its page as it is.
  std::map<std::string, bool> pinned;
  for (const SavedTab& tab : ReadSpaceTabs(*local_state(), active_id_)) {
    if (!tab.custom.sync_id.empty()) {
      pinned[tab.custom.sync_id] = tab.pinned;
    }
  }
  for (tabs::TabInterface* tab : std::vector<tabs::TabInterface*>(model->begin(), model->end())) {
    const auto it = pinned.find(GetTabCustom(tab).sync_id);
    if (it == pinned.end() || it->second == tab->IsPinned()) {
      continue;
    }
    if (const std::optional<split_tabs::SplitTabId> split = tab->GetSplit();
        split && model->ContainsSplit(*split)) {
      model->RemoveSplit(*split);  // else its other tab would move with it
    }
    model->SetTabPinned(model->GetIndexOfTab(tab), it->second);
  }
  ShowSyncedPinnedTabs(closed);
  ShowSyncedTodayTabs(closed);
}

void SidebarController::ShowSyncedTodayTabs(const std::set<std::string>* closed) {
  TabStripModel* model = browser_->GetTabStripModel();
  std::vector<SavedTab> wanted;
  std::vector<std::string> wanted_ids;
  std::vector<GURL> wanted_links;
  for (SavedTab& tab : ReadSpaceTabs(*local_state(), active_id_)) {
    if (!tab.pinned && !tab.custom.sync_id.empty()) {
      wanted_ids.push_back(tab.custom.sync_id);
      wanted_links.push_back(tab.url);
      wanted.push_back(std::move(tab));
    }
  }
  // The today tabs here, by the ids sync knows them by: whatever page a tab shows, it is the same
  // tab. One that no synced tab is by id (none yet, or one sync replaced as the tab took over a
  // record) is a free synced tab on its address, if there is one, and takes its id. A blank tab
  // and the welcome page aren't synced and stay.
  std::vector<tabs::TabInterface*> live;
  std::vector<std::string> live_ids;
  std::vector<GURL> live_links;
  for (int i = model->IndexOfFirstNonPinnedTab(); i < model->count(); ++i) {
    tabs::TabInterface* tab = model->GetTabAtIndex(i);
    const std::vector<SavedTab> saved = SavedTabsOf({tab}, /*mark_active=*/false);
    if (!saved.empty() && SyncsTodayTabAt(saved.front().url)) {
      live.push_back(tab);
      live_ids.push_back(saved.front().custom.sync_id);
      live_links.push_back(saved.front().url);
    }
  }
  const std::vector<int> match = MatchSyncedTabs(live_ids, live_links, wanted_ids, wanted_links);

  // New tabs first, so the window never runs out of tabs: asleep, at the end, without groups
  // (below).
  std::vector<SavedTab> to_add;
  for (size_t i = 0; i < wanted.size(); ++i) {
    if (match[i] < 0) {
      SavedTab tab = wanted[i];
      tab.active = false;
      tab.group_id.clear();
      tab.split_id.clear();
      to_add.push_back(std::move(tab));
    }
  }
  const std::vector<tabs::TabInterface*> added =
      to_add.empty() ? std::vector<tabs::TabInterface*>()
                     : AddSavedTabs(to_add, /*show_active=*/false);
  // Each synced tab here, in order, with the record it is.
  std::vector<tabs::TabInterface*> slots;
  std::vector<const SavedTab*> wanted_of;
  size_t next_added = 0;
  for (size_t i = 0; i < wanted.size(); ++i) {
    tabs::TabInterface* tab =
        match[i] >= 0 ? live[match[i]] : (next_added < added.size() ? added[next_added++] : nullptr);
    if (tab) {
      slots.push_back(tab);
      wanted_of.push_back(&wanted[i]);
    }
  }
  // One with an id that no record has was closed elsewhere.
  for (size_t i = 0; i < live.size(); ++i) {
    if (live_ids[i].empty() || std::ranges::contains(slots, live[i]) ||
        (closed && !closed->contains(live_ids[i]))) {
      continue;
    }
    if (IsBlankTabUrl(live_links[i])) {
      ForgetSyncId(live[i]);  // a blank page stays, a tab of its own now
    } else {
      CloseSyncedTab(model, live[i]);
    }
  }
  const auto index_of = [&](tabs::TabInterface* tab) { return model->GetIndexOfTab(tab); };
  const auto group_of = [](tabs::TabInterface* tab) {
    const std::optional<tab_groups::TabGroupId> group = tab->GetGroup();
    return group ? GroupKeyOf(*group) : std::string();
  };

  // Groups: a tab in another group than its record's leaves it first, then each synced group
  // takes its tabs. A group keeps its id on every device; while another window here has a group
  // with it (it is moving here from that window's space), it is this group's key (group_keys.h).
  TabGroupModel* groups = model->group_model();
  // How each group the sync changes is collapsed, for SyncedGroupCollapsed: new here (none yet),
  // or as it was here before a tab joined it, which Chromium expands as the tab comes.
  std::set<tab_groups::TabGroupId> made_here;
  std::map<tab_groups::TabGroupId, bool> collapsed_before;
  if (groups) {
    std::vector<int> leaving;
    for (size_t k = 0; k < slots.size(); ++k) {
      if (slots[k]->GetGroup() && group_of(slots[k]) != wanted_of[k]->group_id) {
        leaving.push_back(index_of(slots[k]));
      }
    }
    if (!leaving.empty()) {
      std::ranges::sort(leaving);
      model->RemoveFromGroup(leaving);
    }
    std::vector<std::string> group_order;
    std::map<std::string, std::vector<tabs::TabInterface*>> members;
    for (size_t k = 0; k < slots.size(); ++k) {
      const std::string& id = wanted_of[k]->group_id;
      if (id.empty()) {
        continue;
      }
      if (!members.contains(id)) {
        group_order.push_back(id);
      }
      members[id].push_back(slots[k]);
    }
    for (const std::string& id : group_order) {
      const std::optional<base::Token> token = base::Token::FromString(id);
      if (!token) {
        continue;
      }
      const std::optional<tab_groups::TabGroupId> with_key = GroupWithKey(model, id);
      const bool here = with_key.has_value();
      tab_groups::TabGroupId group =
          with_key.value_or(tab_groups::TabGroupId::FromRawToken(*token));
      if (!here && std::ranges::any_of(SidebarController::All(), [&](SidebarController* other) {
            const TabGroupModel* theirs = other->browser_->GetTabStripModel()->group_model();
            return theirs && theirs->ContainsTabGroup(group);
          })) {
        group = tab_groups::TabGroupId::GenerateNew();
      }
      if (!here) {
        SetGroupKey(group, id);
      }
      std::vector<int> joining;
      for (tabs::TabInterface* tab : members[id]) {
        const int index = index_of(tab);
        if (index != TabStripModel::kNoTab && tab->GetGroup() != group) {
          joining.push_back(index);
        }
      }
      if (joining.empty()) {
        continue;
      }
      std::ranges::sort(joining);
      if (here) {
        collapsed_before.emplace(group, groups->GetTabGroup(group)->visual_data()->is_collapsed());
        model->AddToExistingGroup(joining, group);
      } else {
        model->AddToGroupForRestore(joining, group);
        made_here.insert(group);
      }
    }
  }

  // In the synced order, after the pinned tabs, a group at a time: everything before `pos` is in
  // place, so each move goes left, to the edge between two tabs or groups. A split view comes
  // apart when its tabs move apart (Chromium's MaybeRemoveSplitsForMove).
  int pos = model->IndexOfFirstNonPinnedTab();
  std::set<tab_groups::TabGroupId> placed;
  for (size_t k = 0; k < slots.size(); ++k) {
    tabs::TabInterface* tab = slots[k];
    const int index = index_of(tab);
    if (index == TabStripModel::kNoTab) {
      continue;
    }
    const std::optional<tab_groups::TabGroupId> group = tab->GetGroup();
    if (!group) {
      if (index != pos) {
        model->MoveWebContentsAt(index, pos, /*select_after_move=*/false, std::nullopt);
      }
      ++pos;
      continue;
    }
    if (!placed.insert(*group).second || !groups) {
      continue;
    }
    if (static_cast<int>(groups->GetTabGroup(*group)->ListTabs().start()) != pos) {
      model->MoveGroupTo(*group, pos);
    }
    int in_group = pos;
    for (size_t j = k; j < slots.size(); ++j) {
      if (slots[j]->GetGroup() != group) {
        continue;
      }
      const int at = index_of(slots[j]);
      if (at != TabStripModel::kNoTab && at != in_group) {
        model->MoveWebContentsAt(at, in_group, /*select_after_move=*/false, *group);
      }
      ++in_group;
    }
    pos += static_cast<int>(groups->GetTabGroup(*group)->ListTabs().length());
  }

  // Names, ids, when another device last used a tab, and the groups' names and colours. Whether a
  // group is collapsed stays, but for a group new here or one a tab joined: SyncedGroupCollapsed,
  // with the tab Chromium shows now that the sync's closes have picked another.
  const tabs::TabInterface* shown = model->GetActiveTab();
  for (size_t k = 0; k < slots.size(); ++k) {
    TabCustom custom = wanted_of[k]->custom;
    custom.synced_use = wanted_of[k]->last_used;
    SetTabCustom(slots[k], std::move(custom));
    const std::optional<tab_groups::TabGroupId> group = slots[k]->GetGroup();
    if (group && groups && group_of(slots[k]) == wanted_of[k]->group_id) {
      const bool holds_shown = shown && shown->GetGroup() == *group;
      const auto before = collapsed_before.find(*group);
      const bool collapsed =
          made_here.contains(*group) ? SyncedGroupCollapsed(std::nullopt, holds_shown)
          : before != collapsed_before.end()
              ? SyncedGroupCollapsed(before->second, holds_shown)
              : groups->GetTabGroup(*group)->visual_data()->is_collapsed();
      // The uint32_t constructor maps an unknown colour (e.g. from a newer build) to grey.
      model->ChangeTabGroupVisuals(
          *group, tab_groups::TabGroupVisualData(wanted_of[k]->group_title,
                                                 static_cast<uint32_t>(wanted_of[k]->group_color),
                                                 collapsed));
    }
  }
  ScheduleSave();
  ScheduleMirror();
}

void SidebarController::ShowSyncedPinnedTabs(const std::set<std::string>* closed) {
  TabStripModel* model = browser_->GetTabStripModel();
  std::vector<SavedTab> wanted;
  std::vector<std::string> wanted_ids;
  std::vector<GURL> wanted_links;
  for (SavedTab& tab : ReadSpaceTabs(*local_state(), active_id_)) {
    if (tab.pinned) {
      wanted_ids.push_back(tab.custom.sync_id);
      wanted_links.push_back(PinnedLinkOf(tab));
      wanted.push_back(std::move(tab));
    }
  }
  // The pinned tabs here, as they are saved (a blank one isn't, and stays as it is), by their sync
  // ids, then their links: a link edited elsewhere keeps the tab.
  std::vector<tabs::TabInterface*> live;
  std::vector<std::string> live_ids;
  std::vector<GURL> live_links;
  for (int i = 0; i < model->IndexOfFirstNonPinnedTab(); ++i) {
    tabs::TabInterface* tab = model->GetTabAtIndex(i);
    const std::vector<SavedTab> saved = SavedTabsOf({tab}, /*mark_active=*/false);
    if (!saved.empty()) {
      live.push_back(tab);
      live_ids.push_back(saved.front().custom.sync_id);
      live_links.push_back(PinnedLinkOf(saved.front()));
    }
  }
  const std::vector<int> match = MatchSyncedTabs(live_ids, live_links, wanted_ids, wanted_links);

  // New tabs first, so the window never runs out of tabs: asleep, without groups (below).
  std::vector<SavedTab> to_add;
  for (size_t i = 0; i < wanted.size(); ++i) {
    if (match[i] < 0) {
      SavedTab tab = wanted[i];
      tab.active = false;
      tab.group_id.clear();
      tab.split_id.clear();
      to_add.push_back(std::move(tab));
    }
  }
  const std::vector<tabs::TabInterface*> added =
      to_add.empty() ? std::vector<tabs::TabInterface*>()
                     : AddSavedTabs(to_add, /*show_active=*/false);
  std::vector<tabs::TabInterface*> slots;
  std::vector<const SavedTab*> wanted_of;  // for each of `slots`
  size_t next_added = 0;
  for (size_t i = 0; i < wanted.size(); ++i) {
    tabs::TabInterface* tab =
        match[i] >= 0 ? live[match[i]] : (next_added < added.size() ? added[next_added++] : nullptr);
    if (tab) {
      slots.push_back(tab);
      wanted_of.push_back(&wanted[i]);
    }
  }
  for (size_t i = 0; i < live.size(); ++i) {
    if (!std::ranges::contains(slots, live[i]) && (!closed || closed->contains(live_ids[i]))) {
      CloseSyncedTab(model, live[i]);
    }
  }
  // In the synced order, at the start of the pinned tabs. A split view comes apart when its tabs
  // move (they move together).
  const auto index_of = [&](tabs::TabInterface* tab) { return model->GetIndexOfTab(tab); };
  bool reorders = false;
  for (size_t i = 0; i < slots.size(); ++i) {
    reorders |= index_of(slots[i]) != static_cast<int>(i);
  }
  if (reorders) {
    for (tabs::TabInterface* tab : slots) {
      if (const std::optional<split_tabs::SplitTabId> split = tab->GetSplit();
          split && model->ContainsSplit(*split)) {
        model->RemoveSplit(*split);
      }
    }
  }
  for (size_t i = 0; i < slots.size(); ++i) {
    const int index = index_of(slots[i]);
    if (index != TabStripModel::kNoTab && index != static_cast<int>(i)) {
      model->MoveWebContentsAt(index, static_cast<int>(i), /*select_after_move=*/false);
    }
  }
  // Names, links and pinned groups.
  std::vector<std::pair<tabs::TabInterface*, std::optional<PinnedGroup>>> groups;
  for (size_t i = 0; i < slots.size(); ++i) {
    const SavedTab& tab = *wanted_of[i];
    SetTabCustom(slots[i], tab.custom);
    std::optional<PinnedGroup> group;
    if (!tab.group_id.empty()) {
      group = PinnedGroup{.id = tab.group_id,
                          .title = tab.group_title,
                          .color = tab.group_color,
                          .collapsed = tab.group_collapsed};
    }
    groups.emplace_back(slots[i], std::move(group));
  }
  pinned_groups_->Mirror(groups);
  ScheduleSave();
  ScheduleMirror();
}

}  // namespace lb
