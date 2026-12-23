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

## Three NATs on one Linux host

`scripts/field/` places three daemons, Alice, Bob and Charlie, each on its
own internal Docker network behind a NAT router container (`iptables
MASQUERADE`). The routers and a dedicated iroh relay in `--dev` mode share an
internal "wan" network with no route to the internet. The daemons run the
hybrid suite with `--relay` set to that relay, so they use no public relay.
Every container and network is named `airc-ft-*` on the subnets
`10.231.*`. `ft.sh`, `intro.sh` and `intro-hints.sh` take
`AIRC_FIELD_NAME` and `AIRC_FIELD_NET` for another prefix and subnet, so
that a second topology can run beside the first. The other scripts
assume the defaults. Loss rules apply only
inside the router containers. The host needs Docker and `jq`.

```sh
docker build -f scripts/field/Dockerfile -t airc-fieldtest:local .
scripts/field/ft.sh up
scripts/field/intro.sh 600           # introduction and the DM that follows it
scripts/field/ft.sh down; scripts/field/ft.sh up
scripts/field/refs.sh 30 3           # Charlie's router during DM references
scripts/field/loss.sh 600 0 10 20 30 40
scripts/field/ft.sh down
```

Set `AIRC_FIELD_IMAGE` to use another tag. The image also holds `airc-gui`,
Xvfb, `xdotool` and ImageMagick for desktop checks on a virtual display:
`gui.sh NAME start|stop|shot FILE|click X Y|type TEXT|key KEYS` drives the
desktop in a peer container. It focuses the window before input, because
no window manager runs. `desktop-reset.sh` builds a fresh topology with
names, the two groups and a DM from Alice to Bob, and starts three
desktops. `desktop-reset2.sh` adds a DM from Alice to Charlie and opens both groups on
Alice's desktop. `gui-ref.sh NAME Y PREFIX AFTER` sends a reference from the
DM at sidebar position Y. `desktop-accept.sh NAME` accepts a pending
introduction with the primary identity after ticking trust. Coordinates assume the 1280×800
display and the 0.5.1 layout.

- `intro.sh` follows the CLI test `live_exchange_needs_two_independent_trust_choices`.
  It prints the time from the introduction request to each approval, both
  handoffs, the introducer's `Delivered`, and a DM round trip between the
  introduced pair. It also prints whether Alice can read their DM.
- `intro-hints.sh both|none|bob|charlie [DM_TIMEOUT_S] [TIMEOUT_S]` is
  `intro.sh` without its `peer add` step, for the route hints of
  [ADR 0094](adr/0094-route-hints-in-introduced-contacts.md). The
  introduced pair has no route except the one the introduction carries.
  The argument says who accepts with `--share-route-hints`. It prints the
  hints each side was offered and received and whether Bob's DM reached
  Charlie, and counts the packets on Bob's router to the relay and to
  Charlie's router. `INTRO_DELAY` waits between the joins and the
  introduction. `PROBE_FROM` makes one side add the other's endpoint
  without an address when the DM is not delivered. It needs a build with
  ADR 0094 stage 3.
- `refs.sh` alternates captures on Charlie's router (`tcpdump` on its wan
  interface) over equal windows. The windows are idle, an ordinary DM from
  Alice to Bob, and a DM from Alice to Bob with `--mention` of Charlie. It
  repeats the reference windows after a group with all three exists, and
  prints Bob's decoded mentions. Message bodies are encrypted, so the capture
  counts packets and bytes and cannot inspect content.
- `legs.sh LOSS LOSSY_S RECOVERY_S` records the introducer's status and
  each recipient's request and handoff every 30 s, under loss and then
  without it. `recover.sh` watches a stalled introduction after the loss is
  removed.
- `loss.sh` builds a fresh topology for each rate. It applies `netem` loss to
  every router interface after both groups are joined, then runs `intro.sh`.
  A one-way path crosses two routers' egress, so a rate p drops about
  1 − (1 − p)² of packets end to end.
- `catchup.py` (Python 3 on the host) runs the
  [first workload of ADR 0084](adr/0084-end-to-end-performance.md#first-workload--catch-up-during-a-30-second-connection)
  through the local API. `seed DIR` writes the fixture once and saves the
  stopped state directories in DIR: Bob writes 8 messages and stops; Alice
  and Charlie write 1,200 messages and four 1 MiB attachments; Alice
  removes Dave, a sub-identity of Charlie, which starts a new key epoch;
  Alice and Charlie write 120 recent messages, whose IDs the fixture
  records. A keyless mailbox in Charlie's container, authorised by Alice,
  holds the backlog and is restarted once. `run DIR --source
  member|mailbox` restores the saved state for each run and starts only
  Alice or only the mailbox. Bob's router shapes both directions with
  `netem` (`--rate` bytes per second, `--delay` ms, `--queue` packets). The
  window opens when Bob's `peer list` first reports the source connected
  and closes `--window` seconds later, when Bob's interface drops all
  traffic. The script then reads Bob's local API, reconnects Bob without
  shaping until it holds every fixture entry, and downloads and verifies
  each attachment. It waits while the host's 1-minute load is above
  `--max-load`. `--log FILTER` sets `AIRC_LOG` and keeps the logs. Each
  result line carries `received`, Bob's received bytes at each poll since
  the window opened, and `received_95_s`, when they first reached 95% of
  the window's bytes.

```sh
scripts/field/ft.sh up
python3 scripts/field/catchup.py seed /tmp/airc-catchup
python3 scripts/field/catchup.py run /tmp/airc-catchup --source member --runs 3
python3 scripts/field/catchup.py run /tmp/airc-catchup --source mailbox --runs 3
scripts/field/ft.sh down
```

In the runs recorded below, every packet at Charlie's router went to or from
the relay, with none between routers. The topology has not exercised hole
punching. Whether the `--dev` relay offers the address discovery that hole
punching needs is not established.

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
| 2026-12-22 | Three NATs on one Debian host (`scripts/field/`), dedicated relay in `--dev` mode, 0.5.1, hybrid suite | An introduction completed with both approvals and both handoffs, and the introducer reported `Delivered` after 9.8 s. The introduced pair exchanged a DM after adding a peer address: the contact carries no route ([#124](https://github.com/hugoferreira/airc/issues/124)). The introducer could not read their DM. Every packet at Charlie's router went to or from the relay |
| 2026-12-22 | Same topology, `tcpdump` on Charlie's router during DM references, three rounds of 30 s windows | Packets per window: idle 192, 184, 190; ordinary DM from Alice to Bob 171, 203, 224; DM to Bob naming Charlie without a shared group 184, 228, 202. Bob's copies carried no mention. With a group of all three, Bob's copies carried Charlie's identity key, and Charlie's windows (252, 290, 265) matched idle in that state (239, 258, 267) |
| 2026-12-22 | Same topology, `netem` loss per router interface after the groups were joined, 600 s per run | Introduction to `Delivered`: 0 % 9.8 s; 10 % (about 19 % end to end) 9.8 s; 20 % (about 36 %) 23.1 s, DM round trip 34.9 s. At 30 % (about 51 %) Charlie's approval never reached Alice, Bob received no request, and neither recipient received a contact. After the loss was removed the exchange completed with both handoffs. At 40 % (about 64 %) the first request did not arrive |
| 2026-12-22 | Same topology, `catchup.py`, ADR 0084 first workload, 0.5.1 release image, seed 84, Bob's router at 131,072 bytes per second each way, 40 ms delay, 64-packet queue, 30 s window from connection, three alternating runs per source | From Alice: first recent message readable at 10.92 s (10.61–11.14), 7 of 120 readable at cutoff in every run, 3.09 MB (3.07–3.20) to Bob. From the restarted mailbox alone: 11.65 s (11.14–12.18), 7 of 120 in every run, 3.51 MB (3.08–3.81). Connection took 5.0–5.2 s from daemon start. After an unlimited reconnect Bob held every entry within 7.9–10.1 s and verified all four attachments. The source re-queued the whole backlog 3–4 s after its first response. See [ADR 0084](adr/0084-end-to-end-performance.md#catch-up-results) |
| 2026-12-22 | Same, from Alice, one run each at 262,144 and 524,288 bytes per second | First recent message readable at 4.96 s and 2.42 s, 120 of 120 at cutoff in both. At the higher rate every entry arrived within the window, and 54% of the 3,154 envelopes Bob received were repeats |
| 2026-12-22 | As the 0.5.1 runs at 131,072 bytes per second, with sends that end when the receiver acknowledges them, built on 0.5.1 | From Alice: first recent message readable at 1.27 s (1.08–1.33), 120 of 120 at cutoff in every run, 794 entries held, 3.43 MB to Bob. From the restarted mailbox: 0.55 s, 120 of 120, 795 entries, 3.51 MB. Reconnect 6.0–8.0 s; all attachments verified. No loss declared in the window. See [ADR 0086](adr/0086-paced-catch-up.md#amendment-a-send-ends-when-the-receiver-acknowledges-it) |
| 2026-12-22 | Same topology and workload, `dbf2482b` (sends end on acknowledgement), fresh seed, from Alice, one-way delay 0, 20, 50, 100 and 200 ms on Bob's router, queue 64 packets plus the delay line, 45 s window, three alternating runs at 1,048,576 bytes per second and two at 524,288 | Catch-up, first to last stored envelope, at 1,048,576 bytes per second: 6.53, 8.42, 11.90, 16.96 and 30.47 s, 91% to 20% of the link rate. At 524,288: 12.83 to 35.45 s, 93% to 35%. Each datagram adds about one round trip. Every run stored all 1,453 envelopes before the cutoff; one run received 4 repeats. 0.5.1 put 0.93–0.96 MB/s on the link at 200 ms. See [ADR 0086](adr/0086-paced-catch-up.md#link-with-latency) |
| 2026-12-22 | Same topology, `intro-hints.sh` with release builds of [#136](https://github.com/hugoferreira/airc/pull/136) on 915bd54a, introduction right after the joins, six fresh topologies | Every request was version 2. Hints were received only from the side that consented. With consent on both sides (2 runs), Charlie's only (2) or Bob's only (1), Bob's DM reached Charlie 0.17–0.18 s after it was sent, through the relay only: Bob's router sent no packet to Charlie's. Without consent the DM was not delivered in 60 s. See [ADR 0094](adr/0094-route-hints-in-introduced-contacts.md) |
