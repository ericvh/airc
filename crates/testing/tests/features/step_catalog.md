# Feature runner step catalog

Steps are grouped by the operation or observation they express. The
keywords show where a step can be used. Matchers are listed as registered,
with a link to the Rust binding for each runner.

## Prepare and update scenario state

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `the count is {int}` | [Feature runner](../runner.rs#L27) |
| When | `{int} is added` | [Feature runner](../runner.rs#L32) |

## Observe results and exercise failing steps

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `the count is {int}` | [Feature runner](../runner.rs#L37) |
| Then | `the step fails on its first attempt` | [Feature runner](../runner.rs#L42) |
