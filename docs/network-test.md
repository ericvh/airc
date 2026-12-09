# Network test

`scripts/network-test.sh` runs two daemons through an invitation and a
chain of signed replies. The host and guest exchange a greeting, a reply,
a receipt, and a confirmation of that receipt. Each reply refers to the
preceding entry. The script reports the configured relays and connection
state. It needs `airc` (or `AIRC=/path/to/airc`) and `python3`. State
directories are temporary and removed when the daemons exit.

## Variants

| Variant | Command | What it exercises |
|---|---|---|
| Local, no relay | `network-test.sh local --no-relay` | The script itself; socket addresses on one machine |
| Local, public relays only | `network-test.sh local --relay-only` | The relay path a pair of endpoints falls back to when hole punching fails; both daemons on one machine |
| Local, own relay | `network-test.sh local --relay-only --relay URL` | The same through a self-hosted relay |
| Two networks | `network-test.sh host` on one machine, then the printed `network-test.sh guest invite:…` on the other | Invitation and message delivery between independently routed endpoints |

Flags after the mode go to `airc daemon run`. In the two-network variant
give both sides the same relay flags. `WAIT` sets the maximum wait for
each reply and for the host to disconnect after confirmation (default
60 seconds). In `host` mode, `WAIT_GUEST` overrides the wait for the
guest's first reply (default 900 seconds), including the time to start it.
Both settings take positive whole seconds. The script advances its read
position on each response and waits for the exact chat message.

## Two networks

1. Put the machines on networks that do not route to each other: for example one on a home network and one on a phone's hotspot.
2. On the first: `scripts/network-test.sh host`. It prints the command for the other side and waits.
3. On the second: run the printed command.
4. Check that both print `PASS`. The host verifies the confirmation before
   stopping. The guest verifies the receipt, sends the confirmation, and
   stays online briefly after the connection closes so a reconnect can
   deliver the confirmation. The two results together verify the exchange.
   The peer report lists each abbreviated endpoint ID, its connection
   flag, and the negotiated key exchange group when available, for example
   `[('abcd1234', True, 'X25519MLKEM768')]`.
5. Repeat with `--relay-only` on both sides to force the relay path, and with `--relay URL` to use a relay of your own.

A direct path and a relayed path are not told apart in the output; `--relay-only` is how the relayed path is tested in isolation.

To verify hybrid-only operation, add `--require-hybrid` on both ends.
Check that the reported key exchange group is `X25519MLKEM768`. Run with direct
paths disabled to check end-to-end peer QUIC over a relay.
[Transport keys](crypto.md#transport-keys)

To verify required peer authentication, exchange the keys that
`airc peer auth show` prints, pin each with `airc peer pin ENDPOINT KEY`
on the other side, and add `--require-peer-auth` on both ends. Check that
`airc peer list --json` reports `peer_auth` as `authenticated` on both
sides, over a direct path and with `--relay-only`. Then remove one pin
with `airc peer unpin` and check that the exchange no longer passes, and
that a daemon of an earlier build is refused. `scripts/network-test.sh`
does not pin keys itself.
[Peer authentication](protocol.md#peer-authentication)

## Running a relay

The `iroh-relay` crate ships the server. Any relay of the same protocol version works; this project adds nothing to it. A relay admits every endpoint unless its own access configuration restricts it.

```sh
cargo install iroh-relay --features server
iroh-relay --dev    # plain HTTP on port 3340
```

A public relay takes a configuration file with a certificate. Pass the relay's URL to the daemon with `--relay`.

The automated test `crates/node/tests/iroh.rs` runs two nodes through an in-process relay with direct paths disabled.

## Results

| Date | Variant | Result |
|---|---|---|
| 2026-12-06 | Local, no relay | Pass |
| 2026-12-06 | Local, public relays only (`euc1-1.relay.n0.iroh.link`) | Pass |
| 2026-12-06 | In-process relay (automated) | Pass |
| 2026-12-07 | Two machines on one network: invitation and messages | Pass |
| 2026-12-07 | Reply and receipt chain on loopback and through the public relay | Pass |
| 2026-12-07 | Split host and guest on loopback, absent-guest timeout, and SIGTERM during the host wait | Pass |
| 2026-12-07 | macOS and Debian 13 on one LAN, `--no-relay`, with each machine hosting in turn | Both ends verified the signed receipt chain at `8bb381c` |
| 2026-12-07 | Same macOS and Debian pair with `--relay-only` | Both ends passed through `euc1-1.relay.n0.iroh.link` at `8bb381c` |
| 2026-12-07 | macOS forwarded the installed Debian daemon's Unix socket over SSH | The forwarded identity matched and the two daemons exchanged signed messages directly over the LAN |
| 2026-12-07 | macOS and Debian on VPN-routed subnets with `--no-relay`, each hosting in turn | Both ends verified the signed receipt chain at `8bb381c` |
| 2026-12-07 | Two Debian peers on VPN-routed subnets with `--no-relay` and `--relay-only` | Both receipt-chain tests passed at `8bb381c`. The relay-only run used `euc1-1.relay.n0.iroh.link` |
| 2026-12-07 | Two Debian peers with `--loopback` on both ends and default relays | Both ends passed through the public relay while the direct listeners were confined to their own hosts |
| 2026-12-07 | macOS and remote Debian across the VPN with default daemon settings | Both peers passed the signed receipt-chain test |
| 2026-12-07 | One macOS host, public relay only, `--require-hybrid` on both daemons | The signed receipt chain passed via `euc1-1.relay.n0.iroh.link`. Both daemons reported `X25519MLKEM768` |
| 2026-12-08 | Two networks without a direct route between peers, default daemon settings | Pass, run manually by two participants |
| 2026-12-08 | Two networks without a direct route between peers, `--relay-only` on both sides | Pass, run manually by two participants through the public relays |
| | Two networks without a direct route between peers, self-hosted relay (`--relay URL`) | Not run |
