# Migration plan — Python v2.0.9 → Rust

Read `AUDIT.md` first, then `PARITY-CONTRACT.md`. This plan follows the
five-phase port discipline: characterize first, port leaf-first, prove parity
differentially, and only then cut over.

## 0. End state

**End state A — whole-unit replacement.** One Rust workspace that ships:

- `tiktok-core` — a library with every testable behaviour (config, Streamlabs
  API, OAuth, version check, local token scan).
- `tiktok-cli` — a headless command surface used by the differential harness and
  for scripted operation.
- `tiktok-gui` — an `eframe`/`egui` desktop app reproducing the Qt GUI
  state machine.

No PyO3, no Python at runtime, no bindings to maintain. The Python
implementation stays untouched until phase 5 completes.

## 1. Seam and layout

```
rust-tiktok/
├── Cargo.toml                  workspace
├── rust-toolchain.toml
├── LICENSE                     GPL-3.0 (upstream licence)
├── NOTICE                      attribution to Loukious v2.0.9
├── COMPATIBILITY.md            living status: migrated / unverified / accepted
├── docs/
│   ├── AUDIT.md
│   ├── MIGRATION-PLAN.md
│   ├── PARITY-CONTRACT.md
│   └── DEPENDENCY-MAP.md
├── crates/
│   ├── tiktok-core/            no GUI, no global state
│   ├── tiktok-cli/             console subsystem
│   └── tiktok-gui/             windows subsystem, egui
└── tests/
    └── differential/
        ├── corpus/             golden inputs
        ├── mock_server.py      recorder/replayer
        ├── run_python.py       drives the reference modules
        ├── run_rust.py         drives the Rust binaries
        └── compare.py          normalizes and diffs, writes last-report.json
```

The seam is the **process/CLI boundary** (`tiktok-cli`) plus the **HTTP boundary**
(mock server). Nothing imports Python from Rust or vice versa.

## 2. Phase 1 — Inventory and seam ✅ (this audit)

Exit criteria met:

- Build system identified (Nuitka, no source in the release).
- Exact upstream source located and pinned (`v2.0.9`, `ef03fb2`, GPL-3.0).
- Every module, endpoint, file path, thread, timer, and string inventoried.
- Parity units `U1`–`U5` named; acceptable differences written down.
- Defects/dead code recorded rather than fixed.

## 3. Phase 2 — Characterize (before the first line of Rust)

Build the corpus and the Python-side harness against the **reference source**:

| Corpus | Contents | Count target |
|---|---|---|
| `versions.json` | PEP 440 valid/invalid, `v` prefixes, pre/post/dev/local, leading zeros, current `2.0.9` neighbours | ≥ 120 pairs |
| `games.json` | empty, 1/24/25/26 chars, emoji, surrogate-adjacent, `%`, `#`, `&`, `+`, spaces, quotes, slashes, CJK, combining marks | ≥ 40 |
| `configs.json` | valid, missing keys, numeric `audience_type`, nested values, NaN/Infinity, non-ASCII, BOM, duplicate keys, truncated | ≥ 30 |
| `tokens/` | leveldb fixtures: multiple `.log`, NUL bytes, invalid UTF-8, uppercase hex, multiple matches, zero matches, mtime ordering | ≥ 12 trees |
| `http/` | success, 200 bad JSON, 404, 500, missing keys, empty categories, `success:false`, no `oauth_token`, non-JSON, HTML | ≥ 20 scenarios |

Every case records the Python result as JSON. These are *characterization*
tests: they encode what the code does, bugs included.

## 4. Phase 3 — Port leaf-first

Order matters; each step is independently testable.

| Step | Module | Depends on | Differential unit |
|---|---|---|---|
| 3.1 | `version` (PEP 440 compare, `lstrip('v')`) | `pep440_rs` | `U?` (corpus) |
| 3.2 | `jsonwrite` (Python-compatible serializer) | `serde_json` | `U1` |
| 3.3 | `config` (load defaults, save bytes) | 3.2 | `U1` |
| 3.4 | `local_token` (glob, sort, decode, regex) | FS fixtures | `U4` |
| 3.5 | `requote` + `multipart` primitives | — | `U2` (request capture) |
| 3.6 | `stream` client | 3.5 | `U2` |
| 3.7 | `retriever` (PKCE + callback server + exchange) | `sha2`,`base64`,`tiny_http` | `U3` |
| 3.8 | `updater` | 3.1, `reqwest` | `U2`/corpus |
| 3.9 | `cli` surface | all | process harness |
| 3.10 | `gui` (eframe) | all | `U5` state-machine tests |

The GUI is last because it is a thin state machine over `tiktok-core`.

## 5. Phase 4 — Run both

- Mock HTTP server records raw request targets/bodies; Python and Rust hit the
  same scenarios; differ normalizes boundary/Date/Server.
- FS fixtures are copied per run so mtimes are controlled.
- `compare.py` writes `tests/differential/last-report.json` with
  `inputs_compared`, `differences`, and per-unit breakdown.
- CI gate: `differences == 0` **and** `inputs_compared >= corpus minimum`.

## 6. Phase 5 — Cut over and delete (not done in this session)

Only after phase 4 is green:

1. Tag the Rust workspace.
2. Replace the release pipeline with `cargo build --release`.
3. Delete the Python reference and the compiled distribution.
4. Keep `NOTICE` and GPL-3.0.

The user's instruction "do not delete Python until validation is complete" maps
exactly onto this phase; nothing Python is deleted here.

## 7. Verification commands

```powershell
cargo check --workspace --all-targets
cargo test  --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --check
python tests/differential/run_all.py     # Python side + comparison
```

## 8. Risk register

| Risk | Impact | Mitigation |
|---|---|---|
| `requests` URL normalization differs from `url`/`reqwest` | server sees a different query | hand-written `requote_uri`; raw-target capture in harness |
| Python `str()` formatting in `can_be_live` | UI text differs | dedicated formatter + corpus |
| PEP 440 edge cases | wrong update prompt | `pep440_rs` + 120-pair corpus |
| CP1252 config decoding on Windows | mojibake vs UTF-8 | `encoding_rs`, platform branch, fixture test |
| OAuth needs a human and a real Streamlabs account | live flow unverifiable in CI | callback server and exchange tested against mock; live flow documented as unverified |
| Streamlabs API needs an eligible account | `start`/`end`/`getInfo` live paths unverifiable | protocol-level parity against mock; live smoke test manual only |
| GUI toolkit change | no pixel parity | accepted deviations listed; state-machine tests instead |
| egui/reqwest API churn | build breakage | pinned conservative versions |
| No MSVC | linker failure | gnu toolchain + w64devkit, verified by `cargo check` |

## 9. Deliverable for this session

- Audit, plan, contract, dependency map (this folder).
- Rust workspace with core + CLI + GUI, compiling and lint-clean.
- Characterization corpus + differential harness.
- `COMPATIBILITY.md` listing migrated features, accepted deviations, and
  explicitly unverified live-network/GUI-pixel areas.
- Python reference left in place.
