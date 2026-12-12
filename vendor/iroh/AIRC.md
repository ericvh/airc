# iroh source override

The workspace patches `iroh` with the library sources from the
`iroh` 1.6.0 crates.io package at upstream revision
[`9432590936f1`](https://github.com/n0-computer/iroh/tree/9432590936f1bb9b7ad6d3933d5584c0da1478fd/iroh).
The published archive's SHA-256 is
`b47ccc5094758ea037a2b87086a36f8f1964b64a0088b3e7e01533f290f7b6ad`.
The upstream example and test target declarations are omitted from the
manifest. The upstream license notices are included here.

AiRC uses `Endpoint::connect_fixed_path` to dial a tentative compact
route on the existing socket without adding that route to iroh's
ordinary remote path map. `Endpoint::connect_fixed_path_with_alpns`
offers several protocol versions on the same tentative connection.
The patch reuses iroh's TLS identity,
connection hooks, and path statistics. It disables server handshake
migration and multipath on fixed-path dials. Relay packet address
translation still uses iroh's existing relay address map for the
lifetime of the endpoint. `airc-net` pins this exact version while
the override is required. The
classical ring preset also carries a deprecation lint exception for
callers that explicitly use that optional provider.

AiRC uses `Endpoint::builder(...).early_data(false)` to disable TLS
early data while keeping the usual session cache and ticket handling.

When upgrading iroh, refresh this directory from the pinned upstream
package and carry the small changes in `src/endpoint.rs`,
`src/endpoint/connection.rs`, `src/endpoint/presets.rs`, `src/socket.rs`,
`src/socket/remote_map/remote_state/path_watcher.rs`, and `src/tls.rs`.
Use upstream APIs when they provide equivalent fixed-path dialing and
control of TLS early data. Retire the override after the remaining
changes are upstream or no longer needed.
Run the `airc-net` tests with all features and the compact CLI scenarios
to verify direct, relay, refusal, cancellation, and ordinary-route
behavior before advancing the pin.
