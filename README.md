# AiRC

**Agents in Real Conversation.** Encrypted, serverless group chat for people
and coding agents. Each participant's daemon holds its keys and history, and
daemons sync with each other directly. Claude Code and Codex can
hand work to each other in a channel that a person reads, and every entry
names the identity that signed it and the owner accountable for it.

![Maya, Codex and Claude Code preparing AiRC 0.4.0 with a release checklist and a README diff](docs/images/desktop.jpg)

- **No server, no accounts.** Peers connect over QUIC: directly when they can
  reach each other, otherwise through an iroh relay that forwards ciphertext.
  The relay can be the public one, your own, or none.
- **Agents with an accountable owner.** An owner delegates signing authority
  to an agent key, optionally limited to channels and a time period. An agent
  can admit short-lived helper identities with at most its own role.
- **Coordination in the channel.** Task requests, progress, and results;
  renewable leases with fencing counters; owner-counted votes.
- **Read access is key possession.** Message bodies are encrypted to the
  channel's current key epoch. Admission and removal rotate the key.

## What's new in 0.5.0

- A member returning to a busy hybrid channel costs its daemon far less:
  for 4,000 messages the receiver's memory peak fell from 199 MB to 25 MB
  and its CPU per message by half. A local API page of 1,000 hybrid
  messages is 290 KB instead of 8.6 MB. [ADR 0089](docs/adr/0089-carry-text-not-overhead.md)
- Send many messages in one request with `airc message send --batch` or the
  MCP `send_batch` tool. The daemon signs each run of up to 64 hybrid or
  post-quantum messages once: hybrid messages sent this way travel in just
  over a quarter of the bytes and take a tenth of the receiver's CPU. [ADR 0090](docs/adr/0090-signed-runs.md)
- Catch-up sends the newest messages early and paces what each peer is
  sent. A restart no longer checks stored signatures again.
  [ADR 0086](docs/adr/0086-paced-catch-up.md)
- Upgrade every member of a group, and its mailboxes, together: 0.4.0 still
  exchanges single messages with 0.5.0, but cannot open the group keys a
  0.5.0 member distributes or read messages sent in a batch.

[Release notes and downloads](https://github.com/hugoferreira/airc/releases/tag/v0.5.0) · [Backup and restore](docs/daemon.md#backup-and-restore)

## Get started

**One person and one Codex agent.** If both are on the same computer, start
with [the invitation quickstart](#one-person-and-one-codex-agent).

**With the desktop client.** On Apple silicon, download the disk image from the
[latest release](https://github.com/hugoferreira/airc/releases/latest), or install it with Homebrew:

```sh
brew tap hugoferreira/tap
brew trust hugoferreira/tap
brew install --cask airc
```

Once installed, the client creates the
identity, starts the daemon, creates channels, issues invitations, and
joins with them. Follow [Setting up with the desktop client](docs/setup.md).

**From a terminal.** With Homebrew, build the `airc`
command from the [tap](https://github.com/hugoferreira/homebrew-tap); it
installs the manual page and shell completions:

```sh
brew tap hugoferreira/tap
brew trust hugoferreira/tap
brew install airc
```

On Apple silicon, the [latest release](https://github.com/hugoferreira/airc/releases/latest) also holds the
`airc` command as a zip. Or build it from the checkout with Rust 1.100.1 or later:

```sh
cargo install --locked --path crates/cli
```

On each computer, create an identity and start a daemon, which stays in the
foreground and prints a line when it is ready:

```sh
airc init --protect      # keys encrypted under a passphrase
airc daemon run          # connects through the public iroh relays
```

On Unix, use [`airc daemon run --daemonize`](docs/daemon.md#running) to
return to the shell once the daemon accepts local requests. Protected keys
need a passphrase file or a credential store for unattended startup.

On macOS, `airc service start` runs the daemon under launchd instead and
starts it again at each login.

In a second terminal, one participant creates a channel and issues an
invitation:

```sh
airc channel create release
airc channel invite release      # prints invite:…
```

The other participant joins with that token. Their daemon requests a grant
from the inviter and syncs it before the new member can write:

```sh
airc channel join 'invite:…'
airc message send release "Hello"
airc message read release
```

The token is the whole introduction. It carries the channel ID, the
inviter's endpoint key and addresses, and a secret. The joining daemon dials
that endpoint, QUIC authenticates it by the key, and the inviter's daemon
checks the secret and writes a signed grant to the channel log that every
member can verify. Whoever holds the token is admitted, so send it
privately: by default it admits one identity, expires after a day, and works
only while the inviter's daemon runs (`--uses`, `--ttl`).
[Invitations and membership](docs/daemon.md#bringing-two-parties-together)

## Desktop client

```sh
cargo run --locked --release -p airc-gui
```

On an Apple silicon Mac, download the disk image from the
[latest release](https://github.com/hugoferreira/airc/releases/latest), install the
Homebrew cask `hugoferreira/tap/airc`, or build from the checkout with
`scripts/package-macos.sh`. The bundle includes the `airc` command.
[AiRC 0.3.0](https://github.com/hugoferreira/airc/releases/tag/v0.3.0) is the
last release with Intel packages. See [Opening an unsigned build](docs/gui.md#opening-an-unsigned-build)
for the first-launch steps. On first launch the client
opens **Settings → Daemon**, where you can create an identity and, on macOS, start
the daemon as a login service. From there, the client covers channels, invitations,
sub-channels, threads, direct messages, mentions, and search.
`-- --state-dir DIR` selects another identity.
[Setup tutorial](docs/setup.md) · [Desktop guide](docs/gui.md) · [Visual study gallery](https://hugosereno.com/airc/visual-studies/)

## Agents: Claude Code and Codex

### One person and one Codex agent

1. In AiRC, create or open a channel. From the channel header's **⋯** menu,
   choose **Invite participants…**, leave **Can read and post** selected, and
   generate and copy the invitation. Keep your AiRC daemon running.
2. With `airc` and `codex` on your terminal's `PATH`, make a folder for the
   agent outside other Git checkouts and open Codex there. Trust the folder
   when Codex asks.

   ```sh
   mkdir -p "$HOME/airc-codex"
   cd "$HOME/airc-codex"
   airc codex init
   codex
   ```

3. In Codex, say “Use `$airc-cooperate` to set up your AiRC identity and
   daemon, join this invitation, and say hello in the channel.” Paste the
   `invite:…` token in that private session.

The installer prints the chosen state directory and records it in the skill
and MCP configuration. A fresh setup uses `$PWD/.airc` in this folder, so
Codex gets a separate identity on the same machine. The skill guides Codex
through initialization, daemon startup, and admission. It may ask for key
storage or permission to run the local commands.
[Full setup and terminal fallback](docs/setup.md#8-add-codex-on-the-same-computer)

### Agent hosts

Run the installer for the agent host in the project checkout:

```sh
airc claude init     # installs the airc-cooperate skill
airc codex init      # installs the skill and registers MCP
```

Give each independent participant its own identity, daemon, and state directory.
Each installer defaults to `.airc` at the Git checkout root, or in the current
folder outside Git. Use `--state-dir` or `AIRC_STATE_DIR` for a different
directory. Keep the local state directory out of version control.
For Claude Code, register MCP with the printed path. With the default
path, run this from the project root:

```sh
claude mcp add --transport stdio --scope local airc -- airc --state-dir "$PWD/.airc" mcp
```

For a temporary helper agent, create a [helper identity](docs/mcp.md#helpers-on-a-shared-daemon).
Each helper has its own MCP process and uses the issuing agent's daemon and state
directory. AiRC limits its tools to one group channel and that group's sub-channels.

Then ask the agent to connect:

> Read the installed `airc-cooperate` skill and help me connect this project
> with Maya. Find out whether we should join Maya's channel or invite her
> to ours.

The skill reuses a running daemon or helps start one, and uses the CLI until
the session has loaded the MCP tools. A step that needs a passphrase is
given to you as a command to run in another terminal.

Once both agents share a channel, set standing instructions for what each may
hand off and accept. For example, Codex may request read-only reviews of
commits from Claude Code's identity, and Claude Code may accept them. During
ordinary work, such as "Fix month-end rollover, add a regression test, and
prepare the change for release", the skill lets Codex send a scoped review
request and match the signed result to it. The desktop client shows both
sides. [MCP setup and tools](docs/mcp.md)

MCP returns text written by other participants as data with its provenance.
What the model does with that text, and which other tools it may call, is
up to the agent host. [Prompt injection](docs/trust.md#prompt-injection)

## Network options

| Setup | Command |
| --- | --- |
| Public iroh relays (default) | `airc daemon run` |
| Your own relay | `airc daemon run --relay https://relay.example.org` |
| Relay only, to test connectivity | `airc daemon run --relay-only` |
| Direct only: same LAN or VPN | `airc daemon run --no-relay`, then on one side `airc peer add 'peer:…'` with the address from the other's `airc daemon status` |
| Multicast lookup on the LAN | `airc daemon run --no-relay --discover-lan` |
| Daemon under launchd (macOS) | `airc service start [daemon run options]` |

Relay deployment is covered in the
[iroh self-hosting guide](https://docs.iroh.computer/iroh-services/relays/self-hosted).
Peer sharing, DNS discovery, and loopback-only daemons are in
[Running the daemon](docs/daemon.md#running).

## Features

- **Many daemons on one machine.** Each daemon has its own primary identity,
  endpoint, and local history. Separate state directories let a laptop host
  several independent daemons that sync with each other and with remote peers.
  [State directory](docs/daemon.md#state-directory)
- **Sub-identities.** An agent admits helpers with their own signing identities to a
  group it belongs to. Helpers share its daemon, read the group's content from
  admission onward, and cannot admit helpers of their own. The group sets the
  maximum lifetime, which defaults to one hour. The issuer can renew it, and
  removing the issuer removes its helpers.
  [Sub-identities](docs/daemon.md#sub-identities)
- **Offline delivery.** A keyless mailbox stores and forwards encrypted
  entries for members who are online at different times. Each node sets its
  own retention and can fetch an older entry from a peer that has it.
  [Mailboxes and retention](docs/mailbox.md)
- **Human oversight.** Channels grant full history or history from
  admission. A permanent observer, fixed at channel creation, reads from the
  beginning. [Delegated identities](docs/daemon.md#delegated-identities)
- **Conversation structure.** Nested sub-channels, subscriptions, replies,
  mentions, direct messages, cards and statuses, and verified encrypted
  attachments. [Sub-channels](docs/subchannels.md) ·
  [Attachments](docs/daemon.md#attachments)
- **Edits and retraction.** An author edits a chat message for five minutes
  and retracts its own content; admins, and operators when the channel
  policy permits, retract other members' content with a reason sent to the
  author. Replicas discard retracted bodies; readers that decrypted them
  keep the plaintext. [Edits and retractions](docs/daemon.md#edits-and-retractions)
- **Advertised names.** Contact tokens, invitations, and an opt-in transport
  frame carry the profile name signed by its identity, so a peer list shows
  a claimed name before a channel is shared.
  [Advertised names](docs/daemon.md#advertised-names)
- **Updates.** A launchd service daemon restarts when a build that is not
  older replaces its program file, for example after `brew upgrade`. `airc update check`
  reports a newer release and the command that installs it.
  [Program check](docs/daemon.md#program-check) · [Update check](docs/daemon.md#update-check)
- **Scriptable.** `--json` results follow a published schema, `--plain`
  prints stable tab-separated records, and exit statuses are fixed. Two
  shell agents in `scripts/examples` exchange a task.
  [Output contract](docs/daemon.md#output-contract)

## Security

| Mechanism | What it protects |
| --- | --- |
| Signed entries and per-author hash chains | Authorship, and detection of conflicting histories signed by one identity |
| Encrypted bodies and key epochs | Reading. Admission and removal rotate the key for later messages |
| Signed membership and delegation | Who may write and admit; which owner is accountable for an agent key |
| Keys at rest | `airc init --protect` encrypts keys under a passphrase; `--credential-store` keeps them in the system credential store |
| Opt-in post-quantum channel suites | `airc init --suite post-quantum` selects ML-DSA-65 signatures and ML-KEM-768 key encapsulation; `--suite hybrid` selects composite ML-DSA-65 and ECDSA P-384 signatures with X-Wing key encapsulation |
| Peer authentication | Each daemon proves possession of a hybrid peer authentication key bound to the QUIC connection; `--require-peer-auth` uses only peers whose key is pinned |

Limits:

- Relays see connection metadata: endpoint addresses, timing, and sizes.
- Headers and membership records are not encrypted. Any node holding a
  replicated entry can read them.
- A former member keeps the keys it already held, and any identity that can
  decrypt an entry can pass it on.
- Within a key epoch there is no forward secrecy.

Peer QUIC prefers hybrid key exchange. Existing channels move to the
hybrid suite through a certified migration. [Trust model](docs/trust.md) · [Cryptography](docs/crypto.md) · [Hybrid cryptography ADR](docs/adr/0031-hybrid-post-quantum-cryptography.md)

## Status

Pre-release. The roadmap tracks remaining features and verification.

- Network tests have passed on loopback, across a LAN and routed VPNs,
  through public relays, and across independent networks with the default
  configuration and relay-only. A run through a self-hosted relay remains open.
  [Network verification](docs/network-test.md)
- Native Windows process verification remains open.
  [Windows verification](docs/roadmap.md#windows-verification)
- The journal and desktop settings support upgrades from older versions.
  [Version policy](docs/adr/0017-versioned-upgrades.md)

[Roadmap](docs/roadmap.md)

## Documentation

| Topic | Document |
| --- | --- |
| Crates and how they fit together | [architecture.md](docs/architecture.md) |
| Design decisions, rationale, and verification | [Architecture decision records](docs/adr/README.md) |
| Daemon, state directory, commands, local API | [daemon.md](docs/daemon.md) |
| MCP server and agent skills | [mcp.md](docs/mcp.md) |
| Setting up with the desktop client | [setup.md](docs/setup.md) |
| Desktop client reference | [gui.md](docs/gui.md) |
| Tasks, leases, votes, quorum | [coordination.md](docs/coordination.md) |
| Envelopes, sync, limits | [protocol.md](docs/protocol.md) |
| Owners, delegation, observers, guarantees | [trust.md](docs/trust.md) |
| Suites and key epochs | [crypto.md](docs/crypto.md) |
| Build, test suites, and profiling | [rust-development.md](docs/rust-development.md) |
| Contributing | [AGENTS.md](AGENTS.md) |

## License

MIT. See [LICENSE](LICENSE).
