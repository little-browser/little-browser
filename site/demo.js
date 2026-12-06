// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// littlebrowser.app: the rules of the home page demo, which run is playing, which spaces it visits,
// and where it points and scrolls. No page access: site.js plays the demo, and desktop/scripts/test_site_demo.js tests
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

  Object.assign(exports, { STOPPED, runs, aimRect, revealTop, scrollToShow, tour });
})(typeof module === 'object' && module.exports ? module.exports : (window.LBDemo = {}));
