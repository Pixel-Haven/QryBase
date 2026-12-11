package sync

import (
	"maps"
	"strings"
)

// ApplyMergePatch applies an RFC 7396 JSON Merge Patch onto a copy of target.
func ApplyMergePatch(target, patch map[string]any) map[string]any {
	out := make(map[string]any, len(target))
	maps.Copy(out, target)
	for k, v := range patch {
		if v == nil {
			delete(out, k)
			continue
		}
		patchObj, patchIsObj := v.(map[string]any)
		if patchIsObj {
			if existing, ok := out[k]; ok {
				if existingObj, existingIsObj := existing.(map[string]any); existingIsObj {
					out[k] = ApplyMergePatch(existingObj, patchObj)
					continue
				}
			}
			out[k] = ApplyMergePatch(map[string]any{}, patchObj)
			continue
		}
		out[k] = v
	}
	return out
}

// forbiddenSecretSubstrings implements server-side defense-in-depth rejecting
// plaintext credential-like field names outside `secret_envelope` records
// (CLOUD_AND_SYNC_SPEC.md §3.2). Synchronized with Rust `qb-records::is_forbidden_secret_key`.
var forbiddenSecretSubstrings = []string{
	"password",
	"passwd",
	"passphrase",
	"privatekey",
	"sshkey",
	"secret",
	"token",
	"apikey",
	"accesskey",
	"bearer",
	"signingkey",
	"recoverykey",
	"credential",
}

// ContainsSecretKey recursively checks whether any JSON object key looks like a plaintext credential.
func ContainsSecretKey(val any) (string, bool) {
	switch v := val.(type) {
	case map[string]any:
		for k, child := range v {
			// Skip null deletions in merge patches so clients can clear mistaken fields.
			if child == nil {
				continue
			}
			if isForbiddenSecretKey(k) {
				return k, true
			}
			if bad, found := ContainsSecretKey(child); found {
				return bad, true
			}
		}
	case []any:
		for _, item := range v {
			if bad, found := ContainsSecretKey(item); found {
				return bad, true
			}
		}
	}
	return "", false
}

func normalizeSecretKey(key string) string {
	var b strings.Builder
	b.Grow(len(key))
	for _, r := range key {
		// Fold fullwidth ASCII letters/digits/symbols (U+FF01..U+FF5E) to ASCII.
		if r >= 0xFF01 && r <= 0xFF5E {
			r -= 0xFEE0
		}
		if r >= 'A' && r <= 'Z' {
			r += 'a' - 'A'
		}
		if (r >= 'a' && r <= 'z') || (r >= '0' && r <= '9') {
			b.WriteRune(r)
		}
	}
	return b.String()
}

func isForbiddenSecretKey(key string) bool {
	// Exact canonical non-secret metadata fields synchronized 1:1 with core/crates/qb-records/src/lib.rs.
	switch strings.ToLower(strings.TrimSpace(key)) {
	case "secret_envelope_id", "secret_kind", "has_password", "password_sync", "password_sync_enabled":
		return false
	}
	norm := normalizeSecretKey(key)
	for _, sub := range forbiddenSecretSubstrings {
		if strings.Contains(norm, sub) {
			return true
		}
	}
	return false
}
