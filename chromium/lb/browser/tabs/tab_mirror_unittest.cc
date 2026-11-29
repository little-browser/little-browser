// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/tab_mirror.h"

#include <vector>

#include "testing/gtest/include/gtest/gtest.h"
#include "url/gurl.h"

namespace lb {
namespace {

MirroredTab Tab(uint64_t id, std::u16string name = u"") {
  MirroredTab tab{.id = id};
  tab.custom.name = std::move(name);
  return tab;
}

PinnedGroup Group(std::string id, std::u16string title = u"Work") {
  return PinnedGroup{.id = std::move(id), .title = std::move(title)};
}

TEST(TabMirrorTest, NoChangeWhenTheWindowAgrees) {
  const std::vector<MirroredTab> shared = {Tab(1), Tab(2, u"Mail")};
  EXPECT_TRUE(DiffMirror(shared, shared).empty());
}

TEST(TabMirrorTest, AddedRemovedAndMovedTabsAreWhatChanged) {
  const std::vector<MirroredTab> shared = {Tab(1), Tab(2), Tab(3)};
  const MirrorChange added = DiffMirror(shared, {Tab(1), Tab(4), Tab(2), Tab(3), Tab(5)});
  EXPECT_EQ(added.added, (std::vector<std::pair<uint64_t, uint64_t>>{{4, 1}, {5, 3}}));
  EXPECT_TRUE(added.removed.empty());
  EXPECT_FALSE(added.order);  // the kept tabs stayed in order
  const MirrorChange removed = DiffMirror(shared, {Tab(1), Tab(3)});
  EXPECT_EQ(removed.removed, (std::vector<uint64_t>{2}));
  EXPECT_FALSE(removed.order);
  const MirrorChange moved = DiffMirror(shared, {Tab(3), Tab(1), Tab(2)});
  EXPECT_EQ(moved.order, (std::vector<uint64_t>{3, 1, 2}));
  EXPECT_TRUE(moved.added.empty());
  EXPECT_TRUE(moved.removed.empty());
  EXPECT_TRUE(moved.custom.empty());
  EXPECT_TRUE(moved.group.empty());
  // A tab added first has none before it.
  EXPECT_EQ(DiffMirror(shared, {Tab(9), Tab(1), Tab(2), Tab(3)}).added,
            (std::vector<std::pair<uint64_t, uint64_t>>{{9, 0}}));
}

TEST(TabMirrorTest, ANameOrGroupChangeIsOnlyThatTabs) {
  const std::vector<MirroredTab> shared = {Tab(1), Tab(2)};
  std::vector<MirroredTab> window = {Tab(1, u"Mail"), Tab(2)};
  window[1].group = Group("g");
  const MirrorChange change = DiffMirror(shared, window);
  EXPECT_FALSE(change.order);
  ASSERT_EQ(change.custom.size(), 1u);
  EXPECT_EQ(change.custom.at(1).name, u"Mail");
  ASSERT_EQ(change.group.size(), 1u);
  EXPECT_EQ(change.group.at(2), Group("g"));
}

TEST(TabMirrorTest, LeavingAGroupIsAChange) {
  std::vector<MirroredTab> shared = {Tab(1)};
  shared[0].group = Group("g");
  const MirrorChange change = DiffMirror(shared, {Tab(1)});
  ASSERT_EQ(change.group.size(), 1u);
  EXPECT_EQ(change.group.at(1), std::nullopt);
}

TEST(TabMirrorTest, AnotherWindowGetsTheChange) {
  const std::vector<MirroredTab> shared = {Tab(1), Tab(2)};
  std::vector<MirroredTab> window = {Tab(2, u"Docs"), Tab(3, u"New"), Tab(1)};
  window[1].group = Group("g");
  const std::vector<MirroredTab> other =
      ApplyMirrorChange(shared, DiffMirror(shared, window), window);
  EXPECT_EQ(other, window);  // a tab new there comes with its data
}

// The other window renamed tab 1 a moment ago and hasn't been read yet; this window changed only
// tab 2. Tab 1 keeps the other window's name: a window that is behind undoes nothing.
TEST(TabMirrorTest, AWindowBehindUndoesNothing) {
  const std::vector<MirroredTab> shared = {Tab(1), Tab(2)};
  const std::vector<MirroredTab> window = {Tab(1), Tab(2, u"Docs")};
  const std::vector<MirroredTab> renamer = {Tab(1, u"Mail"), Tab(2)};
  const std::vector<MirroredTab> result =
      ApplyMirrorChange(renamer, DiffMirror(shared, window), window);
  EXPECT_EQ(result, (std::vector<MirroredTab>{Tab(1, u"Mail"), Tab(2, u"Docs")}));
}

TEST(TabMirrorTest, ARemovedTabLeavesTheOtherWindows) {
  const std::vector<MirroredTab> shared = {Tab(1), Tab(2)};
  const std::vector<MirroredTab> window = {Tab(2)};
  EXPECT_EQ(ApplyMirrorChange(shared, DiffMirror(shared, window), window),
            (std::vector<MirroredTab>{Tab(2)}));
}

// Two windows changed their pinned tabs before either saw the other's change (a tab drag in one
// holds back what it sends until it ends): both changes stay, whichever is sent first.
TEST(TabMirrorTest, ChangesFromTwoWindowsBothStay) {
  const std::vector<MirroredTab> shared = {Tab(1), Tab(2), Tab(3)};
  // One window pinned 4 after 1; the other removed 3.
  const std::vector<MirroredTab> pinner = {Tab(1), Tab(4), Tab(2), Tab(3)};
  const std::vector<MirroredTab> remover = {Tab(1), Tab(2)};
  const MirrorChange pinned = DiffMirror(shared, pinner);
  const MirrorChange closed = DiffMirror(shared, remover);
  const std::vector<MirroredTab> both = {Tab(1), Tab(4), Tab(2)};
  EXPECT_EQ(ApplyMirrorChange(remover, pinned, pinner), both);
  EXPECT_EQ(ApplyMirrorChange(pinner, closed, remover), both);
  const std::vector<MirroredTab> shared_after =
      ApplyMirrorChange(ApplyMirrorChange(shared, pinned, pinner), closed, remover);
  EXPECT_EQ(shared_after, both);
}

// A pinned tab dragged from one window into the other: the window it left no longer has it (its
// tab went), and the window it went to has it as a new pinned tab with an id of its own, beside its
// copy of the old one, which it gives up. Either window's change may be sent first.
TEST(TabMirrorTest, APinnedTabDraggedToTheOtherWindowMovesThere) {
  const std::vector<MirroredTab> shared = {Tab(1), Tab(2), Tab(3)};
  const std::vector<MirroredTab> left = {Tab(1), Tab(3)};            // 2 dragged out
  const std::vector<MirroredTab> landed = {Tab(1), Tab(3), Tab(7)};  // dropped last, as 7
  const MirrorChange out = DiffMirror(shared, left);
  const MirrorChange in = DiffMirror(shared, {Tab(1), Tab(2), Tab(3), Tab(7)});
  EXPECT_EQ(ApplyMirrorChange(left, in, landed),
            (std::vector<MirroredTab>{Tab(1), Tab(3), Tab(7)}));
  EXPECT_EQ(ApplyMirrorChange({Tab(1), Tab(2), Tab(3), Tab(7)}, out, left),
            (std::vector<MirroredTab>{Tab(1), Tab(3), Tab(7)}));
}

TEST(TabMirrorTest, AMoveKeepsTabsTheMoverDoesntKnowWhereTheyAre) {
  // The receiver has 8, which the mover hasn't seen yet; the mover swapped 1 and 2.
  const std::vector<MirroredTab> shared = {Tab(1), Tab(2)};
  const std::vector<MirroredTab> mover = {Tab(2), Tab(1)};
  EXPECT_EQ(ApplyMirrorChange({Tab(1), Tab(8), Tab(2)}, DiffMirror(shared, mover), mover),
            (std::vector<MirroredTab>{Tab(2), Tab(8), Tab(1)}));
}

TEST(TabMirrorTest, AnAddedTabGoesAfterTheNearestTabBeforeItThere) {
  // 5 was added after 4, which was added after 1: the receiver has neither yet.
  const std::vector<MirroredTab> shared = {Tab(1), Tab(2)};
  const std::vector<MirroredTab> window = {Tab(1), Tab(4), Tab(5), Tab(2)};
  EXPECT_EQ(ApplyMirrorChange(shared, DiffMirror(shared, window), window), window);
  // The tab before it went from the receiver meanwhile: after the one before that, else first.
  const MirrorChange change = DiffMirror(shared, {Tab(2), Tab(6)});
  EXPECT_EQ(ApplyMirrorChange({Tab(1)}, change, {Tab(2), Tab(6)}),
            (std::vector<MirroredTab>{Tab(6)}));  // 1 removed there; 2 not here: first
  // A tab the receiver already has isn't added twice.
  EXPECT_EQ(ApplyMirrorChange(window, DiffMirror(shared, window), window), window);
}

TEST(TabMirrorTest, APageComesOverUnlessItIsInUseInTheWindowInUse) {
  // Shown here by the user, in the window in use: it comes over.
  EXPECT_TRUE(ShouldPullPage(/*window_active=*/true, /*shown_there=*/true,
                             /*there_active=*/true));
  // Shown here by Chromium, in a window in the back, while the page is on screen in the window in
  // use: it stays there for now.
  EXPECT_FALSE(ShouldPullPage(false, true, true));
  // Not on screen there, or that window isn't in use either: it comes over.
  EXPECT_TRUE(ShouldPullPage(false, false, true));
  EXPECT_TRUE(ShouldPullPage(false, true, false));
}

TEST(TabMirrorTest, PlanKeepsTabsCreatesNewOnesAndClosesTheRest) {
  const MirrorPlan plan = PlanMirror({1, 2, 3}, {false, false, false}, {3, 4, 1});
  EXPECT_EQ(plan.slots, (std::vector<std::optional<size_t>>{2, std::nullopt, 0}));
  EXPECT_EQ(plan.close, (std::vector<size_t>{1}));
}

TEST(TabMirrorTest, PlanForAWindowInStepIsNothing) {
  const MirrorPlan plan = PlanMirror({1, 2}, {true, false}, {1, 2});
  EXPECT_EQ(plan.slots, (std::vector<std::optional<size_t>>{0, 1}));
  EXPECT_TRUE(plan.close.empty());
}

// A pinned tab dragged in from another window showing the space, beside this window's own mirror
// of it: one stays, the one whose page is open.
TEST(TabMirrorTest, TwoTabsForOnePinnedTabKeepTheOpenOne) {
  EXPECT_EQ(PlanMirror({5, 1, 5}, {false, false, true}, {1, 5}),
            (MirrorPlan{.close = {0}, .slots = {1, 2}}));
  EXPECT_EQ(PlanMirror({5, 1, 5}, {true, false, false}, {1, 5}),
            (MirrorPlan{.close = {2}, .slots = {1, 0}}));
  // Neither open: the first.
  EXPECT_EQ(PlanMirror({5, 5}, {false, false}, {5}), (MirrorPlan{.close = {1}, .slots = {0}}));
}

TEST(TabMirrorTest, PlanForAnEmptyWindowCreatesEveryTab) {
  EXPECT_EQ(PlanMirror({}, {}, {1, 2}),
            (MirrorPlan{.close = {}, .slots = {std::nullopt, std::nullopt}}));
}

TEST(TabMirrorTest, OwnTabsStandForTheirsByLink) {
  const GURL mail("https://mail.example/");
  const GURL docs("https://docs.example/");
  const GURL news("https://news.example/");
  // After a restart both windows came back with the same tabs.
  EXPECT_EQ(MatchTabsByLink({mail, docs}, {mail, docs}),
            (std::vector<std::optional<size_t>>{0, 1}));
  // In another order, and with a tab of its own: that one stands for none.
  EXPECT_EQ(MatchTabsByLink({docs, news, mail}, {mail, docs}),
            (std::vector<std::optional<size_t>>{1, std::nullopt, 0}));
  // Two tabs with one link stand for two of theirs, one each.
  EXPECT_EQ(MatchTabsByLink({mail, mail, mail}, {mail, docs, mail}),
            (std::vector<std::optional<size_t>>{0, 2, std::nullopt}));
  EXPECT_TRUE(MatchTabsByLink({}, {mail}).empty());
}

MirroredTab Pinned(uint64_t id) {
  MirroredTab tab = Tab(id);
  tab.pinned = true;
  return tab;
}

TEST(TabMirrorTest, PinningATodayTabMovesItAmongThePinnedTabs) {
  const std::vector<MirroredTab> shared = {Pinned(1), Tab(2), Tab(3)};
  // The window pinned 3: its strip puts it after the pinned tabs.
  const std::vector<MirroredTab> window = {Pinned(1), Pinned(3), Tab(2)};
  const MirrorChange change = DiffMirror(shared, window);
  EXPECT_EQ(change.pinned, (std::map<uint64_t, bool>{{3, true}}));
  EXPECT_EQ(ApplyMirrorChange(shared, change, window), window);
  // A window that has only the pin (no order) still puts the pinned tab first.
  MirrorChange pin_only;
  pin_only.pinned[3] = true;
  EXPECT_EQ(ApplyMirrorChange(shared, pin_only, window), window);
}

TEST(TabMirrorTest, ASplitViewIsWhatChangedOfItsTabs) {
  const std::vector<MirroredTab> shared = {Tab(1), Tab(2), Tab(3)};
  std::vector<MirroredTab> window = shared;
  window[1].split = MirroredSplit{.key = "s", .layout = 0, .ratio = 0.4};
  window[2].split = window[1].split;
  const MirrorChange change = DiffMirror(shared, window);
  EXPECT_EQ(change.split.size(), 2u);
  EXPECT_EQ(ApplyMirrorChange(shared, change, window), window);
  // Coming apart.
  EXPECT_EQ(DiffMirror(window, shared).split.size(), 2u);
}

}  // namespace
}  // namespace lb
