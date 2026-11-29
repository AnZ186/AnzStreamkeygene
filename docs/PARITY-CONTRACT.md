# Parity Contract — Python v2.0.9 → Rust

A port is only finished when this document says so. Every clause is testable;
the differential harness in `tests/differential/` is the evidence.

## 1. Unit of parity

Five independent units, each measured separately:

| ID | Unit | Compared artifact |
|---|---|---|
| `U1` | `config.json` read/write | exact bytes written, exact values loaded |
| `U2` | `Stream` HTTP client | request line + selected headers + multipart body; return value / raised error class |
| `U3` | `TokenRetriever` | PKCE pair, auth URL, callback-server HTTP response, token exchange request/result |
| `U4` | `_find_local_token` | returned token or `None` for a fixture leveldb tree |
| `U5` | GUI | widget set, static texts, initial states, state transitions and dialog texts |

The GUI is measured at the **state-machine** level, not pixel level (see §6).

## 2. Acceptable differences (explicitly excluded from comparison)

1. Multipart `boundary=` value and body boundary token.
2. HTTP `Date`, `Server`, `Host` casing, header order, and header whitespace.
3. TCP port chosen for the OAuth callback; ephemeral port reuse.
4. Timing: thread scheduling, timer jitter (±250 ms), suggestion-race winner.
5. Pixel rendering: fonts, emoji glyphs, DPI, focus rings, native window chrome,
   dialog geometry, Qt vs egui widget metrics.
6. Log/console text ordering between independent threads.
7. Backtrace content and Python traceback formatting.
8. `reqwest`'s implicit `accept-encoding`/`connection` headers (see §4.2).
9. The chosen CA store and TLS library (OpenSSL+certifi vs rustls+platform roots).
10. Ordering of keys in JSON **responses read** from the server (only values matter),
    except where clause §3.1 requires exact output bytes.

## 3. Non-negotiable parity (failures block cut-over)

### 3.1 `config.json`

- Same key order, same separators (`": "`, `", "`), `ensure_ascii=true`,
  lowercase booleans, **no trailing newline**.
- `title`, `game`, `audience_type`, `token`, `suppress_donation_reminder`
  exactly as the GUI holds them.
- `audience_type` is `"1"` iff the mature checkbox is checked, else `"0"`.
- Missing/extra/corrupt file never aborts startup; defaults apply.
- Loading compares `audience_type == "1"` **after JSON typing**: a numeric `1`
  in the file is *not* mature mode.
- `suppress_donation_reminder` uses Python truthiness over arbitrary JSON.

### 3.2 `Stream`

- `search("")` and `search(None)` return `[]` without a network call.
- Search truncates the category to the first **25 Unicode scalar values**
  before URL construction.
- URL construction reproduces `requests`' `requote_uri`:
  existing `%XX` is decoded then re-encoded, `%` becomes `%25`,
  space becomes `%20` (never `+`).
- The returned category list is the server's list with
  `{"full_name": "Other", "game_mask_id": ""}` appended last.
- `start` sends exactly four multipart form fields, in order, no filenames,
  `device_platform=win32`.
- `start` reads `response["rtmp"]`, `response["key"]`, `response["id"]`;
  any missing key prints `Error: <response>` and returns `(None, None)`.
- `end` returns `response["success"]` verbatim (any JSON truthy value).
- `getInfo` returns the parsed JSON object unchanged.
- Session headers `user-agent` and `authorization` byte-identical.
- No request timeout on any `Stream` call.

### 3.3 `TokenRetriever`

- Verifier: 64 random bytes, lowercase hex (128 chars).
- Challenge: `base64url(sha256(verifier)).rstrip("=")`, i.e. unpadded.
- Auth URL parameter order/format exactly:
  `skip_splash=true&external=electron&tiktok&force_verify&origin=slobs&port=<p>&code_challenge=<c>&code_flow=true`.
- Callback server: GET only; success iff `success=true` **and** a non-empty
  `code` is present; blank values dropped as `parse_qs` does.
- Exact bodies and statuses from AUDIT §3.3; `Content-Type: text/html`.
- The wait event is signalled for both success and failure.
- Timeout / missing code / non-200 / non-JSON / `success` falsy / missing
  `data.oauth_token` each return `None` (never panic, never throw to the GUI).
- Exchange request carries the exact UA and `Accept*` headers and the
  `code_verifier`/`code` query parameters.

### 3.4 Local token finder

- Windows path: `%appdata%\slobs-client\Local Storage\leveldb\*.log`
  (case-insensitive filesystem, `*` matches any name).
- Darwin path: `~/Library/Application Support/slobs-client/Local Storage/leveldb/*.log`.
- Other OS: no scan, error dialog, `None`.
- Files ordered by mtime descending.
- Each file read as bytes, decoded UTF-8 with invalid bytes dropped, NULs removed.
- Regex `"apiToken":"([a-f0-9]+)"`, case-insensitive, **last** match in the file.
- First file with a match wins; unreadable files are skipped and logged.

### 3.5 GUI state machine

- All static labels/buttons/placeholders/tooltips/dialog texts from the Python
  source, including `👁️`, `☕ Donate`, `Waiting for login…`, `Searching…`.
- Minimum window 800×600, title `StreamLabs TikTok Stream Key Generator`.
- Go Live disabled until the token field is non-empty.
- Account fields default to `Unknown`, `Unknown`, `False`; `can_be_live`
  is formatted with **Python `str()` semantics** (`True`/`False`/`None`/numbers).
- Enable/disable matrix in AUDIT §3.5.
- Every dialog text and button set matches, including the donation-reminder
  checkbox that persists `suppress_donation_reminder`.
- Update prompt only when `latest > current` under PEP 440, and opening the
  release URL on "Yes".

### 3.6 Version comparison

- `tag_name.lstrip('v')` (strips every leading `v`, not one).
- PEP 440 ordering, including `1.0.0rc1 < 1.0.0`, `1.0.0.post1 > 1.0.0`,
  leading zeros, `v` prefixes, local versions, and invalid versions (invalid
  on either side ⇒ no prompt, no error).

## 4. Measurement

### 4.1 Harness shape

1. **Golden corpus** (checked into `tests/differential/corpus/`): version
   strings, game names (including >25 chars, emoji, `%`, `#`, `&`, spaces,
   non-ASCII), config documents (valid, missing keys, wrong types, NaN,
   non-ASCII, nested), leveldb fixtures.
2. **Protocol harness**: a single local mock HTTP server records every request
   (method, raw target, headers, body) and replays scripted responses per
   scenario. Python runs with `requests.Session.request` redirected to the mock;
   Rust runs with `SL_TIKTOK_BASE_URL` pointing at the same mock. Raw targets
   and bodies are compared after boundary normalization.
3. **Process harness** for the CLI: same argv → compare stdout/stderr/exit code
   and produced `config.json` bytes.

### 4.2 Header comparison set

Compared exactly: `User-Agent`, `Authorization`, `Content-Type` (minus
boundary), `Accept`, and every multipart `Content-Disposition`.
Compared with tolerance: `Accept-Encoding`, `Connection`, `Content-Length`
formatting, header casing/order.

## 5. Report format

Every differential run reports **inputs compared** and **differences**, not
pass/fail. Zero differences over ten inputs is not parity. The report is written
to `tests/differential/last-report.json` and summarised in `COMPATIBILITY.md`.

## 6. Known, accepted GUI deviations

A Rust GUI cannot be Qt. The port therefore guarantees: same widget inventory,
same ordering, same texts, same enabled/disabled transitions, same modal
semantics, same persistence. It does **not** guarantee: pixel-identical layout,
native Qt styling, identical font metrics, identical emoji rendering, or
assistive-technology exposure identical to Qt.

These are recorded in `COMPATIBILITY.md` as *accepted deviations*, not as
"unverified features".

## 7. Definition of done

1. `cargo check`, `cargo test`, `cargo clippy -- -D warnings` clean.
2. Differential report: 0 differences across every corpus class in §3,
   with the input count stated.
3. GUI state-machine tests green.
4. Python implementation still present and runnable (deletion is a separate,
   later step — see MIGRATION-PLAN phase 5).
