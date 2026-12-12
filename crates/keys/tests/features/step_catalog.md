# Keys step catalog

## Protect, open, upgrade and rotate keys

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^a (classic\|post-quantum\|hybrid) identity in clear$` | [Keys](../../src/tests/behaviour.rs) |
| Given | `a legacy identity` | [Keys](../../src/tests/behaviour.rs) |
| Given | `^a version 2 (classic\|post-quantum\|hybrid) identity in (clear\|sealed\|credentials) storage$` | [Keys](../../src/tests/behaviour.rs) |
| Given | `the credential store refuses writes` | [Keys](../../src/tests/behaviour.rs) |
| When | `the credential store accepts writes` | [Keys](../../src/tests/behaviour.rs) |
| When | `I move the keys to the credential store` | [Keys](../../src/tests/behaviour.rs) |
| When | `I delete the referenced credential` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the store has {int} entries` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the original key file is unchanged` | [Keys](../../src/tests/behaviour.rs) |
| Then | `^storage is (clear\|sealed\|credentials)$` | [Keys](../../src/tests/behaviour.rs) |
| When | `I open the keys` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the opened keys match the original identity` | [Keys](../../src/tests/behaviour.rs) |
| Then | `reopening preserves all four keys and the file` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the upgrade succeeds` | [Keys](../../src/tests/behaviour.rs) |
| When | `I request an upgrade` | [Keys](../../src/tests/behaviour.rs) |
| Then | `public inspection finds no peer authentication key` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the current file has a private original backup` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the new credential replaces the old one after directory sync` | [Keys](../../src/tests/behaviour.rs) |
| Given | `an identical private backup exists` | [Keys](../../src/tests/behaviour.rs) |
| Given | `a different backup exists` | [Keys](../../src/tests/behaviour.rs) |
| When | `I remove the conflicting backup` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the other backup is unchanged` | [Keys](../../src/tests/behaviour.rs) |
| Then | `there is no upgrade backup` | [Keys](../../src/tests/behaviour.rs) |
| Then | `only the clear backup was reported removed` | [Keys](../../src/tests/behaviour.rs) |
| When | `I protect the keys with a new passphrase` | [Keys](../../src/tests/behaviour.rs) |
| When | `I leave the keys in clear` | [Keys](../../src/tests/behaviour.rs) |
| Then | `no backup was reported removed` | [Keys](../../src/tests/behaviour.rs) |
| Given | `the keys are sealed` | [Keys](../../src/tests/behaviour.rs) |
| When | `I seal the keys` | [Keys](../../src/tests/behaviour.rs) |
| When | `I rotate the peer authentication key` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the peer authentication key changed` | [Keys](../../src/tests/behaviour.rs) |
| Then | `rotation without a passphrase is locked` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the original identity cannot be overwritten` | [Keys](../../src/tests/behaviour.rs) |
| Then | `missing and incorrect passphrases are refused` | [Keys](../../src/tests/behaviour.rs) |
| When | `I replace the public identity` | [Keys](../../src/tests/behaviour.rs) |
| When | `I set the requested memory cost above the limit` | [Keys](../../src/tests/behaviour.rs) |
| Given | `^a key file with (null version\|explicit version one\|short secrets\|future version)$` | [Keys](../../src/tests/behaviour.rs) |
| When | `I inspect the public keys` | [Keys](../../src/tests/behaviour.rs) |
| Then | `^the failure is (malformed\|future version\|credential store\|backup conflict\|wrong passphrase)$` | [Keys](../../src/tests/behaviour.rs) |
| Given | `^a (classic\|post-quantum\|hybrid) identity in credential storage$` | [Keys](../../src/tests/behaviour.rs) |
| Given | `directory sync is unavailable` | [Keys](../../src/tests/behaviour.rs) |
| Given | `directory sync is unsuccessful` | [Keys](../../src/tests/behaviour.rs) |
| When | `I restore the previous key file` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the operation returns the same identity` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the operation reports the I/O error` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the new file opens the same identity with a new peer authentication key` | [Keys](../../src/tests/behaviour.rs) |
| Then | `the opened keys match the original identity and peer authentication key` | [Keys](../../src/tests/behaviour.rs) |
