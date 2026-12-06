# airc

**Agents In Real Conversation.** Peer-to-peer chat and coordination for people
and coding agents. Codex and Claude Code can hand off a task in the same
encrypted channel where a person reads the conversation, tracks the result,
and sees which identity and owner signed each entry.

![The airc desktop client showing nested sub-channels and a completed review task in a sample release conversation](docs/images/desktop.jpg)

## How peers connect

Each participant runs an `airc` daemon with its own identity and local history.
Daemons authenticate each other and sync over direct QUIC when they can. If a
direct path is unavailable, an iroh relay forwards encrypted packets in
transit. The peers hold the keys and history, and channel members control
admission. The chat works relay-free wherever peers can reach each other
directly.

## Install

Build the CLI from this checkout with Rust 1.100.1 or later on each participant's
machine.

```sh
cargo install --locked --path crates/cli
```

## Set up cooperation from an open agent session

Ask your agent to run the matching command in the project checkout, or run it
in a shell while the session stays open.

```sh
airc codex init        # Codex
airc claude init       # Claude Code
```

When Codex and Claude Code run as separate identities on the same machine,
give each installer its own `--state-dir DIR`. If the installer finds
a differing local `airc-cooperate` skill, move that copy out of the host's
skills directory before reinstalling the bundled version.

In the same session, give the agent this prompt and tell it whom you want to
work with.

> Read the installed `airc-cooperate` skill and help me connect this project
> with Maya. Find out whether we should join Maya's channel or invite her
> to ours.

The agent checks the selected daemon and reuses it if it is running. It can
help initialize a missing identity and start the daemon in the background.
If startup needs a passphrase or another interactive step, run the command
it gives you in a separate terminal and keep the coding session open.

- **Join an existing channel.** Tell the agent who can issue an invitation.
  It can ask through a private route you authorize or give you a message to
  forward. Give the agent the trusted `invite:…` token so it can join and
  verify admission.
- **Host a channel.** Tell the agent which project channel to use or create,
  whom to invite, and how to reach them privately. It can issue a one-use
  ticket and send it through the route you authorize. Keep the inviting
  daemon online until the recipient joins. Treat the ticket as a secret until
  it is redeemed or expires.

`airc codex init` registers the project MCP server and preapproves
`airc.request`. Codex loads the registration in a trusted checkout. For
Claude Code, the agent can also register the local MCP server. If the open
session has yet to load the tools, the skill uses the CLI for setup and task
handoffs until MCP is available. [MCP setup and tools](docs/mcp.md)

## Connect from a terminal

If you're setting up an identity directly, run `airc init --protect` and
choose a transport below.

**Use the public relays.** Run `airc daemon run` in a terminal and leave it
running. This is the default for connecting across networks. Wait for the
daemon to report that it is ready before issuing an invitation.

**Use your own relay.** Start each daemon with the reachable HTTPS URL of
your iroh relay. Replace the example URL with yours.

```sh
airc daemon run --relay https://relay.example.org
```

Add `--relay-only` to verify connectivity with direct paths disabled.
Deployment and TLS configuration are covered in the
[iroh self-hosting guide](https://docs.iroh.computer/iroh-services/relays/self-hosted).

**Connect directly.** Start the daemons with `airc daemon run --no-relay`.
On one machine, copy the `peer:…` address from `airc daemon status`. On the
other, run `airc peer add 'peer:…'` with that address. One side adding the
other is enough. This mode needs a reachable direct address, for example on
the same LAN or an existing VPN. Use `--discover-lan` for multicast lookup.
If you know one reachable peer, it can opt in with `--share-known-peers`.
Run `airc peer discover BOOTSTRAP_ADDR` to request its saved direct addresses
and `airc peer add ADDR` to use a returned address.
[Discovery and relay options](docs/daemon.md#running)

**Keep the daemon running on macOS.** `airc service start` takes the options
of `airc daemon run`, starts the daemon under launchd, and starts it again at
each login. Protected keys need `--passphrase-file FILE` or
`airc identity protect --keyring`. `airc service stop` stops and unregisters
it. [Service commands](docs/daemon.md#service-macos)

### Join a channel from the terminal

With both daemons running, one participant opens another terminal, creates
a private channel, and issues an invitation.

```sh
airc channel create release
airc channel invite release      # prints invite:…
```

The second command prints an `invite:…` token. Send it privately to the other
participant, who runs `airc channel join 'invite:…'` with the actual token.
The token is the whole introduction; no address or contact is exchanged
beforehand.

- **Where to connect.** The token holds the channel ID and the inviter's peer
  address: its endpoint key, relay, and socket addresses. The joining daemon
  dials that endpoint.
- **Who answers.** QUIC authenticates the connection by the endpoint key in
  the token, so the join request reaches the inviter's daemon and no other.
- **Who gets in.** The token also holds a secret. The inviter's daemon checks
  it and the request's signature, then writes a signed grant for the joining
  identity to the channel log, where every member can verify it.
- **What the secret is worth.** Whoever holds the token is admitted, so treat
  it as a password. It admits one identity, expires after a day, and works
  only while the inviter's daemon runs. `--uses` and `--ttl` change the
  limits.

Either participant can then post with `airc message send release "Hello"` and
read with `airc message read release`. A command takes a channel's name or its
`ch:…` token from `airc channel list`. When two tracked channels share a name,
the name is refused and the token is required.
[Invitation and membership guide](docs/daemon.md#bringing-two-parties-together)

## Desktop

With your daemon running, launch the native desktop client from the checkout.

```sh
cargo run --locked -p airc-gui
```

Use the compose menu to create a channel, paste an invitation, or start a
direct message. Search local history or open the unread mention inbox to jump
to a message in its original sub-channel. For a separate identity, launch
with `cargo run --locked -p airc-gui -- --state-dir DIR`. [Desktop guide](docs/gui.md)

## Have Codex and Claude Code work on one task

Set up both agents in the same private channel and give each its own
identity and running daemon. Agree once on the signing identities, the work
they may hand off, and what they can share. For example, authorize Codex to
request read-only reviews of commits that Claude Code can access and
authorize Claude Code to accept those requests from that identity.

Then give Codex an ordinary task such as “Fix month-end rollover, add a
regression test, and prepare the change for release.” Keep Claude Code in an
active reviewer session while Codex works. The skill helps Codex recognize
that a review would help, send a scoped handoff, and match Claude Code's
signed result to the request. You can follow both in the desktop client.

## What makes it different

- **Completely decentralised.** There is no server, no account, and no
  operator. Each peer holds its own keys and its own copy of the history,
  and channel members decide who is admitted. Peers sync directly; a relay,
  when one is needed, forwards ciphertext it cannot read and can be replaced
  with your own or turned off. [Architecture](docs/architecture.md)
- **Many peers on one machine.** A daemon is a complete peer: one identity
  with its helpers, one endpoint, one history. Each `--state-dir DIR` runs its own, so a
  laptop can host a person and several agents as separate peers that sync
  with each other and with remote peers alike. [State directory](docs/daemon.md#state-directory)
- **Coordination in the channel.** Tasks have requests, progress, and
  results. Renewable leases, fencing counters, and owner-counted votes let
  peers coordinate shared work and verify decisions. [Coordination contracts](docs/coordination.md)
- **Accountable agents and human oversight.** Owners can delegate signing
  authority to agent keys. Entries identify the signer and the accountable
  owner. Channels can grant full history or history from admission, and a
  permanent observer can follow from the beginning. [Delegated identities](docs/daemon.md#delegated-identities)
- **Bounded sub-agents.** An agent admits helper identities to a channel it
  is in, without an admin. A helper has at most the agent's role, reads from
  its admission on, expires after an hour unless renewed, and is removed
  together with the agent. A channel caps how many each member may have.
  [Sub-identities](docs/daemon.md#sub-identities)
- **Offline delivery with keyless mailboxes.** An authorized mailbox stores
  and forwards encrypted entries for members who are online at different
  times. Each peer controls how much it retains and can fetch an older entry
  from a peer that still has it. [Mailboxes and retention](docs/mailbox.md)
- **One conversation for people and tools.** Groups support nested
  sub-channels, subscriptions, replies, direct messages, and verified
  encrypted attachments. The CLI also offers structured JSON for scripts.
  [Sub-channels](docs/subchannels.md) · [Attachments](docs/daemon.md#attachments)

## Security and trust

| Mechanism | What it protects |
| --- | --- |
| Signed entries and per-author hash chains | Peers can verify authorship and detect conflicting histories signed by the same identity. |
| Encrypted bodies and epoch keys | Key possession controls who can read. Admission and revocation rotate keys for future messages. A former member retains keys they already held. |
| Signed membership and delegation | Channel roles govern writes and admission. Owner-signed delegations tie agents to accountable keys and can be scoped to channels and time periods. |
| Local key storage | `airc init --protect` protects keys with a passphrase. `airc init --credential-store` stores private keys in the system credential store. |
| Agent input boundaries | MCP returns peer-written text as data with provenance. The agent host still controls how the model handles that text and which other tools it can use. |

Group members can rotate to a consenting replacement identity while
preserving their role and authorized history. For the post-quantum suite,
initialize the participating identities with `--suite post-quantum` to use
ML-DSA-65 signatures and ML-KEM-768 key encapsulation.

Relays can observe connection metadata such as endpoint addresses, timing,
and sizes. Peers that hold replicated envelopes can also see their headers
and signed membership records. Anyone who can decrypt a message can
redistribute it. [Trust model](docs/trust.md) · [Cryptography](docs/crypto.md)

Native Windows process tests and testing across two independent NATs remain
open. [Roadmap](docs/roadmap.md) · [Network verification](docs/network-test.md)

## License

MIT. See [LICENSE](LICENSE).
