#!/usr/bin/env python3
"""Differential harness: Python v2.0.9 reference vs the Rust port.

Every unit runs both implementations against the same corpus and the same
scripted mock server, then compares the observable result and the raw HTTP
requests each side produced. The harness reports inputs compared and
differences; it never hides a difference behind a pass/fail.

Run with the Python interpreter that has `requests`, `packaging` and PySide6:

    Z:\\tools\\python313\\python.exe run_all.py
"""

from __future__ import annotations

import base64
import glob
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
REFERENCE = Path(
    os.environ.get(
        "SL_REFERENCE_DIR",
        ROOT.parent / "python-reference" / "StreamLabsTikTokStreamKeyGenerator-2.0.9",
    )
).resolve()
PYTHON313 = os.environ.get("SL_PYTHON313", r"Z:\tools\python313\python.exe")
CORPUS = HERE / "corpus"

sys.path.insert(0, str(HERE))
sys.path.insert(0, str(REFERENCE))

import requests  # noqa: E402
from packaging import version as pyversion  # noqa: E402

from Stream import Stream as PyStream  # noqa: E402
from TokenRetriever import TokenRetriever as PyTokenRetriever  # noqa: E402

from mock_server import free_port, handler, raw_request, start_server, wait_until_listening  # noqa: E402

STATE, SERVER = start_server()
MOCK_BASE = f"http://127.0.0.1:{SERVER.server_address[1]}"

_original_request = requests.Session.request
_ORIGIN = "https://streamlabs.com"


def _redirect(self, method, url, *args, **kwargs):
    # Prefix replacement only: `urlsplit` would strip embedded `\n`/`\t`,
    # hiding a difference the production request does not have.
    if url.startswith(_ORIGIN):
        url = MOCK_BASE + url[len(_ORIGIN) :]
    return _original_request(self, method, url, *args, **kwargs)


requests.Session.request = _redirect


# --------------------------------------------------------------------------
#  Rust process helpers
# --------------------------------------------------------------------------

def find_binary(crate: str) -> Path:
    for profile in ("debug", "release"):
        candidate = ROOT / "target" / profile / f"{crate}.exe"
        if candidate.exists():
            return candidate
    cargo = shutil.which("cargo") or str(Path.home() / ".cargo" / "bin" / "cargo.exe")
    subprocess.run([cargo, "build", "-p", crate], cwd=ROOT, check=True)
    return ROOT / "target" / "debug" / f"{crate}.exe"


CLI = find_binary("tiktok-cli")
GUI = find_binary("tiktok-gui")


def rust_env(extra: dict | None = None) -> dict:
    env = os.environ.copy()
    env["SL_TIKTOK_BASE_URL"] = MOCK_BASE
    env["SL_GITHUB_API_BASE"] = MOCK_BASE
    if extra:
        env.update(extra)
    return env


def rust(args: list[str], cwd: Path | None = None, extra_env: dict | None = None):
    proc = subprocess.run(
        [str(CLI), *args],
        cwd=str(cwd or ROOT),
        env=rust_env(extra_env),
        capture_output=True,
    )
    stdout = proc.stdout.decode("utf-8", "replace")
    lines = [line for line in stdout.splitlines() if line.strip()]
    try:
        envelope = json.loads(lines[-1]) if lines else None
    except json.JSONDecodeError:
        envelope = {"ok": False, "kind": "protocol", "error": stdout}
        lines = lines[:-1]
    return {
        "envelope": envelope,
        "prints": lines[:-1] if envelope is not None else lines,
        "stderr": proc.stderr.decode("utf-8", "replace"),
        "returncode": proc.returncode,
    }


def rust_value(args: list[str], **kwargs):
    return rust(args, **kwargs)["envelope"]["value"]


# --------------------------------------------------------------------------
#  Request normalisation
# --------------------------------------------------------------------------

def _boundary(content_type: str | None) -> str | None:
    match = re.search(r"boundary=([^;\s]+)", content_type or "", re.IGNORECASE)
    return match.group(1) if match else None


_COMPARED_HEADERS = {
    "user-agent",
    "authorization",
    "accept",
    "accept-language",
    "content-type",
    "sec-fetch-site",
    "sec-fetch-mode",
    "sec-fetch-dest",
}


def normalise_records(records: list[dict]) -> list[dict]:
    normalised = []
    for record in records:
        headers = {}
        for key, value in record["headers"].items():
            key = key.lower()
            if key not in _COMPARED_HEADERS:
                continue
            if key == "content-type":
                value = re.sub(r"boundary=[^;\s]+", "boundary=BOUNDARY", value)
            headers[key] = value
        body = record["body"]
        boundary = _boundary(record["headers"].get("content-type"))
        if boundary:
            body = body.replace(boundary, "BOUNDARY")
        # The `url` crate percent-encodes the apostrophe in a special-scheme
        # query (WHATWG "special-query percent-encode set"); urllib3 sends it
        # raw. RFC 3986 treats the two forms as equivalent, so compare them
        # after folding `%27` to `'`.
        path = record["path"].replace("%27", "'")
        normalised.append(
            {
                "method": record["method"],
                "path": path,
                "headers": headers,
                "body": body,
            }
        )
    return normalised


def snapshot() -> list[dict]:
    return normalise_records(STATE.snapshot())


# --------------------------------------------------------------------------
#  Report
# --------------------------------------------------------------------------

def json_safe(value):
    if isinstance(value, bytes):
        return value.decode("utf-8", "backslashreplace")
    if isinstance(value, dict):
        return {str(key): json_safe(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [json_safe(item) for item in value]
    return value


class Report:
    def __init__(self):
        self.units: dict[str, dict] = {}
        self.known: list[dict] = []

    def unit(self, name: str) -> dict:
        return self.units.setdefault(name, {"inputs_compared": 0, "differences": []})

    def compare(self, unit: str, case: str, python, rust_value_, detail=None):
        bucket = self.unit(unit)
        bucket["inputs_compared"] += 1
        if python != rust_value_:
            bucket["differences"].append(
                json_safe(
                    {
                        "case": case,
                        "python": python,
                        "rust": rust_value_,
                        "detail": detail,
                    }
                )
            )

    def known_difference(self, unit: str, case: str, explanation: str):
        self.known.append({"unit": unit, "case": case, "explanation": explanation})

    def write(self):
        differences = sum(len(bucket["differences"]) for bucket in self.units.values())
        inputs = sum(bucket["inputs_compared"] for bucket in self.units.values())
        payload = {
            "python_reference": str(REFERENCE),
            "python_version": sys.version.split()[0],
            "rust_binaries": {"cli": str(CLI), "gui": str(GUI)},
            "mock_base": MOCK_BASE,
            "inputs_compared": inputs,
            "differences_total": differences,
            "units": self.units,
            "known_differences": self.known,
        }
        (HERE / "last-report.json").write_text(
            json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8"
        )
        return payload


REPORT = Report()


def python_kind(error: BaseException) -> str:
    mapping = {
        "KeyError": "key",
        "AttributeError": "attribute",
        "TypeError": "shape",
        "JSONDecodeError": "json",
        "ConnectionError": "http",
        "HTTPError": "http",
        "Timeout": "http",
        "RequestException": "http",
    }
    return mapping.get(type(error).__name__, "message")


def py_error(error: BaseException) -> dict:
    # Exception text is an accepted difference (contract §2.7); only the class
    # mapping is compared.
    return {"error_kind": python_kind(error)}


def rust_error(result: dict) -> dict:
    envelope = result["envelope"] or {}
    return {"error_kind": envelope.get("kind", "message")}


# --------------------------------------------------------------------------
#  U1 — config.json
# --------------------------------------------------------------------------

def write_config(path: Path, entry: dict):
    if "hex" in entry:
        path.write_bytes(bytes.fromhex(entry["hex"]))
        return
    try:
        path.write_bytes(entry["text"].encode("cp1252"))
    except UnicodeEncodeError:
        # Not representable in the Windows locale; both sides will decode the
        # UTF-8 bytes as CP1252 and agree on the mojibake.
        path.write_bytes(entry["text"].encode("utf-8"))


def python_config_roundtrip(path: Path) -> dict:
    try:
        with open(path, "r") as handle:
            data = json.load(handle)
    except Exception:
        data = {}

    def text(key):
        value = data.get(key, "")
        return "" if value is None else value

    loaded = {
        "title": text("title"),
        "game": text("game"),
        "token": text("token"),
        "mature": data.get("audience_type", "0") == "1",
        "suppress": bool(data.get("suppress_donation_reminder", False)),
    }
    document = {
        "title": loaded["title"],
        "game": loaded["game"],
        "audience_type": "1" if loaded["mature"] else "0",
        "token": loaded["token"],
        "suppress_donation_reminder": loaded["suppress"],
    }
    with open(path, "w") as handle:
        json.dump(document, handle)
    loaded["bytes"] = path.read_bytes()
    return loaded


def unit_config():
    entries = json.loads((CORPUS / "configs.json").read_text(encoding="utf-8"))
    with tempfile.TemporaryDirectory() as temp:
        temp = Path(temp)
        for entry in entries:
            py_path = temp / "py" / "config.json"
            rs_in = temp / "rs" / "in.json"
            rs_out = temp / "rs" / "out.json"
            for path in (py_path, rs_in):
                path.parent.mkdir(parents=True, exist_ok=True)
                write_config(path, entry)
            python = python_config_roundtrip(py_path)
            result = rust(["config-roundtrip", str(rs_in), str(rs_out)])
            envelope = result["envelope"]
            if envelope["ok"]:
                value = envelope["value"]
                rust_side = {
                    "title": value["title"],
                    "game": value["game"],
                    "token": value["token"],
                    "mature": value["mature"],
                    "suppress": value["suppress"],
                    "bytes": rs_out.read_bytes(),
                }
            else:
                rust_side = {"error_kind": envelope["kind"], "error": envelope["error"]}
            REPORT.compare("U1 config.json", entry["name"], python, rust_side)


def unit_config_known_divergence():
    """Python raises TypeError during startup for non-string fields."""
    with tempfile.TemporaryDirectory() as temp:
        path = Path(temp) / "config.json"
        path.write_text('{"title": 42}', encoding="ascii")

        # PySide6's setText only accepts str/None; reproduce that contract.
        with open(path, "r") as handle:
            data = json.load(handle)
        value = data.get("title", "")
        raised = (
            "TypeError"
            if not isinstance(value, str) and value is not None
            else None
        )
        rust_side = rust_value(["config-load", str(path)])
        if raised == "TypeError" and rust_side["title"] == "":
            REPORT.unit("U1 config.json (non-string values)")["inputs_compared"] += 1
            REPORT.known_difference(
                "U1 config.json (non-string values)",
                "title=42",
                "Python crashes with TypeError in QLineEdit.setText; Rust treats the "
                "malformed field as an empty string (documented deviation, no crash).",
            )
            return
        REPORT.compare(
            "U1 config.json (non-string values)",
            "title=42",
            {"raises": raised},
            {"title": rust_side["title"]},
        )


# --------------------------------------------------------------------------
#  U2 — Stream HTTP client
# --------------------------------------------------------------------------

def build_handlers(entries: list[dict]) -> list[dict]:
    handlers = []
    for entry in entries:
        handlers.append(
            handler(
                entry["method"],
                entry["path"],
                json_body=entry.get("json"),
                text_body=entry.get("text"),
                status=entry.get("status", 200),
                content_type=entry.get("content_type"),
            )
        )
    return handlers


def python_stream_scenario(scenario: dict) -> dict:
    operation = scenario["op"]
    stream = PyStream("token-abc")
    try:
        if operation == "search":
            return {"categories": stream.search(scenario["game"])}
        if operation == "info":
            return {"info": stream.getInfo()}
        if operation == "start":
            rtmp, key = stream.start(
                scenario["title"], scenario["category"], scenario["audience"]
            )
            if (rtmp, key) == (None, None):
                return {"status": "missing_keys"}
            return {"status": "started", "id": stream.id, "rtmp": rtmp, "key": key}
        if operation == "start-end":
            rtmp, key = stream.start(
                scenario["title"], scenario["category"], scenario["audience"]
            )
            start = (
                {"status": "missing_keys"}
                if (rtmp, key) == (None, None)
                else {"status": "started", "id": stream.id, "rtmp": rtmp, "key": key}
            )
            return {"start": start, "end": stream.end()}
        if operation == "end":
            stream.id = scenario["id"]
            return {"end": stream.end()}
        if operation == "end-without-start":
            return {"end": stream.end()}
        raise AssertionError(operation)
    except Exception as error:
        return py_error(error)


def rust_stream_scenario(scenario: dict) -> dict:
    operation = scenario["op"]
    base = MOCK_BASE
    command = {
        "search": ["search", base, "token-abc", scenario.get("game", "")],
        "info": ["info", base, "token-abc"],
        "start": [
            "start",
            base,
            "token-abc",
            scenario.get("title", ""),
            scenario.get("category", ""),
            scenario.get("audience", "0"),
        ],
        "start-end": [
            "start-end",
            base,
            "token-abc",
            scenario.get("title", ""),
            scenario.get("category", ""),
            scenario.get("audience", "0"),
        ],
        "end": ["end", base, "token-abc", scenario.get("id", "")],
        "end-without-start": ["end-without-start", base, "token-abc"],
    }[operation]
    result = rust(command)
    envelope = result["envelope"]
    if not envelope["ok"]:
        return rust_error(result)
    value = envelope["value"]
    if operation == "search":
        return {"categories": value["categories"]}
    if operation == "info":
        return {"info": value}
    if operation in ("start", "start-end"):
        def public_start(start):
            return {key: start[key] for key in ("status", "id", "rtmp", "key") if key in start}

        if operation == "start":
            return public_start(value)
        return {"start": public_start(value["start"]), "end": value["end"]}
    if operation in ("end", "end-without-start"):
        return {"end": value}
    raise AssertionError(operation)


def unit_stream():
    scenarios = json.loads((CORPUS / "streams.json").read_text(encoding="utf-8"))

    # Every corpus game must produce the same wire target, not just the
    # `requote_uri` string: requests runs a second urllib3 encoding pass.
    games = json.loads((CORPUS / "games.json").read_text(encoding="utf-8"))
    seen = set()
    for game in games:
        if not game or game in seen:
            continue
        seen.add(game)
        scenarios.append(
            {
                "name": f"wire-{game[:20]!r}",
                "op": "search",
                "game": game,
                "responses": [
                    {
                        "method": "GET",
                        "path": "/api/v5/slobs/tiktok/info",
                        "json": {"categories": []},
                    }
                ],
            }
        )

    for scenario in scenarios:
        handlers = build_handlers(scenario["responses"])
        STATE.reset(handlers)
        python = python_stream_scenario(scenario)
        python_records = snapshot()

        STATE.reset(handlers)
        rust_side = rust_stream_scenario(scenario)
        rust_records = snapshot()

        REPORT.compare("U2 Stream", f"{scenario['name']} (result)", python, rust_side)
        REPORT.compare(
            "U2 Stream",
            f"{scenario['name']} (requests)",
            python_records,
            rust_records,
        )


# --------------------------------------------------------------------------
#  U3 — PKCE, auth URL, callback server, token exchange
# --------------------------------------------------------------------------

def python_challenge(verifier: str) -> str:
    digest = hashlib.sha256(verifier.encode()).digest()
    return base64.urlsafe_b64encode(digest).decode().rstrip("=")


def python_auth_url(port: int, challenge: str) -> str:
    return (
        "https://streamlabs.com/slobs/login?"
        "skip_splash=true&external=electron&tiktok&force_verify"
        f"&origin=slobs&port={port}"
        f"&code_challenge={challenge}&code_flow=true"
    )


def unit_retriever_pkce():
    verifiers = [
        "abc",
        "",
        "a" * 128,
        "0123456789abcdef" * 8,
        "café ☕",
        "verifier with spaces and %25 and +",
        "x" * 300,
    ]
    for verifier in verifiers:
        REPORT.compare(
            "U3 PKCE",
            f"challenge:{verifier[:16]!r}",
            python_challenge(verifier),
            rust_value(["challenge", verifier]),
        )
    for port, challenge in [(1, "abc"), (65535, "x" * 43), (0, "")]:
        REPORT.compare(
            "U3 auth URL",
            f"port={port}",
            python_auth_url(port, challenge),
            rust_value(["auth-url", str(port), challenge]),
        )


def python_callback(port: int, raw: bytes):
    retriever = PyTokenRetriever()
    server = retriever._start_callback_server(port)
    try:
        status, headers, body = raw_request(port, raw)
        completed = retriever._server_event.wait(timeout=5)
    finally:
        server.shutdown()
        server.server_close()
    outcome = {
        "outcome": "received" if completed else "timed_out",
        "code": retriever._auth_code,
    }
    return status, headers, body, outcome

def rust_callback(port: int, raw: bytes):
    proc = subprocess.Popen(
        [str(CLI), "oauth-callback", str(port), "5"],
        env=rust_env(),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    if not wait_until_listening(port, timeout=5):
        proc.kill()
        raise RuntimeError("rust callback server did not listen")
    status, headers, body = raw_request(port, raw)
    stdout, _ = proc.communicate(timeout=10)
    lines = [line for line in stdout.decode("utf-8").splitlines() if line.strip()]
    envelope = json.loads(lines[-1])
    value = envelope["value"]
    received = value["outcome"] == "received"
    outcome = {
        "outcome": "received" if received else "timed_out",
        "code": value.get("code") if received else None,
    }
    return status, headers, body, outcome


def raw_get(path: str, method: str = "GET") -> bytes:
    return (
        f"{method} {path} HTTP/1.1\r\n"
        f"Host: 127.0.0.1\r\n"
        f"Connection: close\r\n\r\n"
    ).encode("ascii")


def unit_retriever_callback():
    cases = [
        ("success", "/?success=true&code=abc"),
        ("blank-code", "/?success=true&code="),
        ("code-without-value", "/?success=true&code"),
        ("success-false", "/?success=false&code=abc"),
        ("missing-success", "/?code=abc"),
        ("encoded-code", "/?success=true&code=a%20b"),
        ("duplicate-success", "/?success=true&success=false&code=abc"),
        ("extra-params", "/?success=true&code=abc&state=xyz"),
        ("no-query", "/"),
        ("post-method", "/?success=true&code=abc"),
    ]
    for name, path in cases:
        method = "POST" if name == "post-method" else "GET"
        raw = raw_get(path, method)

        port = free_port()
        py_status, py_headers, py_body, py_outcome = python_callback(port, raw)

        port = free_port()
        rs_status, rs_headers, rs_body, rs_outcome = rust_callback(port, raw)

        REPORT.compare(
            "U3 callback",
            name + " (response)",
            {
                "status": py_status,
                "content_type": py_headers.get("content-type"),
                "body": py_body.decode("utf-8", "replace"),
            },
            {
                "status": rs_status,
                "content_type": rs_headers.get("content-type"),
                "body": rs_body.decode("utf-8", "replace"),
            },
        )
        REPORT.compare("U3 callback", name + " (outcome)", py_outcome, rs_outcome)


def unit_token_exchange():
    verifier = "fixed-verifier-0123456789"
    scenarios = [
        ("ok", 200, {"success": True, "data": {"oauth_token": "oauth-abc"}}),
        ("success-false", 200, {"success": False, "data": {"oauth_token": "x"}}),
        ("success-zero", 200, {"success": 0, "data": {"oauth_token": "x"}}),
        ("success-string", 200, {"success": "yes", "data": {"oauth_token": "x"}}),
        ("missing-data", 200, {"success": True}),
        ("missing-token", 200, {"success": True, "data": {}}),
        ("token-null", 200, {"success": True, "data": {"oauth_token": None}}),
        ("http-500", 500, {"success": True, "data": {"oauth_token": "x"}}),
        ("http-401", 401, {"success": False}),
    ]
    for name, status, body in scenarios:
        handlers = [
            handler("GET", "/api/v5/slobs/auth/data", json_body=body, status=status)
        ]

        STATE.reset(handlers)
        retriever = PyTokenRetriever()
        retriever.code_verifier = verifier
        try:
            python = {"token": retriever._exchange_code_for_token("the-code")}
        except Exception as error:
            python = py_error(error)
        python_records = snapshot()

        STATE.reset(handlers)
        result = rust(["token-exchange", MOCK_BASE, verifier, "the-code"])
        envelope = result["envelope"]
        rust_side = (
            {"token": envelope["value"]} if envelope["ok"] else rust_error(result)
        )
        rust_records = snapshot()

        REPORT.compare("U3 token exchange", name, python, rust_side)
        REPORT.compare("U3 token exchange request", name, python_records, rust_records)

    # Non-JSON body.
    handlers = [
        handler("GET", "/api/v5/slobs/auth/data", text_body="<html>nope</html>")
    ]
    STATE.reset(handlers)
    retriever = PyTokenRetriever()
    retriever.code_verifier = verifier
    try:
        python = {"token": retriever._exchange_code_for_token("the-code")}
    except Exception as error:
        python = py_error(error)
    python_records = snapshot()

    STATE.reset(handlers)
    result = rust(["token-exchange", MOCK_BASE, verifier, "the-code"])
    envelope = result["envelope"]
    rust_side = {"token": envelope["value"]} if envelope["ok"] else rust_error(result)
    rust_records = snapshot()

    REPORT.compare("U3 token exchange", "non-json", python, rust_side)
    REPORT.compare(
        "U3 token exchange request", "non-json", python_records, rust_records
    )


# --------------------------------------------------------------------------
#  U4 — local token finder
# --------------------------------------------------------------------------

def python_find_local_token(directory: str):
    pattern = re.compile(r'"apiToken":"([a-f0-9]+)"', re.IGNORECASE)
    files = sorted(
        glob.glob(os.path.join(directory, "*.log")),
        key=os.path.getmtime,
        reverse=True,
    )
    for file in files:
        try:
            with open(file, "rb") as handle:
                content = handle.read().decode("utf-8", errors="ignore")
            content = re.sub(r"[\x00]", "", content)
            matches = pattern.findall(content)
            if matches:
                return matches[-1]
        except Exception:
            continue
    return None


def make_leveldb_fixture(root: Path) -> list[str]:
    root.mkdir(parents=True, exist_ok=True)
    fixtures = []

    single = root / "single"
    single.mkdir()
    (single / "000003.log").write_bytes(b'xx"apiToken":"aaaa1111"yy')
    fixtures.append(str(single))

    multiple = root / "multiple"
    multiple.mkdir()
    (multiple / "000003.log").write_bytes(
        b'"apiToken":"first111"\0\0"apiToken":"second222"'
    )
    fixtures.append(str(multiple))

    case = root / "case"
    case.mkdir()
    (case / "000003.LOG").write_bytes(b'"apiToken":"ABCDEF01"')
    fixtures.append(str(case))

    invalid = root / "invalid-utf8"
    invalid.mkdir()
    (invalid / "000003.log").write_bytes(
        b'"apiToken":"ff0011"\xff\xfe"' + b"\0" * 10 + b'"apiToken":"ee22"'
    )
    fixtures.append(str(invalid))

    ordering = root / "ordering"
    ordering.mkdir()
    old = ordering / "000001.log"
    new = ordering / "000002.log"
    old.write_bytes(b'"apiToken":"old1111"')
    new.write_bytes(b'"apiToken":"new2222"')
    os.utime(old, (1_600_000_000, 1_600_000_000))
    os.utime(new, (1_600_000_100, 1_600_000_100))
    fixtures.append(str(ordering))

    ignored = root / "ignored"
    ignored.mkdir()
    (ignored / "000003.ldb").write_bytes(b'"apiToken":"ignored1"')
    (ignored / "notes.txt").write_bytes(b'"apiToken":"ignored2"')
    (ignored / "000004.log").mkdir()
    fixtures.append(str(ignored))

    empty = root / "empty"
    empty.mkdir()
    fixtures.append(str(empty))

    missing = root / "does-not-exist"
    fixtures.append(str(missing))

    return fixtures


def unit_local_token():
    with tempfile.TemporaryDirectory() as temp:
        fixtures = make_leveldb_fixture(Path(temp))
        for directory in fixtures:
            REPORT.compare(
                "U4 local token",
                Path(directory).name,
                python_find_local_token(directory),
                rust_value(["local-token", directory]),
            )


# --------------------------------------------------------------------------
#  Version / requote / py-str
# --------------------------------------------------------------------------

def unit_versions():
    cases = json.loads((CORPUS / "versions.json").read_text(encoding="utf-8"))
    for case in cases:
        tag = case["tag"]
        current = case["current"]
        latest = tag.lstrip("v")
        try:
            newer = pyversion.parse(latest) > pyversion.parse(current)
        except Exception:
            newer = False
        name = f"{tag!r} vs {current!r}"
        REPORT.compare(
            "U6 version comparison",
            name,
            {"stripped": latest, "newer": newer},
            {
                "stripped": rust_value(["strip-v", tag]),
                "newer": rust_value(["pep440", latest, current])["newer"],
            },
        )


def unit_requote():
    games = json.loads((CORPUS / "games.json").read_text(encoding="utf-8"))
    for game in games:
        url = (
            "https://streamlabs.com/api/v5/slobs/tiktok/info?category="
            + game[:25]
        )
        REPORT.compare(
            "U2 requote",
            repr(game),
            requests.utils.requote_uri(url),
            rust_value(["requote", url]),
        )


def unit_pystr():
    values = [
        None, True, False, 0, 1, -1, 1.0, -0.0, 1.5, 1e20, 1e-5, 123456789012345678,
        "", "text", "a'b", 'a"b', "both ' and \"", "line\nbreak", "tab\there",
        "\x00\x1f\x7f", "café ☕", [], [1, "a", None], {}, {"a": 1, "b": None},
        {"nested": [1, {"x": True}]}, 3.141592653589793,
    ]
    for value in values:
        encoded = json.dumps(value, ensure_ascii=False)
        REPORT.compare(
            "U6 Python repr",
            encoded[:40],
            {"str": str(value), "repr": repr(value)},
            {
                "str": rust_value(["py-str", encoded]),
                "repr": rust_value(["py-repr", encoded]),
            },
        )


# --------------------------------------------------------------------------
#  U5 — GUI state machine
# --------------------------------------------------------------------------

GUI_SCENARIOS = [
    ("initial", [], None, []),
    ("token-set", ["token=abc123"], None, []),
    ("token-cleared", ["token="], None, []),
    ("toggle-token", ["toggle-token"], None, []),
    ("help", ["help"], None, []),
    ("donation", ["donation"], None, []),
    (
        "donation-suppressed",
        ["donation"],
        {"suppress_donation_reminder": True},
        [],
    ),
    (
        "save-fields",
        ["title=My Stream", "game=Just Chatting", "mature=1", "save"],
        None,
        [],
    ),
    ("game-no-token", ["game=Just Chatting"], None, []),
    (
        "refresh-live",
        ["token=tok-123", "refresh"],
        None,
        [
            {
                "method": "GET",
                "path": "/api/v5/slobs/tiktok/info",
                "json": {
                    "user": {"username": "streamer"},
                    "application_status": {"status": "approved"},
                    "can_be_live": True,
                },
            }
        ],
    ),
    (
        "refresh-not-live",
        ["token=tok-456", "refresh"],
        None,
        [
            {
                "method": "GET",
                "path": "/api/v5/slobs/tiktok/info",
                "json": {
                    "user": {"username": "pending"},
                    "application_status": {"status": "pending"},
                    "can_be_live": False,
                },
            }
        ],
    ),
    (
        "refresh-can-be-live-null",
        ["token=tok-789", "refresh"],
        None,
        [
            {
                "method": "GET",
                "path": "/api/v5/slobs/tiktok/info",
                "json": {"can_be_live": None},
            }
        ],
    ),
    (
        "refresh-can-be-live-number",
        ["token=tok-987", "refresh"],
        None,
        [
            {
                "method": "GET",
                "path": "/api/v5/slobs/tiktok/info",
                "json": {
                    "user": {"username": "numeric"},
                    "can_be_live": 1,
                },
            }
        ],
    ),
]


def seed_gui_dir(directory: Path, config: dict | None):
    directory.mkdir(parents=True, exist_ok=True)
    if config is not None:
        (directory / "config.json").write_text(
            json.dumps(config), encoding="ascii"
        )


def python_gui(directory: Path, actions: list[str]) -> tuple[dict, list[dict]]:
    env = os.environ.copy()
    env["SL_REFERENCE_DIR"] = str(REFERENCE)
    env["SL_MOCK_BASE"] = MOCK_BASE
    env["QT_QPA_PLATFORM"] = "offscreen"
    env["PYTHONIOENCODING"] = "utf-8"
    proc = subprocess.run(
        [PYTHON313, str(HERE / "gui_probe.py"), *actions],
        cwd=str(directory),
        env=env,
        capture_output=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            "gui_probe failed:\n" + proc.stderr.decode("utf-8", "replace")
        )
    snapshot_value = json.loads(proc.stdout.decode("utf-8"))
    config_bytes = None
    path = directory / "config.json"
    if path.exists():
        config_bytes = path.read_bytes()
    return snapshot_value, config_bytes


def rust_gui(directory: Path, actions: list[str]) -> tuple[dict, list[dict]]:
    environment = rust_env()
    proc = subprocess.run(
        [str(GUI), "--dump-state", *actions],
        cwd=str(directory),
        env=environment,
        capture_output=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            "rust gui probe failed:\n" + proc.stderr.decode("utf-8", "replace")
        )
    snapshot_value = json.loads(proc.stdout.decode("utf-8"))
    config_bytes = None
    path = directory / "config.json"
    if path.exists():
        config_bytes = path.read_bytes()
    return snapshot_value, config_bytes


def unit_gui():
    with tempfile.TemporaryDirectory() as temp:
        temp = Path(temp)
        for name, actions, config, responses in GUI_SCENARIOS:
            handlers = build_handlers(responses)

            py_dir = temp / f"py-{name}"
            seed_gui_dir(py_dir, config)
            STATE.reset(handlers)
            python_dump, python_config = python_gui(py_dir, actions)
            python_records = snapshot()

            rs_dir = temp / f"rs-{name}"
            seed_gui_dir(rs_dir, config)
            STATE.reset(handlers)
            rust_dump, rust_config = rust_gui(rs_dir, actions)
            rust_records = snapshot()

            REPORT.compare("U5 GUI", name + " (state)", python_dump, rust_dump)
            REPORT.compare(
                "U5 GUI", name + " (config bytes)", python_config, rust_config
            )
            REPORT.compare(
                "U5 GUI", name + " (requests)", python_records, rust_records
            )


# --------------------------------------------------------------------------
#  Main
# --------------------------------------------------------------------------

UNITS = [
    ("U1 config.json", unit_config),
    ("U1 config.json (non-string values)", unit_config_known_divergence),
    ("U2 Stream", unit_stream),
    ("U2 requote", unit_requote),
    ("U3 PKCE", unit_retriever_pkce),
    ("U3 callback", unit_retriever_callback),
    ("U3 token exchange", unit_token_exchange),
    ("U4 local token", unit_local_token),
    ("U5 GUI", unit_gui),
    ("U6 version comparison", unit_versions),
    ("U6 Python repr", unit_pystr),
]


def main():
    started = time.time()
    failures = []
    for name, function in UNITS:
        unit_start = time.time()
        try:
            function()
        except Exception as error:
            failures.append({"unit": name, "error": repr(error)})
            REPORT.unit(name)["differences"].append(
                {"case": "<unit crashed>", "error": repr(error)}
            )
        bucket = REPORT.unit(name)
        print(
            f"{name:<40} inputs={bucket['inputs_compared']:>4} "
            f"differences={len(bucket['differences']):>3} "
            f"({time.time() - unit_start:.1f}s)"
        )
    payload = REPORT.write()
    payload["unit_failures"] = failures
    payload["duration_seconds"] = round(time.time() - started, 2)
    (HERE / "last-report.json").write_text(
        json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8"
    )

    print()
    print(f"inputs compared: {payload['inputs_compared']}")
    print(f"differences:     {payload['differences_total']}")
    print(f"known deviations: {len(payload['known_differences'])}")
    print(f"report:          {HERE / 'last-report.json'}")
    if failures:
        for failure in failures:
            print(f"  unit crashed: {failure['unit']}: {failure['error']}")
    return 0 if payload["differences_total"] == 0 and not failures else 1


if __name__ == "__main__":
    raise SystemExit(main())
