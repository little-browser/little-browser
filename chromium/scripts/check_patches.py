#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Checks that our patch series applies to a clean tree, without re-fetching it.

    chromium/scripts/check_patches.py [--platform NAME] [--keep DIR] [--refresh]

For every file our series (chromium/patches/series, then desktop/patches/series) or the platform's
ungoogled-chromium series touch, rebuilds the file as fetch.sh sees it just before our patches:
taken from the pinned Chromium tarball in desktop/build/download_cache, then patched by
ungoogled-chromium's core series and the platform's (minus desktop/patches/ungoogled-exclude.txt),
with our carried copies of the platform's patches (desktop/carried/<platform>/patches) in place of
its own. Fails if a platform patch doesn't apply: when the platform's repo is pinned to an older
release than the core's, that is a patch to rebase into the carried folder. Then applies our two
series for that platform (default mac; desktop/platforms/) with the same `patch` flags as
ungoogled's patches.py and fails on any rejected hunk, fuzz or offset. Last, fails on what lib.sh's
check_platform_tag (fetch.sh's check) says of the platform's pinned tag and our carried copies:
copies made for another tag than the pinned one (their TAG file), or kept once its repo has
tagged the release; the patches are still checked, and ours refreshed, first.

This is the check for a new or regenerated patch: `git apply --check -R` against build/src can't
catch a patch made from the wrong base, because build/src already has every patch in it.
With --keep DIR, the clean bases are left in DIR/base (good bases for writing a patch: diff them
against your edited copy) and the result in DIR/patched.

With --refresh, the line numbers of our hunks that apply only at an offset are rewritten in the
patch files first (what a Chromium bump mostly needs). Hunks that need fuzz or are rejected, and
moved ones whose text is in the file more than once, are left for a person and still fail.
"""

import argparse
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile

CHROMIUM = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DESKTOP = os.path.join(os.path.dirname(CHROMIUM), "desktop")
PATCH_FLAGS = ["-p1", "--ignore-whitespace", "--no-backup-if-mismatch", "--forward"]
# Without --verbose, macOS's patch doesn't report fuzz or offsets; GNU patch reports them anyway.
STRICT_FLAGS = ["--verbose"]
FUZZ_OR_OFFSET = re.compile(r"^Hunk #\d+ succeeded at \d+ (with fuzz|\(offset)", re.MULTILINE)


def read_list(path):
    """Lines of a series or exclude file, without comments and blank lines."""
    entries = []
    with open(path) as f:
        for line in f:
            line = line.split("#", 1)[0].strip()
            if line:
                entries.append(line)
    return entries


PLATFORM_TAG = re.compile(r"#\s*\[([A-Za-z0-9_-]+)\]")


def read_series(path, platform=None):
    """(patch path, platform tag or None) for each entry of a series, in order. With a platform,
    only the entries for it: untagged ones, those tagged with it, and on a desktop platform those
    tagged [desktop] (as chromium/scripts/lib.sh's series_for)."""
    entries = []
    with open(path) as f:
        for line in f:
            stripped = line.strip()
            if not stripped or stripped.startswith("#"):
                continue
            name = stripped.split("#", 1)[0].strip()
            tag = PLATFORM_TAG.search(stripped)
            tag = tag.group(1) if tag else None
            if (platform is None or tag in (None, platform)
                    or (tag == "desktop" and platform != "android")):
                entries.append((name, tag))
    return entries


def platform_repo(platform):
    """The platform's ungoogled-chromium repo (PLATFORM_REPO in desktop/platforms/<name>.sh)."""
    path = os.path.join(DESKTOP, "platforms", f"{platform}.sh")
    if not os.path.exists(path):
        sys.exit(f"no desktop platform {platform!r} ({path})")
    with open(path) as f:
        match = re.search(r'^PLATFORM_REPO="([^"]+)"', f.read(), re.MULTILINE)
    if not match:
        sys.exit(f"{path} doesn't set PLATFORM_REPO")
    return match.group(1)


LIB_SH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "lib.sh")


def platform_tag_problem(platform):
    """What lib.sh's check_platform_tag, which fetch.sh runs, says about the platform's pinned tag
    and our carried copies of its patches (a tag for neither the release nor an older one, copies
    made for another tag, or copies of a repo that has caught up), or None. Its own rule, on the
    pins as the build reads them (sourced), so the two can't disagree."""
    result = subprocess.run(
        ["bash", "-c", 'source "$1" && source "$2" && source "$3" && '
         'check_platform_tag "${PLATFORM_TAG:-}" "${UNGOOGLED_TAG:-}" "${PLATFORM_LABEL:-$4}" "$5"',
         "check_platform_tag", LIB_SH, os.path.join(CHROMIUM, "VERSIONS"),
         os.path.join(DESKTOP, "platforms", f"{platform}.sh"), platform,
         os.path.join(DESKTOP, "carried", platform)],
        capture_output=True, text=True)
    if result.returncode == 0:
        return None
    return (result.stderr.strip() or result.stdout.strip()
            or f"check_platform_tag failed for {platform}").removeprefix("error: ")


def versions():
    values = {}
    for line in open(os.path.join(CHROMIUM, "VERSIONS")):
        if "=" in line and not line.lstrip().startswith("#"):
            key, value = line.strip().split("=", 1)
            values[key] = value
    return values


HUNK_HEADER = re.compile(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)((?:,\d+)?) @@")


def file_chunks(patch_text):
    """Splits a patch into (target path, chunk text) per file."""
    lines = patch_text.splitlines(keepends=True)
    chunks, current = [], None
    i = 0
    while i < len(lines):
        line = lines[i]
        if line.startswith("--- ") and i + 1 < len(lines) and lines[i + 1].startswith("+++ "):
            target = lines[i + 1][4:].split("\t")[0].strip()
            if target == "/dev/null":
                target = line[4:].split("\t")[0].strip()
            target = re.sub(r"^[ab]/", "", target)
            current = [target, [line, lines[i + 1]]]
            chunks.append(current)
            i += 2
            continue
        if line.startswith("diff ") or line.startswith("Index:"):
            current = None
        elif current is not None:
            current[1].append(line)
        i += 1
    return [(target, "".join(text)) for target, text in chunks]


def run_patch(tree, text, strict):
    """Applies one file's chunk to the tree: the patch program's exit code and output."""
    with tempfile.NamedTemporaryFile("w", suffix=".patch", delete=False) as f:
        f.write(text)
        path = f.name
    try:
        # Like ungoogled's patches.py: PATCH_BIN picks the patch program.
        command = [os.environ.get("PATCH_BIN", "patch"), *PATCH_FLAGS]
        if strict:
            command += STRICT_FLAGS
        result = subprocess.run([*command, "-i", path, "-d", tree], capture_output=True, text=True)
    finally:
        os.unlink(path)
    return result.returncode, result.stdout + result.stderr


def apply_chunk(tree, label, text, strict):
    """Applies one file's chunk. Returns an error message, or None."""
    returncode, output = run_patch(tree, text, strict)
    if returncode != 0:
        return f"{label}: failed\n{output}"
    if strict and FUZZ_OR_OFFSET.search(output):
        return f"{label}: applies only with fuzz or an offset\n{output}"
    return None


def hunk_places(file_lines, body, old_count):
    """The line numbers in the file where the hunk's old lines are. Whitespace amounts don't count,
    as for `patch --ignore-whitespace`."""
    old = []
    for line in body:
        if len(old) == old_count:
            break
        if not line.startswith(("+", "\\")):
            old.append(" ".join(line[1:].split()))
    return [i + 1 for i in range(len(file_lines) - len(old) + 1) if file_lines[i:i + len(old)] == old]


def refreshed_chunk(tree, target, text):
    """The chunk with the line numbers its moved hunks apply at. None if there is nothing to
    refresh, or a person should look: a hunk is rejected or needs fuzz, or a moved one's text is in
    the file more than once, so `patch` may have picked the wrong place. Leaves the tree alone."""
    source = os.path.join(tree, target)
    if not os.path.isfile(source):
        return None
    with tempfile.TemporaryDirectory(prefix="lb-refresh-") as work:
        def try_patch(chunk):
            copy = os.path.join(work, target)
            os.makedirs(os.path.dirname(copy), exist_ok=True)
            shutil.copyfile(source, copy)
            return run_patch(work, chunk, strict=True)

        returncode, output = try_patch(text)
        if returncode != 0 or "with fuzz" in output or not FUZZ_OR_OFFSET.search(output):
            return None
        with open(source, errors="replace") as f:
            file_lines = [" ".join(line.split()) for line in f]
        lines = text.splitlines(keepends=True)
        for i, line in enumerate(lines):
            header = HUNK_HEADER.match(line)
            if not header:
                continue
            old_count = int(header[2]) if header[2] else 1
            places = hunk_places(file_lines, lines[i + 1:], old_count)
            if int(header[1]) in places:
                continue
            if len(places) != 1:
                return None
            # Where the text is, not what `patch` says: macOS's counts a hunk's offset from the
            # hunk before it, GNU's from the patch's own line number.
            offset = places[0] - int(header[1])
            old_size = f",{header[2]}" if header[2] else ""
            lines[i] = (f"@@ -{int(header[1]) + offset}{old_size} "
                        f"+{int(header[3]) + offset}{header[4]} @@" + line[header.end():])
        fresh = "".join(lines)
        returncode, output = try_patch(fresh)
        return fresh if returncode == 0 and not FUZZ_OR_OFFSET.search(output) else None


def patch_path(patches_dirs, name):
    """The first of the folders that has the patch: a carried copy before the repo's own."""
    for patches_dir in patches_dirs:
        path = os.path.join(patches_dir, name)
        if os.path.exists(path):
            return path
    return os.path.join(patches_dirs[-1], name)


def platform_series(platform, repo):
    """The platform repo's patch folders, carried copies first, and its series."""
    dirs = [os.path.join(DESKTOP, "carried", platform, "patches"),
            os.path.join(DESKTOP, "third_party", repo, "patches")]
    return dirs, read_list(patch_path(dirs, "series"))


def apply_series(tree, patches_dir, series, wanted, excluded, strict, refresh=False):
    errors = []
    patches_dirs = patches_dir if isinstance(patches_dir, list) else [patches_dir]
    for name in series:
        if name in excluded:
            continue
        path = patch_path(patches_dirs, name)
        with open(path, errors="replace") as f:
            text = f.read()
        for target, chunk in file_chunks(text):
            if target in wanted:
                if refresh and (fresh := refreshed_chunk(tree, target, chunk)):
                    with open(path) as f:
                        patch_text = f.read()
                    with open(path, "w") as f:
                        f.write(patch_text.replace(chunk, fresh, 1))
                    print(f"refreshed {name} -> {target}")
                    chunk = fresh
                if error := apply_chunk(tree, f"{name} -> {target}", chunk, strict):
                    errors.append(error)
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--platform", default="mac", help="the desktop platform (default: mac)")
    parser.add_argument("--keep", help="keep the clean bases and the result in this folder")
    parser.add_argument("--refresh", action="store_true",
                        help="rewrite the line numbers of our hunks that apply only at an offset")
    args = parser.parse_args()

    # The shared engine series first, then the desktop one, as fetch.sh applies them.
    ours = [(patches_dir, name)
            for patches_dir in (os.path.join(CHROMIUM, "patches"), os.path.join(DESKTOP, "patches"))
            for name, _ in read_series(os.path.join(patches_dir, "series"), args.platform)]
    repo = platform_repo(args.platform)
    # Reported with the rest at the end: the platform's patches are still checked, and ours
    # refreshed, so a bump whose platform tag moved gets both.
    tag_problem = platform_tag_problem(args.platform)
    wanted = set()
    for patches_dir, name in ours:
        wanted.update(t for t, _ in file_chunks(open(os.path.join(patches_dir, name)).read()))
    # Every file the platform's own patches touch too, so the whole platform series is checked.
    platform_dirs, series = platform_series(args.platform, repo)
    excluded = set(read_list(os.path.join(DESKTOP, "patches", "ungoogled-exclude.txt")))
    for name in series:
        if name not in excluded:
            text = open(patch_path(platform_dirs, name), errors="replace").read()
            wanted.update(t for t, _ in file_chunks(text))

    version = versions()["CHROMIUM_VERSION"]
    tarball = os.path.join(DESKTOP, "build", "download_cache", f"chromium-{version}-lite.tar.xz")
    if not os.path.exists(tarball):
        sys.exit(f"missing {tarball}: run desktop/scripts/fetch.sh once to download it")

    work = args.keep or tempfile.mkdtemp(prefix="lb-check-patches-")
    try:
        check(work, ours, wanted, tarball, version, args.platform, repo, args.refresh, tag_problem)
    finally:
        if not args.keep:
            shutil.rmtree(work, ignore_errors=True)


def tar_members(tarball):
    """Opens the tarball (with a parallel xz when there is one) and yields its file members."""
    xz = shutil.which("xz")
    if xz:
        proc = subprocess.Popen([xz, "-T0", "-dc", tarball], stdout=subprocess.PIPE)
        tar = tarfile.open(fileobj=proc.stdout, mode="r|")
    else:
        proc, tar = None, tarfile.open(tarball, mode="r|xz")
    try:
        for member in tar:
            tar.members = []  # TarFile keeps every member it has read: a few hundred MB here
            yield tar, member
    finally:
        tar.close()
        if proc:
            proc.stdout.close()
            proc.wait()


def check(work, ours, wanted, tarball, version, platform, platform_repo_name,
          refresh=False, tag_problem=None):
    base = os.path.join(work, "base")
    shutil.rmtree(base, ignore_errors=True)
    os.makedirs(base)

    # 1. The files from the tarball (some are created by ungoogled's patches instead).
    prefix = f"chromium-{version}/"
    for tar, member in tar_members(tarball):
        if member.isfile() and member.name.startswith(prefix):
            rel = member.name[len(prefix):]
            if rel in wanted:
                dest = os.path.join(base, rel)
                os.makedirs(os.path.dirname(dest), exist_ok=True)
                with tar.extractfile(member) as src, open(dest, "wb") as out:
                    shutil.copyfileobj(src, out)

    # 2. ungoogled-chromium's core and platform series, as fetch.sh applies them.
    excluded = set(read_list(os.path.join(DESKTOP, "patches", "ungoogled-exclude.txt")))
    core = os.path.join(DESKTOP, "third_party", "ungoogled-chromium", "patches")
    errors = apply_series(base, core, read_list(os.path.join(core, "series")), wanted, excluded,
                          strict=False)
    if errors:
        sys.exit("ungoogled-chromium's own patches failed (wrong checkout?):\n" + "\n".join(errors))
    platform_dirs, series = platform_series(platform, platform_repo_name)
    errors = apply_series(base, platform_dirs, series, wanted, excluded, strict=False)
    if errors:
        sys.exit(f"{platform_repo_name}'s patches failed. Its repo pinned to an older release than "
                 f"ungoogled-chromium's (chromium/VERSIONS)? Then put a copy rebased for this one in "
                 f"desktop/carried/{platform}/patches, at the same path, and the pinned tag in "
                 f"desktop/carried/{platform}/TAG:\n" + "\n".join(errors + ([tag_problem] if tag_problem else [])))

    # 3. Our series, strictly.
    patched = os.path.join(work, "patched")
    shutil.rmtree(patched, ignore_errors=True)
    shutil.copytree(base, patched)
    errors = []
    for patches_dir in dict.fromkeys(d for d, _ in ours):
        series = [name for d, name in ours if d == patches_dir]
        errors += apply_series(patched, patches_dir, series, wanted, set(), strict=True,
                               refresh=refresh)
    if errors:
        print("\n".join(errors), file=sys.stderr)
    if tag_problem:
        print(tag_problem, file=sys.stderr)
    if errors or tag_problem:
        sys.exit(f"{len(errors) + bool(tag_problem)} problem(s) in chromium/patches/series, "
                 f"desktop/patches/series and the platform's pinned tag")
    print(f"OK: {len(ours)} patches apply cleanly to {len(wanted)} files")


if __name__ == "__main__":
    main()
