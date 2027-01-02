// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Tests of label_platform.js, which labels GitHub issues with their platform, of the workflow that
// runs it, and of the issue forms: node --test .github/scripts/test_label_platform.js

'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const http = require('node:http');
const os = require('node:os');
const path = require('node:path');
const { execFile } = require('node:child_process');
const L = require('./label_platform.js');

const ROOT = path.join(__dirname, '../..');
// A YAML file of .github without its comments and blank lines.
const yaml = (name) => fs.readFileSync(path.join(ROOT, '.github', name), 'utf8')
  .split('\n').filter((line) => !/^\s*(#|$)/.test(line)).join('\n') + '\n';
const body = (platform) =>
  `### Platform\n\n${platform}\n\n### Little Browser version\n\n157.0.8103.78-3\n\n### Steps\n\n1. Open`;
const opened = (text) => ({ action: 'opened', issue: { number: 7, body: text } });
const edited = (from, to) =>
  ({ action: 'edited', changes: { body: { from } }, issue: { number: 7, body: to } });

// The forms are checked as text, in the one layout they use: Node has no YAML parser. PLAIN is an
// unquoted value that YAML reads as it is written.
const PLAIN = '(?![-?:,\\[\\]{}#&*!|>\'"%@`])(?:(?!: | #).)+(?<!:)';
const HEADER = new RegExp(`^name: ${PLAIN}\ndescription: ${PLAIN}\nlabels: \\[(\\w+)\\]\nbody:\n`);
const MARKDOWN = /^markdown\n {4}attributes:\n {6}value: \|\n(?: {8}.+\n)+$/;
const FIELD = new RegExp('^(?<type>dropdown|input|textarea)\n {4}id: (?<id>[a-z-]+)\n {4}attributes:\n'
  + ` {6}label: (?<label>${PLAIN})\n(?: {6}description: ${PLAIN}\n)?`
  + `(?: {6}placeholder: (?:${PLAIN}\n|\\|\n(?: {8}.+\n)+))?`
  + `(?: {6}options:\n(?<options>(?: {8}- ${PLAIN}\n)+))?`
  + '(?<required> {4}validations:\n {6}required: true\n)?$');

// A form's label and the fields that ask something.
function readForm(name) {
  const text = yaml(`ISSUE_TEMPLATE/${name}`);
  const header = text.match(HEADER);
  assert.ok(header, `${name}: name, description, labels, body`);
  const [before, ...parts] = text.slice(header[0].length).split(/^ {2}- type: /m);
  assert.equal(before, '', name);
  const fields = parts.filter((part) => !MARKDOWN.test(part)).map((part) => {
    const field = part.match(FIELD);
    assert.ok(field, `${name}: a field GitHub may not read:\n${part}`);
    const { type, id, label, options, required } = field.groups;
    assert.equal(type === 'dropdown', options !== undefined, `${name}: ${id}'s options`);
    return {
      type, id, label, required: Boolean(required),
      options: (options || '').split('\n').filter(Boolean).map((line) => line.trim().slice(2)),
    };
  });
  return { label: header[1], fields };
}

// GitHub's API on an issue with this body and these labels; `calls` are the changes made to it.
function fakeApi(text, labels = []) {
  const calls = [];
  const api = async (method, where, data) => {
    if (method === 'GET') return { body: text, labels: labels.map((name) => ({ name })) };
    calls.push([method, where, data]);
    return {};
  };
  return { api, calls };
}

test('the forms ask for a platform first, and every answer is known', () => {
  const platforms = [...L.LABELS.keys()].filter((answer) => answer !== 'All platforms');
  const field = { type: 'dropdown', id: 'platform', label: 'Platform', required: true };
  assert.deepEqual(readForm('bug.yml').fields[0], { ...field, options: platforms });
  assert.deepEqual(readForm('idea.yml').fields[0],
    { ...field, options: ['All platforms', ...platforms] });
});

test('the forms label their issues, and no two fields share an id or a label', () => {
  for (const [name, label] of [['bug.yml', 'bug'], ['idea.yml', 'enhancement']]) {
    const form = readForm(name);
    assert.equal(form.label, label);
    for (const key of ['id', 'label']) {
      const values = form.fields.map((field) => field[key]);
      assert.deepEqual(values, [...new Set(values)], `${name}: ${key}s`);
    }
  }
});

test('blank issues are off, and security reports are sent to the private form', () => {
  const config = yaml('ISSUE_TEMPLATE/config.yml');
  assert.match(config, /^blank_issues_enabled: false$/m);
  assert.match(config,
    /^ {4}url: https:\/\/github\.com\/little-browser\/little-browser\/security\/advisories\/new$/m);
});

test('the workflow runs the script for each new or edited issue, with what it needs', () => {
  const workflow = yaml('workflows/label-platform.yml');
  const has = (block) => assert.ok(workflow.includes(block), `no\n${block}`);
  has('\non:\n  issues:\n    types: [opened, edited]\npermissions:\n');
  has('\npermissions:\n  contents: read\n  issues: write\nconcurrency:\n');
  // Without `queue: max`, a waiting run is dropped for a newer one.
  has('\n  group: label-platform-${{ github.event.issue.number }}\n  queue: max\njobs:\n');
  has('\n          GITHUB_TOKEN: ${{ github.token }}\n');
  // The only command, with none of the issue's text in it.
  assert.deepEqual(workflow.match(/\brun: .*/g), ['run: node .github/scripts/label_platform.js']);
  assert.ok(fs.existsSync(path.join(ROOT, '.github/scripts/label_platform.js')));
  has('\n          sparse-checkout: .github/scripts\n');
});

test('the answer is the line under the first Platform heading', () => {
  assert.equal(L.platformAnswer(body('Android phone')), 'Android phone');
  assert.equal(L.platformAnswer(body('macOS').replaceAll('\n', '\r\n')), 'macOS');
  assert.equal(L.platformAnswer('### Platform  \n \n  macOS \n'), 'macOS');
  assert.equal(L.platformAnswer(`${body('iOS')}\n\n### Platform\n\nLinux`), 'iOS');
});

test('an issue without the heading, or without text, has no answer', () => {
  for (const text of [null, undefined, '', 'It crashes on macOS', '#### Platform\n\nmacOS',
    '### Platform', '### Platform\n\n']) {
    assert.equal(L.platformAnswer(text), undefined);
  }
});

const change = (add, remove) => ({ add, remove });

test('an opened issue gets its platform, whatever the device', () => {
  const label = (platform) => L.labelChanges(body(platform), undefined, ['bug']);
  assert.deepEqual(label('macOS'), change('platform: macOS'));
  for (const device of ['Android phone', 'Android tablet', 'Chromebook']) {
    assert.deepEqual(label(device), change('platform: Android'));
  }
  assert.deepEqual(label('iOS'), change('platform: iOS'));
  assert.deepEqual(label('Linux'), change('platform: Linux'));
  assert.deepEqual(label('Windows'), change('platform: Windows'));
  assert.deepEqual(label('All platforms'), change());
});

test('an unknown answer changes no labels', () => {
  for (const text of [body('BeOS'), body('constructor'), body('_No response_'), 'no form', null]) {
    assert.deepEqual(L.labelChanges(text, body('macOS'), ['platform: macOS']), {});
  }
});

test("a new answer replaces the old one's label", () => {
  const replace = (to, labels) => L.labelChanges(body(to), body('macOS'), labels);
  assert.deepEqual(replace('Linux', ['bug', 'platform: macOS']),
    change('platform: Linux', 'platform: macOS'));
  assert.deepEqual(replace('All platforms', ['platform: macOS']), change(undefined, 'platform: macOS'));
  // Edited back before the run.
  assert.deepEqual(replace('macOS', ['platform: macOS']), change());
});

test("a typed answer's case doesn't matter", () => {
  assert.deepEqual(L.labelChanges(body('linux'), body('MacOS'), ['platform: macOS']),
    change('platform: Linux', 'platform: macOS'));
});

test('labels set by hand stay', () => {
  const labels = ['platform: Linux', 'platform: iOS', 'platform: undecided'];
  assert.deepEqual(L.labelChanges(body('macOS'), undefined, labels), change('platform: macOS'));
  assert.deepEqual(L.labelChanges(body('macOS'), body('Chromebook'), labels), change('platform: macOS'));
});

test("a label's case doesn't matter", () => {
  const labels = ['Platform: macOS', 'PLATFORM: LINUX'];
  assert.deepEqual(L.labelChanges(body('Linux'), body('macOS'), labels),
    change(undefined, 'Platform: macOS'));
});

test('only opening an issue or changing its platform touches the labels', () => {
  assert.equal(L.changesPlatform(opened(body('macOS'))), true);
  assert.equal(L.changesPlatform(edited(body('macOS'), body('Linux'))), true);
  assert.equal(L.changesPlatform(edited(null, body('Linux'))), true);
  assert.equal(L.changesPlatform(edited(body('macOS'), `${body('macOS')} a page`)), false);
  assert.equal(L.changesPlatform(edited(body('Android phone'), body('Android tablet'))), false);
  assert.equal(L.changesPlatform(
    { action: 'edited', changes: { title: { from: 'x' } }, issue: { body: body('macOS') } }), false);
  assert.equal(L.changesPlatform({ action: 'closed', issue: { body: body('macOS') } }), false);
});

test('a label is made before it is added, and the old one goes', async () => {
  const { api, calls } = fakeApi(body('Linux'), ['bug', 'platform: macOS']);
  await L.labelIssue(edited(body('macOS'), body('Linux')), api);
  assert.deepEqual(calls, [
    ['POST', '/labels', { name: 'platform: Linux', color: 'c5def5' }],
    ['POST', '/issues/7/labels', { labels: ['platform: Linux'] }],
    ['DELETE', '/issues/7/labels/platform%3A%20macOS', undefined],
  ]);
});

test('an edit that came after the event counts', async () => {
  const { api, calls } = fakeApi(body('iOS'));
  await L.labelIssue(opened(body('macOS')), api);
  assert.deepEqual(calls[1][2], { labels: ['platform: iOS'] });
});

test('an edit elsewhere in the issue calls nothing', async () => {
  await L.labelIssue(edited(body('macOS'), `${body('macOS')}!`), () => assert.fail('called'));
});

// githubApi with a fetch that gives these answers in turn, a status or an error to throw.
async function retried(...answers) {
  const waits = [];
  let calls = 0;
  const api = L.githubApi({
    url: 'https://api', repository: 'o/r', token: 't',
    fetch: async () => {
      const answer = answers[calls++];
      if (answer instanceof Error) throw answer;
      return new Response('{}', { status: answer });
    },
    wait: async (ms) => { waits.push(ms); },
  });
  const error = await api('GET', '/issues/7').then(() => null, (thrown) => thrown.message);
  return { calls, waits, error };
}

test("a call GitHub doesn't answer is tried again, and a refused one isn't", async () => {
  const [first, second] = L.RETRY_WAITS;
  assert.deepEqual(await retried(502, 200), { calls: 2, waits: [first], error: null });
  assert.deepEqual(await retried(new Error('reset'), 503, 200),
    { calls: 3, waits: [first, second], error: null });
  assert.deepEqual(await retried(500, 500, 500),
    { calls: 3, waits: [first, second], error: 'GET /issues/7: 500 {}' });
  assert.deepEqual(await retried(new Error('a'), new Error('b'), new Error('c')),
    { calls: 3, waits: [first, second], error: 'c' });
  assert.deepEqual(await retried(403), { calls: 1, waits: [], error: 'GET /issues/7: 403 {}' });
});

// The script as the workflow runs it, against a stand-in for GitHub's API that answers each call,
// such as "GET /repos/o/r/issues/7", with `answer(call)`'s [status, JSON, headers].
async function runScript(event, answer) {
  const requests = [];
  const server = http.createServer(async (request, response) => {
    let text = '';
    for await (const chunk of request) text += chunk;
    const call = `${request.method} ${request.url}`;
    requests.push({ call, data: text ? JSON.parse(text) : undefined, headers: request.headers });
    const [status, json, headers] = answer(call);
    response.writeHead(status, { 'Content-Type': 'application/json', ...headers })
      .end(JSON.stringify(json));
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'label-platform-'));
  try {
    const eventPath = path.join(dir, 'event.json');
    fs.writeFileSync(eventPath, JSON.stringify(event));
    // Nothing of this process's environment, which may set a proxy.
    const env = {
      GITHUB_EVENT_PATH: eventPath,
      GITHUB_API_URL: `http://127.0.0.1:${server.address().port}`,
      GITHUB_REPOSITORY: 'o/r',
      GITHUB_TOKEN: 'a-token',
    };
    const result = await new Promise((resolve) => {
      execFile(process.execPath, [path.join(__dirname, 'label_platform.js')], { env, timeout: 10000 },
        (error, stdout, stderr) => resolve({ code: error ? error.code : 0, stdout, stderr }));
    });
    return { ...result, requests, calls: requests.map(({ call }) => call) };
  } finally {
    server.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

const GET = 'GET /repos/o/r/issues/7';
const MAKE = 'POST /repos/o/r/labels';
const ADD = 'POST /repos/o/r/issues/7/labels';
const REMOVE = 'DELETE /repos/o/r/issues/7/labels/platform%3A%20macOS';
const invalid = (code) =>
  [422, { message: 'Validation Failed', errors: [{ resource: 'Label', code, field: 'name' }] }];
// An issue changed from macOS to Linux, whose calls get these answers, or GitHub's usual ones.
const runEdit = (answers = {}) => runScript(edited(body('macOS'), body('Linux')), (call) =>
  answers[call] || {
    [GET]: [200, { body: body('Linux'), labels: [{ name: 'bug' }, { name: 'platform: macOS' }] }],
    [MAKE]: [201, { name: 'platform: Linux' }],
  }[call] || [200, []]);

test('the script replaces the label', async () => {
  const run = await runEdit();
  assert.equal(run.code, 0, run.stderr);
  assert.deepEqual(run.calls, [GET, MAKE, ADD, REMOVE]);
  assert.deepEqual(run.requests.map(({ data }) => data),
    [undefined, { name: 'platform: Linux', color: 'c5def5' }, { labels: ['platform: Linux'] }, undefined]);
  for (const { headers } of run.requests) {
    assert.equal(headers.authorization, 'Bearer a-token');
    assert.equal(headers['content-type'], 'application/json');
    assert.equal(headers['x-github-api-version'], '2026-03-10');
  }
  assert.match(run.stdout, /#7: added platform: Linux, removed platform: macOS/);
});

test('a label the repository has, or the issue has lost, is fine', async () => {
  const run = await runEdit({
    [MAKE]: invalid('already_exists'), [REMOVE]: [404, { message: 'Label does not exist' }],
  });
  assert.equal(run.code, 0, run.stderr);
  assert.deepEqual(run.calls, [GET, MAKE, ADD, REMOVE]);
});

test('a deleted issue has nothing to label', async () => {
  const run = await runEdit({ [GET]: [410, { message: 'This issue was deleted' }] });
  assert.equal(run.code, 0, run.stderr);
  assert.deepEqual(run.calls, [GET]);
});

test('the script fails at the call GitHub refuses', async () => {
  const refused = [403, { message: 'Not accessible' }];
  const calls = [GET, MAKE, ADD, REMOVE];
  for (const [index, call] of calls.entries()) {
    const run = await runEdit({ [call]: refused });
    assert.equal(run.code, 1, call);
    assert.deepEqual(run.calls, calls.slice(0, index + 1));
    assert.match(run.stderr, /: 403 .*Not accessible/);
  }
  const run = await runEdit({ [MAKE]: invalid('invalid') });
  assert.equal(run.code, 1);
  assert.deepEqual(run.calls, [GET, MAKE]);
});

test("a label added to an issue that has moved isn't taken as added", async () => {
  const run = await runEdit({
    [ADD]: [301, { message: 'Moved Permanently' }, { Location: '/repositories/9/issues/7/labels' }],
  });
  assert.equal(run.code, 1);
  assert.match(run.stderr, /POST \/issues\/7\/labels: redirected/);
});
