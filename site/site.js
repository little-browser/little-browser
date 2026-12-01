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

  // Product mock: space colours and the Peek "grow" demo.
  const mock = document.querySelector('.mock');
  if (mock) {
    const spaces = [...mock.querySelectorAll('.m-spaces button')];
    const setSpace = (b) => {
      mock.style.setProperty('--ws-hue', b.dataset.h);
      mock.querySelector('.m-ws-icon').textContent = b.textContent.trim();
      mock.querySelector('.m-ws-label').textContent = b.title;
      for (const s of spaces) s.setAttribute('aria-pressed', String(s === b));
    };
    spaces.forEach((b) => b.addEventListener('click', () => setSpace(b)));

    // Grow the card from the link in the article, wherever the text wrapped it. The card and the
    // dot are placed in the whole mock (the window), which the Peek covers.
    const link = mock.querySelector('[data-peek-link]');
    const card = mock.querySelector('.m-card');
    const aim = () => {
      if (!link || !card) return;
      const p = mock.getBoundingClientRect();
      const l = link.getBoundingClientRect();
      const x = l.left + l.width / 2 - p.left;
      const y = l.top + l.height / 2 - p.top;
      mock.style.setProperty('--peek-x', `${x}px`);
      mock.style.setProperty('--peek-y', `${y}px`);
      mock.style.setProperty('--peek-origin', `${x - card.offsetLeft}px ${y - card.offsetTop}px`);
    };

    const peek = () => {
      aim();
      mock.classList.remove('peeking');
      void mock.offsetWidth; // restart the animation
      mock.classList.add('peeking');
    };
    for (const el of document.querySelectorAll('[data-peek]')) {
      el.addEventListener('click', (e) => {
        e.preventDefault();
        const r = mock.getBoundingClientRect();
        if (r.top < 0 || r.bottom > innerHeight) {
          mock.scrollIntoView({ behavior: 'smooth', block: 'center' });
          setTimeout(peek, 450); // let the scroll land before the card grows
        } else peek();
      });
    }
    const io = new IntersectionObserver((entries) => {
      if (entries.some((x) => x.isIntersecting)) { setTimeout(peek, 700); io.disconnect(); }
    }, { threshold: 0.5 });
    io.observe(mock);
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

    // Best guess at the OS and, on a computer, the chip (downloads.js' archFromBrowser). iPadOS
    // reports itself as a Mac with touch; a Chromebook's browser, as Linux on X11 with CrOS.
    const detect = async () => {
      const ua = navigator.userAgent;
      const uad = navigator.userAgentData;
      const p = (uad && uad.platform) || navigator.platform || '';
      let os = null;
      if (/iPhone|iPad|iPod/.test(ua) || (/Mac/i.test(p) && navigator.maxTouchPoints > 1)) os = 'ios';
      else if (/Android/i.test(ua)) os = 'android';
      else if (/Mac/i.test(p)) os = 'macos';
      else if (/Win/i.test(p)) os = 'windows';
      else if (/CrOS/.test(ua) || /Chrome ?OS/i.test(p)) os = 'chromeos';
      else if (/Linux|X11/i.test(p)) os = 'linux';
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
