// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Tests of site/demo.js, the rules of the home page demo:
// node --test desktop/scripts/test_site_demo.js

'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const D = require(path.join(__dirname, '../../site/demo.js'));

// A timer that runs what it was given only when flushed, in order.
const manualTimer = () => {
  const due = [];
  const timer = (fn, ms) => { due.push({ fn, ms }); };
  timer.due = due;
  timer.flush = () => { while (due.length) due.shift().fn(); };
  return timer;
};
// 'done' once a wait resolves, or what it rejected with.
const outcome = (p) => p.then(() => 'done', (e) => e);
const rect = (left, top, width, height) => ({ left, top, width, height, right: left + width, bottom: top + height });
const inside = ([x, y], r) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
const middle = (r) => [r.left + r.width / 2, r.top + r.height / 2];

test('a wait resolves after its time while its run is the newest', async () => {
  const timer = manualTimer();
  const runs = D.runs(timer);
  const id = runs.start();
  const waited = outcome(runs.wait(id, 150));
  assert.equal(timer.due[0].ms, 150);
  timer.flush();
  assert.equal(await waited, 'done');
});

test('a newer run stops the one playing: its next wait rejects with STOPPED', async () => {
  const timer = manualTimer();
  const runs = D.runs(timer);
  const first = runs.start();
  const old = outcome(runs.wait(first, 100));
  const second = runs.start();
  const current = outcome(runs.wait(second, 100));
  timer.flush();
  assert.notEqual(first, second);
  assert.equal(await old, D.STOPPED);
  assert.equal(await current, 'done');
});

test('stop ends the run playing without starting another', async () => {
  const timer = manualTimer();
  const runs = D.runs(timer);
  const id = runs.start();
  const stopped = outcome(runs.wait(id, 100));
  runs.stop();
  timer.flush();
  assert.equal(await stopped, D.STOPPED);
  const next = runs.start();
  const played = outcome(runs.wait(next, 100));
  timer.flush();
  assert.equal(await played, 'done');
});

test('only STOPPED marks a stop, so a real error is not taken for one', () => {
  assert.ok(Object.isFrozen(D.STOPPED));
  assert.notEqual(D.STOPPED, undefined);
  assert.ok(!(D.STOPPED instanceof Error));
});

test('the pointer aims at the middle of a link on one line', () => {
  const line = rect(300, 100, 120, 20);
  assert.equal(D.aimRect([line]), line);
});

test('a link the text wraps is aimed at on its longer line, not between its lines', () => {
  // "slow software" ends one line, "movement" starts the next: the middle of the box around both
  // is on neither.
  const first = rect(300, 100, 120, 20);
  const second = rect(40, 121, 70, 20);
  const box = rect(40, 100, 380, 41);
  assert.ok(!inside(middle(box), first) && !inside(middle(box), second));
  assert.equal(D.aimRect([first, second]), first);
  assert.equal(D.aimRect([second, first]), first);
  assert.ok(inside(middle(D.aimRect([first, second])), first));
});

test('a link wrapped over three lines is aimed at on its widest', () => {
  const lines = [rect(380, 100, 40, 20), rect(20, 121, 400, 20), rect(20, 142, 60, 20)];
  assert.equal(D.aimRect(lines), lines[1]);
});

test('aimRect reads any list of rects, and has nothing to aim at without one', () => {
  const line = rect(10, 10, 50, 20);
  assert.equal(D.aimRect(new Set([line])), line);
  assert.equal(D.aimRect([]), null);
});

// A page 300 px tall whose top is 100 px down the window.
const page = rect(0, 100, 200, 300);

test('a link in view stays where it is', () => {
  assert.equal(D.revealTop(rect(20, 200, 80, 20), page, 0), null);
  assert.equal(D.revealTop(rect(20, 100, 80, 20), page, 0), null);
  assert.equal(D.revealTop(rect(20, 380, 80, 20), page, 0), null);
});

test('a link below the fold is scrolled to the middle of the page', () => {
  // A narrow screen: the link is 178 px below the page's bottom edge.
  const link = rect(20, 578, 80, 20);
  const top = D.revealTop(link, page, 0);
  assert.equal(top, 338);
  assert.equal(link.top - top - page.top, (page.height - link.height) / 2);
});

test('a link cut off by the page edge counts as out of view', () => {
  assert.equal(D.revealTop(rect(20, 390, 80, 20), page, 0), 390 - 100 - 140);
  assert.equal(D.revealTop(rect(20, 90, 80, 20), page, 200), 200 + 90 - 100 - 140);
});

test('a page already scrolled keeps its scroll in the sum', () => {
  assert.equal(D.revealTop(rect(20, 578, 80, 20), page, 50), 388);
});

test('a link near the page edge is out of view within the margin', () => {
  const link = rect(20, 360, 80, 20);
  assert.equal(D.revealTop(link, page, 0), null);
  assert.equal(D.revealTop(link, page, 0, 48), 360 - 100 - 140);
  assert.equal(D.revealTop(rect(20, 120, 80, 20), page, 0, 48), 0);
});

test('the page is never scrolled above its top', () => {
  assert.equal(D.revealTop(rect(20, 60, 80, 20), page, 10), 0);
});

test('a window in view below the header is not scrolled', () => {
  assert.equal(D.scrollToShow(rect(0, 100, 800, 500), 64, 720), null);
  assert.equal(D.scrollToShow(rect(0, 64, 800, 656), 64, 720), null);
});

test('a window under the sticky header is scrolled to the middle of the room below it', () => {
  // Its top 30 px down the viewport is under a 64 px header: in view for a check that ignores it.
  const by = D.scrollToShow(rect(0, 30, 800, 500), 64, 720);
  assert.equal(by, 30 - (64 + (720 - 64 - 500) / 2));
});

test('a window below the viewport is scrolled up into the middle of the room', () => {
  assert.equal(D.scrollToShow(rect(0, 900, 800, 500), 64, 720), 900 - 142);
});

test('a window taller than the room has its top put just under the header', () => {
  assert.equal(D.scrollToShow(rect(0, 300, 400, 700), 64, 720), 300 - 64);
  assert.equal(D.scrollToShow(rect(0, -200, 400, 700), 64, 720), -200 - 64);
  // Already there: nothing better to scroll to.
  assert.equal(D.scrollToShow(rect(0, 64, 400, 700), 64, 720), null);
});

test('a header scrolled out of view leaves the whole viewport', () => {
  assert.equal(D.scrollToShow(rect(0, -40, 800, 500), -20, 720), -40 - 110);
  assert.equal(D.scrollToShow(rect(0, 10, 800, 500), -20, 720), null);
});

test('the tour visits every other space in order, then comes back to the first', () => {
  assert.deepEqual(D.tour(4), [1, 2, 3, 0]);
  assert.deepEqual(D.tour(2), [1, 0]);
});

test('a tour from a later space wraps round and ends where it began', () => {
  assert.deepEqual(D.tour(4, 2), [3, 0, 1, 2]);
  assert.deepEqual(D.tour(3, 2), [0, 1, 2]);
});

test('with one space or none there is nowhere to go', () => {
  assert.deepEqual(D.tour(1), []);
  assert.deepEqual(D.tour(0), []);
});

test('an Android phone sees the phone demo first', () => {
  assert.equal(D.demoFor('android', true), 'android');
});

test('an Android tablet and a Chromebook see the Mac window: their app has its sidebar', () => {
  assert.equal(D.demoFor('android', false), 'macos');
  assert.equal(D.demoFor('chromeos', false), 'macos');
});

test('a system without a build yet, or none known, sees the Mac window', () => {
  for (const os of ['macos', 'ios', 'windows', 'linux', null]) {
    assert.equal(D.demoFor(os, os === 'ios'), 'macos');
  }
});

test('every demo the visitor can be given is one of the demos', () => {
  for (const os of ['android', 'macos', 'ios', 'windows', 'linux', 'chromeos', null]) {
    for (const mobile of [true, false]) assert.ok(D.DEMOS.includes(D.demoFor(os, mobile)));
  }
});

test('the phone swipes to each next space on home, and takes the spaces sheet back to the first', () => {
  assert.deepEqual(D.phoneTour(4), [
    { to: 1, by: 'swipe' }, { to: 2, by: 'swipe' }, { to: 3, by: 'swipe' }, { to: 0, by: 'sheet' },
  ]);
});

test('the phone tour from a later space wraps round through the sheet', () => {
  assert.deepEqual(D.phoneTour(3, 1), [{ to: 2, by: 'swipe' }, { to: 0, by: 'sheet' }, { to: 1, by: 'swipe' }]);
});

test('the phone has no tour with one space or none', () => {
  assert.deepEqual(D.phoneTour(1), []);
  assert.deepEqual(D.phoneTour(0), []);
});

test('the phone scrolls a link below the fold into the middle of its page', () => {
  const page = rect(0, 0, 300, 500);
  const link = rect(20, 700, 80, 16);
  assert.equal(D.phoneScrollTop(link, page, 0, 2000, 70, 90), D.revealTop(link, page, 0, 70));
});

test('the phone scrolls at least a little with the link in view, so that the bar hides', () => {
  const page = rect(0, 0, 300, 500);
  assert.equal(D.phoneScrollTop(rect(20, 200, 80, 16), page, 0, 2000, 70, 90), 90);
});

test('the phone never scrolls past the end of its page', () => {
  const page = rect(0, 0, 300, 500);
  assert.equal(D.phoneScrollTop(rect(20, 200, 80, 16), page, 0, 40, 70, 90), 40);
  assert.equal(D.phoneScrollTop(rect(20, 900, 80, 16), page, 0, 300, 70, 90), 300);
});

test('a phone is told from a tablet by userAgentData where the browser has it', () => {
  assert.equal(D.mobileFrom(true, 'Mozilla/5.0 (Linux; Android 15; K)'), true);
  assert.equal(D.mobileFrom(false, 'Mozilla/5.0 (Linux; Android 15; K) Mobile Safari/537.36'), false);
});

test('without userAgentData, an Android phone says Mobile in its user agent and a tablet does not', () => {
  const ua = (s) => `Mozilla/5.0 (Linux; Android 15; ${s}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0`;
  assert.equal(D.mobileFrom(undefined, `${ua('Pixel 9')} Mobile Safari/537.36`), true);
  assert.equal(D.mobileFrom(undefined, `${ua('SM-X710')} Safari/537.36`), false);
  assert.equal(D.mobileFrom(undefined, 'Mozilla/5.0 (Android 15; Mobile; rv:140.0) Gecko/140.0 Firefox/140.0'), true);
  assert.equal(D.mobileFrom(undefined, 'Mozilla/5.0 (Android 15; Tablet; rv:140.0) Gecko/140.0 Firefox/140.0'), false);
  assert.equal(D.mobileFrom(undefined, undefined), false);
});
