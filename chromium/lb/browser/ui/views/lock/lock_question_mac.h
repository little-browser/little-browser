// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_LOCK_LOCK_QUESTION_MAC_H_
#define LB_BROWSER_UI_VIEWS_LOCK_LOCK_QUESTION_MAC_H_

#import <Cocoa/Cocoa.h>

namespace lb {

// Runs `alert`, a question the whole app waits for (Quit Little Browser?), and answers what was
// pressed. Chromium's tasks don't run under one, the lock's among them, and AppKit drops clicks on
// other windows: so this looks at the time itself, and once the browser locks the question ends,
// with NSModalResponseAbort. That is Cancel, never a yes.
NSModalResponse RunQuestion(NSAlert* alert);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_LOCK_LOCK_QUESTION_MAC_H_
