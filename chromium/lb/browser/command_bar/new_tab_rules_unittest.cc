// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/command_bar/new_tab_rules.h"

#include "testing/gtest/include/gtest/gtest.h"
#include "url/gurl.h"

namespace lb {
namespace {

// ⌘T on a new window's blank first tab opens the page there: no empty "New Tab" stays behind.
TEST(NewTabTest, APickOpensInABlankShownTab) {
  EXPECT_TRUE(NewTabOpensInShownTab({GURL("chrome://newtab/")}));
  EXPECT_TRUE(NewTabOpensInShownTab({GURL("about:blank")}));
  EXPECT_TRUE(NewTabOpensInShownTab({GURL()}));
  // A page, a blank tab with a page to go back to, or a pinned tab, keeps its page.
  EXPECT_FALSE(NewTabOpensInShownTab({GURL("https://example.com/")}));
  EXPECT_FALSE(NewTabOpensInShownTab({GURL("chrome://newtab/"), /*can_go_back=*/true}));
  EXPECT_FALSE(NewTabOpensInShownTab(
      {GURL("chrome://newtab/"), /*can_go_back=*/false, /*pinned=*/true}));
}

// A private window opens on one blank tab, and starts with the command bar, as ⌘T.
TEST(NewTabTest, APrivateWindowOnABlankTabOpensWithTheBar) {
  EXPECT_TRUE(OpensWithNewTabBar(true, 1, GURL("chrome://newtab/")));
  // A regular window shows its space's tabs; a private one opened with a page shows that page.
  EXPECT_FALSE(OpensWithNewTabBar(false, 1, GURL("chrome://newtab/")));
  EXPECT_FALSE(OpensWithNewTabBar(true, 1, GURL("https://example.com/")));
  EXPECT_FALSE(OpensWithNewTabBar(true, 2, GURL("chrome://newtab/")));
  EXPECT_FALSE(OpensWithNewTabBar(true, 0, GURL()));
}

}  // namespace
}  // namespace lb
