# Push gateway

Notifies iPhone, iPad and Vision Pro devices for [mailboxes](../../docs/mailbox.md#push-notifications).
Whoever signs the application runs one. It holds the push signing key of
their Apple developer team. [Decision](../../docs/adr/0095-content-free-push.md)

## Run

Create an APNs key under **Certificates, Identifiers & Profiles → Keys** on
Apple's developer site and copy the `.p8` file to the gateway's host. Keep
it out of the repository. [A key works in one environment](https://developer.apple.com/documentation/usernotifications/establishing-a-token-based-connection-to-apns):
sandbox for builds run from Xcode, production for TestFlight and the App
Store. Give either or both.

```sh
cargo build --release --locked --manifest-path apple/push-gateway/Cargo.toml
airc-push-gateway --development-key AuthKey_ABCDE12345.p8 --development-key-id ABCDE12345 \
  --production-key AuthKey_FGHIJ67890.p8 --production-key-id FGHIJ67890 \
  --team-id TEAMID1234 --topic com.example.airc --handle-key handle.key
```

`--topic` is the application's bundle ID. The gateway creates the
`--handle-key` file. Each option can also come from the environment:
`--help` names the variables.

It serves plain HTTP on `127.0.0.1:8787`. Put a server that ends TLS before
it: applications and mailboxes require `https`. Limit requests per address
there, since registration needs no credentials.

Then name its host in the application's `Signing.local.xcconfig`
([Signing.xcconfig](../Signing.xcconfig)) and in each mailbox's
`--push-gateway https://HOST`.

## Requests

| Request | Body | Answer |
|---|---|---|
| `POST /v1/register` | `{"token": HEX, "environment": "development" or "production"}` | `{"handle": …}` · `404` no key for that environment |
| `POST /v1/push` | `{"handle": …}` | `204` sent, or one was sent within 20 seconds · `410` the handle reaches no device · `502` ask again later |

A handle holds the device token, sealed under the handle key, and works for
90 days. The gateway stores no tokens and logs none.
