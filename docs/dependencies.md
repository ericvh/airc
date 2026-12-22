# Dependencies

Which libraries the workspace uses for work that is not specific to it, what each replaced, and what stays written here.

Rule: code that implements a published standard, a platform convention, or a common testing technique comes from a maintained library. Code that defines this system's own contracts stays here.

## Libraries

### Runtime

The browser protocol crate `airc-web` uses the existing `base64`, `zeroize`,
`serde` and `serde_json` libraries. On browser WASM, `airc-crypto` enables
`getrandom/wasm_js` for browser entropy.

| Library | Used in | For | Replaced |
|---|---|---|---|
| `tokio-tungstenite` 0.30, `futures-util` 0.3, `tungstenite` 0.30 (tests) | `airc-daemon`, `airc-cli` tests | WebSocket upgrades, bounded frames and loopback clients | New browser transport |
| `eframe` and `egui` 0.38 | `airc-browser`, `airc-conversation` | WebGL rendering, shared message layout and editor commands | New browser client |
| `wasm-bindgen`, `wasm-bindgen-futures` and `web-sys` | `airc-browser` | Browser events, canvas, origin and WebSocket | New browser client |
| `playwright-core` | `web/smoke.cjs` only | Test the release bundle in Chromium | New browser rehearsal |
| `egui` and `eframe` 0.38 (wgpu on macOS, Glow elsewhere; AccessKit; the system clipboard through `arboard`; links through `webbrowser`) | `airc-gui` | Layout, drawing, input, the clipboard, opening a clicked link in the browser, and the native window | New client |
| `wgpu` 30 (Metal and WGSL only) | `airc-gui` on macOS | Present frames through Metal: three window buffers in place of five | OpenGL presentation on macOS, which kept 70 MB of window buffers |
| `logicraft-ui` (git, `hugoferreira/logicraft` at `7a8e842`, `neutral-palette`; MIT AND GPL-2.0-or-later) | `airc-gui` | Property rows, text fields, and menus of forms, and the accent (`set_accent`) and one-line text layout that AiRC's own segmented choices (`widgets::segments`, taken from it) read | Radio buttons, a checkbox, and a hand-drawn tab row |
| `unicode-properties` 0.1.5 and `unicode-segmentation` 1.13.3 | `airc-proto` | Unicode emoji properties and grapheme boundaries for reactions | Nothing; new reaction validation |
| Rust bindings to Core Foundation, Core Graphics, and Core Text | `airc-gui` on macOS | Rasterize native color emoji for reaction chips and the picker | Monochrome emoji in these controls |
| `image` 0.25 | `airc-gui` | Decode bounded, signed image attachments off the UI thread | Nothing; new inline previews |
| `reqwest` 0.13 (`json`, `rustls`) | `airc-mailbox` | Post push handles to the push gateway over TLS. iroh already uses it | Nothing; new push notifications |
| `pulldown-cmark` 0.13 | `airc-gui` | Parse CommonMark and Markdown extensions for the chat UI | Hand-written Markdown parser |
| `syntect` 5.3 (MIT, bundled grammars and pure-Rust regex) | `airc-gui` | Colour fenced code on a background worker | Monochrome code fences |
| `url` 2.5 | `airc-gui`, `airc-state`, `airc-daemon` | Check canonical browser origins. Validate and construct desktop forge links; check relay URLs in `daemon.yaml`, `--relay`, and the desktop's network settings | String-built destinations |
| `linkify` 0.12 | `airc-gui` | Find bare `http` and `https` addresses in message text | Hand-written address scanner |
| `emojis` 0.9 ((MIT or Apache-2.0) and Unicode-3.0; Unicode 18.0 data) | `airc-gui` | Emoji picker catalog, groups, order, and name lookup. The picker offers emoji up to Unicode 17.0 | Bundled Unicode 17.0 `catalog.txt` and its licence |
| `roaring` 0.12 | `airc-node` | Ancestor sets of ACL operations by local index, rebuilt on load | `BTreeMap<MsgId, BTreeSet<MsgId>>` stored in the checkpoint |
| `hashlink` 0.12 | `airc-gui`, `airc-node` | Least-recently-used caches: image previews, highlighted code, emoji textures, ACL resolutions, verified transport bindings. Its randomly seeded default hasher keys a replica's maps by entry ID | A hand-written LRU map; two caches that evicted the oldest entry; an unbounded resolution map; B-tree maps by entry ID, whose searches were most of a read |
| `muda` 0.22.2 (Apache-2.0 or MIT, without GTK features) | `airc-gui` on macOS | Build the native menu bar | winit's default application menu |
| `objc2` 0.6.5, `objc2-app-kit` 0.3.2, and `objc2-foundation` 0.3.2 (MIT or Apache-2.0) | `airc-gui` on macOS with `native` | Set system symbol images on native menu items, and read the system accent colour, through safe AppKit bindings. The versions are shared with `muda` | Text-only app commands in the native menus, and no **System** accent |
| `winit` 0.30 and `arboard` 3.7 | `airc-gui` on macOS | Disable winit's default menu and route native Paste to egui. The direct dependencies share versions with eframe | eframe's transitive access only |
| Lato 2.015 (font files, OFL 1.1) | `airc-gui` | Proportional text of the desktop client | The system Arial Bold and egui's Ubuntu Light |
| `rfd` 0.18 | `airc-gui` | Native image and folder choosers, opened without blocking the event loop | Nothing; new attachment workflow |
| `mac-usernotifications` 0.3.1 (MIT or Apache-2.0, without `blocking-wrappers`) | `airc-gui` on macOS with `native` | Desktop notifications through `UNUserNotificationCenter`, and clicks on them, without a nested run loop. See [ADR 0034](adr/0034-desktop-notifications.md) | Nothing; new notifications |
| `futures-lite` 2, `futures-channel` 0.3, and `futures-timer` 3 | `airc-gui` on macOS and Linux with `native` | Wait for clicks on every notification from one thread, wake it for new requests, and end each wait after 30 minutes | A thread per notification on Linux; unbounded waits |
| `notify-rust` 4.18.2 (MIT or Apache-2.0; pinned below 4.19, which needs `zbus` 6) | `airc-gui` on Linux and Windows with `native` | Freedesktop notifications over D-Bus and Windows toasts, and their default action | Nothing; new notifications |
| `pollster` 1.0 | `airc-gui` with `native` | Wait for the chooser's future on the chooser thread | A hand-written `block_on` |
| `plist` 1.10 | `airc-cli` on macOS | Write and read the launchd job definition; compare definitions by value. The desktop reads what `airc service info` reports instead | Hand-written XML and an escape that omitted quotes and accepted control characters |
| `clap` 4 (derive) | `airc-cli` | Argument parsing, help | — (used from the start) |
| `rpassword` 7 | `airc-cli` | Read a passphrase from the terminal without echo | — |
| `clap_complete` 4 | `airc-cli` | `airc completions <shell>` | Nothing; new command |
| `clap_mangen` 0.3 | `airc-cli` | `airc man` | Nothing; new command |
| `toml_edit` 0.25 | `airc-cli` | Edit project Codex configuration while preserving comments and other settings | Nothing; new config editing |
| `rustix` 1.1 (`process`) | `airc-cli` and `airc-api` on Unix | New session for detached daemons (`setsid`), real user ID for the launchd `gui/UID` domain and a process existence check for older local daemon registrations | Running `/usr/bin/id -u` |
| `rmcp` 3 (`server`, `transport-io`) | `airc-mcp` | MCP: lifecycle, revision negotiation, JSON-RPC framing, concurrency, cancellation | The hand-written JSON-RPC loop, version table, batch handling, ID recovery, and thread pool for waiting calls |
| `schemars` 1 | `airc-api`, `airc-mcp` | JSON Schema of the local API; tool input schemas are derived from it | — (used from the start) |
| `rusqlite` 0.43 (`bundled`) | `airc-store`, `airc-cli` (test), `airc-runtime` (test) | Daemon and mailbox checkpoints, durable appends, compaction, and testing compaction blocked by a reader | The journal file format: header, length and payload checks, cutting off an interrupted record |
| `zstd` 0.14 | `airc-store` | Compression of the checkpoint's replica state where it saves an eighth, and reading the compressed values of journals up to version 38 | Nothing; the state was stored uncompressed |
| `tempfile` 3 | `airc-state`, `airc-api`, `airc-runtime`, `airc-daemon`, `airc-cli`, `airc-store` | Atomic state replacement, attachment downloads, journal backup staging, daemon registrations, and private SSH forwarding sockets | Hand-written temporary names and renames |
| `same-file` 1 | `airc-store` | Check that a journal upgrade backup has an independent file identity | Platform-specific file identity checks |
| `serde_yaml_ng` 0.10 | `airc-state` | Read and write the YAML settings files `daemon.yaml` and `gui.yaml` | Nothing; new settings files |
| `etcetera` 0.11 | `airc-state`, `airc-api` | Default state and settings directories by platform convention | Hand-written `$XDG_STATE_HOME` and `$HOME` lookup |
| `secrecy` 0.10 | `airc-keys`, `airc-daemon`, `airc-cli` | Passphrases in memory: zeroed on drop, absent from `Debug` output | `String` |
| `keyring` 4 | `airc-keys` | Private identity keys or a key-file passphrase in macOS Keychain, Windows Credential Manager, or Secret Service | Nothing; storage options |
| `hex` 0.4 | `airc-api`, `airc-crypto`, `airc-keys`, `airc-daemon`, `airc-gui` | Hex in tokens, attachment and picture bytes in API results, and the `Display` form of keys and digests | A hand-written encoder and decoder |
| `base64` 0.22 | `airc-api` | Canonical base64url for compact key sharing tokens | A hand-written encoder and decoder |
| `semver` 1 | `airc-api` | Semantic Versioning precedence of release versions: the program check and the update check | Nothing; new version comparison |
| `jiff` 1 | `airc-cli`, `airc-gui` | UTC timestamps in text output and local dates and times in conversations | Hand-written civil-date arithmetic |
| `tracing` 0.1, `tracing-subscriber` 0.3 | `airc-net`, `airc-node`, `airc-runtime`, `airc-daemon`, `airc-mailbox`, `airc-cli`; `tracing-subscriber` in `airc-node` only for its simulator tests | Daemon and mailbox diagnostics on stderr, levels per target from `$AIRC_LOG` through `filter::Targets`, including the node's sync decisions. The node simulator writes the same events under the same variable. CLI tests observe compact grant commit events to stop a fixture daemon at a known point | `eprintln!` |
| `httparse` 1 | `airc-mailbox` | Parse bounded HTTP request headers on the opt-in metrics listener | Hand-written HTTP header parsing |
| `tokio` 1 | `airc-net`, `airc-api`, `airc-runtime`, `airc-daemon`, `airc-mailbox`, `airc-cli`, `airc-mcp`; `airc-node`, `airc-gui`, and `airc-testing` tests | Runtime for iroh, `rmcp`, the helper stdio relay, test daemons, test subprocess I/O, and the Runtime outbox tests' paused clock | — |
| `tokio-util` 0.7 (`codec`), `futures-core` 0.3 | `airc-api`, `airc-daemon` | Length-bounded line framing of the local API, read as a stream | A hand-written bounded line reader for helper connections; owner connections had no limit |
| `interprocess` 2.4, `widestring` 1 | `airc-api` on Windows | Local named pipes and their Windows security descriptor | Nothing; Windows support |
| `bytes` 1.10 | `airc-net` | Immutable datagrams and shared slices passed to and from QUIC | Per-recipient copies of encoded frames |
| `iroh` 1.6 | `airc-net` | Transport: QUIC, hole punching, relays. The [local source override](../vendor/iroh/AIRC.md) adds fixed-path dialing for tentative compact routes | — |
| `noq` 1.6 with Rustls and AWS-LC | `airc-net` | Hybrid TLS provider and negotiated key exchange group from peer QUIC handshake data. Shares the version used by iroh | iroh’s ring preset, which offers classical groups |
| `iroh-mdns-address-lookup` 0.6, `n0-future` 0.3 | `airc-net` | Local multicast endpoint advertisements and iroh lookup streams | Nothing; new lookup services |
| `apple-native-keyring-store` 1 (`protected`) | [`apple/bridge`](../apple/bridge/Cargo.toml) on iOS and visionOS | Lets `keyring` compile there. The app keeps its passphrase in the Keychain itself | — |
| `netdev` 0.48, `netwatch` 0.20 | `apple/bridge`, through iroh | [Copies patched for visionOS](../apple/vendor/README.md) | — |
| `axum` 0.8, `reqwest` 0.13, `aws-lc-rs` 1, `base64`, `clap`, `tracing-subscriber` | [`apple/push-gateway`](../apple/push-gateway/Cargo.toml) | HTTP on both sides, the ES256 signature Apple requires, and AES-256-GCM push handles | — |
| `serde`, `serde_json`, `thiserror` | several | Serialization and error types | — |
| `postcard` 1 | `airc-proto`, `airc-net` | Canonical wire encoding; peer discovery replies | — |

### Cryptography

Cryptographic primitives (`ed25519-dalek`, `x25519-dalek`, `ml-dsa` 0.1, `ml-kem` 0.3, `chacha20poly1305`, `blake3`) are used only inside `airc-crypto`, behind the suite registry. Outside it:

| Library | Used in | For |
|---|---|---|
| `getrandom` 0.4 | `airc-crypto`, `airc-gui` | Operating-system randomness for `OsEntropy`; retry keys for desktop writes |
| `zeroize` 1 | `airc-crypto`, `airc-state`, `airc-keys`, `airc-daemon`, `airc-mailbox` | Clearing secret keys and the decrypted key file, saved state, sub-identity keys, and mailbox key files in memory |
| `argon2` 0.6 | `airc-keys` | Key-file passphrase derivation |
| `x-wing` 0.1.1 | `airc-crypto` | X-Wing KEM of suite `0x0003` (CFRG draft -04), using caller-supplied entropy, zeroized key storage, and `DecapsulationKeyRejectNonContrib` |
| `p384` 0.14 (`ecdsa`, `precomputed-tables`, `std`) and `sha2` 0.11 | `airc-crypto` | ECDSA P-384 signing with a precomputed table of the generator's multiples, verification in the browser and signature parsing, SHA-512 pre-hash of suite `0x0003`, and SHA-384 fingerprints for compact key sharing |
| `aws-lc-rs` 1.19, without default features | `airc-crypto` on native targets | ECDSA P-384 verification of suite `0x0003`, about four times faster than `p384` (ADR 0089). Already linked through the transport's TLS. Signing stays with `p384`, whose RFC 6979 nonces give one signature per signer and message |

### Packaging

| Library | Used in | For | Replaced |
|---|---|---|---|
| `dmgbuild` 1.6.7, `ds_store` 1.3.3, `mac_alias` 2.2.3 (MIT; Python, pinned by hash in `scripts/macos/dmg-requirements.txt`) | `scripts/package-macos.sh` | Write the disk image's window layout without a Finder session | `cargo-packager`, whose image layout needed Finder and the Automation permission, and which chose the bundle's layout and signing steps itself |

### Optional deployment tools

| Tool or image | Used in | For |
|---|---|---|
| Docker CLI and a Linux Docker engine | Desktop mailbox setup and `scripts/mailbox/` | Start and persist a keyless mailbox on the desktop or an SSH host. [ADR 0070](adr/0070-docker-mailboxes.md) |
| `rust:1.100.1-bookworm`, `debian:bookworm-slim` | `scripts/mailbox/Dockerfile` | Build the locked workspace CLI and run it with Debian's C runtime and CA certificates |

### Tests

| Library | Used in | For | Replaced |
|---|---|---|---|
| `airc-crypto` | `airc-gui` tests | Select the hybrid identity suite for compact invitation fixtures | Reuse the workspace suite identifier |
| `assert_cmd` 2 | `airc-cli` tests | Locating the built binary and asserting on status and output | Hand-written assertions |
| `predicates` 3 | `airc-cli` tests | Output assertions | Substring checks |
| `tempfile` 3 | `airc-cli`, `airc-gui`, `airc-store`, `airc-mailbox` tests | Temporary state directories, attachment files, and CLI subprocess I/O | Hand-written scratch directories |
| `insta` 1 | `airc-cli` tests | Snapshot of the API schema, `docs/api-schema.snap` | A comparison against `docs/api-schema.json` with a hand-written update switch |
| `smallvec` 1 | `airc-crypto` benchmark | Comparison in the `DigestBytes` benchmark | Nothing; `DigestBytes` was kept: `SmallVec` was 25–67% slower on insert, lookup, and sort |
| `cargo-mutants` 27.1.0 | Weekly mutation workflow | Generate Store and Protocol mutants for [ADR 0054](adr/0054-mutation-testing.md) | Manual changes for each generated case |
| `cucumber` 0.23 | `airc-testing`, a development dependency of `airc-crypto`, `airc-keys`, `airc-api`, `airc-net`, `airc-node`, `airc-cli`, `airc-store`, `airc-proto`, `airc-daemon`, `airc-state`, `airc-runtime`, and `airc-mailbox` | Execute behaviour examples in Gherkin at the owning test boundary | Compared with typed Rust tables in the [legibility experiment](test-legibility-review.md) |
| `futures-lite` 2 | `airc-testing` | Run features from a synchronous test, outside any Tokio runtime, as the CLI subprocess fixture needs | Nothing; reuse the executor from an existing workspace dependency |
| `proptest` 1 | `airc-node`, `airc-cli` | Properties of the lease resolver (slot limit, independence of arrival order) and of output escaping (inert and reversible) | Nothing; new tests |
| `cargo-fuzz`, `libfuzzer-sys` 0.4 | `fuzz/` | Decoders of peer input, pasted tokens, diffs, and migration evidence. [Targets](../fuzz/AGENTS.md) | Nothing; new tests |
| Python 3, and Docker, macOS `sandbox-exec`, or bubblewrap | `scripts/helper-isolation-test.py`, `scripts/helper-sandbox/` | Optional isolation rehearsal for two shell-enabled helper processes in each helper sandbox | Nothing; new verification |
| Python `cryptography` 51 with ML-DSA, the OpenSSL command line 3.5 or later, Go, and CIRCL v1.6.5 (BSD-3-Clause; Go, pinned by `scripts/composite-interop/go.sum`) | `scripts/composite-interop.py`, `scripts/composite-interop/` | Optional verification of suite `0x0003` composite signatures by other implementations: ML-DSA-65 by OpenSSL and CIRCL, ECDSA P-384 by OpenSSL and Go `crypto/ecdsa` | Nothing; new verification |

- Updating the schema snapshot is described in [crates/cli/AGENTS.md](../crates/cli/AGENTS.md#tests).
- Fuzzing commands are in [fuzz/AGENTS.md](../fuzz/AGENTS.md).

## Behaviour that changed with a library

| Library | Change |
|---|---|
| `rmcp` | Calls are answered as they end, not in the order received. JSON-RPC batches are not served. A line that is no message gets error `-32600` without an `id`, or none, in place of `-32700`. Revision 2026-07-28 is added. An `initialize` naming an unknown revision is answered with 2025-11-25 |
| `rusqlite` | The journal is `journal.db`. A state directory with the earlier `journal` file is refused; there is no migration |
| `insta` | The schema file is `docs/api-schema.snap`, with insta's header before the JSON |
| `keyring` | A protected identity looks in the credential store before prompting |
| `linkify` | A host that is not a domain name or IP address is not a link. A trailing `_` in a path stays in the link. Bracketed IPv6 hosts are links |
| `emojis` | Picker order follows CLDR: multi-person skin-tone variants moved within People & Body. Three flag names are the longer CLDR names |
| `plist` | A label, argument, log path, or `AIRC_LOG` value with a control character is refused before the definition is written. Definitions are compared by value, not by bytes |

## Written here

| Component | Where | Reason |
|---|---|---|
| Simulated network | `airc_net::sim` | Deterministic delivery, loss, partitions, and clocks under a seed, against the same `Transport` trait as iroh. General simulators (`turmoil`, `madsim`) simulate sockets and a runtime; the node is synchronous and needs neither |
| Per-peer quota | `airc-node` `node/quota.rs` | A token bucket of about forty lines over the node's own clock, which the simulation drives. `governor` reads its own clock |
| Local API | `airc-api` | JSON lines on a Unix socket or Windows named pipe, with the schema as the contract. It is the interface every frontend and script uses; a framework (JSON-RPC, gRPC) would add a dependency to each client for no property the API needs |
| Terminal and plain-field escaping | `airc-cli` `output.rs` | The rules are this command's output contract: which characters of peer text may reach a terminal, and how a `--plain` field is reversed. No library states them; the property tests check them |
| Key-file encryption | `airc-keys` | Argon2id and the suite AEAD from `airc-crypto`, with the public keys as associated data. Using `age` or a keystore format would add a second set of primitives outside the suite registry |
| Canonical encoding, envelopes, delegation chains | `airc-proto` | The protocol |
| Membership, key epochs, contracts, sync | `airc-node` | The protocol |
| launchd installation | `airc-cli` `service/launchd.rs` | `service-manager` cannot express the readiness wait on the daemon socket, `KeepAlive.SuccessfulExit`, or labels derived from the state path. `launchctl print` output is not a plist |
| Journal upgrade steps | `airc-store` | `rusqlite_migration` has no step that rewrites the caller's contents, no verified backup before the step, and no oldest-version window |
| ACL linearization | `airc-node` `acl.rs` | Kahn's algorithm with a `(rank, id)` tie-break; `petgraph` toposort has no priority tie-break |
| Held-range arithmetic | `airc-node` `channel/replication.rs` | Ranges arrive from peers unsorted and overlapping and must be tolerated; `rangemap` would convert them on every call |
| Ordered maps in derived state | `airc-node` | `BTreeMap` iteration order is part of determinism; a faster hash map would change it |
| Simulator random numbers | `airc_net::sim` | SplitMix64 in seven lines; `rand_chacha` would change every seed's sequence |
| Diff parser | `airc-gui` `patch/parse.rs` | No maintained pure-Rust parser of multi-file git diffs; this one is bounded and fuzzed |
| Timeline, tables, Markdown rendering | `airc-gui` | Rows are measured before layout; `egui_commonmark`, `egui_extras` tables, and virtual-list crates lay out first |
| Icons | `airc-gui` `icons.rs` | Painter calls without a font; icon-font crates lag the pinned egui and add 0.3–1 MB |
| SSH | `airc-api` `ssh.rs` | Running `ssh` keeps `~/.ssh/config`, the agent, and `ProxyJump` |
| Release request | `airc-cli` `commands/update.rs` | One HTTPS request without following a redirect. Running `/usr/bin/curl` (macOS) or `curl` from `PATH` uses the system's TLS and proxy settings and adds no HTTP client to the binary ([ADR 0033](adr/0033-update-check-and-package-managers.md)) |
| Program file check | `airc-daemon` `program.rs` | One `stat` every 10 s; `notify` or `kqueue` would add a dependency for an event the daemon can wait 10 s for ([ADR 0032](adr/0032-daemon-follows-installed-program.md)) |
| Path-aware I/O errors | `airc-state`, `airc-store` | `fs-err` covers only `std::fs`; most sites wrap `tempfile` and `sync_all`, and the public `Error::Io` shape would change |

## Not verified

- `identity protect --keyring` has no automated test and was not run by hand: it writes to the credential store of the session.
- The fuzz targets have run for 30 seconds each without a finding. No corpus is kept in the repository.
- `keyring` on Linux uses the Secret Service over D-Bus; a host without one (a container) gets the error `keyring` and uses a passphrase file.
