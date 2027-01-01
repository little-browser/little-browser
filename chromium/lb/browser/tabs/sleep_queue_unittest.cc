// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/sleep_queue.h"

#include <memory>
#include <string>

#include "base/memory/weak_ptr.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

class Page {
 public:
  explicit Page(char name) : name(name) {}
  base::WeakPtr<Page> GetWeakPtr() { return weak_factory_.GetWeakPtr(); }

  const char name;
  bool asks = true;  // or it has nothing to ask by the time it is its turn

 private:
  base::WeakPtrFactory<Page> weak_factory_{this};
};

class SleepQueueTest : public testing::Test {
 protected:
  // Moves the queue on, and returns what that did: "?a" asked page a; "zbc" put pages b and c to
  // sleep together; "xd" closed page d's tab for good.
  std::string Proceed() {
    std::string did;
    queue_.Proceed(
        [&did](Page& page) {
          did += std::string("?") + page.name;
          return page.asks;
        },
        [&did, this](const SleepQueue<Page>::Pages& pages) {
          did += "z";
          for (const base::WeakPtr<Page>& page : pages) {
            if (page) {
              did += page->name;
              EXPECT_TRUE(queue_.WillSleep(page.get()));  // none is shown instead of another
            }
          }
        },
        [&did, this](Page& page) {
          did += std::string("x") + page.name;
          EXPECT_FALSE(queue_.LetClose(&page));  // its close isn't held up again
        });
    return did;
  }

  SleepQueue<Page> queue_;
  Page a_{'a'}, b_{'b'}, c_{'c'}, d_{'d'};
};

TEST_F(SleepQueueTest, PagesClosedTogetherSleepTogether) {
  queue_.Add(a_, /*ask=*/false);
  queue_.Add(b_, /*ask=*/false);
  EXPECT_TRUE(queue_.WillSleep(&a_));
  EXPECT_FALSE(queue_.WillSleep(&c_));
  EXPECT_EQ(Proceed(), "zab");
  EXPECT_FALSE(queue_.WillSleep(&a_));
  EXPECT_EQ(Proceed(), "");
}

TEST_F(SleepQueueTest, PagesAreAskedOneAfterAnother) {
  queue_.Add(a_, /*ask=*/true);
  queue_.Add(b_, /*ask=*/false);
  queue_.Add(c_, /*ask=*/true);
  EXPECT_TRUE(queue_.IsToBeAsked(&a_));
  EXPECT_FALSE(queue_.IsToBeAsked(&b_));
  EXPECT_TRUE(queue_.IsToBeAsked(&c_));
  EXPECT_EQ(Proceed(), "?a");
  EXPECT_EQ(queue_.ToAsk(), &a_);
  EXPECT_TRUE(queue_.Answered(/*leaves=*/true));
  EXPECT_FALSE(queue_.IsToBeAsked(&a_));
  EXPECT_TRUE(queue_.WillSleep(&a_));
  EXPECT_EQ(Proceed(), "?c");
  EXPECT_TRUE(queue_.Answered(/*leaves=*/true));
  // All that may be left sleep together, once none is left to ask.
  EXPECT_EQ(Proceed(), "zbac");
  EXPECT_EQ(queue_.ToAsk(), nullptr);
}

TEST_F(SleepQueueTest, APageThatIsToStayDoesntSleepWithTheOthers) {
  queue_.Add(a_, /*ask=*/true);
  queue_.Add(b_, /*ask=*/false);
  EXPECT_EQ(Proceed(), "?a");
  EXPECT_FALSE(queue_.Answered(/*leaves=*/false));
  EXPECT_FALSE(queue_.IsToBeAsked(&a_));
  EXPECT_FALSE(queue_.WillSleep(&a_));
  EXPECT_EQ(Proceed(), "zb");
}

TEST_F(SleepQueueTest, OnePageIsAskedAtATimeOverAllCloses) {
  queue_.Add(a_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "?a");
  queue_.Add(b_, /*ask=*/true);
  // Its question is still open: it isn't asked again, and the other waits.
  EXPECT_EQ(Proceed(), "");
  EXPECT_TRUE(queue_.Answered(/*leaves=*/true));
  // Two closes: neither's tabs wait for the other's.
  EXPECT_EQ(Proceed(), "za?b");
  EXPECT_TRUE(queue_.Answered(/*leaves=*/true));
  EXPECT_EQ(Proceed(), "zb");
}

TEST_F(SleepQueueTest, ACloseWithNothingToAskWaitsForNoOther) {
  queue_.Add(a_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "?a");
  queue_.Add(b_, /*ask=*/false);
  EXPECT_EQ(Proceed(), "zb");
  EXPECT_EQ(queue_.ToAsk(), &a_);
}

// A page that has nothing more to say once its question is open (Chromium takes one asked half a
// second ago for one that may be left) hasn't answered.
TEST_F(SleepQueueTest, AnOpenQuestionIsNoAnswer) {
  queue_.Add(a_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "?a");
  a_.asks = false;
  EXPECT_EQ(Proceed(), "");
  EXPECT_TRUE(queue_.IsToBeAsked(&a_));
  EXPECT_FALSE(queue_.Answered(/*leaves=*/false));
  EXPECT_EQ(Proceed(), "z");
}

TEST_F(SleepQueueTest, APageWhoseQuestionIsGoneIsAskedAgain) {
  queue_.Add(a_, /*ask=*/true);
  queue_.Add(b_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "?a");
  queue_.AskAgain(&b_);  // it is asked in its turn
  EXPECT_EQ(Proceed(), "");
  queue_.AskAgain(&a_);
  EXPECT_EQ(Proceed(), "?a");
  EXPECT_TRUE(queue_.Answered(/*leaves=*/true));
  EXPECT_EQ(Proceed(), "?b");
}

TEST_F(SleepQueueTest, APageWithNothingToAskLeaves) {
  a_.asks = false;
  c_.asks = false;
  queue_.Add(a_, /*ask=*/true);
  queue_.Add(b_, /*ask=*/true);
  queue_.Add(c_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "?a?b");
  EXPECT_TRUE(queue_.Answered(/*leaves=*/true));
  EXPECT_EQ(Proceed(), "?czabc");
}

TEST_F(SleepQueueTest, APageThatIsGoneIsPassedOver) {
  auto gone = std::make_unique<Page>('g');
  auto asleep_gone = std::make_unique<Page>('h');
  queue_.Add(*gone, /*ask=*/true);
  queue_.Add(a_, /*ask=*/true);
  queue_.Add(*asleep_gone, /*ask=*/false);
  EXPECT_EQ(Proceed(), "?g");
  gone.reset();
  asleep_gone.reset();
  EXPECT_EQ(Proceed(), "?a");
  EXPECT_TRUE(queue_.Answered(/*leaves=*/true));
  EXPECT_EQ(Proceed(), "za");

  // The only one to ask.
  gone = std::make_unique<Page>('g');
  queue_.Add(*gone, /*ask=*/true);
  queue_.Add(b_, /*ask=*/false);
  EXPECT_EQ(Proceed(), "?g");
  gone.reset();
  EXPECT_FALSE(queue_.Answered(/*leaves=*/true));
  EXPECT_EQ(Proceed(), "zb");
}

TEST_F(SleepQueueTest, ATabClosedForGoodMeanwhileDoesntSleep) {
  queue_.Add(a_, /*ask=*/true);
  queue_.Add(b_, /*ask=*/true);
  queue_.Add(c_, /*ask=*/false);
  queue_.Add(d_, /*ask=*/false);
  EXPECT_EQ(Proceed(), "?a");
  EXPECT_FALSE(queue_.LetClose(&b_));  // it isn't asked here
  EXPECT_FALSE(queue_.IsToBeAsked(&b_));
  EXPECT_FALSE(queue_.LetClose(&c_));
  EXPECT_FALSE(queue_.WillSleep(&c_));
  // The page being asked: its answer is for the close, and the next waits for it all the same.
  EXPECT_TRUE(queue_.LetClose(&a_));
  EXPECT_EQ(queue_.ToAsk(), &a_);
  EXPECT_FALSE(queue_.Answered(/*leaves=*/true));
  EXPECT_EQ(Proceed(), "zd");
}

// Its question is lost (it crashed, say) and it has nothing to ask any more: no answer will close
// its tab, which closes all the same, and the others of its close sleep.
TEST_F(SleepQueueTest, ATabClosedForGoodGoesThoughItsQuestionIsLost) {
  queue_.Add(a_, /*ask=*/true);
  queue_.Add(b_, /*ask=*/false);
  EXPECT_EQ(Proceed(), "?a");
  EXPECT_TRUE(queue_.LetClose(&a_));
  queue_.AskAgain(&a_);
  a_.asks = false;
  EXPECT_EQ(Proceed(), "?axazb");

  // One that still asks is asked again first.
  queue_.Add(c_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "?c");
  EXPECT_TRUE(queue_.LetClose(&c_));
  queue_.AskAgain(&c_);
  EXPECT_EQ(Proceed(), "?c");
  EXPECT_FALSE(queue_.Answered(/*leaves=*/true));
  EXPECT_EQ(Proceed(), "z");
}

TEST_F(SleepQueueTest, ATabThatStaysThoughClosedForGoodSleepsWhenClosedAgain) {
  queue_.Add(a_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "?a");
  EXPECT_TRUE(queue_.LetClose(&a_));
  EXPECT_FALSE(queue_.Answered(/*leaves=*/false));
  EXPECT_FALSE(queue_.LetClose(&a_));
  EXPECT_EQ(Proceed(), "z");
  queue_.Add(a_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "?a");
  EXPECT_TRUE(queue_.Answered(/*leaves=*/true));
  EXPECT_EQ(Proceed(), "za");
}

TEST_F(SleepQueueTest, TabsClosedLaterAreAnotherClose) {
  queue_.Add(a_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "?a");
  queue_.Add(b_, /*ask=*/false);
  queue_.Add(c_, /*ask=*/false);
  EXPECT_EQ(Proceed(), "zbc");
  EXPECT_TRUE(queue_.Answered(/*leaves=*/true));
  EXPECT_EQ(Proceed(), "za");
}

TEST_F(SleepQueueTest, NoPageIsAskedWhileAnotherIsElsewhere) {
  auto gone = std::make_unique<Page>('g');
  queue_.AskedElsewhere(b_);
  queue_.AskedElsewhere(*gone);
  queue_.Add(a_, /*ask=*/true);
  queue_.Add(c_, /*ask=*/false);
  EXPECT_EQ(Proceed(), "");
  EXPECT_TRUE(queue_.IsToBeAsked(&a_));
  // A close with nothing to ask waits for none.
  queue_.Add(d_, /*ask=*/false);
  EXPECT_EQ(Proceed(), "zd");
  queue_.AnsweredElsewhere(&b_);
  EXPECT_EQ(Proceed(), "");
  gone.reset();
  EXPECT_EQ(Proceed(), "?a");
  EXPECT_TRUE(queue_.Answered(/*leaves=*/true));
  EXPECT_EQ(Proceed(), "zca");

  // Asked there once more, it is waited for once more.
  queue_.AskedElsewhere(b_);
  queue_.Add(a_, /*ask=*/true);
  queue_.Add(d_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "");
  // The next to be asked, but not asked yet: closed for good, it isn't asked here.
  EXPECT_FALSE(queue_.LetClose(&a_));
  EXPECT_FALSE(queue_.IsToBeAsked(&a_));
  queue_.AnsweredElsewhere(&b_);
  EXPECT_EQ(Proceed(), "?d");
}

// Tabs unpinned since they were closed close for good instead, as their close is done.
TEST_F(SleepQueueTest, TabsMayCloseForGoodAsTheirCloseIsDone) {
  queue_.Add(a_, /*ask=*/false);
  queue_.Add(b_, /*ask=*/false);
  queue_.Add(c_, /*ask=*/false);
  std::string closed;
  queue_.Proceed([](Page& page) { return page.asks; },
                 [&closed, this](const SleepQueue<Page>::Pages& pages) {
                   for (const base::WeakPtr<Page>& page : pages) {
                     queue_.LetClose(page.get());
                     EXPECT_FALSE(queue_.WillSleep(page.get()));
                     closed += page->name;
                   }
                 },
                 [](Page& page) { ADD_FAILURE() << page.name; });
  EXPECT_EQ(closed, "abc");
  EXPECT_EQ(Proceed(), "");
}

// One of those is asked as it closes, and the next close's page once that has answered: also when
// its close is done right away, its last page having nothing to ask.
TEST_F(SleepQueueTest, NoPageIsAskedWithOneThatClosesForGood) {
  const auto proceed_closing = [this] {
    std::string asked;
    queue_.Proceed(
        [&asked](Page& page) {
          asked += page.name;
          return page.asks;
        },
        [this](const SleepQueue<Page>::Pages& pages) { queue_.AskedElsewhere(*pages.front()); },
        [](Page& page) { ADD_FAILURE() << page.name; });
    return asked;
  };
  queue_.Add(a_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "?a");
  queue_.Add(b_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "");
  queue_.Add(c_, /*ask=*/true);
  EXPECT_EQ(Proceed(), "");
  EXPECT_TRUE(queue_.Answered(/*leaves=*/true));
  EXPECT_EQ(proceed_closing(), "");
  queue_.AnsweredElsewhere(&a_);
  b_.asks = false;
  EXPECT_EQ(proceed_closing(), "b");
  queue_.AnsweredElsewhere(&b_);
  EXPECT_EQ(Proceed(), "?c");
}

TEST_F(SleepQueueTest, NoAnswerWithoutAPageToAsk) {
  EXPECT_FALSE(queue_.Answered(/*leaves=*/true));
  queue_.Add(a_, /*ask=*/false);
  EXPECT_FALSE(queue_.Answered(/*leaves=*/false));
  EXPECT_EQ(Proceed(), "za");
}

}  // namespace
}  // namespace lb
