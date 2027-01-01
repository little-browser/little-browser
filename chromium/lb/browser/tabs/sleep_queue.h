// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_TABS_SLEEP_QUEUE_H_
#define LB_BROWSER_TABS_SLEEP_QUEUE_H_

#include <algorithm>
#include <list>
#include <vector>

#include "base/memory/weak_ptr.h"

namespace lb {

// The pinned tabs the user closed that are on their way to sleep (docs/ux.md §6), by their pages:
// `Page` gives weak pointers, and one that is gone is passed over.
//
// The tabs closed in one task belong to one close. Those of its pages that may hold unsaved input
// are asked before they are left, one at a time over all closes, Chromium's own too: an open
// question blocks every page in its renderer, and Chromium takes a page that can't answer for one
// that may be left, as it does the page of an open question that is asked again. Once a close has
// none left to ask, its tabs sleep together, but for those that are to stay.
template <typename Page>
class SleepQueue {
 public:
  using Pages = std::vector<base::WeakPtr<Page>>;

  // Adds `page` to the close being made: to be asked first (`ask`), or to sleep with the others.
  void Add(Page& page, bool ask) {
    if (closes_.empty() || closes_.back().made) {
      closes_.emplace_back();
    }
    if (ask) {
      closes_.back().to_ask.push_back({.page = page.GetWeakPtr()});
    } else {
      closes_.back().to_sleep.push_back(page.GetWeakPtr());
    }
  }

  // The page being asked, or the next to be; null with none.
  Page* ToAsk() const {
    for (const Close& close : closes_) {
      for (const Asked& asked : close.to_ask) {
        if (asked.page) {
          return asked.page.get();
        }
      }
    }
    return nullptr;
  }

  // Whether `page` is still to be asked, or being asked.
  bool IsToBeAsked(const Page* page) const {
    return std::ranges::any_of(closes_, [page](const Close& close) {
      return std::ranges::any_of(close.to_ask,
                                 [page](const Asked& asked) { return asked.page.get() == page; });
    });
  }

  // Whether `page`'s tab is to sleep, once no page of its close is left to ask.
  bool WillSleep(const Page* page) const {
    return std::ranges::any_of(closes_, [page](const Close& close) {
      return std::ranges::any_of(close.to_sleep,
                                 [page](const auto& sleeps) { return sleeps.get() == page; });
    });
  }

  // ToAsk() has answered: it may be left (`leaves`), or its tab stays. Returns whether the tab is
  // to sleep: not if it closes for good (LetClose).
  bool Answered(bool leaves) {
    Page* page = ToAsk();
    asked_ = nullptr;
    for (Close& close : closes_) {
      const auto asked = std::ranges::find_if(
          close.to_ask, [page](const Asked& asked) { return asked.page.get() == page; });
      if (page && asked != close.to_ask.end()) {
        const bool sleeps = leaves && !asked->closes;
        close.to_ask.erase(asked);
        if (sleeps) {
          close.to_sleep.push_back(page->GetWeakPtr());
        }
        return sleeps;
      }
    }
    return false;
  }

  // `page`'s question is gone, if it was being asked: it is asked again.
  void AskAgain(const Page* page) {
    if (asked_.get() == page) {
      asked_ = nullptr;
    }
  }

  // Something else closes `page`'s tab, for good. Returns whether the page is being asked, and its
  // answer is for that; otherwise it isn't asked here any more.
  bool LetClose(const Page* page) {
    const bool asked_now = page && page == asked_.get();
    for (Close& close : closes_) {
      std::erase_if(close.to_sleep, [page](const auto& sleeps) { return sleeps.get() == page; });
      if (!asked_now) {
        std::erase_if(close.to_ask,
                      [page](const Asked& asked) { return asked.page.get() == page; });
        continue;
      }
      for (Asked& asked : close.to_ask) {
        asked.closes = asked.closes || asked.page.get() == page;
      }
    }
    return asked_now;
  }

  // Something else asks `page`, whose tab it closes: no page is asked here until that has answered
  // (AnsweredElsewhere), or is gone.
  void AskedElsewhere(Page& page) { asked_elsewhere_.push_back(page.GetWeakPtr()); }
  void AnsweredElsewhere(const Page* page) {
    std::erase_if(asked_elsewhere_,
                  [page](const auto& asked) { return !asked || asked.get() == page; });
  }

  // Moves on: the close being made is complete, or a page has answered or gone. Runs `sleep` for
  // the pages of each close with none left to ask, which are still to sleep (WillSleep) meanwhile,
  // but for one that `sleep` closes for good (LetClose). Then, unless a page is being asked, runs
  // `ask` with the next, which returns whether an answer is to come (Answered): a page with nothing
  // to ask may be left, and the next is asked. If something else closes that page's tab (LetClose),
  // runs `close` with it, as no answer will close it.
  template <typename Ask, typename Sleep, typename CloseForGood>
  void Proceed(Ask ask, Sleep sleep, CloseForGood close) {
    for (Close& made : closes_) {
      made.made = true;
    }
    FinishCloses(sleep);
    while (Page* page = asked_ || IsAskedElsewhere() ? nullptr : ToAsk()) {
      asked_ = page->GetWeakPtr();
      if (ask(*page)) {
        return;
      }
      if (!Answered(/*leaves=*/true)) {
        close(*page);
      }
      FinishCloses(sleep);
    }
  }

 private:
  struct Asked {
    base::WeakPtr<Page> page;
    bool closes = false;  // for good, once it may be left (LetClose)
  };
  struct Close {
    std::vector<Asked> to_ask;
    Pages to_sleep;
    bool made = false;  // it takes in no more tabs
  };

  // Runs `sleep` for each close with no page left to ask, and is done with it.
  template <typename Sleep>
  void FinishCloses(Sleep sleep) {
    for (auto close = closes_.begin(); close != closes_.end();) {
      if (std::ranges::any_of(close->to_ask, [](const Asked& asked) { return !!asked.page; })) {
        ++close;
        continue;
      }
      sleep(Pages(close->to_sleep));
      close = closes_.erase(close);
    }
  }

  bool IsAskedElsewhere() const {
    return std::ranges::any_of(asked_elsewhere_, [](const auto& asked) { return !!asked; });
  }

  std::list<Close> closes_;
  base::WeakPtr<Page> asked_;  // the page being asked: its answer is to come
  Pages asked_elsewhere_;
};

}  // namespace lb

#endif  // LB_BROWSER_TABS_SLEEP_QUEUE_H_
