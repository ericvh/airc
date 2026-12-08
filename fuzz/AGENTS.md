# fuzz

A separate workspace; not built by `cargo build --workspace`. Needs a nightly toolchain and `cargo-fuzz`.

```sh
cargo +nightly fuzz run wire -- -max_total_time=30
```

| Target | Input |
|---|---|
| `wire` | A sync message from a peer |
| `envelope` | An envelope or key bundle from a peer |
| `tokens` | Tokens pasted by a person or agent |
| `patch` | A unified diff from a chat fence or verified attachment |
| `migration` | Detached cutover certificates, bootstrap evidence, history evidence, successor rosters, and migration exchange frames |


- A decoder of input from outside the process gets a target.
- `corpus/` and `artifacts/` are not committed. A finding becomes a unit test in the crate that owns the decoder.
