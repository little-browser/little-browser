#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests of media_check.py, the media check's driver: the platform it checks as, the check page
it serves, the browser started on a profile and the app reached over adb, DevTools' HTTP
endpoints, targets and WebSocket, the page's outcome and its time, the CDM helper on macOS and
the report. The page's own logic is tested by test_media_check.js.
python3 -I -m unittest discover -s chromium/scripts -p 'test_media_check.py'"""

import contextlib
import http.client
import http.server
import io
import json
import os
import re
import socket
import struct
import subprocess
import tempfile
import threading
import unittest
import urllib.error
import urllib.request
from pathlib import Path
from unittest import mock

import media_check as mc

# The probes in the order the page runs them, which its results keep.
RUN_ORDER = ("secure", "h264", "aac", "vp9", "av1", "opus", "hevc", "hls", "mse", "clearkey", "widevine", "pip", "fullscreen")


class FakeSocket:
    """A socket that hands out the bytes it was given and keeps what was sent to it."""

    def __init__(self, incoming: bytes):
        self.incoming = incoming
        self.sent = b""
        self.closed = False

    def recv(self, count):
        chunk, self.incoming = self.incoming[:count], self.incoming[count:]
        return chunk

    def sendall(self, data):
        self.sent += data

    def close(self):
        self.closed = True


def server_frame(payload: bytes, opcode: int = 1, final: bool = True) -> bytes:
    """A frame as a server sends it: unmasked, with the length in the form its size needs."""
    head = bytes([(0x80 if final else 0) | opcode])
    if len(payload) < 126:
        head += bytes([len(payload)])
    elif len(payload) < 65536:
        head += bytes([126]) + struct.pack("!H", len(payload))
    else:
        head += bytes([127]) + struct.pack("!Q", len(payload))
    return head + payload


def client_frames(data: bytes):
    """The frames a client sent, decoded: (opcode, payload) each."""
    frames = []
    while data:
        opcode = data[0] & 0x0F
        length = data[1] & 0x7F
        offset = 2
        if length == 126:
            length, offset = struct.unpack("!H", data[2:4])[0], 4
        elif length == 127:
            length, offset = struct.unpack("!Q", data[2:10])[0], 10
        assert data[1] & 0x80, "a client's frame is masked"
        mask = data[offset:offset + 4]
        payload = mc.unmask(data[offset + 4:offset + 4 + length], mask)
        frames.append((opcode, payload))
        data = data[offset + 4 + length:]
    return frames


def outcome(platform="mac", **results):
    """A page outcome for a platform as check.js makes it: every required probe ok unless given
    otherwise and HEVC reported missing, in the order the page runs the probes."""
    required = [name for name in RUN_ORDER if name not in ("hevc", "hls", "widevine")]
    if platform in ("mac", "win", "linux-x64", "android"):
        required.append("widevine")
    all_results = {}
    for name in RUN_ORDER:
        if name in required:
            all_results[name] = {"ok": True, "detail": f"{name} fine"}
        elif name == "hevc":
            all_results[name] = {"ok": False, "detail": "no hardware"}
    all_results.update(results)
    return mc.judged({"platform": platform, "required": required, "results": all_results})


class PlatformTest(unittest.TestCase):
    def test_architectures_are_arm64_and_x64_whatever_the_machine_says(self):
        for machine, arch in (("arm64", "arm64"), ("aarch64", "arm64"), ("x86_64", "x64"), ("AMD64", "x64")):
            self.assertEqual(mc.arch_from_machine(machine), arch)
        with self.assertRaisesRegex(ValueError, "unknown machine architecture i686"):
            mc.arch_from_machine("i686")

    def test_this_machines_platform(self):
        self.assertEqual(mc.host_platform("Darwin", "arm64"), "mac")
        self.assertEqual(mc.host_platform("Darwin", "x86_64"), "mac")
        self.assertEqual(mc.host_platform("Windows", "AMD64"), "win")
        self.assertEqual(mc.host_platform("Linux", "x86_64"), "linux-x64")
        self.assertEqual(mc.host_platform("Linux", "aarch64"), "linux-arm64")
        with self.assertRaisesRegex(ValueError, "no desktop platform for FreeBSD"):
            mc.host_platform("FreeBSD", "amd64")

    def test_an_android_device_is_the_emulator_when_a_qemu_property_says_so(self):
        self.assertEqual(mc.android_platform(["1\n", ""]), "android-emulator")
        self.assertEqual(mc.android_platform(["", "1\r\n"]), "android-emulator")
        self.assertEqual(mc.android_platform(["", ""]), "android")
        self.assertEqual(mc.android_platform(iter(["0\n", "\n"])), "android")

    def test_the_script_offers_exactly_the_platforms_the_page_knows(self):
        page = (Path(__file__).parent / "media-check" / "check.js").read_text()
        block = page.split("const PLATFORMS = Object.freeze({", 1)[1].split("});", 1)[0]
        keys = re.findall(r"^\s*'?([\w-]+)'?:", block, re.MULTILINE)
        self.assertEqual(len(keys), 6)
        self.assertEqual(sorted(keys), sorted(mc.PLATFORMS))

    def test_a_scripted_start_keeps_the_profile_out_of_the_keychain_or_keyring_as_the_platform_entries_do(self):
        common = ["--no-first-run", "--no-default-browser-check", "--component-updater=fast-update"]
        self.assertEqual(mc.launch_flags("mac"), [*common, "--use-mock-keychain"])
        for linux in ("linux-x64", "linux-arm64"):
            self.assertEqual(mc.launch_flags(linux), [*common, "--password-store=basic"])
        self.assertEqual(mc.launch_flags("win"), common)


class PageServerTest(unittest.TestCase):
    def test_the_page_and_its_script_are_served_from_loopback_only(self):
        server = mc.serve_page()
        try:
            self.assertRegex(server.origin, r"^http://127\.0\.0\.1:\d+$")
            with urllib.request.urlopen(mc.page_url(server.origin, "mac")) as response:
                page = response.read().decode()
            self.assertIn('<script src="check.js">', page)
            self.assertIn("LBMediaCheck.attach(window)", page)
            with urllib.request.urlopen(server.origin + "/check.js") as response:
                self.assertIn("window.LBMediaCheck", response.read().decode())
        finally:
            mc.stop_serving(server)

    def test_the_page_url_names_the_platform(self):
        self.assertEqual(mc.page_url("http://127.0.0.1:4242", "android-emulator"), "http://127.0.0.1:4242/?platform=android-emulator")


class BrowserTest(unittest.TestCase):
    def test_a_mac_apps_executable_is_named_by_its_plist_and_a_binary_is_itself(self):
        with tempfile.TemporaryDirectory() as folder:
            app = Path(folder) / "Little Browser.app"
            (app / "Contents" / "MacOS").mkdir(parents=True)
            (app / "Contents" / "Info.plist").write_bytes(
                b'<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>'
                b"<key>CFBundleExecutable</key><string>Little Browser</string></dict></plist>")
            self.assertEqual(mc.app_binary(app), app / "Contents" / "MacOS" / "Little Browser")
            binary = Path(folder) / "little-browser"
            self.assertEqual(mc.app_binary(binary), binary)

    def test_the_devtools_port_is_the_first_line_of_the_profiles_file(self):
        self.assertEqual(mc.parse_active_port("61234\n/devtools/browser/abc-def\n"), 61234)
        for text in ("", "\n", "/devtools/browser/abc\n", "soon"):
            with self.assertRaisesRegex(ValueError, "no port in DevToolsActivePort"):
                mc.parse_active_port(text)

    def test_waiting_for_the_port_reads_it_once_written_whole(self):
        with tempfile.TemporaryDirectory() as profile:
            path = Path(profile) / "DevToolsActivePort"
            path.write_text("")  # being written
            threading.Timer(0.3, lambda: path.write_text("5555\n/devtools/browser/x\n")).start()
            self.assertEqual(mc.wait_for_active_port(Path(profile), mc.time.monotonic() + 5), 5555)
            with self.assertRaisesRegex(TimeoutError, "didn't write .*DevToolsActivePort"):
                mc.wait_for_active_port(Path(profile) / "none", mc.time.monotonic() - 1)

    def test_a_browser_that_exits_before_it_listens_is_an_error_at_once_with_what_it_printed(self):
        with tempfile.TemporaryDirectory() as profile, tempfile.TemporaryFile() as log:
            log.write(b"[1:1:ERROR:process_singleton_posix.cc] Failed to create socket\nbye\n")
            gone = mock.Mock(**{"poll.return_value": 21}, returncode=21)
            slept = []
            with self.assertRaisesRegex(RuntimeError, r"(?s)exited with status 21 before it listened for DevTools: another instance open on the profile\? \(quit it, or use --port\)\n  \[1:1:ERROR:process_singleton_posix.cc\] Failed to create socket\n  bye$"):
                mc.wait_for_active_port(Path(profile), mc.time.monotonic() + 5, gone, log, sleep=slept.append)
            self.assertEqual(slept, [])
            running = mock.Mock(**{"poll.return_value": None})
            threading.Timer(0.2, lambda: (Path(profile) / "DevToolsActivePort").write_text("7\n/devtools/browser/x\n")).start()
            self.assertEqual(mc.wait_for_active_port(Path(profile), mc.time.monotonic() + 5, running, None), 7)
            self.assertEqual(mc.exit_message(mock.Mock(returncode=1)), "the browser exited with status 1 before it listened for DevTools: another instance open on the profile? (quit it, or use --port)")

    def test_the_check_pages_tab_is_the_page_target_at_our_origin(self):
        targets = [
            {"type": "page", "url": "http://127.0.0.1:62940/?platform=mac", "webSocketDebuggerUrl": "ws://127.0.0.1:9/devtools/page/A"},
            {"type": "page", "url": "http://127.0.0.1:62940/?platform=mac", "webSocketDebuggerUrl": "ws://127.0.0.1:9/devtools/page/B"},
        ]
        self.assertEqual(mc.page_target(targets, "http://127.0.0.1:62940")["webSocketDebuggerUrl"], "ws://127.0.0.1:9/devtools/page/A")
        self.assertIsNone(mc.page_target([{"type": "page", "url": "http://127.0.0.1:6294/?platform=mac"}], "http://127.0.0.1:62940"))
        self.assertIsNone(mc.page_target([{"type": "service_worker", "url": "http://127.0.0.1:62940/sw.js"}], "http://127.0.0.1:62940"))
        self.assertIsNone(mc.page_target([{"type": "page", "url": "chrome://newtab/"}, {"type": "page"}], "http://127.0.0.1:62940"))

    def test_adbs_forwarded_port_is_read_from_what_it_prints(self):
        self.assertEqual(mc.parse_forward_port("39651\n"), 39651)
        self.assertEqual(mc.parse_forward_port("* daemon started successfully\n39651\n"), 39651)
        with self.assertRaisesRegex(ValueError, "printed no port"):
            mc.parse_forward_port("error: device offline\n")

    def test_the_browser_quits_on_terminate_or_is_killed_when_it_will_not(self):
        polite = mock.Mock()
        mc.quit_browser(polite)
        self.assertEqual(polite.method_calls, [mock.call.terminate(), mock.call.wait(15)])
        stubborn = mock.Mock(**{"wait.side_effect": [subprocess.TimeoutExpired("browser", 15), None]})
        mc.quit_browser(stubborn)
        self.assertEqual(stubborn.method_calls, [mock.call.terminate(), mock.call.wait(15), mock.call.kill(), mock.call.wait()])


class _Recording(http.server.BaseHTTPRequestHandler):
    """A DevTools HTTP stand-in: answers any GET or PUT with JSON naming the method, and keeps
    what was asked."""
    seen = []

    def _answer(self):
        self.seen.append((self.command, self.path))
        body = json.dumps({"got": self.command}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    do_GET = do_PUT = _answer

    def log_message(self, *args):
        pass


class DevToolsTest(unittest.TestCase):
    def test_devtools_asks_loopback_with_the_method_whatever_proxy_the_shell_has(self):
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), _Recording)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        port = server.server_address[1]
        try:
            proxied = {"http_proxy": "http://127.0.0.1:1", "HTTP_PROXY": "http://127.0.0.1:1", "no_proxy": "", "NO_PROXY": ""}
            with mock.patch.dict(os.environ, proxied):
                self.assertEqual(mc.devtools(port, "/json/new?http://127.0.0.1:5/?platform=mac", method="PUT"), {"got": "PUT"})
                self.assertEqual(mc.devtools(port, "/json/version"), {"got": "GET"})
            self.assertEqual(_Recording.seen, [("PUT", "/json/new?http://127.0.0.1:5/?platform=mac"), ("GET", "/json/version")])
        finally:
            server.shutdown()
            server.server_close()
            _Recording.seen.clear()

    def test_waiting_for_the_page_rides_out_devtools_not_answering_yet(self):
        target = {"type": "page", "url": "http://127.0.0.1:4242/?platform=android", "webSocketDebuggerUrl": "ws://x"}
        not_yet = [http.client.RemoteDisconnected("Remote end closed connection without response"),
                   ConnectionResetError(54, "Connection reset by peer"),
                   urllib.error.URLError(ConnectionRefusedError(61, "Connection refused")),
                   [{"type": "page", "url": "chrome://newtab/"}], [target]]
        slept = []
        with mock.patch.object(mc, "devtools", side_effect=not_yet) as asked:
            self.assertEqual(mc.wait_for_page(9, "http://127.0.0.1:4242", mc.time.monotonic() + 5, sleep=slept.append), target)
        self.assertEqual(slept, [0.5] * 4)
        self.assertEqual(asked.call_args_list, [mock.call(9, "/json")] * 5)
        with mock.patch.object(mc, "devtools", side_effect=http.client.RemoteDisconnected("closed")):
            with self.assertRaisesRegex(TimeoutError, "the browser's DevTools never answered: closed"):
                mc.wait_for_page(9, "http://127.0.0.1:4242", mc.time.monotonic() - 1, sleep=lambda s: None)
        with mock.patch.object(mc, "devtools", return_value=[]):
            with self.assertRaisesRegex(TimeoutError, "the browser never showed the check page"):
                mc.wait_for_page(9, "http://127.0.0.1:4242", mc.time.monotonic() - 1, sleep=lambda s: None)


class WebSocketTest(unittest.TestCase):
    def test_a_client_frame_is_final_masked_and_sized_for_its_payload(self):
        mask = bytes([1, 2, 3, 4])
        short = mc.encode_frame(b"hello", mask)
        self.assertEqual(short[:2], bytes([0x81, 0x85]))
        self.assertEqual(short[2:6], mask)
        self.assertEqual(mc.unmask(short[6:], mask), b"hello")
        medium = mc.encode_frame(b"x" * 300, mask)
        self.assertEqual(medium[:4], bytes([0x81, 0xFE]) + struct.pack("!H", 300))
        self.assertEqual(len(medium), 4 + 4 + 300)
        large = mc.encode_frame(b"y" * 70000, mask)
        self.assertEqual(large[:10], bytes([0x81, 0xFF]) + struct.pack("!Q", 70000))
        self.assertEqual(mc.encode_frame(b"", mask, opcode=8)[:2], bytes([0x88, 0x80]))
        self.assertEqual(client_frames(short + medium), [(1, b"hello"), (1, b"x" * 300)])

    def test_messages_are_read_whole_across_fragments_and_sizes_with_pings_answered(self):
        big = json.dumps({"id": 1, "result": {"value": "z" * 70000}}).encode()
        incoming = (server_frame(b'{"id":', final=False) + server_frame(b"7}", opcode=0)
                    + server_frame(b"ping!", opcode=9) + server_frame(b"x" * 300) + server_frame(big))
        sock = FakeSocket(incoming[:10])
        sock.incoming = incoming  # everything, in chunks of whatever recv asks for
        ws = mc.WebSocket(sock)
        self.assertEqual(ws.recv(), '{"id":7}')
        self.assertEqual(ws.recv(), "x" * 300)
        self.assertEqual(json.loads(ws.recv())["result"]["value"], "z" * 70000)
        self.assertEqual(client_frames(sock.sent), [(10, b"ping!")])
        ws.close()
        self.assertEqual(client_frames(sock.sent)[-1][0], 8)
        self.assertTrue(sock.closed)

    def test_the_handshakes_leftover_is_the_first_frame_and_a_close_ends_reading(self):
        ws = mc.WebSocket(FakeSocket(server_frame(b"", opcode=8)), leftover=server_frame(b"first"))
        self.assertEqual(ws.recv(), "first")
        with self.assertRaisesRegex(ConnectionError, "closed"):
            ws.recv()
        with self.assertRaisesRegex(ConnectionError, "closed"):
            mc.WebSocket(FakeSocket(b"")).recv()

    def test_connect_does_the_upgrade_handshake_against_a_server_on_loopback(self):
        listener = socket.socket()
        listener.bind(("127.0.0.1", 0))
        listener.listen(1)
        port = listener.getsockname()[1]
        seen = {}

        def serve():
            conn, _ = listener.accept()
            request = b""
            while b"\r\n\r\n" not in request:
                request += conn.recv(4096)
            seen["request"] = request.decode()
            conn.sendall(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n" + server_frame(b"hi"))
            conn.recv(4096)
            conn.close()

        threading.Thread(target=serve, daemon=True).start()
        ws = mc.WebSocket.connect(f"ws://127.0.0.1:{port}/devtools/page/ABC", 5)
        self.assertEqual(ws.recv(), "hi")
        ws.close()
        self.assertIn("GET /devtools/page/ABC HTTP/1.1\r\n", seen["request"])
        self.assertIn(f"Host: 127.0.0.1:{port}\r\n", seen["request"])
        self.assertIn("Upgrade: websocket\r\n", seen["request"])
        self.assertRegex(seen["request"], r"Sec-WebSocket-Key: [A-Za-z0-9+/]{22}==\r\n")
        listener.close()

    def test_connect_refuses_a_response_that_is_not_an_upgrade(self):
        listener = socket.socket()
        listener.bind(("127.0.0.1", 0))
        listener.listen(1)
        port = listener.getsockname()[1]

        def serve():
            conn, _ = listener.accept()
            conn.recv(4096)
            conn.sendall(b"HTTP/1.1 403 Forbidden\r\n\r\n")
            conn.close()

        threading.Thread(target=serve, daemon=True).start()
        with self.assertRaisesRegex(ConnectionError, "DevTools refused the WebSocket: HTTP/1.1 403 Forbidden"):
            mc.WebSocket.connect(f"ws://127.0.0.1:{port}/devtools/page/ABC", 5)
        listener.close()


class EvaluateTest(unittest.TestCase):
    def ws_with(self, *messages):
        incoming = b"".join(server_frame(json.dumps(m).encode()) for m in messages)
        sock = FakeSocket(incoming)
        return mc.WebSocket(sock), sock

    def test_evaluate_awaits_the_promise_skips_events_and_returns_the_remote_object(self):
        ws, sock = self.ws_with({"method": "Runtime.consoleAPICalled", "params": {}},
                                {"id": 2, "result": {"result": {"type": "string", "value": "other"}}},
                                {"id": 1, "result": {"result": {"type": "object", "value": {"pass": True}}}})
        self.assertEqual(mc.evaluate(ws, "window.lbMediaCheck", 1), {"type": "object", "value": {"pass": True}})
        sent = json.loads(client_frames(sock.sent)[0][1])
        self.assertEqual(sent, {"id": 1, "method": "Runtime.evaluate",
                                "params": {"expression": "window.lbMediaCheck", "awaitPromise": True, "returnByValue": True}})

    def test_evaluate_raises_on_a_devtools_error_or_an_exception_in_the_page(self):
        ws, _ = self.ws_with({"id": 1, "error": {"code": -32000, "message": "Target closed"}})
        with self.assertRaisesRegex(RuntimeError, "DevTools: Target closed"):
            mc.evaluate(ws, "1", 1)
        ws, _ = self.ws_with({"id": 1, "result": {"result": {"type": "object"}, "exceptionDetails": {
            "text": "Uncaught", "exception": {"description": "Error: unknown platform ios"}}}})
        with self.assertRaisesRegex(RuntimeError, "the page threw: Error: unknown platform ios"):
            mc.evaluate(ws, "1", 1)
        ws, _ = self.ws_with({"id": 1, "result": {"result": {"type": "object"}, "exceptionDetails": {"text": "Uncaught"}}})
        with self.assertRaisesRegex(RuntimeError, "the page threw: Uncaught"):
            mc.evaluate(ws, "1", 1)

    def test_the_outcome_is_asked_for_again_while_the_page_has_not_started(self):
        ws, sock = self.ws_with({"id": 1, "result": {"result": {"type": "undefined"}}},
                                {"id": 2, "result": {"result": {"type": "object", "value": {"pass": False, "results": {}}}}})
        slept = []
        self.assertEqual(mc.read_outcome(ws, 5, sleep=slept.append), {"pass": False, "results": {}})
        self.assertEqual(slept, [0.5])
        sent = [json.loads(f[1]) for f in client_frames(sock.sent)]
        self.assertEqual([m["id"] for m in sent], [1, 2])
        self.assertEqual(sent[0]["params"]["expression"], mc.OUTCOME_EXPRESSION)
        ws, _ = self.ws_with({"id": 1, "result": {"result": {"type": "undefined"}}})
        with self.assertRaisesRegex(TimeoutError, "the page never ran the check"):
            mc.read_outcome(ws, -1, sleep=lambda s: None)

    def test_the_outcome_is_asked_for_a_second_at_a_time_while_the_page_runs_until_its_time_is_up(self):
        # The expression itself takes the second: the page's promise raced against a timer.
        self.assertIn("Promise.race([window.lbMediaCheck, new Promise((wake) => setTimeout(() => wake({ lbPending: true }), 1000))])", mc.OUTCOME_EXPRESSION)
        self.assertTrue(mc.OUTCOME_EXPRESSION.startswith("window.lbMediaCheck === undefined ? undefined :"))
        pending = {"id": 1, "result": {"result": {"type": "object", "value": {"lbPending": True}}}}
        done = {"id": 3, "result": {"result": {"type": "object", "value": {"pass": True, "results": {}}}}}
        ws, sock = self.ws_with(pending, {**pending, "id": 2}, done)
        slept = []
        self.assertEqual(mc.read_outcome(ws, 5, sleep=slept.append), {"pass": True, "results": {}})
        self.assertEqual(slept, [])
        self.assertEqual([json.loads(f[1])["id"] for f in client_frames(sock.sent)], [1, 2, 3])
        ws, _ = self.ws_with(pending)
        with self.assertRaisesRegex(TimeoutError, r"the page didn't finish within 0 s \(--timeout\)"):
            mc.read_outcome(ws, 0, sleep=lambda s: None)


class OutcomeTest(unittest.TestCase):
    PS = ("  100     1 /Applications/Little Browser.app/Contents/MacOS/Little Browser\n"
          "  101   100 /Applications/Little Browser.app/Contents/Frameworks/Little Browser Framework.framework/Versions/159/Helpers/Little Browser Helper (GPU).app/Contents/MacOS/Little Browser Helper (GPU)\n"
          "  102   100 /Applications/Little Browser.app/Contents/Frameworks/Little Browser Framework.framework/Versions/159/Helpers/Little Browser Helper (Plugin).app/Contents/MacOS/Little Browser Helper (Plugin)\n"
          "  200     1 /Users/me/dev/out/Dev/Little Browser A.app/Contents/MacOS/Little Browser A\n"
          "  201   200 /Users/me/dev/out/Dev/Little Browser A Helper (Plugin).app/Contents/MacOS/Little Browser A Helper (Plugin)\n"
          "  300   1 ps\n"
          "bad line\n")

    def test_the_verdict_follows_the_required_probes(self):
        self.assertTrue(outcome()["pass"])
        failed = outcome(widevine={"ok": False, "detail": "gone"})
        self.assertEqual((failed["pass"], failed["failures"]), (False, ["widevine"]))
        self.assertTrue(outcome("android-emulator", widevine={"ok": False, "detail": "none"})["pass"])
        missing = mc.judged({"platform": "mac", "required": ["secure", "pip"], "results": {"secure": {"ok": True}}})
        self.assertEqual(missing["failures"], ["pip"])

    def test_the_cdm_helper_processes_are_those_with_the_suffix_under_the_browser_and_no_others(self):
        self.assertEqual(mc.helper_processes(self.PS, 100), ["Little Browser Helper (Plugin)"])
        self.assertEqual(mc.helper_processes(self.PS, 200), ["Little Browser A Helper (Plugin)"])
        self.assertEqual(mc.helper_processes(self.PS, 300), [])
        self.assertEqual(mc.helper_processes(self.PS, None), [])
        self.assertEqual(mc.helper_processes("", 100), [])

    def test_the_process_listening_on_a_port_is_read_from_lsof(self):
        self.assertEqual(mc.parse_listener("100\n"), 100)
        self.assertEqual(mc.parse_listener("100\n101\n"), 100)
        self.assertIsNone(mc.parse_listener(""))
        with mock.patch.object(mc.subprocess, "run", return_value=mock.Mock(stdout="4242\n")) as run:
            self.assertEqual(mc.listening_pid(9222), 4242)
        self.assertEqual(run.call_args[0][0], ["lsof", "-nP", "-t", "-iTCP:9222", "-sTCP:LISTEN"])

    def test_on_macos_widevine_at_work_also_needs_the_cdm_helper(self):
        asked = []
        ps = lambda: asked.append(1) or self.PS  # noqa: E731
        judged = mc.with_cdm_helper(outcome(), "mac", ps, 100)
        self.assertTrue(judged["pass"])
        self.assertEqual(judged["results"]["cdm_helper"], {"ok": True, "detail": "the CDM runs in Little Browser Helper (Plugin)"})
        self.assertIn("cdm_helper", judged["required"])
        judged = mc.with_cdm_helper(outcome(), "mac", ps, 300)
        self.assertEqual((judged["pass"], judged["failures"]), (False, ["cdm_helper"]))
        self.assertIn("no CDM helper process", judged["results"]["cdm_helper"]["detail"])
        self.assertEqual(len(asked), 2)
        # Not on other platforms, and not while Widevine itself failed: that failure says enough.
        for platform in ("linux-x64", "win", "android"):
            self.assertNotIn("cdm_helper", mc.with_cdm_helper(outcome(platform), platform, ps, 100)["results"])
        self.assertNotIn("cdm_helper", mc.with_cdm_helper(outcome(widevine={"ok": False, "detail": ""}), "mac", ps, 100)["results"])
        self.assertEqual(len(asked), 2)
        # Without the browser's pid any other browser's helper would pass for it: a failure instead.
        unknown = mc.with_cdm_helper(outcome(), "mac", ps, None)
        self.assertEqual((unknown["pass"], unknown["failures"]), (False, ["cdm_helper"]))
        self.assertEqual(unknown["results"]["cdm_helper"]["detail"], "can't tell the browser's processes: nothing on this machine listens on its DevTools port")
        self.assertEqual(len(asked), 2)

    def test_the_report_names_the_browser_marks_each_probe_and_ends_with_the_verdict(self):
        judged = outcome(widevine={"ok": False, "detail": "NotSupportedError: gone (13 requests over 60 s)"})
        judged["browser"] = "Chrome/159.0.8154.58"
        judged["results"]["cdm_helper"] = {"ok": True, "detail": "the CDM runs in Little Browser Helper (Plugin)"}
        lines = mc.report_lines(judged)
        self.assertEqual(lines[0], "Chrome/159.0.8154.58 as mac")
        self.assertEqual(lines[1], "PASS  secure     secure fine")
        self.assertEqual(lines[7], "info  hevc       no hardware")
        self.assertEqual(lines[10], "FAIL  widevine   NotSupportedError: gone (13 requests over 60 s)")
        self.assertEqual(lines[13], "info  cdm_helper the CDM runs in Little Browser Helper (Plugin)")
        self.assertEqual(lines[14], "media check (mac): FAIL: widevine")
        self.assertEqual(len(lines), 15)
        self.assertEqual(mc.report_lines(outcome("android-emulator"))[-1], "media check (android-emulator): PASS")
        self.assertEqual(mc.report_lines(outcome("android-emulator"))[0], "a browser as android-emulator")
        # The order is the page's: its results come in the order it ran the probes.
        reordered = outcome()
        reordered["results"] = dict(reversed(list(reordered["results"].items())))
        self.assertEqual([line.split()[1] for line in mc.report_lines(reordered)[1:-1]], list(reversed([line.split()[1] for line in mc.report_lines(outcome())[1:-1]])))

    def test_run_check_reads_the_outcome_over_the_tabs_socket_names_the_browser_and_closes_the_socket(self):
        incoming = server_frame(json.dumps({"id": 1, "result": {"result": {"type": "object", "value": outcome("android-emulator")}}}).encode())
        sock = FakeSocket(incoming)
        target = {"webSocketDebuggerUrl": "ws://127.0.0.1:9/devtools/page/A"}
        with mock.patch.object(mc.WebSocket, "connect", return_value=mc.WebSocket(sock)) as connect, \
                mock.patch.object(mc, "devtools", return_value={"Browser": "Chrome/159.0.8154.58", "Android-Package": mc.ANDROID_PACKAGE}) as asked:
            got = mc.run_check(39651, target, 150)
        self.assertEqual(connect.call_args, mock.call("ws://127.0.0.1:9/devtools/page/A", mc.DEVTOOLS_TIMEOUT))
        self.assertEqual(asked.call_args, mock.call(39651, "/json/version"))
        self.assertEqual((got["browser"], got["pass"], got["platform"]), ("Chrome/159.0.8154.58", True, "android-emulator"))
        self.assertTrue(sock.closed)
        failing = FakeSocket(server_frame(json.dumps({"id": 1, "error": {"message": "Target closed"}}).encode()))
        with mock.patch.object(mc.WebSocket, "connect", return_value=mc.WebSocket(failing)):
            with self.assertRaisesRegex(RuntimeError, "DevTools: Target closed"):
                mc.run_check(39651, target, 150)
        self.assertTrue(failing.closed)


def fake_browser(port=61234, exits=None, raises=None):
    """subprocess.Popen as the browser: writes its DevToolsActivePort on start, as Chromium does
    once it listens, or exits with `exits` after printing an error, or can't start (`raises`).
    The instances started are listed in .started."""
    started = []

    class Browser:
        pid = 100

        def __init__(self, argv, stdout=None, stderr=None):
            if raises:
                raise raises
            self.argv = argv
            self.profile = Path(argv[1].split("=", 1)[1])
            self.stale_port_file = (self.profile / "DevToolsActivePort").exists()
            self.quit = []
            self.returncode = None
            started.append(self)
            if exits is None:
                self.profile.mkdir(parents=True, exist_ok=True)
                (self.profile / "DevToolsActivePort").write_text(f"{port}\n/devtools/browser/x\n")
            else:
                stdout.write(b"[ERROR:process_singleton.cc] another instance\n")
                self.returncode = exits

        def poll(self):
            return self.returncode

        def terminate(self):
            self.quit.append("terminate")
            self.returncode = 0

        def wait(self, timeout=None):
            return self.returncode

        def kill(self):
            self.quit.append("kill")

    Browser.started = started
    return Browser


class DesktopTest(unittest.TestCase):
    """check_desktop with the browser, DevTools, the page and ps stood in for; the page's server
    is real."""

    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.binary = Path(self.folder.name) / "little-browser"
        self.binary.write_text("")
        self.calls = {}
        self.printed = []

    def tearDown(self):
        self.folder.cleanup()

    def desktop(self, argv, browser, ps=None, lsof="", result=None):
        def fake_devtools(port, path, method="GET"):
            self.calls["new"] = (port, path, method)
            return {"webSocketDebuggerUrl": "ws://127.0.0.1:1/devtools/page/A"}

        def fake_run(command, **kwargs):
            self.calls.setdefault("run", []).append(command)
            return mock.Mock(stdout=(ps or OutcomeTest.PS) if command[0] == "ps" else lsof)

        with mock.patch.object(mc.subprocess, "Popen", browser), mock.patch.object(mc.subprocess, "run", side_effect=fake_run), \
                mock.patch.object(mc, "devtools", side_effect=fake_devtools), \
                mock.patch.object(mc, "run_check", return_value=result or outcome()) as run_check, \
                mock.patch.object(mc, "stop_serving", wraps=mc.stop_serving) as stopped:
            self.calls["run_check"] = run_check
            self.calls["stopped"] = stopped
            return mc.check_desktop(mc.parse_args(argv), out=self.printed.append)

    def test_the_app_is_started_on_a_fresh_profile_with_the_platforms_switches_checked_and_quit(self):
        Browser = fake_browser()
        got = self.desktop(["desktop", "--app", str(self.binary), "--platform", "mac"], Browser)
        [browser] = Browser.started
        self.assertEqual(browser.argv[0], str(self.binary))
        self.assertTrue(browser.profile.name.startswith("lb-media-check-"), browser.profile)
        self.assertEqual(browser.argv[1:], [f"--user-data-dir={browser.profile}", "--remote-debugging-port=0", "--no-first-run", "--no-default-browser-check",
                                            "--component-updater=fast-update", "--use-mock-keychain"])
        port, path, method = self.calls["new"]
        self.assertEqual((port, method), (61234, "PUT"))
        self.assertRegex(path, r"^/json/new\?http://127\.0\.0\.1:\d+/\?platform=mac$")
        self.assertEqual(self.calls["run_check"].call_args, mock.call(61234, {"webSocketDebuggerUrl": "ws://127.0.0.1:1/devtools/page/A"}, 180))
        # The CDM helper is looked for under the browser started, then it is quit and its profile removed.
        self.assertEqual(got["results"]["cdm_helper"], {"ok": True, "detail": "the CDM runs in Little Browser Helper (Plugin)"})
        self.assertTrue(got["pass"])
        self.assertEqual(browser.quit, ["terminate"])
        self.assertFalse(browser.profile.exists())
        self.assertEqual(self.calls["stopped"].call_count, 1)
        self.assertEqual([c[0] for c in self.calls["run"]], ["ps"])
        self.assertEqual(self.printed, [])

    def test_a_reused_profile_is_rid_of_the_last_runs_devtools_port_first_and_kept(self):
        profile = Path(self.folder.name) / "profile"
        profile.mkdir()
        (profile / "DevToolsActivePort").write_text("1\n/devtools/browser/old\n")
        Browser = fake_browser(port=62000)
        got = self.desktop(["desktop", "--app", str(self.binary), "--profile", str(profile), "--platform", "linux-x64"], Browser)
        [browser] = Browser.started
        self.assertFalse(browser.stale_port_file, "the stale DevToolsActivePort was removed before the start")
        self.assertEqual(self.calls["new"][0], 62000)
        self.assertEqual(browser.argv[-1], "--password-store=basic")
        self.assertNotIn("--use-mock-keychain", browser.argv)
        self.assertNotIn("cdm_helper", got["results"])
        self.assertEqual(browser.quit, ["terminate"])
        self.assertTrue(profile.is_dir(), "--profile is kept")

    def test_keep_leaves_the_browser_open_and_says_what_stays(self):
        Browser = fake_browser()
        self.desktop(["desktop", "--app", str(self.binary), "--keep", "--platform", "mac"], Browser)
        [browser] = Browser.started
        self.assertEqual(browser.quit, [])
        self.assertTrue(browser.profile.is_dir())
        self.assertEqual(self.printed, [f"the browser stays open, with the profile {browser.profile}: quit it when done (the check page's server stops with this script, so its report lasts until the tab reloads; --out keeps it)"])
        self.assertEqual(self.calls["stopped"].call_count, 1)
        import shutil
        shutil.rmtree(browser.profile)

    def test_a_browser_that_exits_or_cannot_start_is_an_error_and_leaves_no_profile_behind(self):
        Browser = fake_browser(exits=21)
        with self.assertRaisesRegex(RuntimeError, r"(?s)exited with status 21.*\n  \[ERROR:process_singleton.cc\] another instance"):
            self.desktop(["desktop", "--app", str(self.binary), "--platform", "mac"], Browser)
        [browser] = Browser.started
        self.assertFalse(browser.profile.exists())
        self.assertEqual(browser.quit, ["terminate"])
        self.assertEqual(self.calls["stopped"].call_count, 1)
        made = []
        real_mkdtemp = mc.tempfile.mkdtemp
        with mock.patch.object(mc.tempfile, "mkdtemp", side_effect=lambda **kw: made.append(real_mkdtemp(**kw)) or made[-1]):
            with self.assertRaises(PermissionError):
                self.desktop(["desktop", "--app", str(self.binary), "--platform", "mac"], fake_browser(raises=PermissionError(13, "Permission denied")))
        self.assertEqual(len(made), 1)
        self.assertFalse(Path(made[0]).exists(), "the profile made for a browser that never started is removed")
        with self.assertRaisesRegex(SystemExit, "no browser executable at"):
            self.desktop(["desktop", "--app", str(self.binary / "none"), "--platform", "mac"], fake_browser())

    def test_port_asks_a_running_browser_and_knows_its_process_from_who_listens(self):
        got = self.desktop(["desktop", "--port", "9222", "--platform", "mac"], fake_browser(), lsof="100\n")
        self.assertEqual(self.calls["new"], (9222, self.calls["new"][1], "PUT"))
        self.assertEqual([c[0] for c in self.calls["run"]], ["lsof", "ps"])
        self.assertEqual(self.calls["run"][0], ["lsof", "-nP", "-t", "-iTCP:9222", "-sTCP:LISTEN"])
        self.assertEqual(got["results"]["cdm_helper"]["detail"], "the CDM runs in Little Browser Helper (Plugin)")
        self.calls.clear()
        got = self.desktop(["desktop", "--port", "9222", "--platform", "mac"], fake_browser(), lsof="")
        self.assertEqual(got["failures"], ["cdm_helper"])
        self.assertIn("can't tell the browser's processes", got["results"]["cdm_helper"]["detail"])
        self.calls.clear()
        got = self.desktop(["desktop", "--port", "9222", "--platform", "linux-x64"], fake_browser(), result=outcome("linux-x64"))
        self.assertNotIn("run", self.calls, "neither lsof nor ps off macOS")
        self.assertNotIn("cdm_helper", got["results"])


class FakeAdb:
    """adb for check_android and wait_for_devtools: the device's answers poll by poll (the app's
    pid and /proc/net/unix), forwards to ports of its own, and /json/version by socket name
    (`versions`: a dict, or an exception to raise). The commands run are in .log."""

    def __init__(self, polls, versions):
        self.polls = polls
        self.versions = versions
        self.log = []
        self.poll = 0
        self.forwards = {}

    def run(self, *command, check=True):
        self.log.append(command)
        current = self.polls[min(self.poll, len(self.polls) - 1)]
        if command[:3] == ("shell", "pidof", "-s"):
            return current[0]
        if command == ("shell", "cat", "/proc/net/unix"):
            self.poll += 1
            return current[1]
        if command[:2] == ("forward", "tcp:0"):
            port = 30000 + len(self.forwards)
            self.forwards[port] = command[2].split(":", 1)[1]
            return f"{port}\n"
        if command[:2] == ("forward", "--remove"):
            return ""
        raise AssertionError(command)

    def version(self, port):
        answer = self.versions[self.forwards[port]]
        if isinstance(answer, Exception):
            raise answer
        return answer


class AndroidTest(unittest.TestCase):
    UNIX = ("Num       RefCount Protocol Flags    Type St Inode Path\n"
            "0000000000000000: 00000002 00000000 00010000 0001 01 12 /dev/socket/adbd\n"
            "0000000000000000: 00000003 00000000 00000000 0001 03 13\n")
    PLAIN = "0000000000000000: 00000002 00000000 00010000 0001 01 334173 @chrome_devtools_remote\n"
    OURS = "0000000000000000: 00000002 00000000 00010000 0001 01 334174 @chrome_devtools_remote_21377\n"
    MINE = {"Browser": "Chrome/159.0.8154.58", "Android-Package": mc.ANDROID_PACKAGE}
    CHROMES = {"Browser": "Chrome/159.0.0.0", "Android-Package": "com.android.chrome"}

    def test_the_apps_devtools_socket_is_the_one_with_its_pid_when_another_browser_holds_the_name(self):
        self.assertEqual(mc.devtools_socket(self.UNIX + self.PLAIN + self.OURS, "21377"), "chrome_devtools_remote_21377")
        self.assertEqual(mc.devtools_socket(self.UNIX + self.PLAIN + self.OURS, "999"), "chrome_devtools_remote")
        self.assertEqual(mc.devtools_socket(self.UNIX + self.PLAIN, "21377"), "chrome_devtools_remote")
        self.assertEqual(mc.devtools_socket(self.UNIX + self.PLAIN, ""), "chrome_devtools_remote")
        self.assertEqual(mc.devtools_socket(self.UNIX + self.OURS, ""), "")
        self.assertEqual(mc.devtools_socket(self.UNIX, "21377"), "")
        self.assertEqual(mc.devtools_socket("", ""), "")

    def test_devtools_are_waited_for_through_a_cold_start_and_found_past_another_browsers(self):
        cold = FakeAdb([("", self.UNIX), ("21377\n", self.UNIX), ("21377\n", self.UNIX + self.PLAIN)], {"chrome_devtools_remote": self.MINE})
        slept = []
        self.assertEqual(mc.wait_for_devtools(cold.run, mc.time.monotonic() + 5, sleep=slept.append, version=cold.version), 30000)
        self.assertEqual(slept, [0.5, 0.5])
        self.assertEqual([c for c in cold.log if c[0] == "forward"], [("forward", "tcp:0", "localabstract:chrome_devtools_remote")])
        self.assertEqual(cold.log[0], ("shell", "pidof", "-s", mc.ANDROID_PACKAGE))
        chrome = FakeAdb([("21377\n", self.UNIX + self.PLAIN), ("21377\n", self.UNIX + self.PLAIN + self.OURS)],
                         {"chrome_devtools_remote": self.CHROMES, "chrome_devtools_remote_21377": self.MINE})
        self.assertEqual(mc.wait_for_devtools(chrome.run, mc.time.monotonic() + 5, sleep=lambda s: None, version=chrome.version), 30001)
        self.assertEqual([c for c in chrome.log if c[0] == "forward"], [
            ("forward", "tcp:0", "localabstract:chrome_devtools_remote"), ("forward", "--remove", "tcp:30000"),
            ("forward", "tcp:0", "localabstract:chrome_devtools_remote_21377")])

    def test_devtools_that_never_come_or_are_another_browsers_are_a_timeout_saying_which(self):
        never = FakeAdb([("", self.UNIX)], {})
        with self.assertRaisesRegex(TimeoutError, "the app never listened for DevTools: is it installed, and did it start?"):
            mc.wait_for_devtools(never.run, mc.time.monotonic() - 1, sleep=lambda s: None, version=never.version)
        chrome = FakeAdb([("", self.UNIX + self.PLAIN)], {"chrome_devtools_remote": self.CHROMES})
        with self.assertRaisesRegex(TimeoutError, "the DevTools socket chrome_devtools_remote is com.android.chrome's, and app.littlebrowser.browser opened none"):
            mc.wait_for_devtools(chrome.run, mc.time.monotonic() - 1, sleep=lambda s: None, version=chrome.version)
        self.assertEqual(chrome.log[-1], ("forward", "--remove", "tcp:30000"))
        mute = FakeAdb([("21377\n", self.UNIX + self.PLAIN)], {"chrome_devtools_remote": http.client.RemoteDisconnected("closed")})
        with self.assertRaisesRegex(TimeoutError, "the app's DevTools didn't answer: closed"):
            mc.wait_for_devtools(mute.run, mc.time.monotonic() - 1, sleep=lambda s: None, version=mute.version)
        self.assertEqual(mute.log[-1], ("forward", "--remove", "tcp:30000"))

    def android(self, argv, am_start="Starting: Intent { act=android.intent.action.VIEW }\n", result=None, failing=None):
        commands = []

        def fake_run(command, **kwargs):
            commands.append(command)
            rest = command[3:] if command[1] == "-s" else command[1:]
            if rest[:2] == ("shell", "getprop") or rest[:2] == ["shell", "getprop"]:
                return mock.Mock(returncode=0, stdout="1\n" if rest[2] == "ro.kernel.qemu" else "\n", stderr="")
            if rest[0] == "shell" and rest[1].startswith("am start"):
                return mock.Mock(returncode=0, stdout=am_start, stderr="")
            if rest[:3] == ["shell", "pidof", "-s"]:
                return mock.Mock(returncode=0, stdout="21377\n", stderr="")
            if rest == ["shell", "cat", "/proc/net/unix"]:
                return mock.Mock(returncode=0, stdout=self.UNIX + self.PLAIN, stderr="")
            if rest[:2] == ["forward", "tcp:0"]:
                return mock.Mock(returncode=0, stdout="39651\n", stderr="")
            if rest[0] in ("reverse", "forward"):
                return mock.Mock(returncode=0, stdout="", stderr="")
            raise AssertionError(command)

        self.last_commands = commands
        target = {"type": "page", "url": "http://127.0.0.1:1/?platform=android-emulator", "webSocketDebuggerUrl": "ws://x"}
        with mock.patch.object(mc, "adb_path", return_value="/sdk/platform-tools/adb"), mock.patch.object(mc.subprocess, "run", side_effect=fake_run), \
                mock.patch.object(mc, "devtools", return_value=self.MINE), mock.patch.object(mc, "wait_for_page", return_value=target) as waited, \
                mock.patch.object(mc, "run_check", side_effect=failing, return_value=result or outcome("android-emulator")) as run_check, \
                mock.patch.object(mc, "stop_serving", wraps=mc.stop_serving) as stopped:
            try:
                got = mc.check_android(mc.parse_args(argv))
            finally:
                self.assertEqual(stopped.call_count, 1)
        return got, commands, waited, run_check

    def test_the_app_is_opened_on_the_page_through_adb_and_its_devtools_reached_and_let_go_of(self):
        got, commands, waited, run_check = self.android(["android", "--serial", "emulator-5554"])
        self.assertTrue(all(c[:3] == ["/sdk/platform-tools/adb", "-s", "emulator-5554"] for c in commands), commands)
        rest = [tuple(c[3:]) for c in commands]
        self.assertEqual(rest[0], ("shell", "getprop", "ro.kernel.qemu"))  # which says the emulator: enough
        reverse = rest[1]
        self.assertRegex(reverse[1], r"^tcp:\d+$")
        self.assertEqual(reverse, ("reverse", reverse[1], reverse[1]))
        port = reverse[1].split(":")[1]
        self.assertEqual(rest[2], ("shell", f"am start -a android.intent.action.VIEW -d 'http://127.0.0.1:{port}/?platform=android-emulator' app.littlebrowser.browser"))
        self.assertIn(("forward", "tcp:0", "localabstract:chrome_devtools_remote"), rest)
        self.assertEqual(waited.call_args[0][:2], (39651, f"http://127.0.0.1:{port}"))
        self.assertEqual(run_check.call_args[0][:2], (39651, waited.return_value))
        self.assertEqual(rest[-2:], [("forward", "--remove", "tcp:39651"), ("reverse", "--remove", f"tcp:{port}")])
        self.assertTrue(got["pass"])
        # Told the platform, the device isn't asked; and the forwards go even when the check fails.
        with self.assertRaisesRegex(ConnectionError, "gone"):
            self.android(["android", "--platform", "android"], failing=ConnectionError("gone"))
        commands = self.last_commands
        rest = [tuple(c[1:]) for c in commands]
        self.assertNotIn("getprop", [c[1] for c in rest if len(c) > 1])
        self.assertEqual(rest[-2][:2], ("forward", "--remove"))
        self.assertEqual(rest[-1][:2], ("reverse", "--remove"))

    def test_an_intent_the_device_cannot_deliver_is_the_error_not_a_wait(self):
        with self.assertRaisesRegex(SystemExit, r"media_check: am start: Starting: Intent.*\nError: Activity not started, unable to resolve Intent"):
            self.android(["android"], am_start="Starting: Intent { act=android.intent.action.VIEW }\nError: Activity not started, unable to resolve Intent { pkg=app.littlebrowser.browser }\n")


class MainTest(unittest.TestCase):
    def test_the_arguments(self):
        args = mc.parse_args(["desktop", "--app", "/Applications/Little Browser.app", "--keep"])
        self.assertEqual((args.where, args.app, args.port, args.keep, args.platform, args.timeout), ("desktop", "/Applications/Little Browser.app", None, True, None, 180))
        args = mc.parse_args(["desktop", "--port", "9222", "--platform", "linux-arm64", "--out", "o.json", "--timeout", "30"])
        self.assertEqual((args.port, args.platform, args.out, args.timeout), (9222, "linux-arm64", "o.json", 30))
        args = mc.parse_args(["android", "--serial", "emulator-5554"])
        self.assertEqual((args.where, args.serial, args.platform), ("android", "emulator-5554", None))
        for bad in (["desktop"], ["desktop", "--app", "a", "--port", "1"], ["android", "--platform", "ios"], []):
            with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
                mc.parse_args(bad)

    def test_main_prints_the_report_writes_the_outcome_and_exits_on_the_verdict(self):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder) / "outcome.json"
            judged = outcome("android-emulator")
            judged["browser"] = "Chrome/159.0.8154.58"
            with mock.patch.object(mc, "check_android", return_value=judged) as check, mock.patch("builtins.print") as printed:
                self.assertEqual(mc.main(["android", "--out", str(out)]), 0)
            self.assertEqual(check.call_args[0][0].where, "android")
            self.assertEqual(printed.call_args_list[-1][0][0], "media check (android-emulator): PASS")
            self.assertEqual(json.loads(out.read_text())["platform"], "android-emulator")
            failed = outcome(pip={"ok": False, "detail": "no"})
            with mock.patch.object(mc, "check_desktop", return_value=failed), mock.patch("builtins.print"):
                self.assertEqual(mc.main(["desktop", "--port", "1"]), 1)

    def test_a_check_that_could_not_run_ends_in_a_line_saying_why(self):
        for error in (TimeoutError("the page didn't finish within 150 s (--timeout)"), RuntimeError("the browser exited with status 21"),
                      ConnectionRefusedError(61, "Connection refused"), ValueError("adb forward tcp:0 printed no port: ''")):
            with mock.patch.object(mc, "check_android", side_effect=error):
                with self.assertRaisesRegex(SystemExit, "^media_check: " + re.escape(str(error)) + "$"):
                    mc.main(["android"])

    def test_adb_is_found_on_path_or_in_the_sdk(self):
        with tempfile.TemporaryDirectory() as folder:
            adb = Path(folder) / "platform-tools" / "adb"
            adb.parent.mkdir()
            adb.write_text("")
            with mock.patch.object(mc.shutil, "which", return_value=None), mock.patch.dict(os.environ, {"ANDROID_HOME": folder}, clear=False):
                self.assertEqual(mc.adb_path(), str(adb))
            with mock.patch.object(mc.shutil, "which", return_value="/usr/bin/adb"):
                self.assertEqual(mc.adb_path(), "/usr/bin/adb")
            with mock.patch.object(mc.shutil, "which", return_value=None), mock.patch.dict(os.environ, {"ANDROID_HOME": "/nowhere", "ANDROID_SDK_ROOT": "/nowhere"}, clear=False):
                with self.assertRaisesRegex(SystemExit, "no adb"):
                    mc.adb_path()


if __name__ == "__main__":
    unittest.main()
