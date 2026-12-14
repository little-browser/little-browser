// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// littlebrowser.app: theme switch, product-mock demo, downloads, colour-swatch copy. No tracking, no cookies.

(() => {
  const root = document.documentElement;
  const store = {
    get: (k) => { try { return localStorage.getItem(k); } catch { return null; } },
    set: (k, v) => { try { v == null ? localStorage.removeItem(k) : localStorage.setItem(k, v); } catch {} },
  };

  // Language: the page's own translations (window.LB_STRINGS, written into each translated page),
  // and the /<lang> prefix of its address, for links this script makes.
  const t = (s, ...args) => {
    let r = (window.LB_STRINGS && window.LB_STRINGS[s]) || s;
    args.forEach((v, i) => { r = r.split(`{${i}}`).join(v); });
    return r;
  };
  const base = (location.pathname.match(/^\/(?:es|fr|de|pt-br|ja|zh|ru|uk|be|el|vi|hi)(?=\/|$)/) || [''])[0];
  // Choosing a language is remembered, so the first-visit guess (head script) doesn't override it.
  document.addEventListener('click', (e) => {
    const a = e.target.closest('.lang a[data-lang]');
    if (a) store.set('lb-lang', a.dataset.lang);
  });
  document.addEventListener('click', (e) => {
    const d = document.querySelector('.lang[open]');
    if (d && !d.contains(e.target)) d.removeAttribute('open');
  });
  document.addEventListener('keydown', (e) => {
    const d = document.querySelector('.lang[open]');
    if (d && e.key === 'Escape') { d.removeAttribute('open'); d.querySelector('summary').focus(); }
  });

  // Theme: auto (system) / light / dark.
  const applyTheme = (t) => {
    if (t === 'light' || t === 'dark') root.dataset.theme = t;
    else delete root.dataset.theme;
    for (const b of document.querySelectorAll('.theme button')) b.setAttribute('aria-pressed', String(b.dataset.t === (t || 'auto')));
  };
  applyTheme(store.get('lb-theme'));
  document.addEventListener('click', (e) => {
    const b = e.target.closest('.theme button');
    if (!b) return;
    const t = b.dataset.t === 'auto' ? null : b.dataset.t;
    store.set('lb-theme', t);
    applyTheme(t);
  });

  // The demos' players, by demo.js' DEMOS name: start() plays one now, stop() ends it. The
  // switcher below picks which demo shows.
  const players = {};

  // Product mock: spaces, each with its own colour, tabs and page, and the demo.
  const mock = document.querySelector('.mock');
  if (mock) {
    const spaces = [...mock.querySelectorAll('.m-spaces button')];
    for (const b of spaces) b.style.setProperty('--h', b.dataset.h);
    // The first space's open tab is the article (.m-page); another's is a plain page (.m-blank)
    // with its open tab's title. Without .m-blank (a page cached from before it), only the
    // colour and the name change.
    const blank = mock.querySelector('.m-blank');
    const article = mock.querySelector('.m-page');
    const setSpace = (b) => {
      const i = spaces.indexOf(b);
      mock.style.setProperty('--ws-hue', b.dataset.h);
      mock.querySelector('.m-ws-icon').textContent = b.textContent.trim();
      mock.querySelector('.m-ws-label').textContent = b.title;
      for (const s of spaces) s.setAttribute('aria-pressed', String(s === b));
      if (!blank) return;
      for (const list of mock.querySelectorAll('.m-tabs[data-space]')) list.hidden = list.dataset.space !== String(i);
      const open = mock.querySelector(`.m-tabs[data-space="${i}"] .m-tab.on`);
      if (open) {
        mock.querySelector('.m-url').textContent = open.dataset.url;
        blank.querySelector('.m-title').textContent = open.textContent.trim();
      }
      article.hidden = i !== 0;
      blank.hidden = i === 0;
    };
    spaces.forEach((b) => b.addEventListener('click', () => setSpace(b)));

    // The demo: click through the other spaces and back to the first, Shift+click the link and
    // close the Peek with the sidebar shown, hide the sidebar with its toggle, do the same again,
    // then show the sidebar with its keys. A pointer does the clicks. The card and the dot are placed in the whole mock (the window), which the Peek
    // covers; the card grows from the link, wherever the text wrapped it. demo.js holds its rules.
    // Without it or one of these elements (a page cached from before them), the mock stays still.
    const L = window.LBDemo;
    const link = mock.querySelector('[data-peek-link]');
    const card = mock.querySelector('.m-card');
    const main = mock.querySelector('.m-main');
    const page = mock.querySelector('.m-page');
    const pointer = mock.querySelector('.m-cursor');
    const toggle = mock.querySelector('.m-toggle');
    const close = mock.querySelector('.m-close');
    if (L && link && card && main && page && pointer && toggle && close) {
      // An element's middle in the mock's coordinates: for a link the text wraps, its longest line's.
      const at = (el) => {
        const p = mock.getBoundingClientRect();
        const r = L.aimRect(el.getClientRects()) || el.getBoundingClientRect();
        return [r.left + r.width / 2 - p.left - mock.clientLeft, r.top + r.height / 2 - p.top - mock.clientTop];
      };
      const aim = () => {
        mock.style.setProperty('--m-page-left', `${main.offsetLeft}px`);
        const [x, y] = at(link);
        mock.style.setProperty('--peek-x', `${x}px`);
        mock.style.setProperty('--peek-y', `${y}px`);
        mock.style.setProperty('--peek-origin', `${x - card.offsetLeft}px ${y - card.offsetTop}px`);
      };

      // A newer run (the replay button) or the visitor taking over stops the one playing: its
      // next wait rejects with L.STOPPED. later: a run waiting to start.
      const runs = L.runs(setTimeout);
      const wait = runs.wait;
      let later = 0;
      const playIn = (ms) => {
        clearTimeout(later);
        later = setTimeout(() => play(), ms);
      };
      // The sidebar's column has slid to its new width (or it can't: reduced motion, a page not
      // drawn), so the link is where it will stay.
      const slid = (id) => new Promise((done) => {
        const end = (e) => { if (e.target === mock && e.propertyName === 'grid-template-columns') finish(); };
        const finish = () => { mock.removeEventListener('transitionend', end); clearTimeout(t); done(); };
        const t = setTimeout(finish, 1200);
        mock.addEventListener('transitionend', end);
      }).then(() => wait(id, 250));
      const sliding = () => Boolean(mock.getAnimations) &&
        mock.getAnimations().some((a) => a.transitionProperty === 'grid-template-columns');
      // On a narrow screen the link can be below the page's fold: the page scrolls to it first,
      // with room below it for the pointer's Shift key.
      const reveal = async (id) => {
        const top = L.revealTop(link.getBoundingClientRect(), page.getBoundingClientRect(), page.scrollTop, 48);
        if (top === null) return;
        page.scrollTo({ top, behavior: 'smooth' });
        await wait(id, 700);
      };
      const point = ([x, y]) => { pointer.style.transform = `translate(${x}px, ${y}px)`; };
      const press = async (id) => {
        pointer.classList.add('press');
        await wait(id, 150);
        pointer.classList.remove('press');
      };
      const peekAndClose = async (id) => {
        await reveal(id);
        aim();
        point(at(link));
        await wait(id, 900);
        pointer.classList.add('shift');
        await wait(id, 350);
        await press(id);
        aim();
        mock.classList.add('peek-click');
        await wait(id, 120);
        mock.classList.add('peek-open');
        pointer.classList.remove('shift');
        await wait(id, 1900);
        point(at(close));
        await wait(id, 900);
        await press(id);
        mock.classList.remove('peek-open', 'peek-click');
        mock.classList.add('peek-shut');
        await wait(id, 320);
        mock.classList.remove('peek-shut');
      };
      const reset = () => {
        mock.classList.remove('peek-open', 'peek-click', 'peek-shut', 'side-hidden', 'keys-on');
        pointer.classList.remove('on', 'press', 'shift');
      };
      const play = async () => {
        clearTimeout(later);
        const id = runs.start();
        reset();
        // It starts in the first space, where the Peek's link is.
        setSpace(spaces[0]);
        // The pointer comes in from the page's lower right.
        const m = mock.getBoundingClientRect();
        pointer.style.transition = 'none';
        point([m.width * 0.82, m.height * 0.86]);
        void pointer.offsetWidth;
        pointer.style.transition = '';
        try {
          // Replayed while the sidebar slides back: the link moves until the column has its width.
          if (sliding()) await slid(id);
          await wait(id, 50);
          pointer.classList.add('on');
          if (blank && L.tour) {
            for (const i of L.tour(spaces.length)) {
              point(at(spaces[i]));
              await wait(id, 800);
              await press(id);
              setSpace(spaces[i]);
              await wait(id, 900);
            }
          }
          await peekAndClose(id);
          await wait(id, 500);
          point(at(toggle));
          await wait(id, 900);
          await press(id);
          mock.classList.add('side-hidden');
          await slid(id);
          await peekAndClose(id);
          await wait(id, 700);
          pointer.classList.remove('on');
          mock.classList.add('keys-on');
          await wait(id, 800);
          mock.classList.remove('side-hidden');
          await wait(id, 1200);
          mock.classList.remove('keys-on');
          // The page back at its top, as it started.
          page.scrollTo({ top: 0, behavior: 'smooth' });
        } catch (e) {
          // Stopped: a newer run, or the visitor, took over.
          if (e !== L.STOPPED) throw e;
        }
      };
      // The visitor takes over the window, with a click in it or focus on a space button: the demo
      // stops, so it neither plays on under them nor hides what they reach for.
      const stop = () => {
        clearTimeout(later);
        runs.stop();
        reset();
      };
      mock.addEventListener('focusin', stop);
      mock.addEventListener('click', (e) => { if (!e.target.closest('[data-peek]')) stop(); });
      // Its own replay buttons: the page has a demo per platform.
      for (const el of (mock.closest('.demo') || document).querySelectorAll('[data-peek]')) {
        el.addEventListener('click', (e) => {
          e.preventDefault();
          // The whole window in view, below the sticky header.
          const nav = document.querySelector('.nav');
          const by = L.scrollToShow(mock.getBoundingClientRect(), nav ? nav.getBoundingClientRect().bottom : 0, innerHeight);
          if (by === null) play();
          else {
            scrollBy({ top: by, behavior: 'smooth' });
            playIn(450); // let the scroll land before the demo starts
          }
        });
      }
      // A window resized while a Peek is open (a phone turned): the card stays over the page.
      if (window.ResizeObserver) {
        new ResizeObserver(() => { if (mock.matches('.peek-open, .peek-shut')) aim(); }).observe(main);
      }
      // It plays once on its own when it comes into view, unless the visitor is in it already.
      const io = new IntersectionObserver((entries) => {
        if (!entries.some((x) => x.isIntersecting)) return;
        io.disconnect();
        if (!mock.contains(document.activeElement)) playIn(700);
      }, { threshold: 0.5 });
      io.observe(mock);
      players.macos = { start: () => { io.disconnect(); play(); }, stop };
    }
  }

  // The Android phone (docs/ux.md §10): the bar's space button opens the spaces sheet, its tab
  // count home, a card on home shows its tab, and scrolling the page hides the bar. Its demo
  // follows the Mac's: through the spaces on home (a swipe to the next, the spaces sheet back to
  // the first), to the open tab, a scroll that hides the bar, a long-press on the link and Preview
  // page, the Peek dragged away, and back up, the bar with it. A finger does the touches.
  const phone = document.querySelector('.phone');
  const P = window.LBDemo;
  if (phone && P && P.phoneTour) {
    const q = (sel) => phone.querySelector(sel);
    const screen = q('.p-screen');
    const page = q('.p-page');
    const blank = q('.p-blank');
    const link = q('[data-peek-link]');
    const finger = q('.p-touch');
    const spaceBtn = q('.p-space');
    const count = q('.p-count');
    const spaces = [...phone.querySelectorAll('.p-spaces button')];
    const homePages = [...phone.querySelectorAll('.p-hpage')];
    let shown = 0;
    for (const b of spaces) b.style.setProperty('--h', b.dataset.h);
    // A space's open tab (its .on card) shown, or a card picked on its page of home.
    const showTab = (card) => {
      const i = homePages.indexOf(card.closest('.p-hpage'));
      for (const c of homePages[i].querySelectorAll('.p-card')) c.classList.toggle('on', c === card);
      const first = i === 0 && card === homePages[0].querySelector('.p-card');
      page.hidden = !first;
      blank.hidden = first;
      blank.querySelector('.m-title').textContent = card.textContent.trim();
      q('.p-url').textContent = card.dataset.url || '';
    };
    // Space i, its colour and icon on the bar, its page of home in view and its open tab behind.
    const setSpace = (i) => {
      shown = i;
      const b = spaces[i];
      phone.style.setProperty('--ws-hue', b.dataset.h);
      phone.style.setProperty('--p-space', String(i));
      q('.p-disc').textContent = b.textContent.trim();
      for (const s of spaces) s.setAttribute('aria-pressed', String(s === b));
      q('.p-count span').textContent = String(homePages[i].querySelectorAll('.p-row, .p-card').length);
      showTab(homePages[i].querySelector('.p-card.on') || homePages[i].querySelector('.p-card'));
    };
    const SHEETS = ['spaces-open', 'menu-open', 'peek-open', 'peek-drag', 'menu-pick'];
    const closeSheets = () => phone.classList.remove(...SHEETS);
    // Scrolling the page down hides the bar, up brings it back, as reading does.
    let lastTop = 0;
    page.addEventListener('scroll', () => {
      const top = page.scrollTop;
      if (Math.abs(top - lastTop) < 4) return;
      phone.classList.toggle('bar-hidden', top > lastTop && top > 8);
      lastTop = top;
    }, { passive: true });

    // The visitor's taps.
    spaceBtn.addEventListener('click', () => {
      phone.classList.toggle('spaces-open');
    });
    spaces.forEach((b, i) => b.addEventListener('click', () => { setSpace(i); closeSheets(); }));
    count.addEventListener('click', () => phone.classList.toggle('home'));
    for (const card of phone.querySelectorAll('.p-card')) {
      card.addEventListener('click', () => { showTab(card); phone.classList.remove('home'); });
    }
    q('.p-scrim').addEventListener('click', closeSheets);

    // The demo. An element's middle in the screen's coordinates: for a wrapped link, its longest line's.
    const at = (el, fx = 0.5, fy = 0.5) => {
      const s = screen.getBoundingClientRect();
      const r = P.aimRect(el.getClientRects()) || el.getBoundingClientRect();
      return [r.left + r.width * fx - s.left, r.top + r.height * fy - s.top];
    };
    const runs = P.runs(setTimeout);
    const wait = runs.wait;
    let later = 0;
    const playIn = (ms) => {
      clearTimeout(later);
      later = setTimeout(() => play(), ms);
    };
    const point = ([x, y]) => { finger.style.transform = `translate(${x}px, ${y}px)`; };
    const tap = async (id) => {
      finger.classList.add('press');
      await wait(id, 160);
      finger.classList.remove('press');
    };
    // A drag from one point to another: the finger down, along, and up.
    const drag = async (id, from, to, during) => {
      point(from);
      await wait(id, 650);
      finger.classList.add('press', 'drag');
      await wait(id, 120);
      point(to);
      during();
      await wait(id, 620);
      finger.classList.remove('press', 'drag');
    };
    const reset = () => {
      phone.classList.remove('home', 'bar-hidden', ...SHEETS);
      finger.classList.remove('on', 'press', 'drag', 'hold');
    };
    const play = async () => {
      clearTimeout(later);
      const id = runs.start();
      reset();
      setSpace(0);
      page.scrollTop = 0;
      lastTop = 0;
      const s = screen.getBoundingClientRect();
      finger.style.transition = 'none';
      point([s.width * 0.7, s.height * 0.78]);
      void finger.offsetWidth;
      finger.style.transition = '';
      try {
        await wait(id, 50);
        finger.classList.add('on');
        // Home, from the tab count.
        point(at(count));
        await wait(id, 850);
        await tap(id);
        phone.classList.add('home');
        await wait(id, 900);
        for (const step of P.phoneTour(spaces.length)) {
          if (step.by === 'swipe') {
            await drag(id, [s.width * 0.78, s.height * 0.42], [s.width * 0.22, s.height * 0.42], () => setSpace(step.to));
          } else {
            point(at(spaceBtn));
            await wait(id, 800);
            await tap(id);
            phone.classList.add('spaces-open');
            await wait(id, 700);
            point(at(spaces[step.to], 0.3));
            await wait(id, 750);
            await tap(id);
            setSpace(step.to);
            closeSheets();
          }
          await wait(id, 800);
        }
        // Its open tab, from its card.
        point(at(homePages[0].querySelector('.p-card.on')));
        await wait(id, 850);
        await tap(id);
        phone.classList.remove('home');
        await wait(id, 900);
        // Reading on: the page scrolls to the link and the bar hides.
        const top = P.phoneScrollTop(link.getBoundingClientRect(), page.getBoundingClientRect(), page.scrollTop,
          page.scrollHeight - page.clientHeight, 70, 90);
        await drag(id, [s.width * 0.55, s.height * 0.72], [s.width * 0.55, s.height * 0.4],
          () => page.scrollTo({ top, behavior: 'smooth' }));
        await wait(id, 500);
        // The link, held: its menu, and Preview page.
        point(at(link));
        await wait(id, 900);
        finger.classList.add('press', 'hold');
        await wait(id, 650);
        finger.classList.remove('press', 'hold');
        phone.classList.add('menu-open');
        await wait(id, 900);
        point(at(q('.p-preview'), 0.35));
        await wait(id, 800);
        phone.classList.add('menu-pick');
        await tap(id);
        await wait(id, 120);
        phone.classList.remove('menu-open', 'menu-pick');
        phone.classList.add('peek-open');
        await wait(id, 2200);
        // The Peek dragged down by its header, and gone.
        const head = at(q('.p-peek-head'));
        await drag(id, head, [head[0], head[1] + s.height * 0.3], () => phone.classList.add('peek-drag'));
        phone.classList.remove('peek-open', 'peek-drag');
        await wait(id, 700);
        // Back up: the bar comes back with it.
        await drag(id, [s.width * 0.55, s.height * 0.35], [s.width * 0.55, s.height * 0.7],
          () => page.scrollTo({ top: 0, behavior: 'smooth' }));
        await wait(id, 400);
        finger.classList.remove('on');
      } catch (e) {
        if (e !== P.STOPPED) throw e;
      }
    };
    // The visitor takes over with a tap or focus in the phone, as on the Mac's window.
    const stop = () => {
      clearTimeout(later);
      runs.stop();
      finger.classList.remove('on', 'press', 'drag', 'hold');
    };
    phone.addEventListener('focusin', stop);
    phone.addEventListener('click', (e) => { if (!e.target.closest('[data-peek]')) stop(); });
    for (const el of (phone.closest('.demo') || document).querySelectorAll('[data-peek]')) {
      el.addEventListener('click', (e) => {
        e.preventDefault();
        const nav = document.querySelector('.nav');
        const by = P.scrollToShow(phone.getBoundingClientRect(), nav ? nav.getBoundingClientRect().bottom : 0, innerHeight);
        if (by === null) play();
        else {
          scrollBy({ top: by, behavior: 'smooth' });
          playIn(450);
        }
      });
    }
    setSpace(0);
    const io = new IntersectionObserver((entries) => {
      if (!entries.some((x) => x.isIntersecting)) return;
      io.disconnect();
      if (!phone.contains(document.activeElement)) playIn(700);
    }, { threshold: 0.5 });
    io.observe(phone);
    players.android = { start: () => { io.disconnect(); play(); }, stop };
  }

  // The switcher: the visitor's platform's demo first (demo.js' demoFor), the others a tap away.
  // Without scripts, or a page cached from before it, the Mac's demo shows alone.
  const pick = document.querySelector('.demo-pick');
  const LD = window.LBDownloads;
  if (pick && P && P.demoFor && LD && LD.osFrom) {
    const demos = [...document.querySelectorAll('.demo[data-demo]')];
    const buttons = [...pick.querySelectorAll('[data-demo-pick]')];
    const show = (name, start) => {
      for (const d of demos) {
        const on = d.dataset.demo === name;
        if (!on && !d.hidden && players[d.dataset.demo]) players[d.dataset.demo].stop();
        d.hidden = !on;
      }
      for (const b of buttons) b.setAttribute('aria-pressed', String(b.dataset.demoPick === name));
      if (start && players[name]) players[name].start();
    };
    const uad = navigator.userAgentData;
    const os = LD.osFrom(navigator.userAgent, (uad && uad.platform) || navigator.platform, navigator.maxTouchPoints);
    const mobile = uad && typeof uad.mobile === 'boolean' ? uad.mobile : /Mobile/.test(navigator.userAgent);
    show(P.demoFor(os, mobile), false);
    pick.hidden = false;
    for (const b of buttons) b.addEventListener('click', () => show(b.dataset.demoPick, true));
  }

  // Downloads: a button for this visitor's system (home page and /downloads), and the list of
  // every release (/downloads). The list is releases.json on downloads.littlebrowser.app, written
  // by the release pipeline:
  //   { "releases": [ { "version": "157.0.8103.78-1", "date": "2026-11-20", "channel": "beta",
  //       "chromium": "157.0.8103.78", "notes": [ "Peek opens faster." ], "files": [ { "platform": "macos", "arch": "arm64",
  //       "url": "https://downloads.littlebrowser.app/...dmg", "size": 123, "sha256": "..." } ] } ] }
  // A file may also have a "format" (a platform with several kinds of file). Each platform's builds
  // are published on their own, so a release can lack one for a while; downloads.js works out each
  // build's current file and which one to offer. Next to it, stats.json (desktop/scripts/download_stats.py) counts each file's
  // completed downloads and the browser's updates to it, keyed by the file's path:
  //   { "counted_through": "2026-11-20", "downloads": { "<version>/<file>": 12 }, "updates": { ... } }
  // Nothing here is sent anywhere: the system is guessed locally from the browser.
  const primary = document.querySelector('[data-dl-primary]');
  const meta = document.querySelector('[data-dl-meta]');
  const list = document.querySelector('[data-releases-list]');
  const notesList = document.querySelector('[data-release-notes]');
  // downloads.js works it out. Without it (a page cached from before it existed, or blocked) the
  // page keeps its static links to the list of releases.
  const D = window.LBDownloads;
  if ((primary || list || notesList) && D) {
    const RELEASES = 'https://downloads.littlebrowser.app/releases.json';
    const STATS = 'https://downloads.littlebrowser.app/stats.json';
    const DOWNLOAD_ORIGIN = 'https://downloads.littlebrowser.app';
    const PLATFORMS = {
      macos: 'macOS', windows: 'Windows', linux: 'Linux', ios: t('iPhone and iPad'), android: 'Android', chromeos: 'ChromeOS',
    };
    // Chip names as people on each platform know them.
    const ARCHES = { macos: { arm64: t('Apple silicon'), x64: 'Intel' }, other: { arm64: 'ARM64', x64: 'x64' } };
    // The chip to offer when the browser doesn't say: Safari and Firefox on a Mac don't, and most
    // Macs sold since 2021 are Apple silicon.
    const USUAL_ARCH = { macos: 'arm64', windows: 'x64', linux: 'x64', android: 'arm64', chromeos: 'arm64' };
    // Store pages for the platforms that ship through a store. An entry here takes over the
    // button on that platform, and on a system that runs its builds (a Chromebook, Android's);
    // none is listed yet.
    const STORE_PAGES = {
      // ios: { url: 'https://apps.apple.com/app/...', label: 'Download on the App Store' },
      // android: { url: 'https://play.google.com/store/apps/details?id=...', label: 'Get it on Google Play' },
    };
    const store = (os) => STORE_PAGES[D.buildPlatform(os)];

    // Best guess at the OS (downloads.js' osFrom) and, on a computer, the chip (archFromBrowser).
    const detect = async () => {
      const ua = navigator.userAgent;
      const uad = navigator.userAgentData;
      const os = D.osFrom(ua, (uad && uad.platform) || navigator.platform, navigator.maxTouchPoints);
      let hints = null;
      if (['macos', 'windows', 'linux', 'chromeos'].includes(os) && uad && uad.getHighEntropyValues) {
        try { hints = await uad.getHighEntropyValues(['architecture', 'bitness']); } catch {}
      }
      return { os, arch: D.archFromBrowser(os, hints, Boolean(uad), ua) };
    };

    // Only ever link to our own download host (local previews may point at a file next to the page).
    const local = ['localhost', '127.0.0.1'].includes(location.hostname);
    const safeUrl = (u) => {
      try {
        const url = new URL(u, location.href);
        return url.origin === DOWNLOAD_ORIGIN || (local && url.origin === location.origin) ? url.href : null;
      } catch { return null; }
    };
    const size = (b) => (b > 0 ? `${Math.round(b / 1048576)} MB` : '');
    const archName = (f) => (f.arch ? (ARCHES[f.platform] || ARCHES.other)[f.arch] || f.arch : '');
    // "Apple silicon", "x64, .deb": what tells a platform's builds apart.
    const buildName = (f) => [archName(f), f.format].filter(Boolean).join(', ');
    // "macOS (Apple silicon)": a build, or just the platform.
    const label = (f) => `${PLATFORMS[f.platform] || f.platform}${buildName(f) ? ` (${buildName(f)})` : ''}`;
    const el = (tag, props = {}, ...kids) => {
      const n = Object.assign(document.createElement(tag), props);
      for (const k of kids) n.append(k);
      return n;
    };
    // "beta" -> "Beta": the release's channel, as written by the release pipeline.
    const channel = (r) => t(r && r.channel ? r.channel[0].toUpperCase() + r.channel.slice(1) : 'Beta');
    const svg = (cls, d) => {
      const n = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      n.setAttribute('viewBox', '0 0 16 16');
      n.setAttribute('class', cls);
      n.setAttribute('aria-hidden', 'true');
      const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
      path.setAttribute('d', d);
      path.setAttribute('fill', 'none');
      path.setAttribute('stroke', 'currentColor');
      path.setAttribute('stroke-width', '1.5');
      path.setAttribute('stroke-linecap', 'round');
      path.setAttribute('stroke-linejoin', 'round');
      n.append(path);
      return n;
    };
    // The full SHA-256, and a button that copies it.
    const shaRow = (sha) => {
      const button = el('button', { type: 'button', className: 'copy', title: t('Copy SHA-256') },
        svg('icon', 'M5.5 5.5V3.5a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-2M3.5 5.5h6a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-6a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1z'),
        svg('done', 'M3.5 8.5l3 3 6-7'));
      const code = el('code', { className: 'sha' }, sha);
      button.setAttribute('aria-label', t('Copy SHA-256'));
      button.addEventListener('click', async () => {
        let copied = false;
        try { await navigator.clipboard.writeText(sha); copied = true; } catch {}
        // Where the Clipboard API is refused, select the checksum: copy it the old way, and if
        // that fails too it stays selected for ⌘C.
        const range = document.createRange();
        range.selectNodeContents(code);
        const sel = getSelection();
        sel.removeAllRanges();
        sel.addRange(range);
        if (!copied) {
          try { copied = document.execCommand('copy'); } catch {}
        }
        if (!copied) return;
        sel.removeAllRanges();
        button.classList.add('copied');
        button.title = t('Copied');
        setTimeout(() => { button.classList.remove('copied'); button.title = t('Copy SHA-256'); }, 1500);
      });
      return el('div', { className: 'sha-row' }, 'SHA-256 ', code, button);
    };

    // A JSON file from the download host, or a sample file next to the page in a local preview
    // (?releases=… or ?stats=…). null if it can't be read.
    const fetchJson = async (src, param) => {
      const override = new URLSearchParams(location.search).get(param);
      if (local && override) src = override;
      try {
        const r = await fetch(src, { cache: 'no-cache' });
        return r.ok ? await r.json() : null;
      } catch { return null; }
    };
    const load = async () => {
      const j = await fetchJson(RELEASES, 'releases');
      return j && Array.isArray(j.releases) ? j.releases : [];
    };
    // "1,234 downloads · 56 updates" for a file, or '' before anything is counted.
    const counts = (stats, f) => {
      if (!stats) return '';
      let key;
      try { key = new URL(f.url, location.href).pathname.replace(/^\//, ''); } catch { return ''; }
      const n = (table) => {
        const v = stats[table] && stats[table][key];
        return Number.isInteger(v) && v > 0 ? v : 0;
      };
      const plural = (v, one, many) => t(v === 1 ? one : many, v.toLocaleString(document.documentElement.lang || 'en'));
      const downloads = n('downloads');
      const updates = n('updates');
      return [plural(downloads, '{0} download', '{0} downloads'), updates ? plural(updates, '{0} update', '{0} updates') : ''].filter(Boolean).join(' · ');
    };

    const releaseId = (r) => `v${r.version}`;

    // A dim line for each build a release doesn't have yet.
    const missing = (builds, r) => D.missingBuilds(builds, r).map((b) =>
      el('div', { className: 'missing dim' }, t('Not available for {0} yet.', label(b.file))));

    (async () => {
      const [{ os, arch }, releases, stats] = await Promise.all([
        detect(), load(), list ? fetchJson(STATS, 'stats') : null,
      ]);
      const rows = D.releaseRows(releases, (f) => safeUrl(f.url));
      const builds = D.currentBuilds(rows);

      // Platform cards: each build's current version, with its download, and which card is yours.
      for (const card of document.querySelectorAll('[data-platform]')) {
        const id = card.dataset.platform;
        const status = card.querySelector('[data-platform-status]');
        const mine = D.platformBuilds(builds, id, USUAL_ARCH[id]);
        if (STORE_PAGES[id]) status.replaceChildren(el('a', { href: STORE_PAGES[id].url }, STORE_PAGES[id].label));
        else if (mine.length) {
          status.textContent = channel(mine[0].release);
          const ul = el('ul', { className: 'builds' });
          for (const b of mine) {
            const a = el('a', { href: safeUrl(b.file.url), title: t('Download for {0}', label(b.file)) },
              buildName(b.file) || t('Download'));
            ul.append(el('li', {}, a, ' ', el('span', { className: 'dim' }, b.release.version)));
          }
          card.insertBefore(ul, status);
        }
        // A Chromebook's card is Android's: it runs the Android app.
        if (id === D.buildPlatform(os)) card.classList.add('yours');
      }

      // Releases table.
      if (list && rows.length) {
        document.querySelector('[data-releases-empty]').hidden = true;
        list.hidden = false;
        const tbody = list.querySelector('tbody');
        rows.forEach((r, i) => {
          const files = el('td');
          for (const f of r.files) {
            const a = el('a', { href: safeUrl(f.url), className: 'file' }, label(f));
            if (f.size) a.append(el('span', { className: 'dim' }, ` · ${size(f.size)}`));
            const item = el('div', {}, a);
            const counted = counts(stats, f);
            if (counted) item.append(el('div', { className: 'counts dim' }, counted));
            if (f.sha256) item.append(shaRow(String(f.sha256)));
            files.append(item);
          }
          files.append(...missing(builds, r));
          const version = el('td', {}, el('b', {}, r.version));
          if (r.channel) version.append(el('span', { className: 'tag' }, r.channel));
          if (i === 0) version.append(el('span', { className: 'tag latest' }, t('latest')));
          // What changed lives on /releases, one anchor per version.
          version.append(el('div', { className: 'notes-link' }, el('a', { href: `${base}/releases#${releaseId(r)}` }, t("What's new"))));
          tbody.append(el('tr', {}, version, el('td', {}, r.date || ''), el('td', {}, r.chromium || ''), files));
        });
      }

      // Release notes (/releases): every release, newest first, each with its own anchor.
      if (notesList && rows.length) {
        document.querySelector('[data-releases-empty]').hidden = true;
        rows.forEach((r, i) => {
          const notes = Array.isArray(r.notes) ? r.notes.filter((n) => typeof n === 'string' && n) : [];
          const h = el('h2', {}, el('a', { href: `#${releaseId(r)}` }, t('Version {0}', r.version)));
          if (r.channel) h.append(el('span', { className: 'tag' }, r.channel));
          if (i === 0) h.append(el('span', { className: 'tag latest' }, t('latest')));
          const when = [r.date, r.chromium ? t('Chromium {0}', r.chromium) : ''].filter(Boolean).join(' · ');
          const body = notes.length
            ? el('ul', {}, ...notes.map((n) => el('li', {}, n)))
            : el('p', { className: 'none' }, t('No changes you would notice in this release.'));
          const get = el('div', { className: 'get' });
          for (const f of r.files) get.append(el('a', { href: safeUrl(f.url) }, t('Download for {0}', label(f))));
          const art = el('article', { className: 'release', id: releaseId(r) }, h, el('div', { className: 'when' }, when), body, get);
          const later = missing(builds, r);
          if (later.length) art.append(el('div', { className: 'later' }, ...later));
          notesList.append(art);
        });
        if (location.hash) {
          const t = document.getElementById(decodeURIComponent(location.hash.slice(1)));
          if (t) t.scrollIntoView();
        }
      }

      // The button: this system's store page, or the current file of its build, which can be in
      // an older release than the newest. Otherwise it goes to the full list, the link under it
      // says why, and the link itself is dropped as it would repeat the button.
      if (!primary || !meta) return;
      const all = meta.querySelector('a');
      const toAll = (why) => {
        primary.href = all.getAttribute('href');
        primary.textContent = all.textContent;
        if (why) meta.replaceChildren(why);
        else meta.hidden = true;
      };
      const o = D.offer(rows, builds, os, arch, USUAL_ARCH[os]);
      if (store(os)) {
        primary.href = store(os).url;
        primary.textContent = store(os).label;
      } else if (o.build) {
        const f = o.build.file;
        const r = o.build.release;
        primary.href = safeUrl(f.url);
        primary.textContent = t('Download for {0}', PLATFORMS[os]);
        // The chip was a guess: the other chips' builds, one click away.
        const alt = o.others.flatMap((b) => [el('a', { href: safeUrl(b.file.url) }, t('Download for {0}', label(b.file))), ' · ']);
        meta.replaceChildren(`${channel(r)} ${r.version} · ${label(f)}${f.size ? ` · ${size(f.size)}` : ''} · `, ...alt, all);
        if (o.newer) meta.append(el('br'), t("Version {0} isn't out for {1} yet.", o.newer.version, label(f)));
      } else if (o.why === 'first') {
        toAll(t('The first build is on its way.'));
      } else if (o.why === 'chip') {
        toAll(t('Not available for {0} yet.', label({ platform: os, arch })));
      } else if (o.why === 'platform') {
        toAll(t('Not available for {0} yet.', PLATFORMS[os]));
      } else {
        toAll();
      }
    })();
  }

  // Brand page: click a swatch to copy its hex value.
  for (const sw of document.querySelectorAll('.swatch')) {
    sw.addEventListener('click', async () => {
      const v = sw.querySelector('code')?.textContent.trim();
      try { await navigator.clipboard.writeText(v); } catch { return; }
      sw.classList.add('copied');
      setTimeout(() => sw.classList.remove('copied'), 1200);
    });
  }
})();
