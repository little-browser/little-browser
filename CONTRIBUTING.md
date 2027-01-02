# Contributing to Little Browser

Thanks for helping. A few rules keep the project small and maintainable.

## Where the code lives

Development happens on GitLab; [github.com/little-browser/little-browser](https://github.com/little-browser/little-browser)
is a read-only mirror of `main` and the release tags, so it has no pull requests. Bug reports and ideas are welcome as
[GitHub issues](https://github.com/little-browser/little-browser/issues/new/choose): each has a form that asks for the platform.

## Sign your commits (DCO)

We use the [Developer Certificate of Origin](https://developercertificate.org/) instead of a CLA.
Add a sign-off to every commit:

```bash
git commit -s
```

By signing off you confirm you wrote the change (or have the right to submit it) under the
project's licence, MPL-2.0.

## Release notes

A commit that people using the browser would notice gets a `Release-note:` line, next to its
sign-off: one sentence, written for them, saying what changed for them. It may wrap onto the
following lines; it ends at a blank line or the next `Key: value` line such as the sign-off.

```
Strip tracking parameters from page navigations

…what changed and why, for reviewers…

Release-note: Links lose their utm_*, fbclid and other tracking parameters.
Signed-off-by: …
```

A release's notes are these lines from the commits since the last release, leaving out commits
that were reverted (`desktop/scripts/release_notes.py`). Commits nobody using the browser would
notice have none:

- CI, tests, refactors and docs;
- the website, branding and the release tooling, which change what people see outside the
  browser, not in it;
- changes only development builds see, such as `run.sh` flags and demo modes;
- `lb-core` changes the browser doesn't use yet; the commit that uses them gets the note;
- fixes and follow-ups to something not released yet, since its own note already covers it. If
  the fix makes that note wrong, the release's notes are corrected when it is published
  (`LB_RELEASE_NOTES` on the release's first publish job).

## Licence headers

New source files start with the MPL-2.0 header:

```
This Source Code Form is subject to the terms of the Mozilla Public
License, v. 2.0. If a copy of the MPL was not distributed with this
file, You can obtain one at https://mozilla.org/MPL/2.0/.
```

## The minimal-patch rule (Chromium code)

Every line we change in Chromium must be rebased every 4 weeks, forever. In order of preference:

1. Turn it off with a **build flag** (`desktop/args/`).
2. Turn it off with a **default pref / feature flag**.
3. **Hide** it in the UI.
4. Only then **patch** Chromium code — keep patches small, one concern per patch, listed in
   `desktop/patches/series` (or, for engine code every Chromium platform needs,
   `chromium/patches/series`) with a one-line reason.

Our own features live in `chromium/lb/` and hook into Chromium through thin patches.

## Scope

Little Browser stays small on purpose. Before proposing a feature, check that
[docs/design.md](docs/design.md) and [docs/ux.md](docs/ux.md) don't already cover it. "An extension
can do it" is usually the answer for optional features.
