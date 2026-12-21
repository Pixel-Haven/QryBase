package passkey

import (
	"bytes"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"testing"
)

func cborEncodeUint(major byte, n uint64) []byte {
	switch {
	case n < 24:
		return []byte{(major << 5) | byte(n)}
	case n <= 0xff:
		return []byte{(major << 5) | 24, byte(n)}
	case n <= 0xffff:
		var b [3]byte
		b[0] = (major << 5) | 25
		binary.BigEndian.PutUint16(b[1:], uint16(n))
		return b[:]
	default:
		var b [5]byte
		b[0] = (major << 5) | 26
		binary.BigEndian.PutUint32(b[1:], uint32(n))
		return b[:]
	}
}

func cborEncodeInt(v int64) []byte {
	if v >= 0 {
		return cborEncodeUint(0, uint64(v))
	}
	return cborEncodeUint(1, uint64(-1-v))
}

func cborEncodeBytes(b []byte) []byte {
	out := cborEncodeUint(2, uint64(len(b)))
	return append(out, b...)
}

func cborEncodeText(s string) []byte {
	out := cborEncodeUint(3, uint64(len(s)))
	return append(out, []byte(s)...)
}

func TestES256RegistrationAndAssertionRoundTrip(t *testing.T) {
	priv, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatalf("GenerateKey: %v", err)
	}
	xBytes := make([]byte, 32)
	yBytes := make([]byte, 32)
	priv.PublicKey.X.FillBytes(xBytes)
	priv.PublicKey.Y.FillBytes(yBytes)

	// Encode COSE EC2 P-256 public key map: {1: 2, 3: -7, -1: 1, -2: x, -3: y}
	var cose bytes.Buffer
	cose.Write(cborEncodeUint(5, 5))
	cose.Write(cborEncodeInt(1))
	cose.Write(cborEncodeInt(2))
	cose.Write(cborEncodeInt(3))
	cose.Write(cborEncodeInt(COSEAlgES256))
	cose.Write(cborEncodeInt(-1))
	cose.Write(cborEncodeInt(1))
	cose.Write(cborEncodeInt(-2))
	cose.Write(cborEncodeBytes(xBytes))
	cose.Write(cborEncodeInt(-3))
	cose.Write(cborEncodeBytes(yBytes))

	rpID := "qrybase.dev"
	rpHash := sha256.Sum256([]byte(rpID))
	credID := []byte("cred-test-0123456789abcdef")

	var authData bytes.Buffer
	authData.Write(rpHash[:])
	authData.WriteByte(flagUP | flagUV | flagAT)
	_ = binary.Write(&authData, binary.BigEndian, uint32(1))
	authData.Write(make([]byte, 16)) // AAGUID
	_ = binary.Write(&authData, binary.BigEndian, uint16(len(credID)))
	authData.Write(credID)
	authData.Write(cose.Bytes())

	// Encode attestationObject: {"fmt": "none", "authData": authData}
	var attObj bytes.Buffer
	attObj.Write(cborEncodeUint(5, 2))
	attObj.Write(cborEncodeText("fmt"))
	attObj.Write(cborEncodeText("none"))
	attObj.Write(cborEncodeText("authData"))
	attObj.Write(cborEncodeBytes(authData.Bytes()))

	challenge := "test-challenge-base64url-value"
	allowedOrigins := []string{"https://account.qrybase.dev", "https://api.qrybase.dev"}
	regClientData, _ := json.Marshal(map[string]any{
		"type":      "webauthn.create",
		"challenge": challenge,
		"origin":    "https://account.qrybase.dev",
	})

	parsed, err := VerifyRegistrationResponse(
		rpID, allowedOrigins, challenge,
		base64.RawURLEncoding.EncodeToString(regClientData),
		base64.RawURLEncoding.EncodeToString(attObj.Bytes()),
	)
	if err != nil {
		t.Fatalf("VerifyRegistrationResponse failed: %v", err)
	}
	if !bytes.Equal(parsed.CredentialID, credID) {
		t.Fatalf("credential ID mismatch")
	}
	if parsed.Algorithm != COSEAlgES256 || !parsed.UserVerified {
		t.Fatalf("unexpected parsed attestation: alg=%d uv=%v", parsed.Algorithm, parsed.UserVerified)
	}

	// Build WebAuthn assertion on sibling subdomain https://api.qrybase.dev sharing rpID=qrybase.dev!
	authChallenge := "login-challenge-value"
	assertClientData, _ := json.Marshal(map[string]any{
		"type":      "webauthn.get",
		"challenge": authChallenge,
		"origin":    "https://api.qrybase.dev",
	})
	var assertAuthData bytes.Buffer
	assertAuthData.Write(rpHash[:])
	assertAuthData.WriteByte(flagUP | flagUV)
	_ = binary.Write(&assertAuthData, binary.BigEndian, uint32(2))

	cdHash := sha256.Sum256(assertClientData)
	signed := append(append([]byte{}, assertAuthData.Bytes()...), cdHash[:]...)
	digest := sha256.Sum256(signed)
	sig, err := ecdsa.SignASN1(rand.Reader, priv, digest[:])
	if err != nil {
		t.Fatalf("SignASN1: %v", err)
	}

	count, uv, err := VerifyAssertionResponse(
		rpID, allowedOrigins, authChallenge,
		parsed.PublicKeySPKI, parsed.Algorithm,
		base64.RawURLEncoding.EncodeToString(assertClientData),
		base64.RawURLEncoding.EncodeToString(assertAuthData.Bytes()),
		base64.RawURLEncoding.EncodeToString(sig),
	)
	if err != nil {
		t.Fatalf("VerifyAssertionResponse failed: %v", err)
	}
	if count != 2 || !uv {
		t.Fatalf("expected signCount=2 uv=true, got count=%d uv=%v", count, uv)
	}

	// Verify disallowed origin is rejected.
	evilClientData, _ := json.Marshal(map[string]any{
		"type":      "webauthn.get",
		"challenge": authChallenge,
		"origin":    "https://evil.example.com",
	})
	if _, _, err := VerifyAssertionResponse(
		rpID, allowedOrigins, authChallenge,
		parsed.PublicKeySPKI, parsed.Algorithm,
		base64.RawURLEncoding.EncodeToString(evilClientData),
		base64.RawURLEncoding.EncodeToString(assertAuthData.Bytes()),
		base64.RawURLEncoding.EncodeToString(sig),
	); err == nil {
		t.Fatal("expected disallowed origin to be rejected")
	}
}
