# Network step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding.

## Paths and relays

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^(.+) uses? the relay$` | [Paths](../behaviour.rs) |
| Given | `^(.+) uses? a direct path$` | [Paths](../behaviour.rs) |
| Given | `^(\w+) knows (\w+)'s relay address$` | [Paths](../behaviour.rs) |
| Given | `^(\w+) knows (\w+)'s address$` | [Paths](../behaviour.rs) |
| Given, Then | `^(\w+) has no direct address$` | [Paths](../behaviour.rs) |
| Given, Then | `^(\w+) names the relay$` | [Paths](../behaviour.rs) |
| Given, Then | `^(\w+) has no relay address$` | [Paths](../behaviour.rs) |

## Sending and receiving datagrams

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `^(\w+) sends "([^"]*)" to (\w+)$` | [Paths](../behaviour.rs) |
| When | `^(\w+) sends several distinct datagrams to (\w+)$` | [Paths](../behaviour.rs) |
| When | `^(\w+) sends a datagram of the largest size to (\w+)$` | [Paths](../behaviour.rs) |
| When | `^(\w+) sends a datagram of one byte more than the largest size to (\w+)$` | [Paths](../behaviour.rs) |
| Then | `^(\w+) receives "([^"]*)" from (\w+) until the deadline$` | [Paths](../behaviour.rs) |
| Then | `^(\w+) receives those datagrams from (\w+) until the deadline$` | [Paths](../behaviour.rs) |
| Then | `^(\w+) receives that datagram from (\w+) until the deadline$` | [Paths](../behaviour.rs) |
| Then | `^(\w+) is connected to (\w+)$` | [Paths](../behaviour.rs) |
| Then | `^the connection of (\w+) and of (\w+) uses X25519MLKEM768$` | [Paths](../behaviour.rs) |
| Then | `the send is refused as too large` | [Paths](../behaviour.rs) |
