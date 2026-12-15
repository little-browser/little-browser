// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// littlebrowser.app: the rules of the home page demos (a Mac window, an Android phone): which one a
// visitor sees first, which run is playing, which spaces it visits, and where it points and scrolls. No page access: site.js plays the demo, and desktop/scripts/test_site_demo.js tests
// this file in Node.

(function (exports) {
  // What a run's wait rejects with once a newer run, or a stop, has taken over.
  const STOPPED = Object.freeze({ stopped: true });

  // The demo's runs. start() begins one and returns its id; stop() ends the one playing without
  // starting another; wait(id, ms) resolves after ms while run id is the newest, and rejects with
  // STOPPED once it isn't. timer: setTimeout, or a stand-in in tests.
  const runs = (timer) => {
    let newest = 0;
    return {
      start: () => ++newest,
      stop: () => { newest++; },
      wait: (id, ms) => new Promise((done, stop) => timer(() => (id === newest ? done() : stop(STOPPED)), ms)),
    };
  };

  // The rect to point at, from an element's client rects: the widest, so a link the text wraps
  // is clicked on one of its lines, not between them. null without rects.
  const aimRect = (rects) => [...rects].reduce((a, r) => (!a || r.width > a.width ? r : a), null);

  // The page's scrollTop that puts the link in the middle of a page that shows only part of it (a
  // narrow screen), or null while the link is in view, margin px clear of the page's edges. link
  // and page are client rects, scrollTop the page's.
  const revealTop = (link, page, scrollTop, margin = 0) => {
    if (link.top >= page.top + margin && link.bottom <= page.bottom - margin) return null;
    return Math.max(0, Math.round(scrollTop + link.top - page.top - (page.height - link.height) / 2));
  };

  // How far to scroll the window to show a box below its sticky header: to the middle of the room
  // under the header, or its top just under the header if it doesn't fit; null if it is shown
  // already. box is a client rect, headerBottom the header's bottom edge, height the viewport's.
  const scrollToShow = (box, headerBottom, height) => {
    const top = Math.max(0, headerBottom);
    if (box.top >= top && box.bottom <= height) return null;
    const by = Math.round(box.top - top - Math.max(0, (height - top - box.height) / 2));
    return by === 0 ? null : by;
  };

  // The spaces the pointer clicks, in order, before the Peek: each of the count spaces after
  // from, wrapping round, then from again, where the Peek's page is. [] with one space or none.
  const tour = (count, from = 0) => {
    if (count < 2) return [];
    return Array.from({ length: count }, (_, i) => (from + i + 1) % count);
  };

  // The demos, in the switcher's order. A platform's demo shows what its app looks like there.
  const DEMOS = ['macos', 'android'];

  // The demo a visitor sees first, from downloads.js' osFrom: an Android phone's (mobile) is the
  // phone's. An Android tablet or a Chromebook runs the app with a sidebar, as a Mac's window has
  // it, and a system without a build yet (iPhone, Windows, Linux, unknown) sees the Mac's.
  const demoFor = (os, mobile) => (os === 'android' && mobile ? 'android' : 'macos');

  // Whether the device is a phone, not a tablet: userAgentData's mobile where the browser has it
  // (Chromium), else "Mobile" in the user agent, which Android phones' browsers write and tablets'
  // don't.
  const mobileFrom = (uaMobile, ua) => (typeof uaMobile === 'boolean' ? uaMobile : /Mobile/.test(ua || ''));

  // The phone's tour of the spaces on home, one page per space: each step is the space it goes to,
  // and how: a swipe to the next page, or the spaces sheet to go back round to an earlier one.
  const phoneTour = (count, from = 0) => {
    let at = from;
    return tour(count, from).map((to) => {
      const by = to === at + 1 ? 'swipe' : 'sheet';
      at = to;
      return { to, by };
    });
  };

  // How far the phone's page scrolls before the long-press: to put the link in view (revealTop),
  // and at least least px down, so that the bar hides as reading does; within 0..maxTop.
  const phoneScrollTop = (link, page, scrollTop, maxTop, margin = 0, least = 0) => {
    const top = revealTop(link, page, scrollTop, margin);
    const want = Math.max(top === null ? scrollTop : top, scrollTop + least);
    return Math.max(0, Math.min(maxTop, want));
  };

  Object.assign(exports, { STOPPED, runs, aimRect, revealTop, scrollToShow, tour, DEMOS, demoFor, mobileFrom, phoneTour,
    phoneScrollTop });
})(typeof module === 'object' && module.exports ? module.exports : (window.LBDemo = {}));
