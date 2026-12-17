// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/media/parked_pip.h"

#include <vector>

#include "base/functional/bind.h"
#include "base/location.h"
#include "base/memory/weak_ptr.h"
#include "base/task/single_thread_task_runner.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "chrome/browser/content_settings/host_content_settings_map_factory.h"
#include "chrome/browser/picture_in_picture/picture_in_picture_window_manager.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/recently_audible_helper.h"
#include "ui/base/base_window.h"
#include "components/content_settings/core/browser/host_content_settings_map.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_delegate.h"
#include "content/public/browser/web_contents_observer.h"
#include "content/public/browser/web_contents_user_data.h"
#include "lb/browser/media/auto_pip_rules.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"

namespace lb {

namespace {

// How long a parked tab waits for its video to pop out before it sleeps anyway (auto-PiP checks
// the page's address first, for up to a second).
constexpr base::TimeDelta kPopOutWait = base::Seconds(5);

// The window that parked `window`'s tabs, if it is still open.
SidebarController* OpenController(BrowserWindowInterface* window) {
  for (SidebarController* controller : SidebarController::All()) {
    if (controller->browser() == window) {
      return controller;
    }
  }
  return nullptr;
}

// Shows `contents`' tab in `window`, which parked it: the window switches back to the tab's space
// (SidebarController::GoToTab) and comes to the front, as the window's own delegate does
// (BrowserWebContentsDelegate::ActivateContents). Another window of the profile lists the tab too,
// so only the one that parked it is asked first; with that one closed, the first that lists it.
void ShowParkedTab(content::WebContents* contents, BrowserWindowInterface* window) {
  tabs::TabInterface* tab = tabs::TabInterface::MaybeGetFromContents(contents);
  if (!tab) {
    return;
  }
  const tabs::TabHandle handle = tab->GetHandle();
  std::vector<SidebarController*> controllers = SidebarController::All();
  if (SidebarController* parking = OpenController(window)) {
    controllers.insert(controllers.begin(), parking);
  }
  for (SidebarController* controller : controllers) {
    for (const TabEntry& entry : controller->GetAllTabs()) {
      if (entry.tab == handle) {
        controller->GoToTab(entry);
        controller->browser()->GetWindow()->Activate();
        return;
      }
    }
  }
}

// A parked tab kept awake for its popped-out video: its delegate while parked, as the window's
// (BrowserWebContentsDelegate) is for picture-in-picture, and its sleep once the video is back.
class ParkedPip : public content::WebContentsUserData<ParkedPip>,
                  public content::WebContentsDelegate,
                  public content::WebContentsObserver {
 public:
  ~ParkedPip() override = default;

  void set_window(BrowserWindowInterface* window) { window_ = window; }

  // content::WebContentsDelegate:
  content::PictureInPictureResult EnterPictureInPicture(
      content::WebContents* web_contents) override {
    return PictureInPictureWindowManager::GetInstance()->EnterVideoPictureInPicture(web_contents);
  }
  void ExitPictureInPicture() override {
    PictureInPictureWindowManager::GetInstance()->ExitPictureInPicture();
  }
  // A page's document picture-in-picture window (a site that answers auto-PiP itself) opens as
  // the window's would (BrowserNavigator); a parked page opens nothing else.
  content::WebContents* AddNewContents(content::WebContents* source,
                                       std::unique_ptr<content::WebContents> new_contents,
                                       const GURL& target_url,
                                       WindowOpenDisposition disposition,
                                       const blink::mojom::WindowFeatures& window_features,
                                       bool user_gesture,
                                       bool* was_blocked) override {
    if (disposition != WindowOpenDisposition::kNewPictureInPicture) {
      if (was_blocked) {
        *was_blocked = true;
      }
      return nullptr;
    }
    content::WebContents* child = new_contents.release();  // the window owns it
    PictureInPictureWindowManager::GetInstance()->EnterDocumentPictureInPicture(source, child);
    return child;
  }
  // The page closes itself: its popped-out window closes, and the tab then sleeps, parked.
  void CloseContents(content::WebContents* source) override {
    PictureInPictureWindowManager* windows = PictureInPictureWindowManager::GetInstance();
    if (windows->GetWebContents() == source) {
      windows->ExitPictureInPicture();
    }
  }
  // The picture-in-picture window's "back to tab": the tab's space again, posted, since showing
  // it ends this stand-in.
  void ActivateContents(content::WebContents* contents) override {
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(
                       [](base::WeakPtr<content::WebContents> contents,
                          BrowserWindowInterface* window) {
                         if (contents) {
                           ShowParkedTab(contents.get(), window);
                         }
                       },
                       contents->GetWeakPtr(), window_));
  }

  // content::WebContentsObserver:
  void MediaPictureInPictureChanged(bool is_picture_in_picture) override {
    // Once the window has closed: the page leaves picture-in-picture first.
    wait_.Start(FROM_HERE, is_picture_in_picture ? kPopOutWait : base::Seconds(1),
                base::BindOnce(&ParkedPip::SleepUnlessPoppedOut, weak_factory_.GetWeakPtr()));
  }

 private:
  friend class content::WebContentsUserData<ParkedPip>;

  explicit ParkedPip(content::WebContents* contents)
      : content::WebContentsUserData<ParkedPip>(*contents),
        content::WebContentsObserver(contents) {
    contents->SetDelegate(this);
    wait_.Start(FROM_HERE, kPopOutWait,
                base::BindOnce(&ParkedPip::SleepUnlessPoppedOut, weak_factory_.GetWeakPtr()));
  }

  void SleepUnlessPoppedOut() {
    if (!web_contents()->HasPictureInPictureVideo() &&
        !web_contents()->HasPictureInPictureDocument()) {
      Sleep();
    }
  }

  // Sleeps as parked tabs do; ends this stand-in.
  void Sleep() {
    content::WebContents* contents = web_contents();
    contents->SetDelegate(nullptr);
    contents->SetPageFrozen(true);
    contents->RemoveUserData(UserDataKey());  // deletes this
  }

  // Compared only, never used: the window can close while the tab is parked.
  raw_ptr<BrowserWindowInterface, DisableDanglingPtrDetection> window_ = nullptr;
  base::OneShotTimer wait_;
  base::WeakPtrFactory<ParkedPip> weak_factory_{this};

  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

WEB_CONTENTS_USER_DATA_KEY_IMPL(ParkedPip);

}  // namespace

bool KeepAwakeForAutoPip(tabs::TabInterface* tab, BrowserWindowInterface* window, bool shown) {
  content::WebContents* contents = tab ? tab->GetContents() : nullptr;
  if (!contents) {
    return false;
  }
  Profile* profile = Profile::FromBrowserContext(contents->GetBrowserContext());
  const GURL& url = contents->GetLastCommittedURL();
  // As Chromium's auto-PiP judges sound (AutoPictureInPictureTabHelper), so that a quiet moment
  // doesn't freeze a tab whose video is popping out.
  const RecentlyAudibleHelper* audible = RecentlyAudibleHelper::FromWebContents(contents);
  const ParkingTab parking{
      .shown = shown,
      .in_picture_in_picture =
          contents->HasPictureInPictureVideo() || contents->HasPictureInPictureDocument(),
      .audible = audible && audible->WasRecentlyAudible(),
      .playing_video = contents->GetCurrentlyPlayingVideoCount() > 0,
      .setting = HostContentSettingsMapFactory::GetForProfile(profile)->GetContentSetting(
          url, url, ContentSettingsType::AUTO_PICTURE_IN_PICTURE),
      .off_the_record = profile->IsOffTheRecord()};
  if (!StaysAwakeForAutoPip(parking)) {
    return false;
  }
  ParkedPip::CreateForWebContents(contents);
  ParkedPip::FromWebContents(contents)->set_window(window);
  return true;
}

void ForgetParkedPip(content::WebContents* contents) {
  if (contents && ParkedPip::FromWebContents(contents)) {
    contents->SetDelegate(nullptr);
    contents->RemoveUserData(ParkedPip::UserDataKey());
  }
}

}  // namespace lb
