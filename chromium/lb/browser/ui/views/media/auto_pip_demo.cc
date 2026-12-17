// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/media/auto_pip_demo.h"

#include <string>
#include <utility>
#include <vector>

#include "base/files/file_path.h"
#include "base/files/file_util.h"
#include "base/functional/bind.h"
#include "base/functional/callback.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/threading/thread_restrictions.h"
#include "base/time/time.h"
#include "base/values.h"
#include "chrome/browser/picture_in_picture/picture_in_picture_window_manager.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_tabstrip.h"
#include "base/strings/utf_string_conversions.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"
#include "lb/browser/demo/demo_report.h"
#include "lb/browser/ui/views/media/auto_pip_choice_dialog.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "net/base/filename_util.h"
#include "ui/base/base_window.h"
#include "ui/base/page_transition_types.h"
#include "url/gurl.h"

namespace lb {

namespace {

constexpr char kMode[] = "auto-pip";

// A page that makes its own video with sound: on lbStart() (run with a user gesture, so it may
// play sound) it records two seconds of a colour-changing canvas and a quiet tone, then plays the
// recording in a loop in a <video> it shows. window.lbState says "playing" once it plays.
constexpr char kPage[] = R"(<!doctype html><title>Auto-PiP</title>
<video id=v width=480 height=270 playsinline></video>
<script>
window.lbState = 'idle';
async function lbStart() {
  lbState = 'recording';
  const canvas = document.createElement('canvas');
  canvas.width = 320;
  canvas.height = 180;
  const g = canvas.getContext('2d');
  const audio = new AudioContext();
  const tone = audio.createOscillator();
  const gain = audio.createGain();
  gain.gain.value = 0.05;
  const sound = audio.createMediaStreamDestination();
  tone.connect(gain).connect(sound);
  tone.start();
  const stream = new MediaStream([...canvas.captureStream(30).getVideoTracks(),
                                  ...sound.stream.getAudioTracks()]);
  const recorder = new MediaRecorder(stream, {mimeType: 'video/webm;codecs=vp8,opus'});
  const chunks = [];
  recorder.ondataavailable = e => chunks.push(e.data);
  let frame = 0;
  const draw = () => {
    g.fillStyle = 'hsl(' + (frame++ * 4) % 360 + ',70%,50%)';
    g.fillRect(0, 0, 320, 180);
    if (recorder.state === 'recording') requestAnimationFrame(draw);
  };
  recorder.start();
  draw();
  await new Promise(done => setTimeout(done, 2000));
  const stopped = new Promise(done => recorder.onstop = done);
  recorder.stop();
  await stopped;
  tone.stop();
  const video = document.getElementById('v');
  video.src = URL.createObjectURL(new Blob(chunks, {type: 'video/webm'}));
  video.loop = true;
  await video.play();
  lbState = 'playing';
}
</script>)";

struct AutoPipRun : DemoChecks {
  base::WeakPtr<BrowserWindowInterface> browser;
  tabs::TabHandle video_tab;
  std::vector<base::OnceClosure> steps;

  SidebarController* controller() { return SidebarController::FromBrowser(browser.get()); }
  TabStripModel* model() { return browser->GetTabStripModel(); }
  content::WebContents* video() {
    return video_tab.Get() ? video_tab.Get()->GetContents() : nullptr;
  }
};

AutoPipRun& TheRun() {
  static base::NoDestructor<AutoPipRun> run;
  return *run;
}

// The tab whose video the picture-in-picture window shows, if one is open.
content::WebContents* PoppedOut() {
  return PictureInPictureWindowManager::GetInstance()->GetWebContents();
}

void NextStep();

// Waits up to `seconds` for `condition`, then notes it as `name`, and goes on to the next step.
void ExpectSoon(base::RepeatingCallback<bool()> condition,
                std::string name,
                std::string what,
                int seconds) {
  if (!TheRun().browser) {
    ReportDemo(kMode, false, "the window went away");
    return;
  }
  const bool met = condition.Run();
  if (!met && seconds > 0) {
    PostDemoTask(base::BindOnce(&ExpectSoon, condition, std::move(name), std::move(what),
                                seconds - 1),
                 base::Seconds(1));
    return;
  }
  TheRun().Check(met, name);
  TheRun().Expect(met, what);
  NextStep();
}

// A step that does `action`, then expects the video popped out (`out`) or back in its tab.
void Then(base::OnceClosure action, bool out, std::string name, std::string what) {
  TheRun().steps.push_back(base::BindOnce(
      [](base::OnceClosure action, bool out, std::string name, std::string what) {
        std::move(action).Run();
        ExpectSoon(base::BindRepeating(
                       [](bool out) {
                         content::WebContents* video = TheRun().video();
                         return out ? video && PoppedOut() == video : !PoppedOut();
                       },
                       out),
                   std::move(name), std::move(what), /*seconds=*/6);
      },
      std::move(action), out, std::move(name), std::move(what)));
}

void NextStep() {
  AutoPipRun& run = TheRun();
  if (run.steps.empty()) {
    ReportDemo(kMode, run.ok, run.detail);
    return;
  }
  base::OnceClosure step = std::move(run.steps.front());
  run.steps.erase(run.steps.begin());
  // A moment between steps, as people take: the helper settles after a change.
  PostDemoTask(std::move(step), base::Seconds(1));
}

void ShowVideoTab() {
  AutoPipRun& run = TheRun();
  if (run.video_tab.Get()) {
    run.model()->ActivateTabAt(run.model()->GetIndexOfTab(run.video_tab.Get()));
  }
}

size_t SpaceIndex(bool other) {
  SidebarController* controller = TheRun().controller();
  const std::string active = controller->GetActiveSpaceId();
  const std::vector<Space> spaces = controller->GetSpaces();
  for (size_t i = 0; i < spaces.size(); ++i) {
    if ((spaces[i].id != active) == other) {
      return i;
    }
  }
  return 0;
}

void RunJs(const char* script, bool gesture) {
  content::WebContents* video = TheRun().video();
  if (!video) {
    return;
  }
  if (gesture) {
    video->GetPrimaryMainFrame()->ExecuteJavaScriptWithUserGestureForTests(
        base::UTF8ToUTF16(script), base::NullCallback(), content::ISOLATED_WORLD_ID_GLOBAL);
  } else {
    video->GetPrimaryMainFrame()->ExecuteJavaScriptForTests(
        base::UTF8ToUTF16(script), base::NullCallback(), content::ISOLATED_WORLD_ID_GLOBAL);
  }
}

// The steps once the video plays with sound.
void Switches() {
  AutoPipRun& run = TheRun();
  // Another tab: the video pops out; its own tab again: it goes back.
  Then(base::BindOnce([] {
         AutoPipRun& run = TheRun();
         chrome::AddAndReturnTabAt(run.browser.get(), GURL("data:text/html,<title>Other</title>"),
                                   -1, /*foreground=*/true);
       }),
       true, "tab_out", "switching tab pops the video out");
  Then(base::BindOnce(&ShowVideoTab), false, "tab_back", "its tab again puts it back");
  // Another space: the tab leaves the window with its space, parked; the video pops out.
  Then(base::BindOnce([] { TheRun().controller()->SwitchTo(SpaceIndex(/*other=*/true)); }), true,
       "space_out", "switching space pops the video out");
  // The picture-in-picture window's "back to tab" shows the parked tab's space again.
  Then(base::BindOnce([] { PictureInPictureWindowManager::GetInstance()->FocusInitiator(); }),
       false, "pip_back_to_tab", "the window's back to tab puts it back");
  run.steps.push_back(base::BindOnce([] {
    AutoPipRun& run = TheRun();
    const bool shown = run.video_tab.Get() && run.video_tab.Get()->IsActivated() &&
                       run.video_tab.Get()->GetBrowserWindowInterface() == run.browser.get();
    run.Check(shown, "back_to_tab_shows_it");
    run.Expect(shown, "back to tab shows the tab in its window");
    NextStep();
  }));
  // Away again, and the picture-in-picture window closed: the parked tab sleeps, as parked tabs
  // do. Then its space again.
  Then(base::BindOnce([] { TheRun().controller()->SwitchTo(SpaceIndex(/*other=*/true)); }), true,
       "space_out_again", "switching space again pops the video out");
  Then(base::BindOnce([] { PictureInPictureWindowManager::GetInstance()->ExitPictureInPicture(); }),
       false, "pip_closed", "closing the window closes it");
  run.steps.push_back(base::BindOnce([] {
    ExpectSoon(base::BindRepeating([] {
                 content::WebContents* video = TheRun().video();
                 return video && !video->GetDelegate() && !video->IsCurrentlyAudible();
               }),
               "parked_sleeps", "the parked tab sleeps once its window is closed", /*seconds=*/6);
  }));
  run.steps.push_back(base::BindOnce([] {
    AutoPipRun& run = TheRun();
    for (size_t i = 0; i < run.controller()->GetSpaces().size(); ++i) {
      if (run.video_tab.Get() && run.video_tab.Get()->GetBrowserWindowInterface()) {
        break;
      }
      run.controller()->SwitchTo(SpaceIndex(/*other=*/true));
    }
    ShowVideoTab();
    RunJs("document.getElementById('v').play()", /*gesture=*/true);
    NextStep();
  }));
  // Minimised (macOS counts it as covered): the video pops out; shown again: it goes back.
  Then(base::BindOnce([] { TheRun().browser->GetWindow()->Minimize(); }), true, "minimised_out",
       "minimising the window pops the video out");
  Then(base::BindOnce([] {
         TheRun().browser->GetWindow()->Show();
         TheRun().browser->GetWindow()->Activate();
       }),
       false, "minimised_back", "showing the window again puts it back");
  // Muted, it stays in its tab: switched away from, nothing pops out in the time a video with
  // sound takes (checked only once the switch is done and that time is up).
  run.steps.push_back(base::BindOnce([] {
    RunJs("document.getElementById('v').muted = true", /*gesture=*/false);
    PostDemoTask(base::BindOnce([] {
                   if (!TheRun().browser) {
                     ReportDemo(kMode, false, "the window went away");
                     return;
                   }
                   chrome::AddAndReturnTabAt(TheRun().browser.get(),
                                             GURL("data:text/html,<title>Muted</title>"), -1,
                                             /*foreground=*/true);
                   PostDemoTask(base::BindOnce([] {
                                  ExpectSoon(base::BindRepeating([] { return !PoppedOut(); }),
                                             "muted_stays", "a muted video stays in its tab",
                                             /*seconds=*/0);
                                }),
                                base::Seconds(6));
                 }),
                 base::Seconds(1));
  }));
  // Leave the window as it was: the video's tab shown and quiet.
  run.steps.push_back(base::BindOnce([] {
    ShowVideoTab();
    RunJs("document.getElementById('v').pause()", /*gesture=*/false);
    NextStep();
  }));
  NextStep();
}

// Waits for the page to play its video with sound, then switches away and back.
void WaitForPlaying(int tries) {
  AutoPipRun& run = TheRun();
  content::WebContents* video = run.video();
  if (!video) {
    ReportDemo(kMode, false, run.detail + " the video's tab went away");
    return;
  }
  video->GetPrimaryMainFrame()->ExecuteJavaScriptForTests(
      u"String(window.lbState)",
      base::BindOnce(
          [](int tries, base::Value state) {
            AutoPipRun& run = TheRun();
            content::WebContents* video = run.video();
            const bool playing = state.is_string() && state.GetString() == "playing" && video &&
                                 video->IsCurrentlyAudible();
            if (playing) {
              run.Check(true, "playing");
              Switches();
              return;
            }
            if (tries <= 0) {
              ReportDemo(kMode, false,
                         run.detail + " playing=0 (state " +
                             (state.is_string() ? state.GetString() : "?") + ")");
              return;
            }
            PostDemoTask(base::BindOnce(&WaitForPlaying, tries - 1), base::Seconds(1));
          },
          tries),
      content::ISOLATED_WORLD_ID_GLOBAL);
}

}  // namespace

void RunAutoPipDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kMode, base::Seconds(90));
  AutoPipRun& run = TheRun();
  run.browser = browser->GetWeakPtr();
  CheckAutoPipChoiceForDemo(browser->GetProfile(), run);
  if (run.controller()->GetSpaces().size() < 2) {
    ReportDemo(kMode, false, run.detail + " no second space");
    return;
  }

  // Auto-PiP pops out videos of https and file pages: the page is a file in the profile.
  const base::FilePath page = browser->GetProfile()->GetPath().AppendASCII("lb-auto-pip.html");
  {
    base::ScopedAllowBlockingForTesting write_page;
    if (!base::WriteFile(page, kPage)) {
      ReportDemo(kMode, false, run.detail + " can't write the page");
      return;
    }
  }
  content::WebContents* contents =
      chrome::AddAndReturnTabAt(browser, net::FilePathToFileURL(page), -1, /*foreground=*/true);
  run.video_tab = tabs::TabInterface::GetFromContents(contents)->GetHandle();
  PostDemoTask(base::BindOnce([] {
                 RunJs("lbStart()", /*gesture=*/true);
                 WaitForPlaying(/*tries=*/15);
               }),
               base::Seconds(3));
}

}  // namespace lb
