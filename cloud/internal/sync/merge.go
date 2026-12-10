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
// (CLOUD_AND_SYNC_SPEC.md §3.2).
var forbiddenSecretSubstrings = []string{
	"password",
	"passwd",
	"passphrase",
	"private_key",
	"privatekey",
	"ssh_key",
	"sshkey",
	"secret",
	"access_token",
	"refresh_token",
	"auth_token",
	"api_key",
	"apikey",
	"token",
	"bearer",
	"signing_key",
	"recovery_key",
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

func isForbiddenSecretKey(key string) bool {
	norm := strings.ToLower(strings.ReplaceAll(strings.TrimSpace(key), "-", "_"))
	// Allow explicit non-secret envelope reference identifiers (`secret_envelope_id`).
	if norm == "secret_envelope_id" || norm == "has_password" || norm == "password_sync" || norm == "password_sync_enabled" {
		return false
	}
	for _, sub := range forbiddenSecretSubstrings {
		if strings.Contains(norm, sub) {
			return true
		}
	}
	return false
}
