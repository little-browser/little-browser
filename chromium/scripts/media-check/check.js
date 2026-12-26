// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The media check before a release (docs/media-check.md): what the engine says it decodes, Media
// Source Extensions, the ClearKey and Widevine CDMs made to answer a licence request, and the
// picture-in-picture and fullscreen APIs, judged for the platform the page is told it runs on. It
// touches the page only through the window it is given: index.html hands it its window (attach),
// where media_check.py reads the outcome over DevTools, and chromium/scripts/test_media_check.js
// runs it in Node with stand-ins.

(function (exports) {
  'use strict';

  // The platforms a build is checked as, and whether Widevine must be there: the desktop builds
  // download the CDM and Android has the OS's, except on Linux arm64, for which Google publishes
  // none (docs/design.md §7.12), and on the Android SDK emulator, which has only ClearKey
  // (docs/media-check.md).
  const PLATFORMS = Object.freeze({
    mac: { widevine: true },
    win: { widevine: true },
    'linux-x64': { widevine: true },
    'linux-arm64': { widevine: false },
    android: { widevine: true },
    'android-emulator': { widevine: false },
  });

  // What every platform must have. HEVC and HLS are reported, not required: HEVC needs the
  // hardware's decoder, and HLS outside Media Source Extensions is Android's alone.
  const REQUIRED = Object.freeze(['secure', 'h264', 'aac', 'vp9', 'av1', 'opus', 'mse', 'clearkey', 'pip', 'fullscreen']);
  // The probes in the order the report lists them.
  const ORDER = Object.freeze(['secure', 'h264', 'aac', 'vp9', 'av1', 'opus', 'hevc', 'hls', 'mse', 'clearkey', 'widevine', 'pip', 'fullscreen']);

  // What a 720p player asks MediaCapabilities about, codec by codec.
  const VIDEO = Object.freeze({ width: 1280, height: 720, bitrate: 2000000, framerate: 30 });
  const AUDIO = Object.freeze({ channels: '2', bitrate: 128000, samplerate: 48000 });
  const CODECS = Object.freeze({
    h264: { label: 'H.264 High 720p', video: 'video/mp4; codecs="avc1.64001f"' },
    aac: { label: 'AAC-LC', audio: 'audio/mp4; codecs="mp4a.40.2"' },
    vp9: { label: 'VP9 720p', video: 'video/webm; codecs="vp09.00.31.08"' },
    av1: { label: 'AV1 Main 720p', video: 'video/mp4; codecs="av01.0.08M.08"' },
    opus: { label: 'Opus', audio: 'audio/webm; codecs="opus"' },
    hevc: { label: 'HEVC Main 720p', video: 'video/mp4; codecs="hvc1.1.6.L93.B0"' },
  });
  // Widevine is asked for as a player does: software-level decryption of H.264 and AAC.
  const WIDEVINE_CONFIG = Object.freeze([{
    initDataTypes: ['cenc'],
    videoCapabilities: [{ contentType: 'video/mp4; codecs="avc1.42E01E"', robustness: 'SW_SECURE_DECODE' }],
    audioCapabilities: [{ contentType: 'audio/mp4; codecs="mp4a.40.2"', robustness: 'SW_SECURE_CRYPTO' }],
  }]);
  const CLEARKEY_CONFIG = Object.freeze([{
    initDataTypes: ['keyids'],
    videoCapabilities: [{ contentType: CODECS.h264.video }],
    audioCapabilities: [{ contentType: CODECS.aac.audio }],
  }]);
  // The key id both CDMs are asked about, and ClearKey's key for it: any 16 bytes each.
  const KEY_ID = Uint8Array.from('LB media check!!', (c) => c.charCodeAt(0));
  const KEY = Uint8Array.from({ length: 16 }, (_, i) => (i * 17 + 3) & 255);
  const WIDEVINE_SYSTEM_ID = Object.freeze([0xed, 0xef, 0x8b, 0xa9, 0x79, 0xd6, 0x4a, 0xce, 0xa3, 0xc8, 0x27, 0xdc, 0xd5, 0x1d, 0x21, 0xed]);
  // A fresh profile is still downloading Widevine at startup: the component updater fetches it
  // after its first check, a minute in (10 s with --component-updater=fast-update, which
  // media_check.py starts the build with). Where it must be there, it is asked for again this
  // often, for this long of the clock.
  const WIDEVINE_RETRY_MS = 5000;
  const WIDEVINE_WAIT_MS = 120000;
  // How long a CDM has to answer a request with an event.
  const EVENT_WAIT_MS = 10000;
  const MSE_WAIT_MS = 5000;

  // The required probes for a platform. Throws for a platform the check doesn't know.
  const expectations = (platform) => {
    const known = PLATFORMS[platform];
    if (!known) throw new Error(`unknown platform ${platform}; one of ${Object.keys(PLATFORMS).join(', ')}`);
    return known.widevine ? [...REQUIRED, 'widevine'] : [...REQUIRED];
  };

  // The verdict over the probes' results so far: a pass when every required probe is ok.
  const verdict = (platform, results) => {
    const required = expectations(platform);
    const failures = required.filter((name) => !(results[name] && results[name].ok));
    return { platform, required, failures, pass: failures.length === 0 };
  };

  // An error as the report says it: a DOMException's name and message, a plain Error's message.
  const describe = (error) => {
    if (!error || !error.message) return String(error);
    return error.name && error.name !== 'Error' ? `${error.name}: ${error.message}` : error.message;
  };
  const utf8 = (text) => new TextEncoder().encode(text);
  const sameBytes = (a, b) => a.length === b.length && a.every((byte, i) => byte === b[i]);

  // Base64url without padding, as JSON Web Keys and ClearKey's key ids carry bytes.
  const base64url = (bytes) => {
    const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';
    let out = '';
    for (let i = 0; i < bytes.length; i += 3) {
      const n = (bytes[i] << 16) | ((bytes[i + 1] || 0) << 8) | (bytes[i + 2] || 0);
      out += alphabet[n >> 18] + alphabet[(n >> 12) & 63];
      if (i + 1 < bytes.length) out += alphabet[(n >> 6) & 63];
      if (i + 2 < bytes.length) out += alphabet[n & 63];
    }
    return out;
  };

  // The box a fragmented MP4 carries to name Widevine's keys, which is what 'cenc' init data
  // is: a PSSH box (version 0) with Widevine's system id and its data, a key id (field 2) under
  // AES-CTR (field 1). The CDM answers it with a licence request.
  const widevinePssh = (keyId) => {
    const data = [0x08, 0x01, 0x12, 0x10, ...keyId];
    const size = 32 + data.length;
    return Uint8Array.from([
      (size >>> 24) & 255, (size >>> 16) & 255, (size >>> 8) & 255, size & 255,
      0x70, 0x73, 0x73, 0x68, 0, 0, 0, 0, ...WIDEVINE_SYSTEM_ID,
      0, 0, 0, data.length, ...data,
    ]);
  };

  // The next event of a type on a target, or a rejection when none comes in time. Awaited
  // together with the request that brings the event (Promise.all), so that a request that fails
  // leaves no waiter whose deadline rejects unheard.
  const nextEvent = (env, target, type, what) => new Promise((resolve, reject) => {
    const timer = env.setTimeout(() => reject(new Error(`no ${what} within ${EVENT_WAIT_MS / 1000} s`)), EVENT_WAIT_MS);
    target.addEventListener(type, (event) => { env.clearTimeout(timer); resolve(event); }, { once: true });
  });

  // A key's status in a session's key statuses, or 'missing'.
  const keyStatus = (session, keyId) => {
    for (const [id, status] of session.keyStatuses) {
      if (sameBytes(new Uint8Array(id), keyId)) return status;
    }
    return 'missing';
  };

  const secure = (env) => {
    const origin = env.location ? env.location.origin : 'an unknown origin';
    return env.isSecureContext === true
      ? { ok: true, detail: `a secure context at ${origin}` }
      : { ok: false, detail: `not a secure context at ${origin}: encrypted media needs one` };
  };

  // Whether the engine decodes a codec at 720p, as MediaCapabilities tells a player (and how
  // well); without MediaCapabilities, whether Media Source Extensions take the type.
  const decodes = async (env, codec) => {
    const type = codec.video || codec.audio;
    const capabilities = env.navigator.mediaCapabilities;
    if (!capabilities) {
      const supported = Boolean(env.MediaSource && env.MediaSource.isTypeSupported(type));
      return { ok: supported, detail: `${codec.label}: ${supported ? 'supported' : 'not supported'} (no MediaCapabilities)` };
    }
    const config = { type: 'media-source' };
    if (codec.video) config.video = { contentType: codec.video, ...VIDEO };
    if (codec.audio) config.audio = { contentType: codec.audio, ...AUDIO };
    const info = await capabilities.decodingInfo(config);
    const how = info.supported
      ? ['supported', info.smooth && 'smooth', info.powerEfficient && 'power-efficient'].filter(Boolean).join(', ')
      : 'not supported';
    return { ok: Boolean(info.supported), detail: `${codec.label}: ${how}` };
  };

  const hls = (env) => {
    const answer = env.document.createElement('video').canPlayType('application/vnd.apple.mpegurl');
    return { ok: answer !== '', detail: `HLS outside Media Source Extensions: ${answer || 'not supported'}` };
  };

  // Media Source Extensions at work: a MediaSource attached to a video opens and takes an H.264
  // buffer.
  const mse = (env) => new Promise((resolve) => {
    const MediaSource = env.MediaSource;
    if (!MediaSource) {
      resolve({ ok: false, detail: 'no MediaSource' });
      return;
    }
    const type = CODECS.h264.video;
    if (!MediaSource.isTypeSupported(type)) {
      resolve({ ok: false, detail: `MediaSource.isTypeSupported('${type}') is false` });
      return;
    }
    const source = new MediaSource();
    const video = env.document.createElement('video');
    const timer = env.setTimeout(() => resolve({ ok: false, detail: `the MediaSource didn't open within ${MSE_WAIT_MS / 1000} s` }), MSE_WAIT_MS);
    source.addEventListener('sourceopen', () => {
      env.clearTimeout(timer);
      try {
        source.addSourceBuffer(type);
        resolve({ ok: true, detail: `a MediaSource opened and took a ${type} buffer` });
      } catch (e) {
        resolve({ ok: false, detail: `addSourceBuffer: ${describe(e)}` });
      }
      env.URL.revokeObjectURL(video.src);
    }, { once: true });
    video.src = env.URL.createObjectURL(source);
  });

  // ClearKey end to end: its MediaKeys, a session whose request for the key id gets a licence
  // request, and the key given in the licence becoming usable.
  const clearkey = async (env) => {
    const access = await env.navigator.requestMediaKeySystemAccess('org.w3.clearkey', CLEARKEY_CONFIG);
    const keys = await access.createMediaKeys();
    const session = keys.createSession('temporary');
    await Promise.all([nextEvent(env, session, 'message', 'licence request'),
      session.generateRequest('keyids', utf8(JSON.stringify({ kids: [base64url(KEY_ID)] })))]);
    const licence = { keys: [{ kty: 'oct', kid: base64url(KEY_ID), k: base64url(KEY) }], type: 'temporary' };
    await Promise.all([nextEvent(env, session, 'keystatuseschange', 'key status'),
      session.update(utf8(JSON.stringify(licence)))]);
    const status = keyStatus(session, KEY_ID);
    return { ok: status === 'usable', detail: `ClearKey: the licence's key is ${status}` };
  };

  // Widevine as a player uses it: its MediaKeys (which starts the CDM's process and loads the
  // module there), kept on the window as a player keeps them so the process stays while the
  // page is up, and a session whose 'cenc' request the CDM answers with a licence request.
  // Rejects while the CDM isn't there.
  const widevine = async (env) => {
    const access = await env.navigator.requestMediaKeySystemAccess('com.widevine.alpha', WIDEVINE_CONFIG);
    const keys = await access.createMediaKeys();
    env.lbMediaKeys = keys;
    const session = keys.createSession('temporary');
    const [event] = await Promise.all([nextEvent(env, session, 'message', 'licence request'),
      session.generateRequest('cenc', widevinePssh(KEY_ID))]);
    return { ok: true, detail: `Widevine: MediaKeys and a ${event.messageType} of ${event.message.byteLength} bytes` };
  };

  // A probe asked again every `every` ms while it rejects, for as long as the next request would
  // still start within `upTo` ms of the clock: an attempt that waits on the CDM counts against
  // the budget, so the page's time stays bounded whatever the CDM does.
  const retrying = async (env, probe, every, upTo) => {
    const start = env.performance.now();
    let attempt = 0;
    let last = '';
    for (;;) {
      attempt++;
      try {
        const result = await probe(env);
        return { ...result, detail: `${result.detail} (${attempt} ${attempt === 1 ? 'request' : 'requests'})` };
      } catch (e) {
        last = describe(e);
      }
      if (env.performance.now() - start + every > upTo) break;
      await new Promise((wake) => env.setTimeout(wake, every));
    }
    const seconds = Math.round((env.performance.now() - start) / 1000);
    return { ok: false, detail: `${last} (${attempt} requests over ${seconds} s)` };
  };

  const flag = (value, name) => ({ ok: value === true, detail: `${name} is ${value === true ? '' : 'not '}available` });

  // Runs every probe, one after the other, and returns the outcome: the verdict with the
  // results. onUpdate gets the outcome so far after each probe.
  const run = async (env, platform, onUpdate = () => {}) => {
    const required = expectations(platform);
    const results = {};
    const settle = async (name, probe) => {
      try {
        results[name] = await probe();
      } catch (e) {
        results[name] = { ok: false, detail: describe(e) };
      }
      onUpdate({ ...verdict(platform, results), results });
    };
    await settle('secure', async () => secure(env));
    for (const name of Object.keys(CODECS)) await settle(name, () => decodes(env, CODECS[name]));
    await settle('hls', async () => hls(env));
    await settle('mse', () => mse(env));
    await settle('clearkey', () => clearkey(env));
    await settle('widevine', () => (required.includes('widevine')
      ? retrying(env, widevine, WIDEVINE_RETRY_MS, WIDEVINE_WAIT_MS)
      : widevine(env)));
    await settle('pip', async () => flag(env.document.pictureInPictureEnabled, 'Picture-in-Picture'));
    await settle('fullscreen', async () => flag(env.document.fullscreenEnabled, 'Fullscreen'));
    return { ...verdict(platform, results), results };
  };

  // The outcome as lines: a PASS, FAIL or info mark per probe (info: not required on the
  // platform), then the verdict. Results the check didn't make (media_check.py adds the CDM
  // helper's) come after its own.
  const report = (outcome) => {
    const names = [...ORDER.filter((name) => name in outcome.results),
      ...Object.keys(outcome.results).filter((name) => !ORDER.includes(name))];
    const lines = names.map((name) => {
      const { ok, detail } = outcome.results[name];
      const mark = outcome.required.includes(name) ? (ok ? 'PASS' : 'FAIL') : 'info';
      return `${mark}  ${name.padEnd(10)} ${detail}`;
    });
    lines.push(`media check (${outcome.platform}): ${outcome.pass ? 'PASS' : `FAIL: ${outcome.failures.join(', ')}`}`);
    return lines;
  };

  // The platform a browser runs on, from its navigator, for a page opened by hand; null when it
  // can't tell. Linux's user agent names no architecture: the client hints do. An emulator
  // looks like any Android: media_check.py says which, and a hand-opened page takes ?platform=.
  const guessPlatform = async (navigator) => {
    const ua = navigator.userAgent || '';
    if (/Android/.test(ua)) return 'android';
    if (/Macintosh/.test(ua)) return 'mac';
    if (/Windows/.test(ua)) return 'win';
    if (/Linux/.test(ua)) {
      const hints = navigator.userAgentData;
      const values = hints && hints.getHighEntropyValues ? await hints.getHighEntropyValues(['architecture']).catch(() => ({})) : {};
      return values.architecture === 'arm' ? 'linux-arm64' : 'linux-x64';
    }
    return null;
  };

  // Runs the check in a page, in the window `win`: as the platform its ?platform= names, or the
  // one guessed from the browser, the report in its #report as the probes land and the verdict in
  // its #status and title. win.lbMediaCheck, the promise media_check.py awaits, is settled with the
  // outcome, or rejected with why the check couldn't run, which the status shows too.
  const attach = (win) => {
    const doc = win.document;
    const status = doc.getElementById('status');
    const show = (outcome) => {
      doc.getElementById('report').replaceChildren(...report(outcome).map((line) => {
        const element = doc.createElement('div');
        element.className = line.split(' ')[0];
        element.textContent = line;
        return element;
      }));
    };
    win.lbMediaCheck = (async () => {
      try {
        const asked = new URLSearchParams(win.location.search).get('platform');
        const platform = asked || await guessPlatform(win.navigator);
        if (!platform) throw new Error(`Which platform is this? Open the page with ?platform= one of ${Object.keys(PLATFORMS).join(', ')}.`);
        status.textContent = `Checking as ${platform}${asked ? '' : ' (guessed; ?platform= says otherwise)'}…`;
        const outcome = await run(win, platform, show);
        show(outcome);
        status.textContent = outcome.pass ? 'PASS' : `FAIL: ${outcome.failures.join(', ')}`;
        status.className = outcome.pass ? 'PASS' : 'FAIL';
        doc.title = `Media check: ${status.textContent}`;
        return outcome;
      } catch (e) {
        status.textContent = describe(e);
        status.className = 'FAIL';
        throw e;
      }
    })();
    win.lbMediaCheck.catch(() => {}); // shown in the status, and to media_check.py: not unhandled
    return win.lbMediaCheck;
  };

  Object.assign(exports, { PLATFORMS, REQUIRED, ORDER, CODECS, KEY_ID, expectations, verdict, run, report, guessPlatform, attach, base64url, widevinePssh });
})(typeof module === 'object' && module.exports ? module.exports : (window.LBMediaCheck = {}));
