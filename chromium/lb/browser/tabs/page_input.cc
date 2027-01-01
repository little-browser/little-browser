// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/page_input.h"

#include "base/memory/weak_ptr.h"
#include "components/performance_manager/public/graph/page_node.h"
#include "components/performance_manager/public/performance_manager.h"
#include "content/public/browser/web_contents.h"

namespace lb {

PageInput ReadPageInput(content::WebContents& contents) {
  // Typing is read where Chromium's memory saver reads it before it discards a tab.
  const base::WeakPtr<performance_manager::PageNode> page =
      performance_manager::PerformanceManager::GetPrimaryPageNodeForWebContents(&contents);
  return {.asks_before_leaving = contents.NeedToFireBeforeUnload(),
          .had_user_edits = page && (page->HadUserEdits() || page->HadFormInteraction())};
}

}  // namespace lb
