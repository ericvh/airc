# Crypto step catalog

## Suite operations and registration

| Keyword | Step or matcher | Binding |
|---|---|---|
| Given | `^the (classic\|post-quantum\|hybrid) suite$` | [Crypto](../behaviour.rs) |
| Then | `^suite ([0-9]+) is named (.+)$` | [Crypto](../behaviour.rs) |
| Then | `the default registry lists only the production suites in order` | [Crypto](../behaviour.rs) |
| When | `I register the test suite` | [Crypto](../behaviour.rs) |
| Then | `a duplicate registration fails and preserves the test suite` | [Crypto](../behaviour.rs) |
| Then | `a {int} byte public key displays two lowercase hex digits per byte after the suite` | [Crypto](../behaviour.rs) |
| When | `I sign a message with a kept key pair` | [Crypto](../behaviour.rs) |
| Then | `the signature verifies under the original public key` | [Crypto](../behaviour.rs) |
| Then | `the signature is no longer than the suite's signature length` | [Crypto](../behaviour.rs) |
| Then | `repeated signing and deriving the key give the same signature` | [Crypto](../behaviour.rs) |
| Then | `the signature fails for another message` | [Crypto](../behaviour.rs) |
| Then | `another key cannot verify or sign as the original pair` | [Crypto](../behaviour.rs) |
| Then | `a foreign public key tag gives a suite mismatch` | [Crypto](../behaviour.rs) |
| When | `a sender encapsulates a key for the recipient` | [Crypto](../behaviour.rs) |
| Then | `the recipient recovers the same key of the required length` | [Crypto](../behaviour.rs) |
| Then | `another recipient derives a different key` | [Crypto](../behaviour.rs) |
| Then | `^the (zero\|one\|minus one) point is refused in the (public key\|ciphertext)$` | [Crypto](../behaviour.rs) |
| When | `I seal plaintext with associated data` | [Crypto](../behaviour.rs) |
| Then | `opening restores the plaintext` | [Crypto](../behaviour.rs) |
| Then | `^changing the (associated data\|ciphertext) prevents opening$` | [Crypto](../behaviour.rs) |
| Then | `the digest depends on the bytes and ignores chunk boundaries` | [Crypto](../behaviour.rs) |

## Hybrid vectors

| Keyword | Step or matcher | Binding |
|---|---|---|
| Then | `^all ([0-9]+) (CFRG\|CIRCL) X-Wing records match$` | [Crypto](../behaviour/vectors.rs) |
| Then | `X-Wing rejects invalid keys and insufficient entropy` | [Crypto](../behaviour/vectors.rs) |
| Given | `the RFC 10073 composite signing example` | [Crypto](../behaviour/vectors.rs) |
| Then | `the published and fresh signatures verify` | [Crypto](../behaviour/vectors.rs) |
| When | `^I change the composite (first component\|second component\|message\|suite\|length\|component count\|public point)$` | [Crypto](../behaviour/vectors.rs) |
| Then | `^composite verification reports (invalid signature\|suite mismatch\|invalid key)$` | [Crypto](../behaviour/vectors.rs) |

## Key fingerprints

| Keyword | Step or matcher | Binding |
|---|---|---|
| When | `I fingerprint the peer authentication key` | [Crypto](../behaviour.rs) |
| When | `^I derive the compact (invitation\|contact) verifier$` | [Crypto](../behaviour.rs) |
| Then | `^the fingerprint is ([0-9a-f]+)$` | [Crypto](../behaviour.rs) |
| Then | `debug output hides the compact secret` | [Crypto](../behaviour.rs) |
