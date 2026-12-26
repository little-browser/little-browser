// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Tests of media-check/check.js, the media check's probes and verdict, with stand-ins for the
// browser's media APIs:
// node --test chromium/scripts/test_media_check.js

'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const C = require(path.join(__dirname, 'media-check/check.js'));

// A target that takes listeners and dispatches events to them.
class Target {
  constructor() { this.listeners = {}; }
  addEventListener(type, listener) { (this.listeners[type] = this.listeners[type] || []).push(listener); }
  dispatch(type, event = {}) {
    const listeners = this.listeners[type] || [];
    this.listeners[type] = [];
    listeners.forEach((listener) => listener({ type, ...event }));
  }
}

// A MediaKeySession: generateRequest answers with a message, update with the key statuses given.
class Session extends Target {
  constructor(statuses = [[C.KEY_ID, 'usable']], { requestFails } = {}) {
    super();
    this.statuses = statuses;
    this.requestFails = requestFails;
    this.requests = [];
    this.updates = [];
    this.keyStatuses = [];
  }
  async generateRequest(type, data) {
    if (this.requestFails) throw this.requestFails;
    this.requests.push({ type, data });
    this.dispatch('message', { messageType: 'license-request', message: new ArrayBuffer(42) });
  }
  async update(licence) {
    this.updates.push(JSON.parse(new TextDecoder().decode(licence)));
    this.keyStatuses = this.statuses.map(([id, status]) => [id.buffer, status]);
    this.dispatch('keystatuseschange');
  }
}

// navigator.requestMediaKeySystemAccess for a set of key systems, each with its session; any
// other is refused as Chromium refuses one it lacks. ask.calls lists the key systems asked for.
const keySystems = (systems) => {
  const ask = async (name, configs) => {
    ask.calls.push(name);
    const system = systems[name];
    if (!system) throw Object.assign(new Error('Unsupported keySystem or supportedConfigurations.'), { name: 'NotSupportedError' });
    system.configs = configs;
    return { createMediaKeys: async () => ({ createSession: () => system.session }) };
  };
  ask.calls = [];
  return ask;
};
const widevineAsks = (ask) => ask.calls.filter((name) => name === 'com.widevine.alpha').length;

// A MediaSource that opens once attached to a video, unless told not to.
const mediaSource = ({ supported = true, opens = true, buffers = [] } = {}) => {
  class MediaSource extends Target {
    static isTypeSupported() { return supported; }
    addSourceBuffer(type) { buffers.push(type); }
  }
  const url = {
    createObjectURL(source) { if (opens) setTimeout(() => source.dispatch('sourceopen'), 0); return 'blob:check'; },
    revokeObjectURL() {},
  };
  return { MediaSource, url, buffers };
};

// Timers on a virtual clock (performance.now): none fires on its own. settle() runs a promise to
// its end, and whenever the work in flight has nothing left to do, fires the earliest pending
// timer and moves the clock to it, so a probe's wait or deadline costs no real time and the one
// that comes first wins, as in a browser. log lists every delay asked for.
const timers = () => {
  const pending = new Map();
  const log = [];
  let now = 0;
  let next = 1;
  return {
    log,
    setTimeout: (fn, ms) => { log.push(ms); pending.set(next, { fn, due: now + ms }); return next++; },
    clearTimeout: (id) => { pending.delete(id); },
    performance: { now: () => now },
    hasPending: () => pending.size > 0,
    fireNext: () => {
      const [id, timer] = [...pending.entries()].sort((a, b) => a[1].due - b[1].due || a[0] - b[0])[0];
      pending.delete(id);
      now = Math.max(now, timer.due);
      timer.fn();
    },
  };
};

// Awaits a promise made against timers(): lets the work in flight settle (two turns of the real
// event loop: the microtasks, then a macrotask such as a stand-in's setTimeout(fn, 0)), and while
// the promise is still pending, fires the next timer.
const settle = async (promise, env) => {
  let done = false;
  promise.then(() => { done = true; }, () => { done = true; });
  while (!done) {
    await new Promise((turn) => setTimeout(turn, 0));
    await new Promise((turn) => setTimeout(turn, 0));
    if (!done) {
      if (!env.hasPending()) throw new Error('the promise is pending with no timer left to fire');
      env.fireNext();
    }
  }
  return promise;
};
const run = (env, platform, onUpdate) => settle(C.run(env, platform, onUpdate), env);

// Fires every timer a run left behind and lets their work settle: what a browser does after the
// outcome is in.
const drain = async (env) => {
  while (env.hasPending()) env.fireNext();
  await new Promise((turn) => setTimeout(turn, 0));
  await new Promise((turn) => setTimeout(turn, 0));
};

// A whole browser that passes on macOS: MediaCapabilities decoding everything, both CDMs, Media
// Source Extensions, picture-in-picture and fullscreen.
const browser = (over = {}) => {
  const { MediaSource, url, buffers } = mediaSource();
  const systems = { 'org.w3.clearkey': { session: new Session() }, 'com.widevine.alpha': { session: new Session() } };
  const decoding = [];
  const env = {
    isSecureContext: true,
    location: { origin: 'http://127.0.0.1:4242' },
    navigator: {
      mediaCapabilities: { decodingInfo: async (config) => { decoding.push(config); return { supported: true, smooth: true, powerEfficient: config.video ? true : false }; } },
      requestMediaKeySystemAccess: keySystems(systems),
    },
    document: {
      pictureInPictureEnabled: true,
      fullscreenEnabled: true,
      createElement: () => ({ canPlayType: () => '' }),
    },
    MediaSource,
    URL: url,
    ...timers(),
    ...over,
  };
  return { env, systems, buffers, decoding };
};

test('every platform requires the codecs, MSE, ClearKey, PiP and fullscreen; Widevine where the CDM exists', () => {
  for (const platform of Object.keys(C.PLATFORMS)) {
    assert.ok(C.REQUIRED.every((name) => C.expectations(platform).includes(name)), platform);
  }
  assert.ok(C.expectations('mac').includes('widevine'));
  assert.ok(C.expectations('win').includes('widevine'));
  assert.ok(C.expectations('linux-x64').includes('widevine'));
  assert.ok(C.expectations('android').includes('widevine'));
  assert.ok(!C.expectations('linux-arm64').includes('widevine'));
  assert.ok(!C.expectations('android-emulator').includes('widevine'));
  assert.ok(!C.expectations('mac').includes('hevc'));
  assert.ok(!C.expectations('android').includes('hls'));
  assert.throws(() => C.expectations('ios'), /unknown platform ios; one of mac, win, linux-x64/);
});

test('the verdict fails on a required probe that failed or never ran, never on an informational one', () => {
  const all = Object.fromEntries(C.expectations('mac').map((name) => [name, { ok: true, detail: '' }]));
  assert.deepEqual(C.verdict('mac', all), { platform: 'mac', required: C.expectations('mac'), failures: [], pass: true });
  assert.deepEqual(C.verdict('mac', { ...all, widevine: { ok: false, detail: 'gone' }, hevc: { ok: false, detail: '' } }).failures, ['widevine']);
  const { widevine, ...without } = all;
  assert.deepEqual(C.verdict('mac', without).failures, ['widevine']);
  assert.equal(C.verdict('linux-arm64', without).pass, true);
  assert.equal(C.verdict('android-emulator', { ...without, widevine: { ok: false, detail: '' } }).pass, true);
});

test('base64url matches Node for every remainder, without padding', () => {
  for (const length of [0, 1, 2, 3, 4, 15, 16, 17]) {
    const bytes = Uint8Array.from({ length }, (_, i) => (i * 97 + 251) & 255);
    assert.equal(C.base64url(bytes), Buffer.from(bytes).toString('base64url'), `${length} bytes`);
  }
  assert.equal(C.base64url(Uint8Array.from([251, 255, 254])), '-__-');
});

test("the Widevine init data is a PSSH box with Widevine's system id and the key id", () => {
  const box = C.widevinePssh(C.KEY_ID);
  assert.equal(box.length, 52);
  assert.deepEqual([...box.subarray(0, 4)], [0, 0, 0, 52]);
  assert.equal(String.fromCharCode(...box.subarray(4, 8)), 'pssh');
  assert.deepEqual([...box.subarray(8, 12)], [0, 0, 0, 0], 'version 0, no flags');
  assert.equal(Buffer.from(box.subarray(12, 28)).toString('hex'), 'edef8ba979d64acea3c827dcd51d21ed');
  assert.deepEqual([...box.subarray(28, 32)], [0, 0, 0, 20], 'the data size');
  assert.deepEqual([...box.subarray(32, 36)], [0x08, 0x01, 0x12, 0x10], 'AES-CTR, then a 16-byte key id');
  assert.deepEqual(box.subarray(36), C.KEY_ID);
});

test('a browser with everything passes on macOS, probe by probe, in the report\'s order', async () => {
  const { env, systems, buffers, decoding } = browser();
  const updates = [];
  const outcome = await run(env, 'mac', (so_far) => updates.push(so_far.failures.length));
  assert.equal(outcome.pass, true, JSON.stringify(outcome.results));
  assert.deepEqual(Object.keys(outcome.results), [...C.ORDER]);
  assert.equal(updates.length, C.ORDER.length);
  assert.ok(updates[0] > 0 && updates[updates.length - 1] === 0, 'the verdict settles as the probes land');
  // MediaCapabilities was asked about each codec at 720p, as a player would.
  assert.equal(decoding.length, 6);
  assert.deepEqual(decoding[0], { type: 'media-source', video: { contentType: 'video/mp4; codecs="avc1.64001f"', width: 1280, height: 720, bitrate: 2000000, framerate: 30 } });
  assert.deepEqual(decoding[1], { type: 'media-source', audio: { contentType: 'audio/mp4; codecs="mp4a.40.2"', channels: '2', bitrate: 128000, samplerate: 48000 } });
  assert.equal(outcome.results.h264.detail, 'H.264 High 720p: supported, smooth, power-efficient');
  assert.equal(outcome.results.aac.detail, 'AAC-LC: supported, smooth');
  assert.equal(outcome.results.hevc.ok, true);
  assert.equal(outcome.results.hls.detail, 'HLS outside Media Source Extensions: not supported');
  assert.deepEqual(buffers, ['video/mp4; codecs="avc1.64001f"']);
  // ClearKey got the key id in its request and the key in its licence, as a JSON Web Key.
  const clearkey = systems['org.w3.clearkey'].session;
  assert.equal(clearkey.requests[0].type, 'keyids');
  assert.deepEqual(JSON.parse(new TextDecoder().decode(clearkey.requests[0].data)), { kids: [C.base64url(C.KEY_ID)] });
  assert.equal(clearkey.updates[0].keys[0].kty, 'oct');
  assert.equal(clearkey.updates[0].keys[0].kid, C.base64url(C.KEY_ID));
  assert.equal(clearkey.updates[0].keys[0].k.length, 22);
  assert.equal(outcome.results.clearkey.detail, "ClearKey: the licence's key is usable");
  // Widevine was asked for software-level decryption with 'cenc' init data, and its keys kept.
  const widevine = systems['com.widevine.alpha'];
  assert.equal(widevine.configs[0].videoCapabilities[0].robustness, 'SW_SECURE_DECODE');
  assert.equal(widevine.session.requests[0].type, 'cenc');
  assert.equal(widevine.session.requests[0].data.length, 52);
  assert.ok(env.lbMediaKeys, 'the MediaKeys stay on the window');
  assert.equal(outcome.results.widevine.detail, 'Widevine: MediaKeys and a license-request of 42 bytes (1 request)');
  assert.equal(outcome.results.secure.detail, 'a secure context at http://127.0.0.1:4242');
  assert.equal(outcome.results.pip.detail, 'Picture-in-Picture is available');
});

test('a codec MediaCapabilities refuses fails, and without MediaCapabilities MSE answers', async () => {
  const { env } = browser();
  env.navigator.mediaCapabilities = { decodingInfo: async (config) => ({ supported: !config.video || !config.video.contentType.includes('av01') }) };
  let outcome = await run(env, 'mac');
  assert.deepEqual(outcome.failures, ['av1']);
  assert.equal(outcome.results.av1.detail, 'AV1 Main 720p: not supported');
  assert.equal(outcome.results.h264.detail, 'H.264 High 720p: supported');
  delete env.navigator.mediaCapabilities;
  outcome = await run(env, 'mac');
  assert.equal(outcome.results.av1.ok, true);
  assert.equal(outcome.results.av1.detail, 'AV1 Main 720p: supported (no MediaCapabilities)');
  env.MediaSource.isTypeSupported = () => false;
  outcome = await run(env, 'mac');
  assert.ok(outcome.failures.includes('av1') && outcome.failures.includes('mse'));
});

test('Media Source Extensions fail when there is no MediaSource, the type is refused, the source never opens or the buffer is refused', async () => {
  let { env } = browser({ MediaSource: undefined });
  assert.equal((await run(env, 'mac')).results.mse.detail, 'no MediaSource');
  let source = mediaSource({ supported: false });
  ({ env } = browser({ MediaSource: source.MediaSource, URL: source.url }));
  assert.match((await run(env, 'mac')).results.mse.detail, /isTypeSupported\('video\/mp4; codecs="avc1.64001f"'\) is false/);
  source = mediaSource({ opens: false });
  ({ env } = browser({ MediaSource: source.MediaSource, URL: source.url }));
  assert.equal((await run(env, 'mac')).results.mse.detail, "the MediaSource didn't open within 5 s");
  source = mediaSource();
  source.MediaSource.prototype.addSourceBuffer = () => { throw Object.assign(new Error('no more'), { name: 'QuotaExceededError' }); };
  ({ env } = browser({ MediaSource: source.MediaSource, URL: source.url }));
  assert.equal((await run(env, 'mac')).results.mse.detail, 'addSourceBuffer: QuotaExceededError: no more');
});

test('ClearKey fails when the key system is refused, the request fails, no message comes or the key is not usable', async () => {
  let { env } = browser();
  env.navigator.requestMediaKeySystemAccess = keySystems({ 'com.widevine.alpha': { session: new Session() } });
  let outcome = await run(env, 'mac');
  assert.deepEqual(outcome.failures, ['clearkey']);
  assert.equal(outcome.results.clearkey.detail, 'NotSupportedError: Unsupported keySystem or supportedConfigurations.');

  ({ env } = browser());
  env.navigator.requestMediaKeySystemAccess = keySystems({
    'org.w3.clearkey': { session: new Session(undefined, { requestFails: Object.assign(new Error('bad init data'), { name: 'TypeError' }) }) },
    'com.widevine.alpha': { session: new Session() },
  });
  assert.equal((await run(env, 'mac')).results.clearkey.detail, 'TypeError: bad init data');
  await drain(env); // the licence request's waiter, whose deadline fires with nobody left to hear it

  const silent = new Session();
  silent.generateRequest = async () => {};
  ({ env } = browser());
  env.navigator.requestMediaKeySystemAccess = keySystems({ 'org.w3.clearkey': { session: silent }, 'com.widevine.alpha': { session: new Session() } });
  assert.equal((await run(env, 'mac')).results.clearkey.detail, 'no licence request within 10 s');

  ({ env } = browser());
  env.navigator.requestMediaKeySystemAccess = keySystems({
    'org.w3.clearkey': { session: new Session([[C.KEY_ID, 'output-restricted']]) },
    'com.widevine.alpha': { session: new Session() },
  });
  outcome = await run(env, 'mac');
  assert.equal(outcome.results.clearkey.detail, "ClearKey: the licence's key is output-restricted");
  ({ env } = browser());
  env.navigator.requestMediaKeySystemAccess = keySystems({
    'org.w3.clearkey': { session: new Session([[Uint8Array.from({ length: 16 }), 'usable']]) },
    'com.widevine.alpha': { session: new Session() },
  });
  assert.equal((await run(env, 'mac')).results.clearkey.detail, "ClearKey: the licence's key is missing");
});

test('where Widevine must be there it is asked for again every 5 s for two minutes, as a fresh profile is still downloading it', async () => {
  const { env, systems } = browser();
  const arrives = keySystems(systems);
  let refusals = 2;
  env.navigator.requestMediaKeySystemAccess = async (name, configs) => {
    if (name === 'com.widevine.alpha' && refusals-- > 0) {
      arrives.calls.push(name);
      throw Object.assign(new Error('not yet'), { name: 'NotSupportedError' });
    }
    return arrives(name, configs);
  };
  let outcome = await run(env, 'mac');
  assert.equal(outcome.pass, true);
  assert.equal(outcome.results.widevine.detail, 'Widevine: MediaKeys and a license-request of 42 bytes (3 requests)');
  assert.equal(widevineAsks(arrives), 3);

  const never = browser();
  const ask = keySystems({ 'org.w3.clearkey': { session: new Session() } });
  never.env.navigator.requestMediaKeySystemAccess = ask;
  outcome = await run(never.env, 'mac');
  assert.deepEqual(outcome.failures, ['widevine']);
  assert.equal(outcome.results.widevine.detail, 'NotSupportedError: Unsupported keySystem or supportedConfigurations. (25 requests over 120 s)');
  assert.equal(widevineAsks(ask), 25);
});

test('a Widevine CDM that never answers a request is given up on within the two minutes, and leaves nothing unhandled', async () => {
  const silent = new Session();
  silent.generateRequest = async () => {};
  const { env } = browser();
  const ask = keySystems({ 'org.w3.clearkey': { session: new Session() }, 'com.widevine.alpha': { session: silent } });
  env.navigator.requestMediaKeySystemAccess = ask;
  const outcome = await run(env, 'mac');
  assert.deepEqual(outcome.failures, ['widevine']);
  // Each request waits 10 s for the CDM, then 5 s before the next: nine start within the budget.
  assert.equal(outcome.results.widevine.detail, 'no licence request within 10 s (9 requests over 130 s)');
  assert.equal(widevineAsks(ask), 9);
  assert.ok(env.performance.now() <= 130000 + 2 * 10000 + 5000, `the page took ${env.performance.now()} ms`);

  const failing = new Session(undefined, { requestFails: Object.assign(new Error('bad pssh'), { name: 'TypeError' }) });
  const other = browser();
  other.env.navigator.requestMediaKeySystemAccess = keySystems({ 'org.w3.clearkey': { session: new Session() }, 'com.widevine.alpha': { session: failing } });
  assert.equal((await run(other.env, 'mac')).results.widevine.detail, 'TypeError: bad pssh (25 requests over 120 s)');
  await drain(other.env);
});

test('where Widevine is not expected it is asked for once and reported, and its absence is no failure', async () => {
  for (const platform of ['android-emulator', 'linux-arm64']) {
    const { env } = browser();
    const ask = keySystems({ 'org.w3.clearkey': { session: new Session() } });
    env.navigator.requestMediaKeySystemAccess = ask;
    const outcome = await run(env, platform);
    assert.equal(outcome.pass, true, platform);
    assert.equal(outcome.results.widevine.ok, false);
    assert.equal(outcome.results.widevine.detail, 'NotSupportedError: Unsupported keySystem or supportedConfigurations.');
    assert.equal(widevineAsks(ask), 1);
    assert.match(C.report(outcome).find((line) => line.includes('widevine')), /^info {2}widevine/);
  }
  const { env } = browser();
  const outcome = await run(env, 'android-emulator');
  assert.equal(outcome.results.widevine.detail, 'Widevine: MediaKeys and a license-request of 42 bytes');
});

test('an insecure context, no picture-in-picture or no fullscreen fail with what is missing', async () => {
  const { env } = browser({ isSecureContext: false });
  env.document.pictureInPictureEnabled = false;
  env.document.fullscreenEnabled = undefined;
  const outcome = await run(env, 'mac');
  assert.deepEqual(outcome.failures, ['secure', 'pip', 'fullscreen']);
  assert.equal(outcome.results.secure.detail, 'not a secure context at http://127.0.0.1:4242: encrypted media needs one');
  assert.equal(outcome.results.pip.detail, 'Picture-in-Picture is not available');
  assert.equal(outcome.results.fullscreen.detail, 'Fullscreen is not available');
});

test('HLS outside MSE is reported as the video element answers', async () => {
  const { env } = browser();
  env.document.createElement = () => ({ canPlayType: (type) => (type === 'application/vnd.apple.mpegurl' ? 'maybe' : '') });
  const outcome = await run(env, 'android');
  assert.equal(outcome.results.hls.detail, 'HLS outside Media Source Extensions: maybe');
  assert.equal(outcome.results.hls.ok, true);
});

test('the report marks each probe PASS, FAIL or info, lists results of others after its own, and ends with the verdict', () => {
  const results = Object.fromEntries(C.ORDER.map((name) => [name, { ok: true, detail: `${name} fine` }]));
  results.widevine = { ok: false, detail: 'gone' };
  results.hevc = { ok: false, detail: 'no hardware' };
  results.cdm_helper = { ok: true, detail: 'in the Plugin helper' };
  const outcome = { ...C.verdict('mac', results), results };
  outcome.required = [...outcome.required, 'cdm_helper'];
  const lines = C.report(outcome);
  assert.equal(lines[0], 'PASS  secure     secure fine');
  assert.equal(lines[6], 'info  hevc       no hardware');
  assert.equal(lines[10], 'FAIL  widevine   gone');
  assert.equal(lines[13], 'PASS  cdm_helper in the Plugin helper');
  assert.equal(lines[14], 'media check (mac): FAIL: widevine');
  assert.equal(lines.length, 15);
  results.widevine.ok = true;
  assert.equal(C.report({ ...C.verdict('mac', results), results }).at(-1), 'media check (mac): PASS');
});

test('the platform is guessed from the user agent, with the client hints telling Linux\'s architecture', async () => {
  const ua = (userAgent, userAgentData) => ({ userAgent, userAgentData });
  assert.equal(await C.guessPlatform(ua('Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 Chrome/159.0.0.0 Mobile Safari/537.36')), 'android');
  assert.equal(await C.guessPlatform(ua('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/159.0.0.0 Safari/537.36')), 'mac');
  assert.equal(await C.guessPlatform(ua('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/159.0.0.0 Safari/537.36')), 'win');
  const linux = 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/159.0.0.0 Safari/537.36';
  assert.equal(await C.guessPlatform(ua(linux, { getHighEntropyValues: async () => ({ architecture: 'arm' }) })), 'linux-arm64');
  assert.equal(await C.guessPlatform(ua(linux, { getHighEntropyValues: async () => ({ architecture: 'x86' }) })), 'linux-x64');
  assert.equal(await C.guessPlatform(ua(linux)), 'linux-x64');
  assert.equal(await C.guessPlatform(ua(linux, { getHighEntropyValues: async () => { throw Object.assign(new Error('denied'), { name: 'NotAllowedError' }); } })), 'linux-x64');
  assert.equal(await C.guessPlatform(ua('Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X)')), null);
});

// A page: the window of browser() with a document of the elements index.html has, a location and
// a user agent.
const page = (search, userAgent = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Chrome/159.0.0.0') => {
  const element = () => ({ className: '', textContent: '', children: [], replaceChildren(...nodes) { this.children = nodes; } });
  const elements = { status: element(), report: element() };
  const { env } = browser();
  const win = {
    ...env,
    document: { ...env.document, title: 'Media check', getElementById: (id) => elements[id], createElement: () => element() },
    location: { origin: 'http://127.0.0.1:4242', search },
    navigator: { ...env.navigator, userAgent },
  };
  win.document.createElement = (tag) => (tag === 'video' ? { canPlayType: () => '' } : element());
  return { win, elements };
};

test('attached to a page, the check runs as the platform asked for, reports as it goes and settles window.lbMediaCheck', async () => {
  const { win, elements } = page('?platform=android-emulator');
  const outcome = await settle(C.attach(win), win);
  assert.equal(outcome.platform, 'android-emulator');
  assert.equal(outcome.pass, true);
  assert.equal(await win.lbMediaCheck, outcome);
  assert.equal(elements.status.textContent, 'PASS');
  assert.equal(elements.status.className, 'PASS');
  assert.equal(win.document.title, 'Media check: PASS');
  const lines = elements.report.children.map((child) => child.textContent);
  assert.deepEqual(lines, C.report(outcome));
  assert.deepEqual(elements.report.children.map((child) => child.className), lines.map((line) => line.split(' ')[0]));

  const failing = page('?platform=mac');
  failing.win.document.pictureInPictureEnabled = false;
  const failed = await settle(C.attach(failing.win), failing.win);
  assert.deepEqual(failed.failures, ['pip']);
  assert.equal(failing.elements.status.textContent, 'FAIL: pip');
  assert.equal(failing.win.document.title, 'Media check: FAIL: pip');
});

test('attached to a page without ?platform= the platform is guessed and said; one that cannot be rejects the promise and says so', async () => {
  const { win, elements } = page('');
  const outcome = await settle(C.attach(win), win);
  assert.equal(outcome.platform, 'mac');
  assert.equal(elements.status.textContent, 'PASS');

  const unknown = page('', 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X)');
  await assert.rejects(settle(C.attach(unknown.win), unknown.win), /Which platform is this\? Open the page with \?platform= one of mac, win, linux-x64/);
  assert.match(unknown.elements.status.textContent, /^Which platform is this\?/);
  assert.equal(unknown.elements.status.className, 'FAIL');
  await assert.rejects(unknown.win.lbMediaCheck, /Which platform/);

  const wrong = page('?platform=ios');
  await assert.rejects(settle(C.attach(wrong.win), wrong.win), /unknown platform ios/);
  assert.match(wrong.elements.status.textContent, /^unknown platform ios; one of/);
});
