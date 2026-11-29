# Compatibility report — Python v2.0.9 → Rust

Evidence for this report: `tests/differential/last-report.json`, produced by
`tests/differential/run_all.py`.

* Last run: **323 inputs compared, 0 differences, 1 documented deviation**
* Python reference: `v2.0.9` (`ef03fb2`)
* Environment: Python 3.13.9, requests 2.34.2, urllib3 2.8.0, packaging 26.3,
  PySide6 6.12.0; Rust 1.100.0 (`stable-x86_64-pc-windows-gnu`)

## 1. Verified behaviour (by unit)

| Unit | Inputs | Differences | What was compared |
|---|---:|---:|---|
| U1 `config.json` | 29 | 0 | Exact bytes written (`json.dump` layout, key order, `ensure_ascii`, no trailing newline) and the five loaded values, including corrupt/partial/typed/CP1252 fixtures |
| U1 `config.json` non-string fields | 1 | 0 (1 known) | `title: 42`: Python aborts with `TypeError`, Rust is tolerant (§3.3) |
| U2 `Stream` | 104 | 0 | 23 scripted search/info/start/end scenarios plus every corpus game through the mock: return value or exception class, raw request target, compared headers, multipart body |
| U2 URL preparation | 30 | 0 | `requests.utils.requote_uri` for every corpus game (the lower-level normaliser) |
| U3 PKCE | 7 | 0 | Challenge `base64url(sha256(verifier)).rstrip("=")` for ASCII, empty, long and non-ASCII verifiers |
| U3 auth URL | 3 | 0 | Exact parameter order and separators |
| U3 callback server | 20 | 0 | HTTP status, `Content-Type`, body and captured code for success, blank code, missing `success`, duplicate params, encoded code and POST |
| U3 token exchange | 10 | 0 | Success/failure/HTTP-error/non-JSON/missing-token results |
| U3 token exchange request | 10 | 0 | Request URL, headers and body sent for each exchange case |
| U4 local token | 8 | 0 | Newest-file-wins, last match wins, uppercase hex, invalid UTF-8, NULs, ignored extensions, missing directory |
| U5 GUI | 39 | 0 | 13 state-machine scenarios × (state snapshot, `config.json` bytes, HTTP requests): initial, token, toggle, help, donation, suppressed donation, save, game typing, four account-info shapes |
| U6 version comparison | 35 | 0 | `lstrip('v')` and PEP 440 ordering including pre/post/dev/local, leading zeros, epochs, invalid strings |
| U6 Python `str`/`repr` | 27 | 0 | Scalars, floats, strings with quotes/escapes, lists and dicts |

Features re-implemented and exercised by this evidence:

* `config.json` read/write with CP1252 text I/O, tolerant parse, Python
  truthiness for `suppress_donation_reminder`, and `audience_type == "1"` string
  comparison.
* `Stream.search/getInfo/start/end` with session `user-agent`/`authorization`,
  four-part multipart body, `Other` category appended, and Python exception
  classes (`KeyError`, `AttributeError`, JSON error).
* URL wire formatting equivalent to `requests`: urllib3's component encoding
  (`%` → `%25` when not already escaped) followed by `requote_uri`
  (`requote.rs::prepare_url`).
* PKCE verifier/challenge, login URL, single-GET callback server, success
  condition (`success=true` **and** non-empty `code`), exact HTML bodies, and
  token exchange request/response handling.
* Local leveldb token scan: path per OS, mtime-descending order, UTF-8 decode
  with invalid bytes dropped, NUL removal, case-insensitive last match.
* GUI widget inventory, static texts/tooltips/placeholders, enabled-state
  matrix, dialog texts and button sets, donation reminder + suppression,
  update prompt, and `config.json` persistence on refresh/save.
* GUI `--dump-state` snapshots the same schema as `gui_probe.py`.

## 2. Not verified (live services)

These use the real Streamlabs/GitHub endpoints in production and were exercised
only against the mock server:

1. **Go Live** (`POST /api/v5/slobs/tiktok/stream/start`) with a real token.
2. **End Live** (`POST /api/v5/slobs/tiktok/stream/{id}/end`) with a real token.
3. **Load from Web** end-to-end: real browser consent, real callback, real token
   exchange. The local server and exchange logic are verified against the mock.
4. **Refresh Account Info / account fields** against the real `/info` endpoint.
5. **Local token** against a real Streamlabs installation (fixtures only).
6. **Update check** against the live GitHub API (mock responses and PEP 440
   ordering are verified; the real release feed is not).
7. **Browser launch** (`webbrowser::open`) and clipboard (`arboard` copy) on real
   desktops.

Live flows are the highest-risk area only in the sense that remote payload
shapes can drift; the client-side request bytes were compared against Python.

## 3. Accepted deviations

These are deliberate and excluded from the parity contract.

1. **GUI rendering.** Slint is not Qt: fonts, DPI, emoji glyphs, focus rings,
   spacing, native window chrome and dialog geometry differ. Widget inventory,
   ordering, texts, enabled states, tooltips and modal semantics are preserved.
2. **Exception message text.** Python's `str(e)` for arbitrary network/JSON
   errors is leaked into dialogs. Rust preserves the error *class* and the
   well-defined messages (`KeyError`, `AttributeError`), not every backend
   string. `docs/PARITY-CONTRACT.md` §2.7.
3. **Non-string config fields.** `QLineEdit.setText` raises `TypeError` for a
   JSON number/bool/object in `title`, `game` or `token`, so Python aborts at
   startup. Rust treats such a field as empty (tolerant). This is the single
   `known_differences` entry in the report. `null` maps to `""` in both.
   *(Rationale: the upstream contract says a corrupt config must not abort
   startup; deliberately reproducing a crash was judged worse than tolerance.)*
   The same tolerance applies to malformed `/info` fields (`user.username`,
   `application_status.status`) and malformed category objects, where Python's
   `QLineEdit.setText`/`category["full_name"]` would raise and show an error or
   drop the update. Well-formed payloads are compared exactly.
4. **Apostrophe in the query string.** The `url` crate percent-encodes `'` to
   `%27` in special-scheme queries (WHATWG); urllib3 sends `'` raw. The two
   forms are RFC 3986-equivalent; the harness folds `%27` → `'` before
   comparing raw targets.
5. **TLS backend and CA store.** requests uses OpenSSL + certifi; reqwest uses
   rustls + platform roots. Certificate acceptance can differ in edge cases.
6. **Implicit transport headers.** `accept-encoding`, `connection`,
   `content-length` formatting, header casing/order and `Date`/`Server` are not
   compared.
7. **Threading and timers.** Suggestion-race winner, worker-thread interleaving
   and ±250 ms timer jitter are unspecified in Python too.
8. **JSON response key order.** Only parsed values are compared; config output
   bytes are compared exactly.
9. **Local-token tie order.** Files with identical mtimes are ordered by
   directory enumeration in Python (`glob`), which is unspecified; Rust uses a
   stable sort by mtime. Distinct mtimes are verified.
10. **Python JSON error column.** Rust's parse errors reproduce the shape
    (`reason: line L column C`) but not CPython's character offset.
11. **`char` column helper in `error.rs`.** Best-effort only; not part of the
    compared surface.

## 4. Reproducing

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\w64devkit\bin;$env:PATH"
cargo build --workspace
Z:\tools\python313\python.exe tests\differential\run_all.py
```

The report is rewritten at `tests/differential/last-report.json`. A non-zero
exit code means at least one difference was recorded (except listed known
deviations, which are reported separately).
