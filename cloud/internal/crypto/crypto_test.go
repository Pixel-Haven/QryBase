package crypto_test

import (
	"crypto/ed25519"
	"crypto/rand"
	"testing"
	"time"

	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
)

func TestEdDSAAndDPoPRoundTrip(t *testing.T) {
	t.Parallel()

	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatalf("generate key: %v", err)
	}

	type sampleClaims struct {
		Sub string `json:"sub"`
	}
	tok, kid, err := qbcrypto.SignEdDSA(priv, "qrybase-entitlement+jwt", sampleClaims{Sub: "acct-1"})
	if err != nil {
		t.Fatalf("sign: %v", err)
	}
	if kid != qbcrypto.JWKThumbprint(pub) {
		t.Fatalf("kid mismatch: %s != %s", kid, qbcrypto.JWKThumbprint(pub))
	}

	var decoded sampleClaims
	hdr, err := qbcrypto.VerifyEdDSA(tok, pub, "qrybase-entitlement+jwt", &decoded)
	if err != nil {
		t.Fatalf("verify: %v", err)
	}
	if hdr.Kid != kid || decoded.Sub != "acct-1" {
		t.Fatalf("unexpected decoded claims: %+v %+v", hdr, decoded)
	}

	// Wrong typ must be rejected.
	if _, err := qbcrypto.VerifyEdDSA(tok, pub, "at+jwt", &decoded); err == nil {
		t.Fatal("expected typ mismatch error")
	}

	// DPoP sign & verify.
	now := time.Now().UTC()
	proof, err := qbcrypto.SignDPoP(priv, "POST", "https://qrybase.internal/v2/sync/scopes/personal/changes", "access-tok", "jti-123", now)
	if err != nil {
		t.Fatalf("sign DPoP: %v", err)
	}
	gotPub, claims, err := qbcrypto.VerifyDPoP(proof, "POST", "https://qrybase.internal/v2/sync/scopes/personal/changes", "access-tok", now)
	if err != nil {
		t.Fatalf("verify DPoP: %v", err)
	}
	if !gotPub.Equal(pub) || claims.Jti != "jti-123" {
		t.Fatalf("unexpected DPoP result")
	}
	if _, _, err := qbcrypto.VerifyDPoP(proof, "GET", "https://qrybase.internal/v2/sync/scopes/personal/changes", "access-tok", now); err == nil {
		t.Fatal("expected htm mismatch failure")
	}
	if _, _, err := qbcrypto.VerifyDPoP(proof, "POST", "https://qrybase.internal/v2/sync/scopes/personal/changes", "wrong-tok", now); err == nil {
		t.Fatal("expected ath mismatch failure")
	}
}

func TestPKCEArgon2AndBase62(t *testing.T) {
	t.Parallel()

	verifier := "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-._~"
	challenge := qbcrypto.SHA256Base64URL([]byte(verifier))
	if !qbcrypto.VerifyPKCES256(verifier, challenge) {
		t.Fatal("expected valid PKCE S256 verification")
	}
	if qbcrypto.VerifyPKCES256(verifier+"x", challenge) {
		t.Fatal("expected PKCE mismatch to fail")
	}

	hash, err := qbcrypto.HashPassword("s3cr3t-share-pass")
	if err != nil {
		t.Fatalf("hash password: %v", err)
	}
	if !qbcrypto.VerifyPassword("s3cr3t-share-pass", hash) {
		t.Fatal("expected valid password to verify")
	}
	if qbcrypto.VerifyPassword("wrong-pass", hash) {
		t.Fatal("expected wrong password to fail")
	}
	// Malformed Argon2id parameters must return false safely without panicking or OOMing.
	for _, bad := range []string{
		"$argon2id$v=19$m=32768,t=2,p=0$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
		"$argon2id$v=19$m=32768,t=0,p=2$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
		"$argon2id$v=19$m=999999999,t=2,p=2$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
		"$argon2id$v=19$m=32768,t=2,p=2$AA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
	} {
		if qbcrypto.VerifyPassword("any", bad) {
			t.Fatalf("expected malformed Argon2id hash to be rejected: %s", bad)
		}
	}

	token, err := qbcrypto.RandomBase62(43)
	if err != nil {
		t.Fatalf("random base62: %v", err)
	}
	if len(token) != 43 {
		t.Fatalf("expected 43-char base62 token, got %d", len(token))
	}
}
