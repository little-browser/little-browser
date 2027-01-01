// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_TABS_PAGE_INPUT_H_
#define LB_BROWSER_TABS_PAGE_INPUT_H_

namespace content {
class WebContents;
}  // namespace content

namespace lb {

// What tells whether a page may hold unsaved input (lb_core::tabs::may_hold_unsaved_input).
struct PageInput {
  // It has a beforeunload handler. Many pages register one and never ask, so this alone says
  // little.
  bool asks_before_leaving = false;
  // The user has typed into it: a form field, or editable content.
  bool had_user_edits = false;
};

// Reads it from the page `contents` shows: false for both while none is loaded.
PageInput ReadPageInput(content::WebContents& contents);

}  // namespace lb

#endif  // LB_BROWSER_TABS_PAGE_INPUT_H_
