// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/tabs/pinned_tab_sleep.h"

#include <algorithm>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/location.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/process/kill.h"
#include "base/task/sequenced_task_runner.h"
#include "base/time/time.h"
#include "chrome/browser/resource_coordinator/lifecycle_unit_state.mojom.h"
#include "chrome/browser/resource_coordinator/tab_lifecycle_unit_external.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/tabs/tab_close_types_data.h"
#include "chrome/browser/ui/tabs/tab_enums.h"
#include "chrome/browser/ui/tabs/tab_muted_utils.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/tabs/tab_strip_model_delegate.h"
#include "chrome/browser/ui/tabs/tab_strip_user_gesture_details.h"
#include "components/split_tabs/split_tab_id.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/invalidate_type.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/page.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"
#include "content/public/browser/web_contents_user_data.h"
#include "lb/browser/tabs/page_input.h"
#include "lb/browser/tabs/pinned_close.h"
#include "lb/browser/tabs/sleep_queue.h"
#include "lb/browser/tabs/tab_names.h"
#include "lb/browser/tabs/tab_to_show.h"
#include "lb/browser/ui/tabs/pinned_group_tracker.h"
#include "lb/browser/ui/tabs/tab_custom_data.h"
#include "ui/views/metrics.h"
#include "url/gurl.h"

namespace lb {

namespace {

using resource_coordinator::TabLifecycleUnitExternal;

// The tabs on their way to sleep, by their pages, which may move to another window of a shared
// space meanwhile (sidebar_shared_space.cc): the tab a page is in by then sleeps.
SleepQueue<content::WebContents>& Queue() {
  static base::NoDestructor<SleepQueue<content::WebContents>> queue;
  return *queue;
}

// The tabs that went to sleep last, together, and when.
struct LastSlept {
  std::vector<tabs::TabHandle> tabs;
  base::TimeTicks at;
};
LastSlept& GetLastSlept() {
  static base::NoDestructor<LastSlept> last;
  return *last;
}

// Whether `tab`, which the user closed, sleeps or is about to: also right after it fell asleep, for
// as long as the second click of a double click on its "✕" may still come.
bool IsClosedAlready(const tabs::TabInterface& tab) {
  const LastSlept& last = GetLastSlept();
  return Queue().WillSleep(tab.GetContents()) ||
         (IsAsleep(tab) && std::ranges::contains(last.tabs, tab.GetHandle()) &&
          base::TimeTicks::Now() - last.at < views::GetDoubleClickInterval());
}

// The tab strip `tab`, which the user closed, is still in, or null: it is gone, or its window is
// closing.
TabStripModel* ModelOf(tabs::TabInterface* tab) {
  if (!tab || !tab->GetBrowserWindowInterface()) {
    return nullptr;
  }
  TabStripModel* model = tab->GetBrowserWindowInterface()->GetTabStripModel();
  return model && !model->closing_all() && model->GetIndexOfTab(tab) != TabStripModel::kNoTab
             ? model
             : nullptr;
}

// The index of the window's tab to show instead of `tab` (see ChooseTabToShow), or -1. Tabs about
// to go to sleep themselves are left out, and so is the other tab of `tab`'s split view: showing
// it would show the same split view.
int TabToShowInstead(const TabStripModel& model, const tabs::TabInterface* tab) {
  std::vector<const tabs::TabInterface*> tabs;
  std::vector<TabToShowCandidate> others;
  for (const tabs::TabInterface* other : model) {
    if (other == tab || Queue().WillSleep(other->GetContents()) ||
        (tab->IsSplit() && other->GetSplit() == tab->GetSplit())) {
      continue;
    }
    TabLifecycleUnitExternal* unit =
        TabLifecycleUnitExternal::FromWebContents(other->GetContents());
    tabs.push_back(other);
    others.push_back({.asleep = IsAsleep(*other),
                      .last_focused = unit ? unit->GetLastFocusedTime() : base::Time(),
                      .in_collapsed_group = (other->GetGroup().has_value() &&
                                             model.IsGroupCollapsed(*other->GetGroup())) ||
                                            IsInCollapsedPinnedGroup(other)});
  }
  const std::optional<size_t> chosen = ChooseTabToShow(others);
  return chosen ? model.GetIndexOfTab(tabs[*chosen]) : -1;
}

// Unloads the page of pinned `tab` of `model`, which isn't shown.
void Unload(TabStripModel& model, tabs::TabInterface* tab) {
  content::WebContents* contents = tab->GetContents();
  if (IsAsleep(*tab)) {
    return;
  }
  TabLifecycleUnitExternal* unit = TabLifecycleUnitExternal::FromWebContents(contents);
  if (!unit) {
    return;
  }
  // The new, unloaded contents doesn't inherit a mute set on the tab (by an extension, say).
  const bool muted = contents->IsAudioMuted();
  const TabMutedReason muted_reason = GetTabAudioMutedReason(contents);
  const LastMuteMetadata* mute_metadata = LastMuteMetadata::FromWebContents(contents);
  const std::string muted_by = mute_metadata ? mute_metadata->extension_id : std::string();
  const GURL page = CurrentUrlOf(tab);

  // Chromium's own discard, as chrome.tabs.discard does it (no eligibility policy for this
  // reason): the page unloads and loads again when the tab is next shown.
  if (!unit->DiscardTab(::mojom::LifecycleUnitDiscardReason::EXTERNAL)) {
    // Chromium still counts the tab as discarded although it holds a page again: one that came to
    // it from another window of a shared space (sidebar_shared_space.cc) without being shown. The
    // page is then replaced by an unloaded copy here, as Chromium's discard would.
    if (unit->GetTabState() != ::mojom::LifecycleUnitState::DISCARDED) {
      return;
    }
    content::WebContents::CreateParams params(contents->GetBrowserContext());
    params.initially_hidden = true;
    params.desired_renderer_state = content::WebContents::CreateParams::kNoRendererProcess;
    std::unique_ptr<content::WebContents> copy = content::WebContents::Create(params);
    copy->GetController().CopyStateFrom(&contents->GetController(), /*needs_reload=*/false);
    copy->SetWasDiscarded(true);
    std::unique_ptr<content::WebContents> old = model.DiscardWebContents(contents, std::move(copy));
  }
  contents = tab->GetContents();
  // Load again whenever the tab is shown, not only once Chromium sees it focused in the active
  // window (it never discards the shown tab, so this can't reload it straight away).
  contents->GetController().SetNeedsReload();
  if (muted) {
    SetTabAudioMuted(contents, true, muted_reason, muted_by);
  }
  // Closed away from its link, it wakes at its link (docs/ux.md §6).
  SetTabCustom(tab, AfterPinnedSleep(GetTabCustom(tab), page));
  // Redraw the tab's row as asleep right away (INVALIDATE_TYPE_LOAD is not deferred), so its
  // button is "−" before the user can click it again.
  contents->NotifyNavigationStateChanged(static_cast<content::InvalidateTypes>(
      content::INVALIDATE_TYPE_TAB | content::INVALIDATE_TYPE_LOAD));
}

// Puts the tabs of `pages` to sleep. None is shown instead of another: they all count as on their
// way to sleep meanwhile. One unpinned since it was closed closes for good, as closing it does now.
void SleepTogether(const std::vector<base::WeakPtr<content::WebContents>>& pages) {
  std::vector<tabs::TabHandle> pinned, unpinned;
  for (const base::WeakPtr<content::WebContents>& page : pages) {
    tabs::TabInterface* tab = page ? tabs::TabInterface::MaybeGetFromContents(page.get()) : nullptr;
    if (ModelOf(tab)) {
      (tab->IsPinned() ? pinned : unpinned).push_back(tab->GetHandle());
    }
  }
  // Those first: Chromium may show one of the others instead.
  for (const tabs::TabHandle& handle : unpinned) {
    if (TabStripModel* model = ModelOf(handle.Get())) {
      model->CloseWebContentsAt(
          model->GetIndexOfTab(handle.Get()),
          TabCloseTypes::CLOSE_USER_GESTURE | TabCloseTypes::CLOSE_CREATE_HISTORICAL_TAB);
    }
  }
  std::vector<tabs::TabHandle> hidden;
  for (const tabs::TabHandle& handle : pinned) {
    tabs::TabInterface* tab = handle.Get();
    TabStripModel* model = ModelOf(tab);
    if (!model) {
      continue;
    }
    // A sleeping tab can't be shown in a split view.
    if (const std::optional<split_tabs::SplitTabId> split = tab->GetSplit()) {
      model->RemoveSplit(*split);
    }
    // The page on screen can't sleep: another tab is shown first, or a new one if there is none.
    if (ShowAnotherTabInstead(*model, tab)) {
      hidden.push_back(handle);
    }
  }
  for (const tabs::TabHandle& handle : hidden) {
    if (TabStripModel* model = ModelOf(handle.Get())) {
      Unload(*model, handle.Get());
    }
  }
  GetLastSlept() = {.tabs = std::move(hidden), .at = base::TimeTicks::Now()};
}

// Moves the queue on, once the current task is done: the model can't change while it closes tabs,
// nor a page's tab while the page answers.
void ProceedSoon();

// Watches a page that is asked, here or by Chromium as it closes its tab, for its answer, and for
// when it goes without one: its tab goes to another page, or it crashes or is destroyed.
class AskedPageWatcher : public content::WebContentsObserver,
                         public content::WebContentsUserData<AskedPageWatcher> {
 private:
  friend class content::WebContentsUserData<AskedPageWatcher>;

  explicit AskedPageWatcher(content::WebContents* contents)
      : content::WebContentsObserver(contents),
        content::WebContentsUserData<AskedPageWatcher>(*contents) {}

  void BeforeUnloadFired(bool proceed) override { MoveOn(); }
  void PrimaryPageChanged(content::Page& page) override { MoveOn(); }
  void PrimaryMainFrameRenderProcessGone(base::TerminationStatus status) override { MoveOn(); }
  void WebContentsDestroyed() override { MoveOn(); }

  // No question of the page is open any more. Without an answer, it is asked again.
  void MoveOn() {
    Queue().AskAgain(web_contents());
    Queue().AnsweredElsewhere(web_contents());
    ProceedSoon();
  }

  WEB_CONTENTS_USER_DATA_KEY_DECL();
};
WEB_CONTENTS_USER_DATA_KEY_IMPL(AskedPageWatcher);

// Asks the page in `contents`, as Chromium asks before it closes a tab: left, one unpinned since it
// was closed closes for good. Returns whether its answer is to come (SleepOnceAsked): not if it has
// nothing to ask (any more).
bool Ask(content::WebContents& contents) {
  TabStripModel* model = ModelOf(tabs::TabInterface::MaybeGetFromContents(&contents));
  if (!model) {
    return false;
  }
  AskedPageWatcher::CreateForWebContents(&contents);
  return model->delegate()->RunUnloadListenerBeforeClosing(&contents);
}

// Closes the tab of the page in `contents`, which something else closed while the page was being
// asked, for good: no answer is to come any more (Ask).
void CloseLeft(content::WebContents& contents) {
  if (TabStripModel* model = ModelOf(tabs::TabInterface::MaybeGetFromContents(&contents))) {
    model->CloseWebContentsAt(model->GetIndexOfWebContents(&contents),
                              TabCloseTypes::CLOSE_CREATE_HISTORICAL_TAB);
  }
}

void ProceedSoon() {
  static bool soon = false;
  if (std::exchange(soon, true)) {
    return;
  }
  base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce([] {
        soon = false;
        Queue().Proceed(&Ask, &SleepTogether, &CloseLeft);
      }));
}

}  // namespace

bool ShowAnotherTabInstead(TabStripModel& model, const tabs::TabInterface* tab) {
  if (model.GetActiveTab() != tab) {
    return true;
  }
  if (const int other = TabToShowInstead(model, tab); other != -1) {
    model.ActivateTabAt(
        other, TabStripUserGestureDetails(TabStripUserGestureDetails::GestureType::kOther));
  } else {
    model.delegate()->AddTabAt(GURL(), -1, /*foreground=*/true);
  }
  return model.GetActiveTab() != tab;
}

bool IsAsleep(const tabs::TabInterface& tab) {
  content::WebContents* contents = tab.GetContents();
  return contents->WasDiscarded() || contents->GetController().NeedsReload();
}

namespace {

// `tab` as the user closes it, or something else (`close_types`).
PinnedCloseState StateOf(const TabStripModel& model,
                         const tabs::TabInterface& tab,
                         uint32_t close_types) {
  content::WebContents* contents = tab.GetContents();
  const PageInput input = tab.IsPinned() ? ReadPageInput(*contents) : PageInput();
  return {
      .user_gesture = (close_types & TabCloseTypes::CLOSE_USER_GESTURE) != 0,
      .closing_all = model.closing_all(),
      .pinned = tab.IsPinned(),
      .split = tab.IsSplit(),
      .asleep = IsAsleep(tab),
      .closed_already = IsClosedAlready(tab),
      .asks_before_leaving = input.asks_before_leaving,
      .had_user_edits = input.had_user_edits,
  };
}

// Whether the tab of the page in `contents`, closed in `state`, stays: it goes to sleep, or does
// already.
bool SleepsInstead(const PinnedCloseState& state, content::WebContents* contents) {
  const PinnedCloseOutcome outcome = DecidePinnedClose(state);
  if (outcome == PinnedCloseOutcome::kClose) {
    return false;
  }
  if (Queue().IsToBeAsked(contents)) {
    // Closed again, before its question shows, or since that has got lost: with it on screen the
    // user can't.
    Queue().AskAgain(contents);
  } else if (outcome != PinnedCloseOutcome::kAlreadySleeping) {
    Queue().Add(*contents, /*ask=*/outcome == PinnedCloseOutcome::kSleepAskingFirst);
  }
  ProceedSoon();
  return true;
}

}  // namespace

void SleepPinnedTabs(TabStripModel& model, const std::vector<tabs::TabInterface*>& tabs) {
  for (tabs::TabInterface* tab : tabs) {
    if (tab && model.GetIndexOfTab(tab) != TabStripModel::kNoTab) {
      PinnedCloseState state = StateOf(model, *tab, TabCloseTypes::CLOSE_USER_GESTURE);
      state.split = false;  // its split view comes apart as it sleeps
      SleepsInstead(state, tab->GetContents());
    }
  }
}

bool SleepInsteadOfClose(const TabStripModel& model,
                         const tabs::TabInterface& tab,
                         uint32_t close_types) {
  const PinnedCloseState state = StateOf(model, tab, close_types);
  content::WebContents* contents = tab.GetContents();
  if (SleepsInstead(state, contents)) {
    return true;
  }
  if (Queue().LetClose(contents)) {
    // Something else than the user, who can't while its question is open, closes it: once it is
    // left. Chromium would close it at once, as it does one asked a while ago.
    if (state.user_gesture || state.closing_all) {
      return false;
    }
    TabCloseTypesData::CreateForWebContents(contents, close_types);  // as Chromium does (IsClosing)
    return true;
  }
  if (contents->NeedToFireBeforeUnload()) {
    AskedPageWatcher::CreateForWebContents(contents);
    Queue().AskedElsewhere(*contents);
  }
  return false;
}

bool IsClosing(const tabs::TabInterface& tab) {
  content::WebContents* contents = tab.GetContents();
  // Chromium notes how a tab closes while it can't yet. One unpinned since it was closed is only in
  // the queue.
  return TabCloseTypesData::FromWebContents(contents) ||
         (!tab.IsPinned() && (Queue().IsToBeAsked(contents) || Queue().WillSleep(contents)));
}

bool SleepOnceAsked(content::WebContents* contents, bool proceed, bool closing_window) {
  if (!proceed) {
    // The close is off. Chromium leaves its types noted, and the next close, which may not be the
    // user's, would count as that kind.
    contents->RemoveUserData(TabCloseTypesData::UserDataKey());
  }
  ProceedSoon();
  if (Queue().ToAsk() != contents) {
    // A tab Chromium closes, or no longer does, perhaps without having asked its page.
    Queue().AnsweredElsewhere(contents);
    return false;
  }
  tabs::TabInterface* tab = tabs::TabInterface::MaybeGetFromContents(contents);
  if (!proceed || !tab || !tab->GetBrowserWindowInterface()) {
    return Queue().Answered(/*leaves=*/false);
  }
  PinnedCloseState state = StateOf(*tab->GetBrowserWindowInterface()->GetTabStripModel(), *tab,
                                   TabCloseTypes::CLOSE_USER_GESTURE);
  state.closing_all = state.closing_all || closing_window;
  state.page_agreed = true;
  return Queue().Answered(/*leaves=*/DecidePinnedClose(state) != PinnedCloseOutcome::kClose);
}

}  // namespace lb
