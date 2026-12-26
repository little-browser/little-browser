#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""The media check before a release (docs/media-check.md): opens media-check/index.html, served
from this machine, in a build of the browser, and reads its outcome over Chromium's DevTools
protocol: the codecs the engine decodes, Media Source Extensions, ClearKey and Widevine made to
answer a licence request, and picture-in-picture and fullscreen, judged for the platform.

    chromium/scripts/media_check.py desktop --app <Little Browser.app, or the Linux binary> [--profile <dir>] [--keep]
    chromium/scripts/media_check.py desktop --port <port>   # a browser started with --remote-debugging-port=<port>
    chromium/scripts/media_check.py android [--serial <device>]   # the installed app, over adb

desktop --app starts the build on a fresh profile (--profile keeps one), with the switches
desktop/platforms/<platform>.sh starts a dev build with, so a release's download of the Widevine
CDM is checked too, and quits it afterwards; --keep leaves it open afterwards, for the streaming
sites. android reaches the app's DevTools socket and the page through adb (ANDROID_HOME, or adb
on PATH). Common options: --platform (mac, win, linux-x64, linux-arm64, android,
android-emulator; by default this machine's, or the device's), --out <file> (the outcome as
JSON), --timeout <seconds> (the page's; default 180).
Prints each probe and "media check (<platform>): PASS" or "FAIL: ...", and exits 1 on a FAIL, or
with one line saying why when the check couldn't run.
On macOS the CDM's process must be the helper without library validation
(chromium/lb/browser/media/cdm_helper.h), as --lb-sidebar-demo=widevine checks in a dev build.
Tested by test_media_check.py; the page by test_media_check.js.
"""

import argparse
import base64
import http.client
import json
import os
import platform as this_machine
import plistlib
import shlex
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import urllib.request
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

PAGE_DIR = Path(__file__).resolve().parent / "media-check"
PLATFORMS = ("mac", "win", "linux-x64", "linux-arm64", "android", "android-emulator")
ANDROID_PACKAGE = "app.littlebrowser.browser"
# Chromium's Android app listens for DevTools on this abstract socket, or, when another browser
# holds the name, on it followed by _<pid> (chrome/browser/android/devtools_server.cc).
DEVTOOLS_SOCKET = "chrome_devtools_remote"
# What follows the helper's name in the CDM helper's executable (lb/browser/media/cdm_helper.h).
CDM_HELPER_SUFFIX = " (Plugin)"
DEFAULT_TIMEOUT = 180
# Seconds a DevTools request may take: the page's outcome is asked for a second at a time.
DEVTOOLS_TIMEOUT = 30
# Asked of the page over DevTools: window.lbMediaCheck, the promise check.js settles with the
# outcome, raced against a second, so the time the page gets stays the script's to bound;
# undefined while the page hasn't run check.js.
OUTCOME_EXPRESSION = ("window.lbMediaCheck === undefined ? undefined : Promise.race([window.lbMediaCheck, "
                      "new Promise((wake) => setTimeout(() => wake({ lbPending: true }), 1000))])")
# DevTools' HTTP endpoints are on this machine's loopback: the shell's proxy settings don't apply.
_direct = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def arch_from_machine(machine: str) -> str:
    """Our name for an architecture as platform.machine() gives it (arch_from_machine in lib.sh)."""
    name = machine.lower()
    if name in ("arm64", "aarch64"):
        return "arm64"
    if name in ("x86_64", "amd64"):
        return "x64"
    raise ValueError(f"unknown machine architecture {machine}")


def host_platform(system: str, machine: str) -> str:
    """The platform this machine's build is checked as."""
    if system == "Darwin":
        return "mac"
    if system == "Windows":
        return "win"
    if system == "Linux":
        return f"linux-{arch_from_machine(machine)}"
    raise ValueError(f"no desktop platform for {system}")


def android_platform(qemu_properties) -> str:
    """android-emulator when a device property says it is the SDK emulator (ro.kernel.qemu or
    ro.boot.qemu is 1), which has no Widevine, else android."""
    return "android-emulator" if any(p.strip() == "1" for p in qemu_properties) else "android"


def page_url(origin: str, platform: str) -> str:
    return f"{origin}/?platform={platform}"


class _QuietHandler(SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


def serve_page(directory: Path = PAGE_DIR):
    """Serves the check page from this machine's loopback on a free port, in a thread. The
    server's .origin is the page's origin; stop_serving stops it."""
    handler = lambda *args, **kwargs: _QuietHandler(*args, directory=str(directory), **kwargs)  # noqa: E731
    server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
    server.origin = f"http://127.0.0.1:{server.server_address[1]}"
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def stop_serving(server):
    server.shutdown()
    server.server_close()


def app_binary(path: Path) -> Path:
    """The executable to start: a macOS app's, named by its Info.plist, or the path itself."""
    if path.suffix == ".app" and path.is_dir():
        with open(path / "Contents" / "Info.plist", "rb") as f:
            return path / "Contents" / "MacOS" / plistlib.load(f)["CFBundleExecutable"]
    return path


def launch_flags(platform: str) -> list:
    """The switches a scripted start of the build takes besides its profile and DevTools port: no
    first-run or default-browser prompts; the component updater's first check 10 s in instead of
    a minute, which is when a fresh profile gets the Widevine CDM; and, as
    desktop/platforms/<platform>.sh's platform_run gives them to a dev build, the throwaway
    profile kept out of the machine's keychain (macOS would ask for it at every ad-hoc-signed
    rebuild; desktop/AGENTS.md) or keyring."""
    flags = ["--no-first-run", "--no-default-browser-check", "--component-updater=fast-update"]
    if platform == "mac":
        flags.append("--use-mock-keychain")
    elif platform.startswith("linux"):
        flags.append("--password-store=basic")
    return flags


def parse_active_port(text: str) -> int:
    """The port in a profile's DevToolsActivePort file, which Chromium writes once it listens
    when started with --remote-debugging-port=0: its first line."""
    first = text.strip().splitlines()[0] if text.strip() else ""
    if not first.isdigit():
        raise ValueError(f"no port in DevToolsActivePort: {text!r}")
    return int(first)


def exit_message(browser, log=None) -> str:
    """Why the browser just started is gone: its exit status, and the end of what it printed."""
    tail = ""
    if log is not None:
        log.seek(0)
        lines = log.read().decode(errors="replace").strip().splitlines()
        tail = "".join(f"\n  {line}" for line in lines[-10:])
    return (f"the browser exited with status {browser.returncode} before it listened for DevTools: "
            f"another instance open on the profile? (quit it, or use --port){tail}")


def wait_for_active_port(profile: Path, deadline: float, browser=None, log=None, sleep=time.sleep) -> int:
    """The DevTools port of the browser just started on `profile`, from the file it writes once
    it listens (--remote-debugging-port=0). With `browser`, its process, an exit is an error at
    once, with what it printed to `log`."""
    path = profile / "DevToolsActivePort"
    while True:
        if path.exists():
            try:
                return parse_active_port(path.read_text())
            except ValueError:
                pass
        if browser is not None and browser.poll() is not None:
            raise RuntimeError(exit_message(browser, log))
        if time.monotonic() > deadline:
            raise TimeoutError(f"the browser didn't write {path}: did it start?")
        sleep(0.2)


def devtools(port: int, path: str, method: str = "GET"):
    """A DevTools HTTP endpoint's JSON (/json, /json/version, PUT /json/new?<url>)."""
    request = urllib.request.Request(f"http://127.0.0.1:{port}{path}", method=method)
    with _direct.open(request, timeout=10) as response:
        return json.load(response)


def page_target(targets, origin: str):
    """The tab showing the check page among DevTools' targets (/json), or None."""
    for target in targets:
        if target.get("type") == "page" and target.get("url", "").startswith(origin + "/"):
            return target
    return None


def wait_for_page(port: int, origin: str, deadline: float, sleep=time.sleep):
    """The DevTools target of the check page, once the browser shows it: asked for again while
    DevTools don't answer yet (an app still starting) or list no such page."""
    failure = None
    while True:
        try:
            target = page_target(devtools(port, "/json"), origin)
            failure = None
        except (OSError, http.client.HTTPException) as e:
            target, failure = None, e
        if target:
            return target
        if time.monotonic() > deadline:
            if failure is not None:
                raise TimeoutError(f"the browser's DevTools never answered: {failure}") from failure
            raise TimeoutError("the browser never showed the check page")
        sleep(0.5)


def encode_frame(payload: bytes, mask: bytes, opcode: int = 1) -> bytes:
    """A WebSocket frame from a client (RFC 6455): one final frame, masked with `mask` (4 bytes)."""
    head = bytes([0x80 | opcode])
    length = len(payload)
    if length < 126:
        head += bytes([0x80 | length])
    elif length < 65536:
        head += bytes([0x80 | 126]) + struct.pack("!H", length)
    else:
        head += bytes([0x80 | 127]) + struct.pack("!Q", length)
    return head + mask + unmask(payload, mask)


def unmask(payload: bytes, mask: bytes) -> bytes:
    return bytes(b ^ mask[i % 4] for i, b in enumerate(payload))


class WebSocket:
    """The least of a WebSocket client that DevTools needs: a text message out, the next one in.
    `sock` is connected and past the handshake; `leftover` is what came with the handshake."""

    def __init__(self, sock, leftover: bytes = b""):
        self.sock = sock
        self.buffer = leftover

    @classmethod
    def connect(cls, url: str, timeout: float):
        parts = urllib.parse.urlsplit(url)
        sock = socket.create_connection((parts.hostname, parts.port), timeout=timeout)
        try:
            key = base64.b64encode(os.urandom(16)).decode()
            sock.sendall((f"GET {parts.path or '/'} HTTP/1.1\r\nHost: {parts.hostname}:{parts.port}\r\n"
                          f"Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\n"
                          "Sec-WebSocket-Version: 13\r\n\r\n").encode())
            response = b""
            while b"\r\n\r\n" not in response:
                chunk = sock.recv(4096)
                if not chunk:
                    raise ConnectionError("the DevTools socket closed during the handshake")
                response += chunk
            status, _, leftover = response.partition(b"\r\n\r\n")
            if b" 101 " not in status.split(b"\r\n", 1)[0]:
                raise ConnectionError(f"DevTools refused the WebSocket: {status.decode(errors='replace')}")
        except Exception:
            sock.close()
            raise
        return cls(sock, leftover)

    def _exact(self, count: int) -> bytes:
        while len(self.buffer) < count:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise ConnectionError("the DevTools socket closed")
            self.buffer += chunk
        data, self.buffer = self.buffer[:count], self.buffer[count:]
        return data

    def send(self, text: str):
        self.sock.sendall(encode_frame(text.encode(), os.urandom(4)))

    def recv(self) -> str:
        """The next text message, whole: fragments are joined, pings answered."""
        message = b""
        while True:
            head = self._exact(2)
            final, opcode = head[0] & 0x80, head[0] & 0x0F
            masked, length = head[1] & 0x80, head[1] & 0x7F
            if length == 126:
                length = struct.unpack("!H", self._exact(2))[0]
            elif length == 127:
                length = struct.unpack("!Q", self._exact(8))[0]
            mask = self._exact(4) if masked else None
            payload = self._exact(length)
            if mask:
                payload = unmask(payload, mask)
            if opcode == 8:
                raise ConnectionError("the DevTools socket closed")
            if opcode == 9:
                self.sock.sendall(encode_frame(payload, os.urandom(4), opcode=10))
                continue
            if opcode == 10:
                continue
            message += payload
            if final:
                return message.decode()

    def close(self):
        try:
            self.sock.sendall(encode_frame(b"", os.urandom(4), opcode=8))
        except OSError:
            pass
        self.sock.close()


def evaluate(ws: WebSocket, expression: str, call_id: int):
    """Runs `expression` in the page, awaiting a promise, and returns the value's RemoteObject
    ({"type": ..., "value": ...}); raises on a DevTools error or an exception in the page."""
    ws.send(json.dumps({"id": call_id, "method": "Runtime.evaluate",
                        "params": {"expression": expression, "awaitPromise": True, "returnByValue": True}}))
    while True:
        message = json.loads(ws.recv())
        if message.get("id") != call_id:
            continue  # an event
        if "error" in message:
            raise RuntimeError(f"DevTools: {message['error'].get('message', message['error'])}")
        result = message["result"]
        if "exceptionDetails" in result:
            details = result["exceptionDetails"]
            raise RuntimeError("the page threw: " + details.get("exception", {}).get("description", details.get("text", "?")))
        return result["result"]


def read_outcome(ws: WebSocket, timeout: float, sleep=time.sleep):
    """The page's outcome: window.lbMediaCheck, the promise check.js settles once every probe is
    done, asked for a second at a time (OUTCOME_EXPRESSION) while the page runs, and again while
    it hasn't started, for `timeout` seconds."""
    deadline = time.monotonic() + timeout
    call_id = 0
    while True:
        call_id += 1
        remote = evaluate(ws, OUTCOME_EXPRESSION, call_id)
        started = remote.get("type") != "undefined"
        if started and not (isinstance(remote.get("value"), dict) and remote["value"].get("lbPending")):
            return remote["value"]
        if time.monotonic() > deadline:
            raise TimeoutError(f"the page didn't finish within {timeout:g} s (--timeout)" if started
                               else "the page never ran the check: is it media-check/index.html?")
        if not started:
            sleep(0.5)


def judged(outcome: dict) -> dict:
    """The outcome with its failures and verdict recomputed from its required probes."""
    outcome["failures"] = [name for name in outcome["required"] if not outcome["results"].get(name, {}).get("ok")]
    outcome["pass"] = not outcome["failures"]
    return outcome


def helper_processes(ps_output: str, parent_pid) -> list:
    """The CDM helper processes of the browser with pid `parent_pid` in `ps -axo pid=,ppid=,comm=`
    output: its children whose executable ends in the helper's suffix."""
    found = []
    for line in ps_output.splitlines():
        parts = line.strip().split(None, 2)
        if len(parts) < 3:
            continue
        _, ppid, command = parts
        if command.endswith(CDM_HELPER_SUFFIX) and ppid == str(parent_pid):
            found.append(os.path.basename(command))
    return found


def parse_listener(lsof_output: str):
    """The pid `lsof -t` printed, or None."""
    for token in lsof_output.split():
        if token.isdigit():
            return int(token)
    return None


def listening_pid(port: int):
    """The process on this machine listening on a TCP port (a browser's DevTools), or None."""
    done = subprocess.run(["lsof", "-nP", "-t", f"-iTCP:{port}", "-sTCP:LISTEN"], capture_output=True, text=True)
    return parse_listener(done.stdout)


def cdm_helper_result(processes: list) -> dict:
    if processes:
        return {"ok": True, "detail": f"the CDM runs in {', '.join(sorted(set(processes)))}"}
    return {"ok": False, "detail": "no CDM helper process: the CDM isn't in the helper without library "
                                   "validation (desktop/patches/lb/cdm-helper.patch)"}


def with_cdm_helper(outcome: dict, platform: str, ps_output, parent_pid) -> dict:
    """On macOS, once Widevine works, the CDM's process must be the helper without library
    validation: adds that as a required result, from the children of the browser's process
    `parent_pid` in ps's output (`ps_output` gives it when asked). A FAIL when the browser's pid
    isn't known: any other browser's helper would pass for it."""
    if platform != "mac" or not outcome["results"].get("widevine", {}).get("ok"):
        return outcome
    if parent_pid is None:
        result = {"ok": False, "detail": "can't tell the browser's processes: nothing on this machine listens on its DevTools port"}
    else:
        result = cdm_helper_result(helper_processes(ps_output(), parent_pid))
    outcome["results"]["cdm_helper"] = result
    outcome["required"] = [*outcome["required"], "cdm_helper"]
    return judged(outcome)


def report_lines(outcome: dict) -> list:
    """The outcome as lines, as check.js's report: the browser, then a PASS, FAIL or info mark
    per probe in the order the page ran them (the script's own, cdm_helper, last), then the
    verdict."""
    lines = [f"{outcome.get('browser', 'a browser')} as {outcome['platform']}"]
    for name, result in outcome["results"].items():
        mark = ("PASS" if result.get("ok") else "FAIL") if name in outcome["required"] else "info"
        lines.append(f"{mark}  {name:<10} {result.get('detail', '')}")
    verdict = "PASS" if outcome["pass"] else "FAIL: " + ", ".join(outcome["failures"])
    lines.append(f"media check ({outcome['platform']}): {verdict}")
    return lines


def run_check(port: int, target: dict, timeout: float) -> dict:
    """The outcome of the check page open in the tab `target` (a DevTools target) of the
    browser whose DevTools listen on `port`, given `timeout` seconds."""
    ws = WebSocket.connect(target["webSocketDebuggerUrl"], DEVTOOLS_TIMEOUT)
    try:
        outcome = read_outcome(ws, timeout)
    finally:
        ws.close()
    outcome["browser"] = devtools(port, "/json/version").get("Browser", "?")
    return judged(outcome)


def quit_browser(browser: subprocess.Popen):
    browser.terminate()
    try:
        browser.wait(15)
    except subprocess.TimeoutExpired:
        browser.kill()
        browser.wait()


def check_desktop(args, out=print) -> dict:
    platform = args.platform or host_platform(this_machine.system(), this_machine.machine())
    server = serve_page()
    browser = profile = log = None
    try:
        if args.app:
            binary = app_binary(Path(args.app))
            if not binary.is_file():
                sys.exit(f"media_check: no browser executable at {binary}")
            profile = Path(args.profile) if args.profile else Path(tempfile.mkdtemp(prefix="lb-media-check-"))
            # Chromium leaves the file on the profile after a run: this run's is the one awaited.
            (profile / "DevToolsActivePort").unlink(missing_ok=True)
            log = tempfile.TemporaryFile()
            browser = subprocess.Popen([str(binary), f"--user-data-dir={profile}", "--remote-debugging-port=0", *launch_flags(platform)],
                                       stdout=log, stderr=subprocess.STDOUT)
            port = wait_for_active_port(profile, time.monotonic() + 60, browser, log)
        else:
            port = args.port
        target = devtools(port, "/json/new?" + page_url(server.origin, platform), method="PUT")
        outcome = run_check(port, target, args.timeout)
        ps = lambda: subprocess.run(["ps", "-axo", "pid=,ppid=,comm="], capture_output=True, text=True, check=True).stdout  # noqa: E731
        if browser:
            parent = browser.pid
        else:
            parent = listening_pid(port) if platform == "mac" else None
        return with_cdm_helper(outcome, platform, ps, parent)
    finally:
        if browser and args.keep:
            out(f"the browser stays open, with the profile {profile}: quit it when done (the check page's server "
                "stops with this script, so its report lasts until the tab reloads; --out keeps it)")
        elif browser:
            quit_browser(browser)
        if profile and not args.profile and not (browser and args.keep):
            shutil.rmtree(profile, ignore_errors=True)
        if log:
            log.close()
        stop_serving(server)


def adb_path() -> str:
    """adb: on PATH, or in the SDK ANDROID_HOME or ANDROID_SDK_ROOT names (android/README.md)."""
    found = shutil.which("adb")
    if found:
        return found
    for name in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        if os.environ.get(name):
            candidate = Path(os.environ[name]) / "platform-tools" / "adb"
            if candidate.is_file():
                return str(candidate)
    sys.exit("media_check: no adb: put the SDK's platform-tools on PATH or set ANDROID_HOME")


def parse_forward_port(output: str) -> int:
    """The port adb chose for `adb forward tcp:0 ...`, which it prints."""
    for token in output.split():
        if token.isdigit():
            return int(token)
    raise ValueError(f"adb forward tcp:0 printed no port: {output!r}")


def devtools_socket(proc_net_unix: str, pid: str) -> str:
    """The abstract socket the app's DevTools listen on, among the device's (/proc/net/unix):
    DEVTOOLS_SOCKET followed by _<pid>, the app's, when another browser holds the plain name,
    else the plain name; "" while neither is there."""
    names = set()
    for line in proc_net_unix.splitlines():
        fields = line.split()
        if fields and fields[-1].startswith("@" + DEVTOOLS_SOCKET):
            names.add(fields[-1][1:])
    with_pid = f"{DEVTOOLS_SOCKET}_{pid}"
    if pid and with_pid in names:
        return with_pid
    return DEVTOOLS_SOCKET if DEVTOOLS_SOCKET in names else ""


def wait_for_devtools(run_adb, deadline: float, sleep=time.sleep, version=None) -> int:
    """The port on this machine that adb forwards to the app's DevTools, once the app listens:
    its socket found among the device's (devtools_socket), forwarded, and asked which package it
    serves (/json/version), since the plain name may be another browser's; one that isn't the
    app's is let go of and the device looked at again. The forward is the caller's to remove."""
    version = version or (lambda port: devtools(port, "/json/version"))
    why = "the app never listened for DevTools: is it installed, and did it start?"
    while True:
        pid = run_adb("shell", "pidof", "-s", ANDROID_PACKAGE, check=False).strip()
        name = devtools_socket(run_adb("shell", "cat", "/proc/net/unix"), pid)
        if name:
            port = parse_forward_port(run_adb("forward", "tcp:0", f"localabstract:{name}"))
            try:
                package = version(port).get("Android-Package", ANDROID_PACKAGE)
            except (OSError, http.client.HTTPException) as e:
                package, why = None, f"the app's DevTools didn't answer: {e}"
            if package == ANDROID_PACKAGE:
                return port
            run_adb("forward", "--remove", f"tcp:{port}", check=False)
            if package:
                why = f"the DevTools socket {name} is {package}'s, and {ANDROID_PACKAGE} opened none"
        if time.monotonic() > deadline:
            raise TimeoutError(why)
        sleep(0.5)


def check_android(args) -> dict:
    adb = [adb_path()] + (["-s", args.serial] if args.serial else [])

    def run_adb(*command, check=True) -> str:
        done = subprocess.run([*adb, *command], capture_output=True, text=True)
        if check and done.returncode:
            sys.exit(f"media_check: adb {' '.join(command)} failed: {done.stderr.strip() or done.stdout.strip()}")
        return done.stdout

    platform = args.platform or android_platform(run_adb("shell", "getprop", name) for name in ("ro.kernel.qemu", "ro.boot.qemu"))
    server = serve_page()
    device_port = server.server_address[1]
    forwarded = None
    try:
        # The device reaches this machine's page at the same loopback port, and this machine the
        # app's DevTools socket at a port adb picks.
        run_adb("reverse", f"tcp:{device_port}", f"tcp:{device_port}")
        url = page_url(server.origin, platform)
        started = run_adb("shell", f"am start -a android.intent.action.VIEW -d {shlex.quote(url)} {ANDROID_PACKAGE}")
        if "Error" in started:  # an intent am couldn't deliver (the app isn't installed), whatever its status
            sys.exit(f"media_check: am start: {started.strip()}")
        deadline = time.monotonic() + 60
        forwarded = wait_for_devtools(run_adb, deadline)
        target = wait_for_page(forwarded, server.origin, deadline)
        return run_check(forwarded, target, args.timeout)
    finally:
        if forwarded:
            run_adb("forward", "--remove", f"tcp:{forwarded}", check=False)
        run_adb("reverse", "--remove", f"tcp:{device_port}", check=False)
        stop_serving(server)


def parse_args(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    where = parser.add_subparsers(dest="where", required=True)
    desktop = where.add_parser("desktop", help="a macOS or Linux build")
    browser = desktop.add_mutually_exclusive_group(required=True)
    browser.add_argument("--app", help="the app or binary to start on a fresh profile")
    browser.add_argument("--port", type=int, help="a running browser's --remote-debugging-port")
    desktop.add_argument("--profile", help="with --app: the profile to start on, kept afterwards")
    desktop.add_argument("--keep", action="store_true", help="with --app: leave the browser open afterwards")
    android = where.add_parser("android", help="the app installed on a device or emulator, over adb")
    android.add_argument("--serial", help="the device, as adb devices lists it")
    for sub in (desktop, android):
        sub.add_argument("--platform", choices=PLATFORMS, help="check as this platform (default: this machine's, or the device's)")
        sub.add_argument("--out", help="write the outcome as JSON here")
        sub.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT, help=f"seconds the page gets (default {DEFAULT_TIMEOUT})")
    return parser.parse_args(argv)


def main(argv=None) -> int:
    args = parse_args(argv)
    try:
        outcome = check_desktop(args) if args.where == "desktop" else check_android(args)
    except (OSError, RuntimeError, ValueError) as e:  # the check couldn't run: say why, in a line
        sys.exit(f"media_check: {e}")
    for line in report_lines(outcome):
        print(line)
    if args.out:
        Path(args.out).write_text(json.dumps(outcome, indent=2) + "\n")
    return 0 if outcome["pass"] else 1


if __name__ == "__main__":
    sys.exit(main())
