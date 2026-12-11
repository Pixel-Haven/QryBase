// Package crypto provides standard Ed25519 JWS/JWKS, RFC 7638 thumbprints,
// DPoP proof verification, PKCE S256, Argon2id hashing, and secure tokens.
package crypto

import (
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"math/big"
	"net/url"
	"strconv"
	"strings"
	"time"

	"golang.org/x/crypto/argon2"
)

const base62Alphabet = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"

// ZeroBytes overwrites sensitive byte buffers in place.
func ZeroBytes(b []byte) {
	for i := range b {
		b[i] = 0
	}
}

// Ed25519PublicJWK represents an RFC 7517 OKP Ed25519 JWK.
type Ed25519PublicJWK struct {
	Kty string `json:"kty"`
	Crv string `json:"crv"`
	Use string `json:"use,omitempty"`
	Alg string `json:"alg,omitempty"`
	Kid string `json:"kid,omitempty"`
	X   string `json:"x"`
	D   string `json:"d,omitempty"`
}

// PublicJWK returns the RFC 7517 Ed25519 JWK with its RFC 7638 SHA-256 thumbprint kid.
func PublicJWK(pub ed25519.PublicKey) Ed25519PublicJWK {
	x := base64.RawURLEncoding.EncodeToString(pub)
	kid := JWKThumbprint(pub)
	return Ed25519PublicJWK{
		Kty: "OKP",
		Crv: "Ed25519",
		Use: "sig",
		Alg: "EdDSA",
		Kid: kid,
		X:   x,
	}
}

// JWKThumbprint computes the RFC 7638 SHA-256 thumbprint of an Ed25519 public key.
// Canonical JSON members in lexicographical order: {"crv":"Ed25519","kty":"OKP","x":"..."}.
func JWKThumbprint(pub ed25519.PublicKey) string {
	x := base64.RawURLEncoding.EncodeToString(pub)
	canonical := fmt.Sprintf(`{"crv":"Ed25519","kty":"OKP","x":"%s"}`, x)
	sum := sha256.Sum256([]byte(canonical))
	return base64.RawURLEncoding.EncodeToString(sum[:])
}

// JWSHeader is the protected header of a compact Ed25519 JWS.
type JWSHeader struct {
	Alg  string            `json:"alg"`
	Typ  string            `json:"typ"`
	Kid  string            `json:"kid,omitempty"`
	Jwk  *Ed25519PublicJWK `json:"jwk,omitempty"`
	Crit []string          `json:"crit,omitempty"`
}

func rejectCriticalHeader(hdrBytes []byte) error {
	var raw map[string]json.RawMessage
	if err := json.Unmarshal(hdrBytes, &raw); err != nil {
		return fmt.Errorf("parse JWS header object: %w", err)
	}
	if _, hasCrit := raw["crit"]; hasCrit {
		return errors.New("unsupported JWS critical header parameter 'crit'")
	}
	return nil
}

// SignEdDSA creates a compact JWS (`header.payload.signature`) signed with Ed25519.
func SignEdDSA(priv ed25519.PrivateKey, typ string, claims any) (string, string, error) {
	if len(priv) != ed25519.PrivateKeySize {
		return "", "", errors.New("invalid Ed25519 private key length")
	}
	pub, ok := priv.Public().(ed25519.PublicKey)
	if !ok || len(pub) != ed25519.PublicKeySize {
		return "", "", errors.New("invalid Ed25519 private key")
	}
	kid := JWKThumbprint(pub)
	hdr := JWSHeader{
		Alg: "EdDSA",
		Typ: typ,
		Kid: kid,
	}
	hdrBytes, err := json.Marshal(hdr)
	if err != nil {
		return "", "", fmt.Errorf("marshal JWS header: %w", err)
	}
	payloadBytes, err := json.Marshal(claims)
	if err != nil {
		return "", "", fmt.Errorf("marshal JWS claims: %w", err)
	}

	signingInput := base64.RawURLEncoding.EncodeToString(hdrBytes) + "." + base64.RawURLEncoding.EncodeToString(payloadBytes)
	sig := ed25519.Sign(priv, []byte(signingInput))
	token := signingInput + "." + base64.RawURLEncoding.EncodeToString(sig)
	return token, kid, nil
}

// VerifyEdDSA verifies an Ed25519 compact JWS, checks its typ header, and unmarshals payload into dst.
func VerifyEdDSA(token string, pub ed25519.PublicKey, expectedTyp string, dst any) (JWSHeader, error) {
	if len(pub) != ed25519.PublicKeySize {
		return JWSHeader{}, errors.New("invalid Ed25519 public key length")
	}
	parts := strings.Split(token, ".")
	if len(parts) != 3 {
		return JWSHeader{}, errors.New("malformed JWS compact serialization")
	}
	strict := base64.RawURLEncoding.Strict()
	hdrBytes, err := strict.DecodeString(parts[0])
	if err != nil {
		return JWSHeader{}, fmt.Errorf("decode JWS header: %w", err)
	}
	if err := rejectCriticalHeader(hdrBytes); err != nil {
		return JWSHeader{}, err
	}
	var hdr JWSHeader
	if err := json.Unmarshal(hdrBytes, &hdr); err != nil {
		return JWSHeader{}, fmt.Errorf("parse JWS header: %w", err)
	}
	if hdr.Alg != "EdDSA" {
		return JWSHeader{}, fmt.Errorf("unexpected JWS alg %q", hdr.Alg)
	}
	if expectedTyp != "" && hdr.Typ != expectedTyp {
		return JWSHeader{}, fmt.Errorf("unexpected JWS typ %q (want %q)", hdr.Typ, expectedTyp)
	}
	sig, err := strict.DecodeString(parts[2])
	if err != nil || len(sig) != ed25519.SignatureSize {
		return JWSHeader{}, errors.New("invalid JWS Ed25519 signature encoding")
	}
	signingInput := parts[0] + "." + parts[1]
	if !ed25519.Verify(pub, []byte(signingInput), sig) {
		return JWSHeader{}, errors.New("invalid JWS Ed25519 signature")
	}
	payloadBytes, err := strict.DecodeString(parts[1])
	if err != nil {
		return JWSHeader{}, fmt.Errorf("decode JWS payload: %w", err)
	}
	if dst != nil {
		if err := json.Unmarshal(payloadBytes, dst); err != nil {
			return JWSHeader{}, fmt.Errorf("parse JWS payload: %w", err)
		}
	}
	return hdr, nil
}

// DPoPClaims represents the RFC 9449 DPoP proof payload signed by a device's DSK.
type DPoPClaims struct {
	Jti string `json:"jti"`
	Htm string `json:"htm"`
	Htu string `json:"htu"`
	Iat int64  `json:"iat"`
	Ath string `json:"ath"`
}

// SignDPoP creates an Ed25519 DPoP proof JWT (used by tests and Go SDK clients).
func SignDPoP(dsk ed25519.PrivateKey, method, htu, accessToken, jti string, now time.Time) (string, error) {
	if len(dsk) != ed25519.PrivateKeySize {
		return "", errors.New("invalid DSK private key length")
	}
	pub, ok := dsk.Public().(ed25519.PublicKey)
	if !ok || len(pub) != ed25519.PublicKeySize {
		return "", errors.New("invalid DSK private key")
	}
	jwk := Ed25519PublicJWK{
		Kty: "OKP",
		Crv: "Ed25519",
		X:   base64.RawURLEncoding.EncodeToString(pub),
	}
	hdr := JWSHeader{
		Alg: "EdDSA",
		Typ: "dpop+jwt",
		Jwk: &jwk,
	}
	claims := DPoPClaims{
		Jti: jti,
		Htm: strings.ToUpper(method),
		Htu: htu,
		Iat: now.Unix(),
		Ath: SHA256Base64URL([]byte(accessToken)),
	}
	hdrBytes, err := json.Marshal(hdr)
	if err != nil {
		return "", err
	}
	payloadBytes, err := json.Marshal(claims)
	if err != nil {
		return "", err
	}
	signingInput := base64.RawURLEncoding.EncodeToString(hdrBytes) + "." + base64.RawURLEncoding.EncodeToString(payloadBytes)
	sig := ed25519.Sign(dsk, []byte(signingInput))
	return signingInput + "." + base64.RawURLEncoding.EncodeToString(sig), nil
}

func canonicalizeHTU(raw string) (string, error) {
	u, err := url.Parse(raw)
	if err != nil || u.Scheme == "" || u.Host == "" || u.RawQuery != "" || u.Fragment != "" || u.User != nil {
		return "", errors.New("invalid DPoP htu")
	}
	scheme := strings.ToLower(u.Scheme)
	host := strings.ToLower(u.Hostname())
	port := u.Port()
	if (scheme == "https" && port == "443") || (scheme == "http" && port == "80") {
		port = ""
	}
	if strings.Contains(host, ":") {
		host = "[" + host + "]"
	}
	authority := host
	if port != "" {
		authority += ":" + port
	}
	return scheme + "://" + authority + u.EscapedPath(), nil
}

// VerifyDPoP validates an Ed25519 DPoP proof header, signature, embedded JWK, htm, htu, ath, and freshness.
func VerifyDPoP(proof, expectedMethod, expectedHTU, accessToken string, now time.Time) (ed25519.PublicKey, DPoPClaims, error) {
	parts := strings.Split(proof, ".")
	if len(parts) != 3 {
		return nil, DPoPClaims{}, errors.New("malformed DPoP proof")
	}
	strict := base64.RawURLEncoding.Strict()
	hdrBytes, err := strict.DecodeString(parts[0])
	if err != nil {
		return nil, DPoPClaims{}, fmt.Errorf("decode DPoP header: %w", err)
	}
	if err := rejectCriticalHeader(hdrBytes); err != nil {
		return nil, DPoPClaims{}, err
	}
	var hdr JWSHeader
	if err := json.Unmarshal(hdrBytes, &hdr); err != nil {
		return nil, DPoPClaims{}, fmt.Errorf("parse DPoP header: %w", err)
	}
	if hdr.Typ != "dpop+jwt" || hdr.Alg != "EdDSA" || hdr.Jwk == nil {
		return nil, DPoPClaims{}, errors.New("DPoP header must specify typ=dpop+jwt, alg=EdDSA, and jwk")
	}
	if hdr.Jwk.D != "" {
		return nil, DPoPClaims{}, errors.New("DPoP jwk must not contain private key parameter 'd'")
	}
	if hdr.Jwk.Kty != "OKP" || hdr.Jwk.Crv != "Ed25519" {
		return nil, DPoPClaims{}, errors.New("DPoP jwk must be OKP Ed25519")
	}
	pubBytes, err := strict.DecodeString(hdr.Jwk.X)
	if err != nil || len(pubBytes) != ed25519.PublicKeySize {
		return nil, DPoPClaims{}, errors.New("invalid DPoP Ed25519 public key")
	}
	pub := ed25519.PublicKey(pubBytes)

	var claims DPoPClaims
	if _, err := VerifyEdDSA(proof, pub, "dpop+jwt", &claims); err != nil {
		return nil, DPoPClaims{}, err
	}
	if claims.Jti == "" || len(claims.Jti) > 128 {
		return nil, DPoPClaims{}, errors.New("DPoP jti must be 1..128 characters")
	}
	if !strings.EqualFold(claims.Htm, expectedMethod) {
		return nil, DPoPClaims{}, fmt.Errorf("DPoP htm mismatch: got %q, want %q", claims.Htm, expectedMethod)
	}
	gotHTU, err := canonicalizeHTU(claims.Htu)
	if err != nil {
		return nil, DPoPClaims{}, err
	}
	wantHTU, err := canonicalizeHTU(expectedHTU)
	if err != nil {
		return nil, DPoPClaims{}, err
	}
	if gotHTU != wantHTU {
		return nil, DPoPClaims{}, fmt.Errorf("DPoP htu mismatch: got %q, want %q", claims.Htu, expectedHTU)
	}
	expectedAth := SHA256Base64URL([]byte(accessToken))
	if subtle.ConstantTimeCompare([]byte(claims.Ath), []byte(expectedAth)) != 1 {
		return nil, DPoPClaims{}, errors.New("DPoP ath does not match access token")
	}
	delta := now.Unix() - claims.Iat
	if delta < -120 || delta > 120 {
		return nil, DPoPClaims{}, errors.New("DPoP iat outside allowed clock skew")
	}

	return pub, claims, nil
}

// VerifyPKCES256 verifies RFC 7636 verifier charset/length and BASE64URL(SHA256(verifier)) == challenge.
func VerifyPKCES256(verifier, challenge string) bool {
	if len(verifier) < 43 || len(verifier) > 128 {
		return false
	}
	for i := 0; i < len(verifier); i++ {
		c := verifier[i]
		isUnreserved := (c >= 'A' && c <= 'Z') ||
			(c >= 'a' && c <= 'z') ||
			(c >= '0' && c <= '9') ||
			c == '-' || c == '.' || c == '_' || c == '~'
		if !isUnreserved {
			return false
		}
	}
	computed := SHA256Base64URL([]byte(verifier))
	return subtle.ConstantTimeCompare([]byte(computed), []byte(challenge)) == 1
}

// SHA256Hex returns lowercase hex SHA-256 of data.
func SHA256Hex(data []byte) string {
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
}

// SHA256Base64URL returns unpadded base64url SHA-256 of data.
func SHA256Base64URL(data []byte) string {
	sum := sha256.Sum256(data)
	return base64.RawURLEncoding.EncodeToString(sum[:])
}

// RandomTokenBase64URL returns n random bytes encoded with unpadded base64url.
func RandomTokenBase64URL(n int) (string, error) {
	buf := make([]byte, n)
	defer ZeroBytes(buf)
	if _, err := rand.Read(buf); err != nil {
		return "", fmt.Errorf("generate random token: %w", err)
	}
	return base64.RawURLEncoding.EncodeToString(buf), nil
}

// RandomBase62 returns a cryptographically random base62 string of exact length n.
func RandomBase62(n int) (string, error) {
	maxIdx := big.NewInt(int64(len(base62Alphabet)))
	out := make([]byte, n)
	for i := range n {
		idx, err := rand.Int(rand.Reader, maxIdx)
		if err != nil {
			return "", fmt.Errorf("generate base62 token: %w", err)
		}
		out[i] = base62Alphabet[idx.Int64()]
	}
	return string(out), nil
}

// HashPassword hashes a user-supplied share password using Argon2id.
func HashPassword(password string) (string, error) {
	salt := make([]byte, 16)
	if _, err := rand.Read(salt); err != nil {
		return "", fmt.Errorf("generate password salt: %w", err)
	}
	const (
		timeCost  uint32 = 2
		memoryKiB uint32 = 32 * 1024
		threads   uint8  = 2
		keyLen    uint32 = 32
	)
	derived := argon2.IDKey([]byte(password), salt, timeCost, memoryKiB, threads, keyLen)
	defer ZeroBytes(derived)
	return fmt.Sprintf(
		"$argon2id$v=%d$m=%d,t=%d,p=%d$%s$%s",
		argon2.Version,
		memoryKiB,
		timeCost,
		threads,
		base64.RawStdEncoding.EncodeToString(salt),
		base64.RawStdEncoding.EncodeToString(derived),
	), nil
}

// VerifyPassword verifies a plaintext password against a strict Argon2id v=19 PHC hash string.
func VerifyPassword(password, encoded string) bool {
	parts := strings.Split(encoded, "$")
	if len(parts) != 6 || parts[0] != "" || parts[1] != "argon2id" || parts[2] != "v=19" {
		return false
	}
	kv := strings.Split(parts[3], ",")
	if len(kv) != 3 || !strings.HasPrefix(kv[0], "m=") || !strings.HasPrefix(kv[1], "t=") || !strings.HasPrefix(kv[2], "p=") {
		return false
	}
	m64, err1 := strconv.ParseUint(kv[0][2:], 10, 32)
	t64, err2 := strconv.ParseUint(kv[1][2:], 10, 32)
	p64, err3 := strconv.ParseUint(kv[2][2:], 10, 8)
	if err1 != nil || err2 != nil || err3 != nil {
		return false
	}
	memoryKiB := uint32(m64)
	timeCost := uint32(t64)
	threads := uint8(p64)
	if threads < 1 || threads > 16 || timeCost < 1 || timeCost > 32 || memoryKiB < 1024 || memoryKiB > 512*1024 {
		return false
	}
	salt, err := base64.RawStdEncoding.Strict().DecodeString(parts[4])
	if err != nil || len(salt) < 8 || len(salt) > 64 {
		return false
	}
	expected, err := base64.RawStdEncoding.Strict().DecodeString(parts[5])
	if err != nil || len(expected) == 0 || len(expected) > 128 {
		return false
	}
	keyLen := uint32(len(expected)) // #nosec G115 -- bounded to <= 128 above
	derived := argon2.IDKey([]byte(password), salt, timeCost, memoryKiB, threads, keyLen)
	defer ZeroBytes(derived)
	return subtle.ConstantTimeCompare(derived, expected) == 1
}
