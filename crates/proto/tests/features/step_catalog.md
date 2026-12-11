# Protocol step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Construct bodies and set their fields or sizes

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^((?:an? )?[a-z -]+) in a (group\|direct) channel$` | [Protocol](../behaviour/main.rs#L28) |
| Given | `^its (.+?) (?:is\|are) (.+)$` | [Protocol](../behaviour/main.rs#L33) |
| Given | `^it has (\d+\|the most\|1 more than the most\|the default number of) ([a-z-]+)$` | [Protocol](../behaviour/main.rs#L42) |
| Given | `^its (.+?) (?:has\|have) (\d+\|the most\|1 more than the most) bytes$` | [Protocol](../behaviour/main.rs#L51) |

## Write a body and verify the result

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `the author writes the body` | [Protocol](../behaviour/main.rs#L60) |
| Then | `the protocol accepts the body` | [Protocol](../behaviour/main.rs#L65) |
| Then | `^the protocol refuses the body: "([^"]+)"$` | [Protocol](../behaviour/main.rs#L72) |
| Then | `^the protocol refuses the body: the (.+) (?:is\|are) too large$` | [Protocol](../behaviour/main.rs#L81) |

## Check quorum thresholds

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^(a majority\|two thirds\|unanimity) of (\d+) owners takes (\d+) owners$` | [Protocol](../behaviour/main.rs#L89) |
