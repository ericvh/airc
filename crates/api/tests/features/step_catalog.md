# Local API step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Write and parse invitation tokens

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^an invitation of version ([123])$` | [Api](../behaviour.rs) |
| When | `the caller writes the invitation` | [Api](../behaviour.rs) |
| When | `^the reader parses the invitation token "([^"]+)"$` | [Api](../behaviour.rs) |
| Then | `^the invitation token is "([^"]+)"$` | [Api](../behaviour.rs) |
| Then | `^the reader parses "([^"]+)" as that invitation$` | [Api](../behaviour.rs) |
| Then | `the reader refuses the invitation` | [Api](../behaviour.rs) |
