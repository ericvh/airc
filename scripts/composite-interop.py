#!/usr/bin/env python3
"""Verify AiRC suite 0x0003 composite signatures with other implementations.

Input: the file written by the ignored test
`export_composite_signatures_for_other_implementations` in
`crates/crypto/tests/hybrid.rs`:

    AIRC_TEST_COMPOSITE_VECTORS=/path/vectors.bin \
      cargo test -p airc-crypto --test hybrid export_composite -- --ignored
    python3 -I scripts/composite-interop.py /path/vectors.bin

The message representative is built here from RFC 10073 (ML-DSA-65 with
ECDSA P-384 and SHA-512), not taken from AiRC. Each signature is checked by:
- pyca/cryptography: ML-DSA-65 with the algorithm label as context, ECDSA
  P-384 with SHA-384, and low S;
- the OpenSSL command line: both components;
- Go's standard library crypto/ecdsa: the ECDSA component (an implementation
  that does not use OpenSSL).
Negative checks: a changed message, a wrong ML-DSA context, and a changed
signature byte are refused. Requires Python cryptography with ML-DSA,
OpenSSL 3.5 or later, and Go.
"""

import hashlib
import os
import struct
import subprocess
import sys
import tempfile

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec, mldsa
from cryptography.hazmat.primitives.asymmetric.utils import decode_dss_signature

PREFIX = b"CompositeAlgorithmSignatures2025"
LABEL = b"COMPSIG-MLDSA65-ECDSA-P384-SHA512"
ML_DSA_KEY = 1952
ML_DSA_SIGNATURE = 3309
PUBLIC_KEY = ML_DSA_KEY + 97
P384_ORDER = int(
    "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf"
    "581a0db248b0a77aecec196accc52973",
    16,
)

GO_VERIFIER = r"""
package main

import (
	"bufio"
	"crypto/ecdsa"
	"crypto/sha512"
	"encoding/binary"
	"fmt"
	"io"
	"os"
)

func field(r io.Reader) []byte {
	var n uint32
	if err := binary.Read(r, binary.LittleEndian, &n); err != nil {
		return nil
	}
	b := make([]byte, n)
	if _, err := io.ReadFull(r, b); err != nil {
		panic(err)
	}
	return b
}

func main() {
	r := bufio.NewReader(os.Stdin)
	ok, refused := 0, 0
	for {
		point := field(r)
		if point == nil {
			break
		}
		message, der := field(r), field(r)
		key, err := ecdsa.ParseUncompressedPublicKey(ecdsaP384(), point)
		if err != nil {
			panic(err)
		}
		digest := sha512.Sum384(message)
		if ecdsa.VerifyASN1(key, digest[:], der) {
			ok++
		} else {
			refused++
		}
	}
	fmt.Println(ok, refused)
}
"""

GO_CURVE = """
package main

import "crypto/elliptic"

func ecdsaP384() elliptic.Curve { return elliptic.P384() }
"""


def records(data):
    at = 0
    while at < len(data):
        key = data[at : at + PUBLIC_KEY]
        at += PUBLIC_KEY
        (length,) = struct.unpack_from("<I", data, at)
        payload = data[at + 4 : at + 4 + length]
        at += 4 + length
        (length,) = struct.unpack_from("<I", data, at)
        signature = data[at + 4 : at + 4 + length]
        at += 4 + length
        yield key, payload, signature


def representative(payload):
    return PREFIX + LABEL + b"\x00" + hashlib.sha512(payload).digest()


def pyca_verifies(keys, message, signature, context=LABEL):
    mldsa_key, ecdsa_key = keys
    try:
        mldsa_key.verify(signature[:ML_DSA_SIGNATURE], message, context)
        ecdsa_key.verify(signature[ML_DSA_SIGNATURE:], message, ec.ECDSA(hashes.SHA384()))
        return True
    except InvalidSignature:
        return False


def openssl_verifies(directory, keys, message, signature):
    paths = {}
    for name, value in [
        ("mldsa.pem", keys[0].public_bytes(serialization.Encoding.PEM, serialization.PublicFormat.SubjectPublicKeyInfo)),
        ("ecdsa.pem", keys[1].public_bytes(serialization.Encoding.PEM, serialization.PublicFormat.SubjectPublicKeyInfo)),
        ("message", message),
        ("mldsa.sig", signature[:ML_DSA_SIGNATURE]),
        ("ecdsa.sig", signature[ML_DSA_SIGNATURE:]),
    ]:
        paths[name] = os.path.join(directory, name)
        with open(paths[name], "wb") as file:
            file.write(value)
    common = ["openssl", "pkeyutl", "-verify", "-pubin", "-rawin", "-in", paths["message"]]
    mldsa_run = subprocess.run(
        common
        + ["-inkey", paths["mldsa.pem"], "-sigfile", paths["mldsa.sig"]]
        + ["-pkeyopt", "context-string:" + LABEL.decode()],
        capture_output=True,
    )
    ecdsa_run = subprocess.run(
        common + ["-inkey", paths["ecdsa.pem"], "-sigfile", paths["ecdsa.sig"], "-digest", "sha384"],
        capture_output=True,
    )
    return mldsa_run.returncode == 0, ecdsa_run.returncode == 0


def go_verifies(directory, cases):
    for name, source in [("main.go", GO_VERIFIER), ("curve.go", GO_CURVE)]:
        with open(os.path.join(directory, name), "w") as file:
            file.write(source)
    stream = b"".join(
        b"".join(struct.pack("<I", len(part)) + part for part in case) for case in cases
    )
    run = subprocess.run(
        ["go", "run", "main.go", "curve.go"],
        cwd=directory,
        input=stream,
        capture_output=True,
        check=True,
        env={**os.environ, "GO111MODULE": "off"},
    )
    accepted, refused = map(int, run.stdout.split())
    return accepted, refused


def main():
    with open(sys.argv[1], "rb") as file:
        data = file.read()
    failures = []
    count = 0
    go_cases, go_negative = [], []
    with tempfile.TemporaryDirectory() as directory:
        for index, (key, payload, signature) in enumerate(records(data)):
            count += 1
            keys = (
                mldsa.MLDSA65PublicKey.from_public_bytes(key[:ML_DSA_KEY]),
                ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP384R1(), key[ML_DSA_KEY:]),
            )
            message = representative(payload)
            ecdsa_der = signature[ML_DSA_SIGNATURE:]
            _, s = decode_dss_signature(ecdsa_der)
            checks = {
                "pyca accepts": pyca_verifies(keys, message, signature),
                "low S": s <= P384_ORDER // 2,
                "pyca refuses a changed message": not pyca_verifies(keys, representative(payload + b"x"), signature),
                "pyca refuses a wrong context": not pyca_verifies(keys, message, signature, context=b""),
            }
            altered = bytearray(signature)
            altered[index % ML_DSA_SIGNATURE] ^= 1
            checks["pyca refuses a changed ML-DSA byte"] = not pyca_verifies(keys, message, bytes(altered))
            mldsa_ok, ecdsa_ok = openssl_verifies(directory, keys, message, signature)
            checks["openssl accepts ML-DSA"] = mldsa_ok
            checks["openssl accepts ECDSA"] = ecdsa_ok
            mldsa_bad, ecdsa_bad = openssl_verifies(directory, keys, representative(payload + b"x"), signature)
            checks["openssl refuses a changed message"] = not mldsa_bad and not ecdsa_bad
            failures += [(index, name) for name, passed in checks.items() if not passed]
            go_cases.append((key[ML_DSA_KEY:], message, ecdsa_der))
            go_negative.append((key[ML_DSA_KEY:], representative(payload + b"x"), ecdsa_der))
        go_dir = os.path.join(directory, "go")
        os.mkdir(go_dir)
        accepted, refused = go_verifies(go_dir, go_cases)
        if (accepted, refused) != (count, 0):
            failures.append(("go", f"accepted {accepted}, refused {refused} of {count}"))
        accepted, refused = go_verifies(go_dir, go_negative)
        if (accepted, refused) != (0, count):
            failures.append(("go", f"changed messages: accepted {accepted} of {count}"))
    print(f"{count} signatures; {len(failures)} failures")
    for failure in failures[:20]:
        print("FAIL", *failure)
    sys.exit(1 if failures or count == 0 else 0)


if __name__ == "__main__":
    main()
