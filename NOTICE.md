# NOTICE

This Rust workspace is a behaviour-preserving port of:

**StreamLabs TikTok Stream Key Generator v2.0.9**
- Upstream: <https://github.com/Loukious/StreamlabsTikTokStreamKeyGenerator>
- Reference tag: `v2.0.9` (commit `ef03fb2`)
- Copyright (C) the upstream authors
- Licensed under the GNU General Public License, version 3 (see `LICENSE`)

The Python reference implementation is kept in
`../python-reference/StreamLabsTikTokStreamKeyGenerator-2.0.9/` for the
differential harness. It is not part of the Rust binary and is not distributed
with it.

Rust dependencies and their licences are listed by `cargo metadata`; the direct
dependencies are `eframe`/`egui` (MIT OR Apache-2.0), `reqwest` (MIT OR
Apache-2.0), `serde_json` (MIT OR Apache-2.0), `tiny_http`
(MIT OR Apache-2.0), `pep440_rs` (Apache-2.0 OR BSD-2-Clause), `base64`
(MIT OR Apache-2.0), `sha2` (MIT OR Apache-2.0), `getrandom`
(MIT OR Apache-2.0), `regex` (MIT OR Apache-2.0), `encoding_rs`
(MIT OR Apache-2.0), `uuid` (Apache-2.0 OR MIT), `url` (MIT OR Apache-2.0),
and `webbrowser` (MIT OR Apache-2.0).

Because the port is a derivative work of a GPL-3.0 project, the combined work
is distributed under GPL-3.0. See `LICENSE`.
