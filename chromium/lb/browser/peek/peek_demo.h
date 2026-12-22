// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_PEEK_PEEK_DEMO_H_
#define LB_BROWSER_PEEK_PEEK_DEMO_H_

class BrowserWindowInterface;

namespace lb {

// --lb-sidebar-demo=peek: checks Peek and the little window in a running browser and logs
// "lb demo: peek PASS ..." or "... FAIL ..." (chromium/lb/README.md). On local pages, with real
// mouse and key events sent to the page:
//   - on a page that handles clicks itself (as Gmail does), a Cmd+click its script passes on to
//     a link opens a tab behind with the notice, a Shift+click passed on opens Peek, and a sized
//     window.open during a Shift+click opens Peek, not a little window;
//   - Shift+click on a link opens it in Peek, growing from a smaller card to one as tall as the
//     window and a little narrower than the page, with no new tab, its site shown above it and
//     the ad blocker on its page;
//   - Reload, from the command and from the button beside the card, acts on the Peek's page, not
//     the page under it, and asks before a form is sent again; View Source does nothing;
//   - Find opens over the card, unless a dialog is over the page, and searches the Peek's page, not
//     the page under it; the find bar moves off the match it covers, follows the card, and hides
//     and comes back with the Peek; Esc in it gives the page the keyboard, and the next Esc closes
//     the Peek; opened while the page loads it stays, and it closes when the page is replaced,
//     becomes a tab or goes;
//   - Esc, the Close button, Cmd+W pressed in the page, the Close Tab command and a click on the
//     backdrop each close it, and no tab;
//   - a drag on the backdrop moves the window and one from its right edge resizes it, the Peek
//     following; a click in the edge band closes the Peek; with a stand-in pointer on the hidden
//     strip's band (the strip's own checks of where it is), a hidden sidebar slides in above the
//     Peek, which leaves it out, and the Peek covers the window again once the pointer moves over
//     it and the sidebar slides out (not checked while the window isn't active);
//   - Shift+click inside the Peek replaces its page (and the site shown);
//   - its page can't open a window without a click; its alert() shows; its requestFullscreen()
//     is refused;
//   - Cmd+click in it opens a tab behind it, and the Peek keeps the keyboard; a tab its page
//     opens in front keeps that page as a tab, so window.opener works;
//   - "Open as tab" makes the Peek's page a tab next to the page it came from, without
//     reloading it (a value the page set when it loaded is still there), and in history;
//   - Shift+click on a target=_blank link opens Peek too; "Open in split view" pairs its page with
//     the page it came from, and beside a split view the Peek offers no second split;
//   - showing another tab closes it; a page that asks before it is left ("Leave site?") asks,
//     and "Leave" closes the Peek;
//   - in a little window, Peek offers no split view and "Open as tab" moves its page here;
//   - Cmd+Option+N opens the command bar, and an address chosen there opens in a little window
//     (a page of 960 x 680 with "Open in <space>", following the space's name, and Copy URL),
//     whose button moves its page into a tab here; Cmd+L and Cmd+Option+N in it open the command
//     bar over it;
//   - the keys that switch spaces work in the little window, whose button follows, and in a Peek;
//   - a link's context menu has "Open Link in Little Window", which opens one.
// It then closes the tabs and windows it opened and deletes its pages.
// With --lb-ui-snapshot-peek=<png> it stops at the first open Peek, with
// --lb-ui-snapshot-peek-find=<png> at its find bar, and with --lb-ui-snapshot-little-window=<png>
// at the first little window, which is then captured.
void RunPeekDemo(BrowserWindowInterface* browser);

}  // namespace lb

#endif  // LB_BROWSER_PEEK_PEEK_DEMO_H_
