package httpapi_test

import (
	"crypto/ed25519"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"net/http"
	"strings"
	"testing"
	"time"

	"github.com/google/uuid"

	"github.com/pixelhaven/qrybase/cloud/internal/api"
	"github.com/pixelhaven/qrybase/cloud/internal/config"
	qbcrypto "github.com/pixelhaven/qrybase/cloud/internal/crypto"
	"github.com/pixelhaven/qrybase/cloud/internal/orgs"
)

func TestOrganizationsNestedTeamsAndOrgSync(t *testing.T) {
	env := setupPostgresEnv(t, config.ProfileSelfhosted, 200)

	ownerTok, _ := env.signInPKCE("org-owner@pixelhaven.dev")
	memberTok, _ := env.signInPKCE("org-member@pixelhaven.dev")
	outsiderTok, _ := env.signInPKCE("org-outsider@pixelhaven.dev")

	// Register a DPoP key device for owner and member.
	registerKeyDev := func(bearer string, name string) func(method, path string) string {
		dskPub, dskPriv, err := ed25519.GenerateKey(rand.Reader)
		if err != nil {
			t.Fatalf("generate dsk: %v", err)
		}
		dekPub := make([]byte, 32)
		_, _ = rand.Read(dekPub)

		dskB64 := base64.RawURLEncoding.EncodeToString(dskPub)
		dekB64 := base64.RawURLEncoding.EncodeToString(dekPub)
		keyDevID := uuid.New()

		res := env.doJSON(http.MethodPost, "/v2/devices", bearer, nil, api.RegisterDeviceRequest{
			MachineIdHash: "hmac-org-test-" + uuid.NewString(),
			InstallId:     uuid.New(),
			Platform:      api.Macos,
			Name:          name,
			AppVersion:    "0.2.2",
			OsVersion:     "macOS 15",
			KeyDeviceId:   &keyDevID,
			DskPublicKey:  &dskB64,
			DekPublicKey:  &dekB64,
		})
		if res.Status != http.StatusCreated {
			t.Fatalf("register device failed: %d %s", res.Status, string(res.Body))
		}
		return func(method, path string) string {
			proof, err := qbcrypto.SignDPoP(dskPriv, method, env.ts.URL+path, bearer, uuid.NewString(), time.Now().UTC())
			if err != nil {
				t.Fatalf("sign dpop: %v", err)
			}
			return proof
		}
	}

	ownerDPoP := registerKeyDev(ownerTok.AccessToken, "Owner Mac")
	memberDPoP := registerKeyDev(memberTok.AccessToken, "Member Mac")

	// 1. Create Organization
	res := env.doJSON(http.MethodPost, "/v2/orgs", ownerTok.AccessToken, nil, orgs.CreateOrganizationRequest{
		Name: "PixelHaven Engineering",
		Slug: "pixelhaven-eng",
	})
	if res.Status != http.StatusCreated {
		t.Fatalf("POST /v2/orgs failed: %d %s", res.Status, string(res.Body))
	}
	var createdOrg orgs.Organization
	if err := json.Unmarshal(res.Body, &createdOrg); err != nil {
		t.Fatalf("decode org: %v", err)
	}
	if createdOrg.SyncScope != "org:"+createdOrg.OrganizationID.String() {
		t.Fatalf("unexpected org sync scope: %q", createdOrg.SyncScope)
	}

	// 2. Verify org:<uuid> appears in GET /v2/sync/scopes
	res = env.doJSON(http.MethodGet, "/v2/sync/scopes", ownerTok.AccessToken, nil, nil)
	if res.Status != http.StatusOK || !strings.Contains(string(res.Body), createdOrg.SyncScope) {
		t.Fatalf("expected org scope in /v2/sync/scopes, got %d %s", res.Status, string(res.Body))
	}

	// 3. Invite member as viewer, verify GET /v2/invitations lists it, and accept via POST /v2/invitations/org/{id}/accept
	res = env.doJSON(http.MethodPost, "/v2/orgs/"+createdOrg.OrganizationID.String()+"/invitations", ownerTok.AccessToken, nil, orgs.InviteOrgMemberRequest{
		Email: "org-member@pixelhaven.dev",
		Role:  "viewer",
	})
	if res.Status != http.StatusCreated {
		t.Fatalf("invite org member failed: %d %s", res.Status, string(res.Body))
	}
	var orgInv orgs.OrganizationInvitation
	_ = json.Unmarshal(res.Body, &orgInv)

	res = env.doJSON(http.MethodGet, "/v2/invitations", memberTok.AccessToken, nil, nil)
	if res.Status != http.StatusOK || !strings.Contains(string(res.Body), orgInv.InvitationID.String()) {
		t.Fatalf("expected incoming org invite, got %d %s", res.Status, string(res.Body))
	}

	res = env.doJSON(http.MethodPost, "/v2/invitations/org/"+orgInv.InvitationID.String()+"/accept", memberTok.AccessToken, nil, nil)
	if res.Status != http.StatusOK {
		t.Fatalf("accept org invite failed: %d %s", res.Status, string(res.Body))
	}

	// 4. Owner pushes encrypted connection + secret_envelope to org:<uuid>; viewer cannot push; viewer CAN pull!
	orgSyncPath := "/v2/sync/scopes/" + createdOrg.SyncScope + "/changes"
	connPatch := map[string]any{
		"name":   "Prod Analytics PG",
		"engine": "postgres",
		"host":   "pg.internal",
		"port":   5432,
	}
	envPatch := map[string]any{
		"suite":      "qb1",
		"kv":         1,
		"nonce":      "bm9uY2UxMjM0NTY=",
		"ciphertext": "Y2lwaGVydGV4dA==",
	}
	pushBody := api.SyncPushRequest{
		Epoch: 1,
		Changes: []api.SyncChangeInput{
			{Kind: "connection", RecordId: "conn-org-1", Op: api.Patch, BaseVersion: 0, Patch: &connPatch},
			{Kind: "secret_envelope", RecordId: "env:conn-org-1:password", Op: api.Patch, BaseVersion: 0, Patch: &envPatch},
		},
	}

	// Viewer must be forbidden from pushing to org scope.
	res = env.doJSON(http.MethodPost, orgSyncPath, memberTok.AccessToken, map[string]string{
		"DPoP":            memberDPoP(http.MethodPost, orgSyncPath),
		"Idempotency-Key": "org-viewer-push-001",
	}, pushBody)
	if res.Status != http.StatusForbidden {
		t.Fatalf("expected 403 for org viewer push, got %d %s", res.Status, string(res.Body))
	}

	// Owner push succeeds.
	res = env.doJSON(http.MethodPost, orgSyncPath, ownerTok.AccessToken, map[string]string{
		"DPoP":            ownerDPoP(http.MethodPost, orgSyncPath),
		"Idempotency-Key": "org-owner-push-001",
	}, pushBody)
	if res.Status != http.StatusOK {
		t.Fatalf("expected 200 for org owner push, got %d %s", res.Status, string(res.Body))
	}

	// Plaintext password key must be rejected even on org scope.
	badPatch := map[string]any{"name": "Oops", "password": "plaintext-password"}
	res = env.doJSON(http.MethodPost, orgSyncPath, ownerTok.AccessToken, map[string]string{
		"DPoP":            ownerDPoP(http.MethodPost, orgSyncPath),
		"Idempotency-Key": "org-owner-bad-secret-001",
	}, api.SyncPushRequest{
		Epoch:   1,
		Changes: []api.SyncChangeInput{{Kind: "connection", RecordId: "conn-bad", Op: api.Patch, BaseVersion: 0, Patch: &badPatch}},
	})
	if res.Status != http.StatusOK || !strings.Contains(string(res.Body), "secret_key") {
		t.Fatalf("expected secret_key rejection on org scope, got %d %s", res.Status, string(res.Body))
	}

	// Member (viewer) pulls org scope and receives the pushed connection.
	res = env.doJSON(http.MethodGet, orgSyncPath, memberTok.AccessToken, nil, nil)
	if res.Status != http.StatusOK || !strings.Contains(string(res.Body), "Prod Analytics PG") {
		t.Fatalf("expected org member pull to see pushed record, got %d %s", res.Status, string(res.Body))
	}

	// 5. Promote org member to editor -> member can now push to org scope!
	detRes := env.doJSON(http.MethodGet, "/v2/orgs/"+createdOrg.OrganizationID.String(), ownerTok.AccessToken, nil, nil)
	if detRes.Status != http.StatusOK {
		t.Fatalf("GET /v2/orgs/{id} failed: %d %s", detRes.Status, string(detRes.Body))
	}
	var det orgs.OrganizationDetail
	_ = json.Unmarshal(detRes.Body, &det)
	var memberRowID uuid.UUID
	for _, m := range det.Members {
		if m.Email == "org-member@pixelhaven.dev" {
			memberRowID = m.MemberID
		}
	}
	if memberRowID == uuid.Nil {
		t.Fatalf("expected invited member in org detail")
	}
	res = env.doJSON(http.MethodPatch, "/v2/orgs/"+createdOrg.OrganizationID.String()+"/members/"+memberRowID.String(), ownerTok.AccessToken, nil, orgs.UpdateOrgMemberRequest{
		Role: "editor",
	})
	if res.Status != http.StatusOK {
		t.Fatalf("promote org member failed: %d %s", res.Status, string(res.Body))
	}

	editorPatch := map[string]any{"name": "Staging ClickHouse", "engine": "clickhouse"}
	res = env.doJSON(http.MethodPost, orgSyncPath, memberTok.AccessToken, map[string]string{
		"DPoP":            memberDPoP(http.MethodPost, orgSyncPath),
		"Idempotency-Key": "org-editor-push-002",
	}, api.SyncPushRequest{
		Epoch:   1,
		Changes: []api.SyncChangeInput{{Kind: "connection", RecordId: "conn-org-2", Op: api.Patch, BaseVersion: 0, Patch: &editorPatch}},
	})
	if res.Status != http.StatusOK || !strings.Contains(string(res.Body), `"applied"`) {
		t.Fatalf("expected promoted org editor push to succeed, got %d %s", res.Status, string(res.Body))
	}

	// 6. Create nested Team inside Organization + invite member + accept team invite!
	res = env.doJSON(http.MethodPost, "/v2/orgs/"+createdOrg.OrganizationID.String()+"/teams", ownerTok.AccessToken, nil, orgs.CreateOrgTeamRequest{
		Name: "Billing Data Team",
		Slug: "billing-data-team",
	})
	if res.Status != http.StatusCreated {
		t.Fatalf("create org team failed: %d %s", res.Status, string(res.Body))
	}
	var orgTeam api.Team
	_ = json.Unmarshal(res.Body, &orgTeam)

	res = env.doJSON(http.MethodPost, "/v2/teams/"+orgTeam.TeamId.String()+"/invitations", ownerTok.AccessToken, nil, api.CreateTeamInvitationRequest{
		Email: "org-member@pixelhaven.dev",
		Role:  api.Editor,
	})
	if res.Status != http.StatusCreated {
		t.Fatalf("invite to org team failed: %d %s", res.Status, string(res.Body))
	}
	var teamInv api.TeamInvitation
	_ = json.Unmarshal(res.Body, &teamInv)

	res = env.doJSON(http.MethodPost, "/v2/invitations/team/"+teamInv.InvitationId.String()+"/accept", memberTok.AccessToken, nil, nil)
	if res.Status != http.StatusOK {
		t.Fatalf("accept team invite failed: %d %s", res.Status, string(res.Body))
	}

	// Outsider must receive 404 (zero cross-tenant existence oracle).
	outOrgRes := env.doJSON(http.MethodGet, "/v2/orgs/"+createdOrg.OrganizationID.String(), outsiderTok.AccessToken, nil, nil)
	if outOrgRes.Status != http.StatusNotFound {
		t.Fatalf("expected 404 for outsider GET /v2/orgs/{id}, got %d", outOrgRes.Status)
	}
	outSyncRes := env.doJSON(http.MethodGet, orgSyncPath, outsiderTok.AccessToken, nil, nil)
	if outSyncRes.Status != http.StatusNotFound {
		t.Fatalf("expected 404 for outsider GET org sync scope, got %d", outSyncRes.Status)
	}
}
