// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_MEDIA_AUTO_PIP_CHOICE_DIALOG_H_
#define LB_BROWSER_UI_VIEWS_MEDIA_AUTO_PIP_CHOICE_DIALOG_H_

#include "base/functional/callback_forward.h"

class BrowserWindowInterface;
class Profile;

namespace lb {

struct DemoChecks;

// First run's auto-PiP question (docs/ux.md §12): "Pop out playing videos when you switch away?",
// On or Off with the profile's setting chosen (On, Chromium's auto-picture-in-picture default),
// and only Use this; Escape uses the choice shown too. Asked once per profile, on its
// first run or on the first window after the update that brought auto-PiP
// (lb/browser/media/auto_pip.h). `done` runs once it is answered, or at once when it isn't asked.
void MaybeShowAutoPipChoice(BrowserWindowInterface* browser, base::OnceClosure done);

// The question's checks for the auto-PiP demo (--lb-sidebar-demo=auto-pip): it has only Use this,
// it opens on the profile's setting, and Escape uses the choice shown. Leaves the setting as it
// found it.
void CheckAutoPipChoiceForDemo(Profile* profile, DemoChecks& checks);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_MEDIA_AUTO_PIP_CHOICE_DIALOG_H_
