# Local API step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Write and parse tokens

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a contact of version ([12])$` | [Api](../behaviour.rs) |
| Given | `^a peer address with relay URLs "([^"]*)" and socket addresses "([^"]*)"$` | [Api](../behaviour.rs) |
| Given | `^an invitation of version ([123])$` | [Api](../behaviour.rs) |
| When | `^the caller writes the (invitation\|peer address\|contact)$` | [Api](../behaviour.rs) |
| When | `^the reader parses the (invitation\|peer address\|contact) token "([^"]+)"$` | [Api](../behaviour.rs) |
| Then | `^the (invitation\|peer address\|contact) token is "([^"]+)"$` | [Api](../behaviour.rs) |
| Then | `^the reader parses "([^"]+)" as that (invitation\|peer address\|contact)$` | [Api](../behaviour.rs) |
| Then | `^the reader refuses the (invitation\|peer address\|contact)$` | [Api](../behaviour.rs) |

## Shorten tokens

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a token with the prefix "([^"]+)" and a value of (\d+) bytes$` | [Api](../behaviour.rs) |
| When | `the caller shortens the token` | [Api](../behaviour.rs) |
| Then | `the short form has the shape of a token` | [Api](../behaviour.rs) |
| Then | `the short form is shorter than the token and begins it` | [Api](../behaviour.rs) |
