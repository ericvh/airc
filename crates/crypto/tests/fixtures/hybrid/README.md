# Hybrid suite interoperability fixtures

- `xwing-cfrg-04.bin` contains all ten `MLKEM768-X25519` records from
  [CFRG draft -04, Appendix B.2](https://datatracker.ietf.org/doc/html/draft-irtf-cfrg-concrete-hybrid-kems-04#appendix-B.2).
  Each record concatenates the seed, encapsulation randomness, public key,
  ciphertext, and shared secret. Their lengths in bytes are 32, 64, 1216,
  1120, and 32.
- `xwing-circl-1.6.3.bin` uses the same layout. The seed is the consecutive
  bytes `40` through `5f` and the randomness is `00` through `3f` in hex.
  [CIRCL v1.6.3](https://github.com/cloudflare/circl/tree/v1.6.3/kem/xwing)
  produced the values using `DeriveKeyPairPacked` and `Encapsulate`.
- `composite-rfc10073.bin` uses the `id-MLDSA65-ECDSA-P384-SHA512` case from
  [RFC 10073, Appendix E](https://www.rfc-editor.org/rfc/rfc10073.html#appendix-E).
  It concatenates the public test case's 32-byte ML-DSA seed, 48-byte P-384
  scalar extracted from the DER private key, 2049-byte public key, and the
  published signature `s` with empty application context. The message `m`
  is written in the test.
