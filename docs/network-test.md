# Network test

`scripts/network-test.sh` runs two daemons through an invitation and one message in each direction, and reports the relays and connections each daemon ended with. It needs `airc` (or `AIRC=/path/to/airc`) and `python3`. State directories are temporary and removed at the end.

## Variants

| Variant | Command | What it exercises |
|---|---|---|
| Local, no relay | `network-test.sh local --no-relay` | The script itself; socket addresses on one machine |
| Local, public relays only | `network-test.sh local --relay-only` | The relay path a pair of endpoints falls back to when hole punching fails; both daemons on one machine |
| Local, own relay | `network-test.sh local --relay-only --relay URL` | The same through a self-hosted relay |
| Two networks | `network-test.sh host` on one machine, then the printed `network-test.sh guest invite:…` on the other | Hole punching and relay fallback between two NATs |

Flags after the mode go to `airc daemon run`. In the two-network variant give both sides the same relay flags. `WAIT` (default 60) is the number of seconds a message may take; the host waits `WAIT_GUEST` (default 900) for the guest to be started.

## Two networks

1. Put the machines on networks that do not route to each other: for example one on a home network and one on a phone's hotspot.
2. On the first: `scripts/network-test.sh host`. It prints the command for the other side and waits.
3. On the second: run the printed command.
4. Both print `PASS` and their peer list. `connected: True` for the other endpoint on both sides is the result.
5. Repeat with `--relay-only` on both sides to force the relay path, and with `--relay URL` to use a relay of your own.

A direct path and a relayed path are not told apart in the output; `--relay-only` is how the relayed path is tested in isolation.

## Running a relay

`cargo install iroh-relay --features server`, then `iroh-relay --dev` for a plain-HTTP relay on port 3340, or a configuration file with a certificate for a public one. Pass its URL with `--relay`.

The automated test `crates/node/tests/iroh.rs` runs two nodes through an in-process relay with direct paths disabled.

## Results

| Date | Variant | Result |
|---|---|---|
| 2026-12-06 | Local, no relay | Pass |
| 2026-12-06 | Local, public relays only (`euc1-1.relay.n0.iroh.link`) | Pass |
| 2026-12-06 | In-process relay (automated) | Pass |
| 2026-12-07 | Two machines on one network: invitation and messages | Pass |
| | Two networks | Not run: needs a second machine on another network |
