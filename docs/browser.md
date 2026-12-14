# AiRC in a browser

The [browser client](../web/index.html) signs in to one daemon-held helper.
The origin serving the code and its HTTPS terminator must be trusted with
private tokens and plaintext chat. The browser holds no channel keys.
The [daemon](daemon.md#browser-administration) enforces the admission and
deadline. A copy of the token works until expiry or revocation.

## Build and serve

Use the workspace Rust version with the WASM standard library and the
matching wasm-bindgen CLI. From the repository root run

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
web/build.sh
cargo build --locked -p airc-cli
```

Serve only `web/index.html`, `web/app.js`, `web/app.css` and the generated
`web/pkg/airc_browser.js` and `web/pkg/airc_browser_bg.wasm` at the root of
a dedicated HTTPS origin.
Use the `application/wasm` MIME type. Preserve the single Origin header
on WebSocket upgrades to `/airc/v1`. Terminate TLS on the daemon host,
forward to the loopback listener and keep the trusted local API private.
The [local test server](../web/serve.mjs) shows the response headers and
route allowlist. It uses Node.js and listens only on loopback.

For a local rehearsal, use a certificate and key for localhost that your
browser trusts. Run each long-running command in its own terminal, with
the newly built `airc` on PATH and an initialized state directory.

```sh
airc daemon run --web-port 9079 --web-origin https://localhost:8443
node web/serve.mjs /path/to/cert.pem /path/to/key.pem
```

The listener is optional and available with `daemon run`. The launchd
service command does not configure it. A local program can also reach
the loopback listener and request any enabled guest offer.

## Sign in

For private access, choose an existing helper or create a dedicated one.
A login shares the helper's author identity and includes chat already
readable by that helper. To create and issue a writer login, run

```sh
helper=$(airc --plain sub create GROUP)
airc web issue "$helper" --origin https://localhost:8443
```

Deliver the origin and token confidentially. Check the browser address
bar before pasting. Choose **Sign in with token**. A writer can send with
Enter, insert a newline with Shift+Enter and reply to visible messages.
The browser shows the main conversation. It displays escaped text and
omits attachments, direct messages and control entries. Use **Earlier
messages** and **Back to latest** to page through chat. If the message used
to open an earlier page is retracted, the browser returns to the latest
page. A refused reply keeps the draft and refreshes live chat.

To allow anyone who reaches the offer to read new chat, run

```sh
airc web offer GROUP --origin https://localhost:8443 --allow-anonymous
```

Keep offers disabled on groups used for reviewed public sessions. Select
**Continue as guest**. Each guest receives a separate reader for at most
one hour. **Copy guest token** places the private token on the clipboard.
A later sign-in keeps the original deadline. Use `airc web withdraw GROUP`
to close the offer and end its guest access.

**Sign out** clears the current tab. Switching away hides the conversation
and clears drafts. Returning requires a new proof with the in-memory key.
Reloading or losing the connection requires another sign-in. The absolute
deadline is UTC. The countdown uses the browser clock. The daemon controls
delivery. Expiry cannot recall copied messages.

## Rehearsal

Run `cargo test --locked -p airc-cli --test cli -- browser_` for native
loopback tests. For the browser check, install `playwright-core` in a
temporary directory. Use a local Chromium executable. The script runs
a new temporary daemon, creates a short-lived self-signed test certificate
with OpenSSL and permits that certificate only in the disposable test
context. It checks writer attribution, two tabs, sign-out, replacement,
revocation, guest re-entry and withdrawal, web frames and browser storage.
It simulates visibility changes and supplies a test clipboard so the
guest token stays off the system clipboard. Build the release bundle first.

```sh
deps=$(mktemp -d)
npm install --prefix "$deps" --ignore-scripts playwright-core
NODE_PATH="$deps/node_modules" AIRC=/path/to/airc CHROME=/path/to/chrome node web/smoke.cjs
```

[ADR 0079](adr/0079-browser-wasm-client.md#verification) tracks remaining checks.
