// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/tab_mirror.h"

#include <algorithm>
#include <cstddef>
#include <iterator>
#include <set>
#include <utility>

namespace lb {

namespace {

std::vector<uint64_t> IdsOf(const std::vector<MirroredTab>& tabs) {
  std::vector<uint64_t> ids;
  ids.reserve(tabs.size());
  for (const MirroredTab& tab : tabs) {
    ids.push_back(tab.id);
  }
  return ids;
}

const MirroredTab* Find(const std::vector<MirroredTab>& tabs, uint64_t id) {
  for (const MirroredTab& tab : tabs) {
    if (tab.id == id) {
      return &tab;
    }
  }
  return nullptr;
}

}  // namespace

MirrorChange DiffMirror(const std::vector<MirroredTab>& shared,
                        const std::vector<MirroredTab>& window) {
  MirrorChange change;
  const std::vector<uint64_t> before = IdsOf(shared);
  const std::vector<uint64_t> after = IdsOf(window);
  const std::set<uint64_t> before_set(before.begin(), before.end());
  const std::set<uint64_t> after_set(after.begin(), after.end());
  for (uint64_t id : before) {
    if (!after_set.contains(id)) {
      change.removed.push_back(id);
    }
  }
  uint64_t previous = 0;
  std::vector<uint64_t> kept_after;
  for (uint64_t id : after) {
    if (!before_set.contains(id)) {
      change.added.emplace_back(id, previous);
    } else {
      kept_after.push_back(id);
    }
    previous = id;
  }
  std::vector<uint64_t> kept_before;
  for (uint64_t id : before) {
    if (after_set.contains(id)) {
      kept_before.push_back(id);
    }
  }
  if (kept_before != kept_after) {
    change.order = std::move(kept_after);
  }
  for (const MirroredTab& tab : window) {
    const MirroredTab* was = Find(shared, tab.id);
    if (!was) {
      continue;  // a new tab: it comes with its data
    }
    if (was->pinned != tab.pinned) {
      change.pinned[tab.id] = tab.pinned;
    }
    if (was->custom != tab.custom) {
      change.custom[tab.id] = tab.custom;
    }
    if (was->group != tab.group) {
      change.group[tab.id] = tab.group;
    }
    if (was->split != tab.split) {
      change.split[tab.id] = tab.split;
    }
  }
  return change;
}

std::vector<MirroredTab> ApplyMirrorChange(std::vector<MirroredTab> state,
                                           const MirrorChange& change,
                                           const std::vector<MirroredTab>& window) {
  const std::set<uint64_t> removed(change.removed.begin(), change.removed.end());
  std::erase_if(state, [&](const MirroredTab& tab) { return removed.contains(tab.id); });
  if (change.order) {
    // The places in `state` of the tabs the window moved take them in the window's order.
    const std::set<uint64_t> moved(change.order->begin(), change.order->end());
    std::vector<size_t> places;
    for (size_t i = 0; i < state.size(); ++i) {
      if (moved.contains(state[i].id)) {
        places.push_back(i);
      }
    }
    std::vector<MirroredTab> in_order;
    for (uint64_t id : *change.order) {
      if (const MirroredTab* tab = Find(state, id)) {
        in_order.push_back(*tab);
      }
    }
    for (size_t i = 0; i < places.size() && i < in_order.size(); ++i) {
      state[places[i]] = in_order[i];
    }
  }
  for (const auto& [id, after] : change.added) {
    if (Find(state, id)) {
      continue;
    }
    const MirroredTab* data = Find(window, id);
    if (!data) {
      continue;
    }
    // After the tab before it, or the nearest one before that which `state` has; else first.
    size_t at = 0;
    for (uint64_t previous = after; previous != 0;) {
      const auto it = std::ranges::find(state, previous, &MirroredTab::id);
      if (it != state.end()) {
        at = static_cast<size_t>(it - state.begin()) + 1;
        break;
      }
      const auto in_window = std::ranges::find(window, previous, &MirroredTab::id);
      previous =
          in_window == window.begin() || in_window == window.end() ? 0 : std::prev(in_window)->id;
    }
    state.insert(state.begin() + static_cast<std::ptrdiff_t>(at), *data);
  }
  for (MirroredTab& tab : state) {
    if (const auto it = change.pinned.find(tab.id); it != change.pinned.end()) {
      tab.pinned = it->second;
    }
    if (const auto it = change.custom.find(tab.id); it != change.custom.end()) {
      tab.custom = it->second;
    }
    if (const auto it = change.group.find(tab.id); it != change.group.end()) {
      tab.group = it->second;
    }
    if (const auto it = change.split.find(tab.id); it != change.split.end()) {
      tab.split = it->second;
    }
  }
  std::ranges::stable_partition(state, &MirroredTab::pinned);
  return state;
}

bool ShouldPullPage(bool window_active, bool shown_there, bool there_active) {
  return window_active || !(shown_there && there_active);
}

MirrorPlan PlanMirror(const std::vector<uint64_t>& ids,
                      const std::vector<bool>& open,
                      const std::vector<uint64_t>& wanted) {
  // The tab that stays for each id: the open one, else the first.
  std::map<uint64_t, size_t> keep;
  const auto is_open = [&](size_t i) { return i < open.size() && open[i]; };
  for (size_t i = 0; i < ids.size(); ++i) {
    const auto [it, inserted] = keep.try_emplace(ids[i], i);
    if (!inserted && is_open(i) && !is_open(it->second)) {
      it->second = i;
    }
  }
  MirrorPlan plan;
  std::set<size_t> used;
  for (uint64_t id : wanted) {
    const auto it = keep.find(id);
    if (it != keep.end() && !used.contains(it->second)) {
      plan.slots.push_back(it->second);
      used.insert(it->second);
    } else {
      plan.slots.push_back(std::nullopt);
    }
  }
  for (size_t i = 0; i < ids.size(); ++i) {
    if (!used.contains(i)) {
      plan.close.push_back(i);
    }
  }
  return plan;
}

std::vector<std::optional<size_t>> MatchTabsByLink(const std::vector<GURL>& own,
                                                   const std::vector<GURL>& theirs) {
  std::vector<std::optional<size_t>> match;
  std::vector<bool> taken(theirs.size(), false);
  for (const GURL& link : own) {
    std::optional<size_t> found;
    for (size_t i = 0; i < theirs.size() && !found; ++i) {
      if (!taken[i] && theirs[i] == link) {
        taken[i] = true;
        found = i;
      }
    }
    match.push_back(found);
  }
  return match;
}

}  // namespace lb
