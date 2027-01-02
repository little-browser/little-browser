// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Labels a GitHub issue with the platform chosen in its form (.github/ISSUE_TEMPLATE), when it is
// opened and when an edit changes that platform. Run by .github/workflows/label-platform.yml.

'use strict';
const fs = require('node:fs');

// Each answer the forms offer, with its label; null is an answer that has none.
const LABELS = new Map([
  ['All platforms', null],
  ['macOS', 'platform: macOS'],
  ['Android phone', 'platform: Android'],
  ['Android tablet', 'platform: Android'],
  ['Chromebook', 'platform: Android'],
  ['iOS', 'platform: iOS'],
  ['Linux', 'platform: Linux'],
  ['Windows', 'platform: Windows'],
]);
const COLOR = 'c5def5';
// How long to wait before each retry of a call GitHub failed to answer, in milliseconds.
const RETRY_WAITS = [2000, 10000];

// The answer under the issue's first "### Platform" heading, as GitHub writes a form's answers;
// undefined without one.
function platformAnswer(body) {
  const lines = (body || '').split(/\r?\n/).map((line) => line.trim());
  const heading = lines.indexOf('### Platform');
  if (heading < 0) return undefined;
  return lines.slice(heading + 1).find((line) => line !== '');
}

// The label of an issue's answer: null for one that has none, undefined for one the forms don't
// offer. Case doesn't matter, as people edit an issue's answer by typing.
function labelFor(body) {
  const answer = (platformAnswer(body) || '').toLowerCase();
  return LABELS.get([...LABELS.keys()].find((known) => known.toLowerCase() === answer));
}

// Whether the event gives the issue a platform label: it was opened, or an edit changed its
// answer to one with another label.
function changesPlatform(event) {
  if (event.action === 'opened') return true;
  if (event.action !== 'edited' || !event.changes || !event.changes.body) return false;
  return labelFor(event.changes.body.from) !== labelFor(event.issue.body);
}

// The label to add to an issue with this body and these labels, and the one to remove, if any.
// Only the label of the answer before the edit is removed: people set the other ones by hand, such
// as a second platform a bug is on. An answer the forms don't offer changes nothing.
function labelChanges(body, previousBody, current) {
  const label = labelFor(body);
  if (label === undefined) return {};
  const previous = labelFor(previousBody);
  // GitHub ignores case in label names.
  const find = (name) => current.find((other) => other.toLowerCase() === name.toLowerCase());
  return {
    add: label && !find(label) ? label : undefined,
    remove: previous && previous !== label ? find(previous) : undefined,
  };
}

const isGone = (status) => status === 410;
const isNotThere = (status) => status === 404;
const alreadyExists = (status, text) => status === 422 && /"code":\s*"already_exists"/.test(text);

// `api(method, path, body, allow)` calls GitHub's API on the repository and returns the answer's
// JSON. An error throws, unless `allow(status, text)` is true for it: then the answer is null.
async function labelIssue(event, api) {
  if (!changesPlatform(event)) return {};
  const path = `/issues/${event.issue.number}`;
  // The issue as it is now, not as the event has it: it may have been edited again since, or
  // deleted.
  const issue = await api('GET', path, undefined, isGone);
  if (!issue) return {};
  const previousBody = event.changes && event.changes.body && event.changes.body.from;
  const { add, remove } =
    labelChanges(issue.body, previousBody, issue.labels.map((label) => label.name));
  if (add) {
    await api('POST', '/labels', { name: add, color: COLOR }, alreadyExists);
    await api('POST', `${path}/labels`, { labels: [add] });
  }
  if (remove) {
    await api('DELETE', `${path}/labels/${encodeURIComponent(remove)}`, undefined, isNotThere);
  }
  return { add, remove };
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function githubApi({ url, repository, token, fetch, wait = sleep }) {
  // Every call here can be repeated safely.
  const send = async (path, options) => {
    for (const ms of RETRY_WAITS) {
      const response = await fetch(path, options).catch(() => null);
      if (response && response.status < 500) return response;
      await wait(ms);
    }
    return fetch(path, options);
  };
  return async (method, path, body, allow = () => false) => {
    const response = await send(`${url}/repos/${repository}${path}`, {
      method,
      headers: {
        Accept: 'application/vnd.github+json',
        Authorization: `Bearer ${token}`,
        'Content-Type': 'application/json',
        'X-GitHub-Api-Version': '2026-03-10',
      },
      body: body && JSON.stringify(body),
    });
    const text = await response.text();
    // fetch follows a POST's redirect, such as a moved issue's, with a GET, which changes nothing.
    if (method === 'POST' && response.redirected) {
      throw new Error(`${method} ${path}: redirected to ${response.url}`);
    }
    if (response.ok) return JSON.parse(text);
    if (allow(response.status, text)) return null;
    throw new Error(`${method} ${path}: ${response.status} ${text}`);
  };
}

async function main() {
  const env = process.env;
  const event = JSON.parse(fs.readFileSync(env.GITHUB_EVENT_PATH, 'utf8'));
  const api = githubApi({
    url: env.GITHUB_API_URL, repository: env.GITHUB_REPOSITORY, token: env.GITHUB_TOKEN, fetch,
  });
  const { add, remove } = await labelIssue(event, api);
  console.log(`#${event.issue.number}: added ${add || 'nothing'}, removed ${remove || 'nothing'}`);
}

module.exports = {
  LABELS, RETRY_WAITS, platformAnswer, changesPlatform, labelChanges, labelIssue, githubApi,
};

if (require.main === module) {
  main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
  });
}
