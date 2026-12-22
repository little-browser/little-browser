// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/history_sync.h"

#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/memory/raw_ptr.h"
#include "base/no_destructor.h"
#include "base/scoped_observation.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/cancelable_task_tracker.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "chrome/browser/history/history_service_factory.h"
#include "chrome/browser/profiles/profile.h"
#include "components/history/core/browser/history_service.h"
#include "components/prefs/pref_service.h"
#include "components/history/core/browser/history_service_observer.h"
#include "components/history/core/browser/history_types.h"
#include "components/keyed_service/core/service_access_type.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/sync/keyed_sync.h"
#include "lb/browser/sync/mirror_rules.h"
#include "lb/core_bridge/sync.rs.h"
#include "url/gurl.h"

namespace lb {
namespace {

constexpr char kKind[] = "history_visit";
constexpr base::TimeDelta kExportAfter = base::Seconds(1);
// Visits come one page load at a time: they are read again at most this often.
constexpr base::TimeDelta kReadAfter = base::Seconds(10);

std::string VisitKey(const GURL& url, base::Time time) {
  return std::string(core::sync_history_key(url.spec(), time.InMillisecondsSinceUnixEpoch()));
}

// The profile's visits in the window, read from HistoryService (which answers later) and kept
// here, so the mirror has them at once.
class HistoryMirror : public KeyedMirror, public history::HistoryServiceObserver {
 public:
  HistoryMirror(Profile* profile,
                history::HistoryService* history,
                base::OnceCallback<void(Profile*)> gone)
      : KeyedMirror(profile, kKind, SyncData::kHistory, kExportAfter, std::move(gone)),
        history_(history) {
    observation_.Observe(history);
    StateChanged();
  }

 private:
  // history::HistoryServiceObserver:
  void OnHistoryServiceLoaded(history::HistoryService*) override { StateChanged(); }
  void OnURLVisited(history::HistoryService*, const history::VisitedURLInfo&) override {
    ReadSoon();
  }
  void OnHistoryDeletions(history::HistoryService*, const history::DeletionInfo& info) override {
    if (!info.is_from_expiration()) {
      profile()->GetPrefs()->SetBoolean(kSyncHistoryRemovedPref, true);
    }
    ReadSoon();
  }
  void HistoryServiceBeingDeleted(history::HistoryService*) override {
    ModelGone();
    read_timer_.Stop();
    tracker_.TryCancelAll();
    observation_.Reset();
    history_ = nullptr;
  }

  void ReadSoon() {
    if (!read_timer_.IsRunning()) {
      read_timer_.Start(FROM_HERE, kReadAfter,
                        base::BindOnce(&HistoryMirror::Read, base::Unretained(this)));
    }
  }

  // Whether the visits are read: only while sync is on and the device syncs history.
  bool Reading() const {
    return history_ && history_->BackendLoaded() && SyncService::Get().ready(SyncData::kHistory);
  }

  // KeyedMirror: history turned on, or its service loaded, reads the visits afresh (what the
  // mirror had may be from before it was off).
  void StateChanged() override {
    const bool reading = Reading();
    if (reading && !reading_) {
      visits_.Unload();
      Read();
    }
    reading_ = reading;
  }

  void Read() {
    read_timer_.Stop();
    if (!Reading()) {
      return;
    }
    history::QueryOptions options;
    options.begin_time = base::Time::FromMillisecondsSinceUnixEpoch(
        core::sync_history_window_start(base::Time::Now().InMillisecondsSinceUnixEpoch()));
    options.duplicate_policy = history::QueryOptions::KEEP_ALL_DUPLICATES;
    history_->QueryHistory(
        std::u16string(), options,
        base::BindOnce(&HistoryMirror::OnRead, base::Unretained(this), visits_.ReadStarted()),
        &tracker_);
  }

  void OnRead(int started, history::QueryResults results) {
    base::DictValue visits;
    for (const history::URLResult& visit : results) {
      if (!visit.url().is_valid() || !visit.url().SchemeIsHTTPOrHTTPS()) {
        continue;
      }
      const int64_t ms = visit.visit_time().InMillisecondsSinceUnixEpoch();
      visits.Set(VisitKey(visit.url(), visit.visit_time()),
                 base::DictValue()
                     .Set("url", visit.url().spec())
                     .Set("title", base::UTF16ToUTF8(visit.title()))
                     .Set("time", static_cast<double>(ms)));
    }
    if (!visits_.Read(started, std::move(visits))) {
      Read();  // read before a visit this mirror set or removed: it would undo it
      return;
    }
    Sync();  // the first read
    Changed();
  }

  // KeyedMirror:
  bool Loaded() const override { return visits_.loaded(); }

  // History the user cleared, while this kind was off too, stays cleared; without that, none of
  // the visits it had means that its database was lost or couldn't be opened.
  bool RemovedSinceExport() override {
    return profile()->GetPrefs()->GetBoolean(kSyncHistoryRemovedPref);
  }
  void Exported() override {
    if (!read_timer_.IsRunning() && !tracker_.HasTrackedTasks()) {  // else the next read has it
      profile()->GetPrefs()->ClearPref(kSyncHistoryRemovedPref);
    }
  }

  base::DictValue Local() override { return visits_.visits().Clone(); }

  void Set(const std::string& key, const base::Value& value) override {
    const base::DictValue* visit = value.GetIfDict();
    const std::string* url = visit ? visit->FindString("url") : nullptr;
    const std::optional<double> ms = visit ? visit->FindDouble("time") : std::nullopt;
    const GURL link(url ? *url : std::string());
    if (!history_ || !ms || !link.is_valid() || !link.SchemeIsHTTPOrHTTPS()) {
      return;
    }
    const base::Time time = base::Time::FromMillisecondsSinceUnixEpoch(static_cast<int64_t>(*ms));
    if (VisitKey(link, time) != key) {
      return;  // a record whose key isn't its visit's
    }
    const std::string* title = visit->FindString("title");
    const std::u16string new_title =
        title ? base::UTF8ToUTF16(*title) : std::u16string();
    // A visit here already only takes its title: adding it again would make a second visit.
    if (visits_.Set(key, value.Clone())) {
      history_->AddPage(link, time, history::VisitSource::SOURCE_SYNCED);
    }
    if (!new_title.empty()) {
      history_->SetPageTitle(link, new_title);
    }
  }

  void Remove(const std::string& key) override {
    const base::DictValue* visit = visits_.visits().FindDict(key);
    const std::string* url = visit ? visit->FindString("url") : nullptr;
    const std::optional<double> ms = visit ? visit->FindDouble("time") : std::nullopt;
    if (history_ && url && ms) {
      // The visit's millisecond: the visit time here may have finer precision.
      const base::Time from =
          base::Time::FromMillisecondsSinceUnixEpoch(static_cast<int64_t>(*ms));
      history::ExpireHistoryArgs args;
      args.urls.insert(GURL(*url));
      args.begin_time = from;
      args.end_time = from + base::Milliseconds(1);
      history_->ExpireHistory({args}, base::DoNothing(), &tracker_);
    }
    visits_.Remove(key);
  }

  raw_ptr<history::HistoryService> history_;
  bool reading_ = false;
  // The visits as last read, with those this mirror added or removed since. Its own changes
  // come back as notices too, and the next read finds them as they are here.
  HistoryVisits visits_;
  base::OneShotTimer read_timer_;
  base::CancelableTaskTracker tracker_;
  base::ScopedObservation<history::HistoryService, history::HistoryServiceObserver> observation_{
      this};
};

}  // namespace

void StartHistorySync() {
  static base::NoDestructor<KeyedMirrors> mirrors(base::BindRepeating(
      [](Profile* profile,
         base::OnceCallback<void(Profile*)> gone) -> std::unique_ptr<KeyedMirror> {
        history::HistoryService* history = HistoryServiceFactory::GetForProfile(
            profile, ServiceAccessType::EXPLICIT_ACCESS);
        if (!history) {
          return nullptr;
        }
        return std::make_unique<HistoryMirror>(profile, history, std::move(gone));
      }));
  mirrors->Start();
}

}  // namespace lb
