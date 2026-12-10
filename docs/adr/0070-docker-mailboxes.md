# ADR 0070: Run keyless mailboxes in Docker

## Status

Proposed on 2026-12-10. The Docker image recipe and both desktop setup
options are implemented.

## Context

A mailbox operator may already run Docker on the desktop or on an
always-on host reached over SSH. Docker should be another way to run
the keyless mailbox of [ADR 0007](0007-keyless-mailbox.md) and
[ADR 0068](0068-writer-sponsored-mailboxes.md). An iroh relay remains a
separate process that forwards traffic between endpoints. A mailbox
keeps signed ciphertext for later delivery.

## Decision

- Provide a Linux image that runs the existing `airc mailbox run`
  command as an unprivileged user. The operator builds or loads an
  image onto the chosen Docker engine before setup. Desktop setup
  uses the selected image's local ID. A running container keeps using
  that image until the operator replaces it.
- Offer **Docker on this computer** and **Docker over SSH** in the
  desktop mailbox setup. Use the Docker engine on the chosen host via
  its Unix socket. SSH uses the desktop's existing batch authentication
  and trusted host keys. The SSH account needs access to Docker.
  That access is an infrastructure operator credential.
- Use the existing **Set up mailbox** channel selection and signed
  registration requests. Wait for the container's startup result before
  registering the endpoint. Send only the sponsor's public peer address
  to the container. The sponsoring daemon keeps the participant identity
  and channel keys. A partial registration can be retried against the
  same running container.
- Use Docker bridge networking and the sponsor's advertised relay URLs.
  The relay must be reachable from the container and the participants.
  Publish no ports and give the container no access to the Docker socket
  or participant state directories. This setup requires a relay and works
  on Docker Desktop as well as on Linux hosts with Docker Engine.
- Keep the mailbox's endpoint key, peer authentication key, and journal
  in a dedicated named volume. Start the container with
  `--restart unless-stopped`. Retrying the same name reuses the container
  when its setup matches. Reject conflicting names. On removal or
  replacement of a container, keep the volume unless the operator
  explicitly deletes it. [Docker restart policies](https://docs.docker.com/engine/containers/start-containers-automatically/)

## Consequences

The mailbox stays online independently of the desktop and SSH sessions
while its Docker engine runs. Docker Desktop on a sleeping or stopped
computer cannot provide offline delivery. Operators can manage the
container independently of channel administration. Revoking sponsorship
or mailbox authorization stops that channel's exchange after peers learn
the change. Container lifecycle and volume deletion remain operator actions.

The image adds a packaging path. Mailbox authorization, history rules,
storage ceilings, and journal compatibility continue to use the existing
implementation.

## Verification

The desktop test covers runtime selection and writer-channel filtering.
The provisioning test uses a simulated Docker engine to check the
container's options, retries, and refusal to reuse unrelated resources.
[Desktop test](../../crates/gui/src/app/tests/daemon_window.rs) ·
[Provisioning test](../../crates/api/src/ssh/mailbox.rs)

On 2026-12-10, the Dockerfile built successfully on Debian x86-64. The
SSH setup started a keyless container on that host and reused it on a
second call. Two macOS participant daemons reached it through the LAN
relay with direct paths disabled. Removing and recreating the container
with the same volume preserved its endpoint and peer authentication
key. The returning sponsor received the message sent while it was
offline, with the channel owner still offline.

Rehearse the local option on Docker Desktop and exercise partial
registration from the desktop. Verify that the successful channels
and the remaining failures are both shown and that retrying reuses
the container.
