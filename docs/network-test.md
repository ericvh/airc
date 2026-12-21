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

### Monitor a self-hosted relay

In the pinned iroh-relay 1.6.0 configuration, add these settings for a
collector on the same machine. Keep the existing relay settings and
certificate configuration.

```toml
enable_metrics = true
metrics_bind_addr = "127.0.0.1:9090"
```

Use the [Prometheus scrape example](../scripts/monitoring/prometheus.yml)
with Prometheus 3. The pinned relay responds with `text/plain` without a
protocol version. The relay job sets `fallback_scrape_protocol` to
`OpenMetricsText1.0.0`. Verify `up{job="airc-relay"}` before importing the
[relay dashboard](../scripts/monitoring/grafana-relay.json). The drop
counter covers an absent recipient or a failed write to its stream. It
omits drops from a full or closed recipient queue. Check the [upstream
relay metrics](https://github.com/n0-computer/iroh/blob/v1.6.0/iroh-relay/src/server/metrics.rs)
and [Prometheus migration guide](https://prometheus.io/docs/prometheus/latest/migration/#scrape-protocols)
when changing relay versions.

### LAN relay on Linux

Run the relay as a service on an address reachable by the members and the
mailbox. This Docker example pins iroh-relay 1.6.0, the version AiRC uses,
and publishes its HTTP listener only on the chosen LAN interface. Set
`RELAY_LAN_IP` to that interface's address.

```sh
docker run -d --name airc-relay --restart unless-stopped \
  --publish "${RELAY_LAN_IP}:3340:3340/tcp" \
  --read-only --cap-drop ALL --security-opt no-new-privileges \
  --log-opt max-size=10m --log-opt max-file=3 \
  n0computer/iroh-relay@sha256:2afcc01c0176e61667f31e9f7e9f4bee6b9255132001e5f267ec2d78e409b8a8 \
  --dev
```

Use `--relay "http://${RELAY_LAN_IP}:3340" --relay-only --require-hybrid`
on each daemon and on the Linux mailbox. For required peer authentication,
pin the mailbox key on each daemon as described in
[Members that require peer authentication](mailbox.md#members-that-require-peer-authentication).
The relay forwards packets. The separate mailbox process needs a group
channel token and authorization to hold that group's encrypted entries.
The LAN HTTP listener does not authenticate access to the relay itself.
Member QUIC and peer authentication run end to end. The default public
relay configuration still applies to daemons with no custom relay.

The automated test `crates/node/tests/iroh.rs` runs two nodes through an in-process relay with direct paths disabled.
The authenticated offline-delivery rehearsal can also run against an
existing relay:

```sh
AIRC_TEST_RELAY="http://${RELAY_LAN_IP}:3340" \
  cargo test --locked -p airc-cli --test cli \
  mailbox_delivers_hybrid_history_through_a_self_hosted_relay -- --ignored
```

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
| 2026-12-10 | macOS and Debian x86-64, Debian-hosted iroh-relay 1.6.0, `--relay-only --require-hybrid` | Both hosts passed the signed receipt chain and reported `X25519MLKEM768`. The Linux build was `a8b0489` |
| 2026-12-10 | macOS participant daemons and Debian writer-sponsored mailbox, Debian-hosted relay, direct paths disabled | A member fetched pre-admission history with the other participants offline. The sponsor alone received authenticated group statistics, caught up after the mailbox restarted, and saw one copy after a member reconnected. Required peer authentication used the signed registration to authenticate the mailbox |
| 2026-12-10 | Two isolated Docker bridge networks on Debian, the same self-hosted relay, `--relay-only --require-hybrid` | Both peers passed the signed receipt chain and reported `X25519MLKEM768` |
| 2026-12-10 | Hybrid-suite group and keyless mailbox on Debian, through the same relay, `--relay-only --require-hybrid` and both members in required peer authentication mode | The members pinned the same mailbox key, were never online together, and each recovered the other's message. The mailbox restarted between deliveries and kept its key |
