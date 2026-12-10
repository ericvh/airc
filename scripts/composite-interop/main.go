// Command composite-interop verifies the components of AiRC suite 0x0003
// composite signatures without OpenSSL: ML-DSA-65 with CIRCL and ECDSA
// P-384 with Go's crypto/ecdsa. scripts/composite-interop.py writes the
// records to standard input; each is five fields, each preceded by its
// length as 4 little-endian bytes: the ML-DSA public key, the uncompressed
// P-384 point, the message representative, the ML-DSA signature, and the
// DER ECDSA signature. It prints the number of ML-DSA and ECDSA components
// accepted.
package main

import (
	"bufio"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/sha512"
	"encoding/binary"
	"fmt"
	"io"
	"os"

	"github.com/cloudflare/circl/sign/mldsa/mldsa65"
)

var context = []byte("COMPSIG-MLDSA65-ECDSA-P384-SHA512")

func field(r io.Reader) ([]byte, bool) {
	var n uint32
	if err := binary.Read(r, binary.LittleEndian, &n); err != nil {
		return nil, false
	}
	b := make([]byte, n)
	if _, err := io.ReadFull(r, b); err != nil {
		panic(err)
	}
	return b, true
}

func main() {
	r := bufio.NewReader(os.Stdin)
	mldsaAccepted, ecdsaAccepted := 0, 0
	for {
		mldsaKey, more := field(r)
		if !more {
			break
		}
		point, _ := field(r)
		message, _ := field(r)
		mldsaSignature, _ := field(r)
		der, _ := field(r)

		var key mldsa65.PublicKey
		if err := key.UnmarshalBinary(mldsaKey); err != nil {
			panic(err)
		}
		if mldsa65.Verify(&key, message, context, mldsaSignature) {
			mldsaAccepted++
		}
		ecdsaKey, err := ecdsa.ParseUncompressedPublicKey(elliptic.P384(), point)
		if err != nil {
			panic(err)
		}
		digest := sha512.Sum384(message)
		if ecdsa.VerifyASN1(ecdsaKey, digest[:], der) {
			ecdsaAccepted++
		}
	}
	fmt.Println(mldsaAccepted, ecdsaAccepted)
}
