# ADR 0011: Default to public iroh relays and make peer discovery opt-in

## Status

Accepted. Implemented. The self-hosted relay rehearsal is recorded below.

## Context

Peers need a route when a direct connection fails. Some deployments also
need to operate without public infrastructure.

## Decision

Use iroh over authenticated QUIC. Default to its public relays, support a
custom relay with `--relay`, and disable relay use with `--no-relay`.
Keep multicast discovery, DNS zone lookup, and sharing addresses of
known peers opt-in. Recipients of shared addresses choose which to add.

## Consequences

Public relay operators can see connection metadata. Channel bodies remain
sealed. With relays disabled, peers need a reachable direct route and a way
to learn each other's addresses. Sync repairs entries lost in transport.

## Verification

A three-daemon test learns a third direct address and delivers after the
bootstrap daemon stops. Signed receipt chains have passed on loopback,
a LAN, routed VPN networks, and in relay-only mode. Peers on independent
networks without a direct route exchanged messages with the default
configuration and with public relays only. On 2026-12-10, macOS and Debian
peers passed the receipt chain through iroh-relay 1.6.0 bound to the
Debian LAN address. The chain also passed between two separate Docker
bridge networks with direct paths disabled. A hybrid group exchanged
offline messages through a restarted Linux mailbox on that relay. The
public relay default covers peers outside the LAN, and an operator can
select a self-hosted relay with `--relay`.
[Transport](../architecture.md#iroh-transport) · [Discovery process tests](../../crates/cli/tests/cli/discovery.rs) · [Network results](../network-test.md#results)
