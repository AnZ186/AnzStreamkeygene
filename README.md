# StreamLabs TikTok Stream Key Generator — Rust port

A behaviour-preserving Rust port of
[StreamLabs TikTok Stream Key Generator v2.0.9](https://github.com/Loukious/StreamlabsTikTokStreamKeyGenerator)
(Python 3 + PySide6). The GUI is rebuilt with [Slint](https://slint.dev) 1.18;
every network,
filesystem, PKCE and persistence behaviour is ported one-for-one and checked
against the Python source by a differential harness.

* Upstream reference: tag `v2.0.9` (`ef03fb2`) in
  `../python-reference/StreamLabsTikTokStreamKeyGenerator-2.0.9/`
* Licence: GPL-3.0 (`LICENSE`, `NOTICE.md`)
* Parity status: **323 differential inputs, 0 differences, 1 documented
  deviation** (see `COMPATIBILITY.md` and `tests/differential/last-report.json`)

## Workspace layout

| Crate | Purpose |
|---|---|
| `crates/tiktok-core` | Every non-GUI behaviour: `config.json` bytes, `Stream` client, PKCE/OAuth callback and token exchange, local leveldb token scan, PEP 440 comparison, Python-compatible JSON/repr/URL helpers |
| `crates/tiktok-gui` | Slint desktop app. `model.rs` holds the Qt-free state machine; `ui/app.slint` is a thin projection of it. `--dump-state` prints a JSON snapshot for the harness |
| `crates/tiktok-cli` | Headless command surface used by the differential harness (JSON envelope on the last stdout line) |

Documentation:

* `docs/AUDIT.md` — what the Python app does, defects preserved verbatim
* `docs/PARITY-CONTRACT.md` — the clauses the port must satisfy, and what is
  explicitly excluded
* `docs/MIGRATION-PLAN.md`, `docs/DEPENDENCY-MAP.md` — plan and crate mapping
* `COMPATIBILITY.md` — migrated features, unverified flows, accepted deviations

## Building

The workspace builds with the stable GNU toolchain for Windows:

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\w64devkit\bin;$env:PATH"
cargo build --release --workspace
```

Binaries: `target/release/tiktok-gui.exe` (the application) and
`target/release/tiktok-cli.exe` (harness surface).

```powershell
cargo check --workspace --all-targets
cargo test  --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
```

## Running the application

`tiktok-gui.exe` behaves like the Python app:

* reads/writes `config.json` in the current working directory (same five keys,
  same byte layout, no trailing newline);
* loads a token from `%APPDATA%\slobs-client\Local Storage\leveldb\*.log` or via
  the Streamlabs OAuth browser flow;
* searches game categories, starts/ends a stream, copies URL/key, shows the
  donation reminder after three seconds and checks GitHub for updates three
  seconds after that dialog closes.

Widget *placement* is Slint-based, not Qt-based. Texts, ordering, enabled states,
dialogs, tooltips and persistence match the Python app; pixels do not (see
`COMPATIBILITY.md` §3). Window title is unchanged.

Interface notes:

* dark "studio console" theme (`ui/app.slint` `Theme` global): near-black
  `#0a0e13`, graphite cards, signal-red accent, cyan live state; Segoe UI /
  Consolas, Bahnschrift wordmark;
* custom components instead of stock widgets — `TextField`, `ActionButton`,
  `Check`, `Pill`, `Card`, `InfoRow`, plus a tooltip-capable button;
* two columns above 880 px, single column below, `ScrollView` for the rest;
* keyboard: focus rings on every control, Enter/Space activate the focused
  button, Escape closes the top dialog, Tab follows the visual order;
  accessible roles/labels on inputs, buttons and the mature-content checkbox;
* footer watermark `Anz · v2.0.9`; the Help/About dialog repeats it.

### Measured performance

`tests/bench/gui_bench.ps1` starts the release binary five times, measures
time-to-window, idle private/working set and CPU over three seconds.

| Metric (median) | egui baseline | Slint | Δ |
|---|---|---|---|
| Time to window | 44 ms | 40 ms | −9 % |
| Idle private bytes | 106.2 MB | 11.4 MB | −89 % |
| Idle working set | 75.4 MB | 26.6 MB | −65 % |
| CPU, first 3 s | 422 ms | 297 ms | −30 % |
| Steady-state CPU | continuous repaint | 0 ms / 5 s | — |
| Handles / threads | 352 / 14 | 238 / 10 | −32 % / −29 % |
| Binary size | 8.26 MB | 15.60 MB | +89 % |

The binary grows because the Slint runtime (winit backend, software renderer,
fluent style, accessibility) is statically linked; `lto`, `codegen-units = 1`
and `strip` are already enabled. Raw runs:
`tests/bench/baseline-egui.json`, `tests/bench/after-slint.json`.

## Differential harness

The harness runs both implementations against a local mock HTTP server that
records every request (method, raw target, compared headers, body). Python
traffic is redirected with a `requests.Session.request` prefix rewrite; Rust
traffic uses `SL_TIKTOK_BASE_URL` / `SL_GITHUB_API_BASE`.

```powershell
Z:\tools\python313\python.exe tests\differential\run_all.py
```

Requirements: the Python reference tree at
`../python-reference/StreamLabsTikTokStreamKeyGenerator-2.0.9/`, a Python 3.13
with `requests`, `packaging` and `PySide6`, and both binaries built (the harness
builds them if missing).

Corpus files live in `tests/differential/corpus/`:

| File | Contents |
|---|---|
| `versions.json` | PEP 440 edge cases and `lstrip('v')` tags |
| `games.json` | category strings: long, emoji, `%`, `#`, `&`, tabs, newlines, non-ASCII |
| `configs.json` | valid/partial/wrong-typed/corrupt config documents, CP1252 byte fixtures |
| `streams.json` | scripted search/info/start/end scenarios |

The report (`tests/differential/last-report.json`) states **inputs compared**
and **differences** per unit. The harness exits non-zero if any difference is
recorded, so it can gate CI. Multipart boundaries, header order, `Date`/`Server`
and TCP ports are normalised per `docs/PARITY-CONTRACT.md` §2.

GUI state is compared through `tests/differential/gui_probe.py`, which boots the
PySide6 app with `QT_QPA_PLATFORM=offscreen`, records dialogs instead of showing
them, and prints the same JSON schema as `tiktok-gui --dump-state`.

## Not verified

Live Streamlabs flows (Go Live, End Live, Load from Web, account refresh against
the real API) are covered by the mock server only; no live credentials were
used. The browser launch itself opens the real login URL but the callback and
exchange were exercised against the mock. Details in `COMPATIBILITY.md` §2.
