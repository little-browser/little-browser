// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sent_tabs.h"

#include <utility>

#include "base/functional/bind.h"
#include "base/functional/callback.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "lb/browser/unlock/browser_lock.h"
#include "lb/browser/unlock/system_unlock.h"

namespace lb {
namespace {

class SentTabs : public SyncObserver, public BrowserLock::Observer {
 public:
  void Start() {
    if (started_) {
      return;
    }
    started_ = true;
    SyncService::Get().AddObserver(this);
    GetBrowserLock().AddObserver(this);
    Refresh();
  }

  void SetShell(SentTabsShell* shell) {
    shell_ = shell;
    Refresh();
  }

  const std::vector<SendTarget>& targets() const { return targets_; }

 private:
  // SyncObserver:
  void OnSyncStateChanged() override { Refresh(); }
  void OnSyncRecordsChanged() override { Refresh(); }

  // BrowserLock::Observer: the pages, and their notice, wait for the unlock.
  void OnBrowserLockChanged() override { Refresh(); }

  // The devices again, and the pages sent here, once this device's profiles met the group's
  // (a page's space is the group's id).
  void Refresh() {
    if (!started_ || !SyncService::Get().ready()) {
      targets_.clear();
      return;
    }
    SyncService::Get().Devices(base::BindOnce(&SentTabs::OnDevices, weak_.GetWeakPtr()));
    if (shell_ && !taking_ && !GetBrowserLock().locked()) {
      taking_ = true;
      SyncService::Get().TakeSentTabs(base::BindOnce(&SentTabs::OnTaken, weak_.GetWeakPtr()));
    }
  }

  void OnDevices(std::vector<SyncDeviceInfo> devices) {
    targets_.clear();
    for (const SyncDeviceInfo& d : devices) {
      if (!d.this_device) {
        targets_.push_back({d.id, d.name});
      }
    }
  }

  void OnTaken(std::vector<SyncSentTab> tabs) {
    taking_ = false;
    for (const SyncSentTab& tab : tabs) {
      VLOG(1) << "lb sync: a page sent from " << tab.from;
      if (shell_) {
        shell_->OpenSentTab(tab);
      }
    }
  }

  bool started_ = false;
  bool taking_ = false;
  raw_ptr<SentTabsShell> shell_ = nullptr;
  std::vector<SendTarget> targets_;
  base::WeakPtrFactory<SentTabs> weak_{this};
};

SentTabs& Instance() {
  static base::NoDestructor<SentTabs> sent;
  return *sent;
}

}  // namespace

void SetSentTabsShell(SentTabsShell* shell) {
  Instance().SetShell(shell);
}

std::vector<SendTarget> SendTargets() {
  return Instance().targets();
}

void SendTab(const std::string& device_id, const SyncSentTab& page) {
  if (SyncService::Get().ready()) {
    SyncService::Get().SendTab(device_id, page);
  }
}

void StartSentTabs() {
  Instance().Start();
}

}  // namespace lb
