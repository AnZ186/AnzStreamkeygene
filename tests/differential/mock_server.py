"""Scripted mock HTTP server used by the differential harness.

Both implementations talk to this server. It records every request verbatim
(method, raw target, headers, body) and replays a queue of scripted responses,
so the harness can compare what each side *sent* as well as what it returned.
"""

from __future__ import annotations

import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

# Headers that the parity contract tolerates as different (transport details).
IGNORED_HEADERS = {
    "host",
    "content-length",
    "connection",
    "keep-alive",
    "accept-encoding",
    "date",
    "server",
    "transfer-encoding",
}


def handler(method, path_prefix, *, json_body=None, text_body=None, status=200,
            content_type=None):
    """One scripted response."""
    entry = {
        "method": method.upper(),
        "path_prefix": path_prefix,
        "status": status,
    }
    if json_body is not None:
        entry["body"] = json.dumps(json_body, ensure_ascii=False).encode("utf-8")
        entry["content_type"] = content_type or "application/json"
    elif text_body is not None:
        entry["body"] = text_body.encode("utf-8")
        entry["content_type"] = content_type or "text/html"
    else:
        entry["body"] = b""
        entry["content_type"] = content_type or "text/plain"
    return entry


class MockState:
    def __init__(self):
        self.lock = threading.Lock()
        self.handlers = []
        self.records = []

    def reset(self, handlers):
        with self.lock:
            self.handlers = list(handlers)
            self.records = []

    def take(self, method, path):
        route = urlsplit(path).path
        with self.lock:
            for index, entry in enumerate(self.handlers):
                if entry["method"] == method and route.startswith(entry["path_prefix"]):
                    self.handlers.pop(index)
                    return entry
        return None

    def record(self, method, path, headers, body):
        entry = {
            "method": method,
            "path": path,
            "headers": {
                key.lower(): value
                for key, value in headers.items()
                if key.lower() not in IGNORED_HEADERS
            },
            "body": body.decode("utf-8", "replace"),
        }
        with self.lock:
            self.records.append(entry)

    def snapshot(self):
        with self.lock:
            return list(self.records)


def start_server():
    state = MockState()

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def _handle(self):
            length = int(self.headers.get("Content-Length") or 0)
            body = self.rfile.read(length) if length else b""
            route = urlsplit(self.path).path

            if route == "/__reset":
                state.reset(json.loads(body or b"[]"))
                self._send(200, b"", "application/json")
                return
            if route == "/__recordings":
                payload = json.dumps(state.snapshot(), ensure_ascii=False).encode("utf-8")
                self._send(200, payload, "application/json")
                return
            if route == "/__health":
                self._send(200, b"ok", "text/plain")
                return

            state.record(self.command, self.path, self.headers, body)
            entry = state.take(self.command, self.path)
            if entry is None:
                self._send(404, b"no scripted response", "text/plain")
                return
            self._send(entry["status"], entry["body"], entry["content_type"])

        def _send(self, status, body, content_type):
            self.send_response(status)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):  # noqa: N802 - http.server API
            self._handle()

        def do_POST(self):  # noqa: N802 - http.server API
            self._handle()

        def log_message(self, *_args):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return state, server


def wait_until_listening(port, timeout=3.0):
    """Wait for a process to bind `port` without opening a connection."""
    import socket
    import time

    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        probe = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        try:
            probe.bind(("127.0.0.1", port))
        except OSError:
            return True
        finally:
            probe.close()
        time.sleep(0.02)
    return False


def free_port():
    import socket

    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def raw_request(port, raw: bytes, timeout=3.0) -> tuple[int, dict, bytes]:
    """Send raw HTTP bytes and read the whole response."""
    import socket

    with socket.create_connection(("127.0.0.1", port), timeout=timeout) as sock:
        sock.sendall(raw)
        chunks = []
        while True:
            chunk = sock.recv(65536)
            if not chunk:
                break
            chunks.append(chunk)
            data = b"".join(chunks)
            if b"\r\n\r\n" in data:
                head, _, rest = data.partition(b"\r\n\r\n")
                length = None
                for line in head.split(b"\r\n")[1:]:
                    name, _, value = line.partition(b":")
                    if name.strip().lower() == b"content-length":
                        length = int(value.strip())
                if length is not None and len(rest) >= length:
                    break
        data = b"".join(chunks)
    head, _, body = data.partition(b"\r\n\r\n")
    lines = head.split(b"\r\n")
    status = int(lines[0].split(b" ")[1])
    headers = {}
    for line in lines[1:]:
        name, _, value = line.partition(b":")
        headers[name.strip().lower().decode()] = value.strip().decode()
    return status, headers, body
