# Patched dependencies of the Apple client

`netdev` 0.48.1 and `netwatch` 0.20.3 as published on crates.io, reached
through iroh. Their platform conditions name `ios` and `tvos` but not
`visionos`, so neither compiles for Vision Pro. The only source change adds
`target_os = "visionos"` beside each `target_os = "tvos"`. Tests, examples
and packaging metadata were left out.

Only the [bridge](../bridge/Cargo.toml) uses these copies. Remove them once
the published crates support visionOS.
