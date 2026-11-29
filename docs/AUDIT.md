# Audit — StreamLabs TikTok Stream Key Generator v2.0.9

## 1. What was actually in the working directory

The supplied folder `StreamLabsTikTokStreamKeyGeneratorRelease-win-2.0.9` contains
**no Python source code**. It is the published, compiled Windows distribution:

| Item | Kind | Notes |
|---|---|---|
| `StreamLabsTikTokStreamKeyGenerator.exe` | PE32+ executable | 20,886,016 bytes |
| `python313.dll`, `python3.dll`, `*.pyd` | CPython 3.13 runtime | bundled runtime |
| `PySide6/`, `pyside6.abi3.dll`, `qt6*.dll` | Qt 6 (PySide6) | bundled GUI stack |
| `shiboken6/`, `shiboken6.abi3.dll` | Shiboken bindings runtime | bundled |
| `libcrypto-3.dll`, `libssl-3.dll`, `libffi-8.dll` | OpenSSL / libffi | bundled |
| `certifi/cacert.pem` | CA bundle | used by `requests` |
| `config.json` | runtime user config | 97 bytes, generated on first save |

There are **no `.py`, `.pyc`, `.pyz`, `.spec` files anywhere in the folder or in
`StreamLabsTikTokStreamKeyGeneratorRelease-win-2.0.9.zip`**.

### 1.1 Build system identified

The executable is a **Nuitka** standalone build, not PyInstaller:

- The PyInstaller `MEI` archive cookie is absent (verified by byte scan).
- 31 ASCII occurrences of `nuitka`, including `__nuitka_version__`,
  `__nuitka_binary_dir`, `nuitka_module_loader`, `nuitka_distribution`,
  `Nuitka: A segmentation fault has occurred`, and the version-check URLs.
- UI strings from the Python source are present verbatim 4× (the onefile payload
  appears twice in the PE image), e.g. `Waiting for login`, `Searching`,
  `Paste token here or load below...`, `Never show this message again`,
  `Authentication successful! You can close this tab.`

Nuitka compiles Python to C and then to native code. There is no supported
decompiler, so the original AST cannot be recovered from the binary.

### 1.2 Reference source used

The application is open source under **GPL-3.0**:

- Repository: <https://github.com/Loukious/StreamLabsTikTokStreamKeyGenerator>
- Tag matched to this build: **`v2.0.9`** (`ef03fb2`, "fix: emit token_ready
  signal instead of restore_online_btn when token is obtained")
- The release folder name and all embedded runtime strings match `v2.0.9`.
- Fetched verbatim into `../python-reference/StreamLabsTikTokStreamKeyGenerator-2.0.9/`.

All parity claims below are relative to **that source**, not to a guess.

## 2. Source inventory

| File | Lines | Responsibility |
|---|---|---|
| `StreamLabsTikTokStreamKeyGenerator.py` | 613 | `StreamApp(QMainWindow)` — entire GUI, config I/O, local token scan, threading, dialogs, startup timers |
| `Stream.py` | 45 | `Stream` — Streamlabs REST client (`search`, `start`, `end`, `getInfo`) |
| `TokenRetriever.py` | 184 | PKCE OAuth: verifier/challenge, ephemeral-port HTTP callback server, browser launch, code→token exchange |
| `Updater.py` | 27 | `VersionChecker.check_update()` — GitHub releases API + PEP 440 comparison |
| `_version.py` | generated | `__version__ = "2.0.9"` (written by CI, not in the tarball) |
| `requirements.txt` | 5 | `PySide6>=6.9.0`, `requests>=2.32.3`, `nuitka>=2.6.9`, `clang>=20.1.0`, `packaging>=26.0` |

Third-party imports actually used at runtime: `PySide6`, `requests`,
`packaging.version`, plus stdlib (`hashlib`, `json`, `os`, `base64`, `socket`,
`threading`, `webbrowser`, `http.server`, `urllib.parse`, `glob`, `platform`,
`re`, `sys`, `traceback`).

`selenium`, `seleniumbase`, `tkinter` and Chrome automation are **not** used in
v2.0.9 (they were removed in v2.0.0).

## 3. Behaviour surface (units of parity)

### 3.1 Persistent state

- Single file: `config.json` in the **process working directory** (relative path).
- Read once at startup; written on every `save_config()` call, including the
  implicit call at the end of `refresh_account_info()`.
- Written with `json.dump` defaults: insertion-ordered keys, `", "` / `": "`
  separators, `ensure_ascii=True`, lowercase `true`/`false`, no trailing newline.
- Keys: `title` (str), `game` (str), `audience_type` (str `"0"`/`"1"`), `token`
  (str), `suppress_donation_reminder` (bool).
- Read tolerates any JSON / any missing keys over a bare `except`.

### 3.2 Network endpoints

| Method | URL | Caller | Timeout |
|---|---|---|---|
| GET | `https://streamlabs.com/api/v5/slobs/tiktok/info` | `Stream.getInfo` | none |
| GET | `https://streamlabs.com/api/v5/slobs/tiktok/info?category=<g>` | `Stream.search` | none |
| POST | `https://streamlabs.com/api/v5/slobs/tiktok/stream/start` (multipart) | `Stream.start` | none |
| POST | `https://streamlabs.com/api/v5/slobs/tiktok/stream/<id>/end` | `Stream.end` | none |
| GET | `https://streamlabs.com/api/v5/slobs/auth/data?code_verifier=&code=` | `TokenRetriever` | 30 s |
| GET | `https://api.github.com/repos/Loukious/StreamlabsTikTokStreamKeyGenerator/releases/latest` | `VersionChecker` | 5 s |
| GET | `https://streamlabs.com/slobs/login?...` (browser) | `TokenRetriever` | — |

Session headers on every `Stream` request:
`user-agent` (exact StreamlabsDesktop 1.17.0 string) and
`authorization: Bearer <token>`.

Multipart fields in order: `title`, `device_platform=win32`, `category`,
`audience_type`; each is a `(None, value)` tuple, i.e. a form field **without a
filename**.

### 3.3 Local callback server (OAuth)

- Binds `127.0.0.1` on an OS-chosen free port (port 0 probe, then re-bind).
- Handles **GET only**; other verbs get the stdlib 501 page.
- Success condition: `parse_qs(query)["success"][0] == "true"` **and**
  `"code" in params`. `parse_qs` drops blank values, so `code=` counts as absent.
- Response 200 with body `<h2>Authentication successful! You can close this tab.</h2>`
  or 400 with `<h2>Authentication failed. Please try again.</h2>`,
  `Content-Type: text/html`, `Content-Length`, then the server event is set in
  both cases.
- Suppresses access logging.

### 3.4 Startup / timers

- `load_config()` → `refresh_account_info()` → implicit `save_config(False)`.
- 3 s after show: modal donation reminder.
- 3 s after that dialog closes: GitHub update check (blocking on the GUI thread).
- 5 s default wait for OAuth callback (300 s).

### 3.5 GUI state machine

Widget texts, layout, initial enabled/disabled states, and transitions are all
part of the contract (see `PARITY-CONTRACT.md` §5). Notable rules:

- `go_live` enabled ⇔ token field non-empty (`textChanged`).
- Account info (`username`, `application_status.status`, `can_be_live`) written
  into read-only fields with defaults `"Unknown"`, `"Unknown"`, `"False"`.
- `can_be_live` false ⇒ title, game, mature and go-live disabled; true ⇒ enabled.
- Game typing spawns an **unthrottled thread per keystroke**; results arrive via
  a queued signal; list visibility ⇔ result list non-empty.
- Suggestion click sets the game text and resolves `game_mask_id` by exact
  `full_name` match; `"Other"` maps to `""`.
- `start` success sets URL/key, enables End, disables Go Live, shows
  "Stream started successfully!".
- `end` success clears URL/key, enables Go Live, disables End, shows
  "Stream ended successfully!".
- Copy writes the widget text to the clipboard and shows "Text copied to clipboard!".
- Help text, donate URL, live-monitor URL, update prompt text are fixed strings.

## 4. Defects and dead code observed (preserved, not fixed)

Per the port contract, behaviour is preserved; these are recorded as follow-ups:

1. `handle_ui_update()` is connected to `update_ui` but nothing emits it — dead.
2. `binary_location_entry` (Linux only) is created and never read — dead UI.
3. `search_games()` shows a `QMessageBox` from a worker thread (Qt thread-safety
   violation); races are possible between keystrokes.
4. `Stream.end()` uses `self.id` before it exists → `AttributeError` if End is
   somehow pressed first (button is disabled, so only reachable via API misuse).
5. `Stream.search()` assumes `categories` exists; a missing key raises `KeyError`.
6. `refresh_account_info()` performs blocking network I/O on the GUI thread.
7. `_find_local_token()` does a full read of every `*.log` file on every click.
8. Exception text from Python (`str(e)`) leaks into dialogs; Rust cannot match
   it byte-for-byte for arbitrary errors.

## 5. Portability notes

- `platform.system()` branches: Windows and Darwin support local token scan;
  Linux shows "Unsupported operating system for local token retrieval.".
- Config text I/O uses the platform locale encoding (`open()` with no `encoding=`).
  On Windows that is CP1252; writes are pure ASCII because `ensure_ascii=True`.
- `sorted(files, key=mtime, reverse=True)` with `glob` ordering for mtime ties.
