package updates

import (
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/pixelhaven/qrybase/cloud/internal/config"
)

func TestLatestReturnsSignedUpdateAndDetectsNewerBuild(t *testing.T) {
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatalf("generate key: %v", err)
	}

	manifest := Manifest{
		Version:      "0.2.0",
		BuildNumber:  5,
		Commit:       "abc1234",
		BuiltAt:      "2026-12-14T10:00:00Z",
		ReleaseNotes: "AI Assistant + OTA Updates",
		Artifacts: []ManifestArtifact{
			{
				Filename:  "QryBase-0.2.0-macos-arm64.dmg",
				URL:       "downloads/QryBase-0.2.0-macos-arm64.dmg",
				Platform:  "macos",
				Arch:      "arm64",
				Kind:      "desktop",
				SizeBytes: 8500000,
				SizeHuman: "8.1 MB",
				SHA256:    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
			},
			{
				Filename:  "QryBase-0.2.0-macos-arm64.zip",
				URL:       "downloads/QryBase-0.2.0-macos-arm64.zip",
				Platform:  "macos",
				Arch:      "arm64",
				Kind:      "desktop",
				SizeBytes: 7600000,
				SizeHuman: "7.2 MB",
				SHA256:    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
			},
		},
	}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(manifest)
	}))
	defer srv.Close()

	svc := New(config.Config{
		Profile:           config.ProfileSaas,
		SigningPrivateKey: priv,
		UpdateManifestURL: srv.URL + "/downloads/manifest.json",
	})

	resp, err := svc.Latest(context.Background(), "macos", "arm64", "stable", "0.1.0", 1)
	if err != nil {
		t.Fatalf("Latest failed: %v", err)
	}
	if !resp.UpdateAvailable {
		t.Fatalf("expected update_available=true for 0.1.0 -> 0.2.0")
	}
	if resp.Artifact == nil || resp.Artifact.Filename != "QryBase-0.2.0-macos-arm64.zip" {
		t.Fatalf("expected macOS .zip OTA artifact, got %+v", resp.Artifact)
	}
	if resp.Artifact.DownloadURL != srv.URL+"/downloads/QryBase-0.2.0-macos-arm64.zip" {
		t.Fatalf("unexpected resolved download URL: %s", resp.Artifact.DownloadURL)
	}
	if resp.Signature == nil || resp.Signature.Alg != "Ed25519" {
		t.Fatalf("expected Ed25519 signature, got %+v", resp.Signature)
	}
	rawSig, err := base64.RawURLEncoding.DecodeString(resp.Signature.SigB64)
	if err != nil {
		t.Fatalf("decode signature: %v", err)
	}
	canonical := CanonicalSigningPayload(resp.LatestVersion, resp.BuildNumber, *resp.Artifact)
	if !ed25519.Verify(pub, []byte(canonical), rawSig) {
		t.Fatalf("Ed25519 signature failed verification")
	}

	// Same version + newer build number triggers update; same version + equal build does not.
	sameVerOlderBuild, err := svc.Latest(context.Background(), "macos", "arm64", "stable", "0.2.0", 4)
	if err != nil || !sameVerOlderBuild.UpdateAvailable {
		t.Fatalf("expected update_available=true for same version with build 4 < 5")
	}
	upToDate, err := svc.Latest(context.Background(), "macos", "arm64", "stable", "0.2.0", 5)
	if err != nil || upToDate.UpdateAvailable {
		t.Fatalf("expected update_available=false for 0.2.0 build 5")
	}
}

func TestSelfHostedWithoutFeedStaysAirGapped(t *testing.T) {
	svc := New(config.Config{Profile: config.ProfileSelfhosted})
	resp, err := svc.Latest(context.Background(), "macos", "arm64", "stable", "0.1.0", 1)
	if err != nil {
		t.Fatalf("expected clean response when selfhosted feed unset: %v", err)
	}
	if resp.UpdateAvailable || !resp.UpdatesDisabled {
		t.Fatalf("expected updates_disabled=true, got %+v", resp)
	}
}

func TestWindowsDesktopArchNormalizationMatchesX86_64AndAMD64(t *testing.T) {
	manifest := Manifest{
		Version:     "0.1.0",
		BuildNumber: 8,
		Commit:      "2d75704",
		BuiltAt:     "2026-12-15T10:00:00Z",
		Artifacts: []ManifestArtifact{
			{
				Filename:  "qrybase-cli-0.1.0-windows-x86_64.zip",
				URL:       "downloads/qrybase-cli-0.1.0-windows-x86_64.zip",
				Platform:  "windows",
				Arch:      "x86_64",
				Kind:      "cli",
				SizeBytes: 10558354,
				SizeHuman: "10.1 MB",
				SHA256:    "1111111111111111111111111111111111111111111111111111111111111111",
			},
			{
				Filename:  "QryBase-0.1.0-windows-x86_64.zip",
				URL:       "downloads/QryBase-0.1.0-windows-x86_64.zip",
				Platform:  "windows",
				Arch:      "x86_64",
				Kind:      "desktop",
				SizeBytes: 52000000,
				SizeHuman: "49.6 MB",
				SHA256:    "2222222222222222222222222222222222222222222222222222222222222222",
			},
		},
	}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(manifest)
	}))
	defer srv.Close()

	svc := New(config.Config{
		Profile:           config.ProfileSaas,
		UpdateManifestURL: srv.URL + "/downloads/manifest.json",
	})

	for _, qArch := range []string{"x86_64", "x64", "amd64"} {
		resp, err := svc.Latest(context.Background(), "windows", qArch, "stable", "0.1.0", 7)
		if err != nil {
			t.Fatalf("Latest(windows, %s) failed: %v", qArch, err)
		}
		if !resp.UpdateAvailable {
			t.Fatalf("expected update_available=true for arch=%s", qArch)
		}
		if resp.Artifact == nil || resp.Artifact.Filename != "QryBase-0.1.0-windows-x86_64.zip" {
			t.Fatalf("expected Windows desktop artifact for arch=%s, got %+v", qArch, resp.Artifact)
		}
	}
}
