(() => {
  const ALL_12_FEATURES = [
    "compare_sync",
    "data_rewind",
    "query_insights",
    "result_charts",
    "encrypted_export",
    "env_var_references",
    "linked_folders",
    "team_catalog",
    "icloud_sync",
    "service_sync",
    "team_library",
    "shared_links",
  ];

  const STORAGE_ACCESS = "qb_portal_access_token";
  const STORAGE_REFRESH = "qb_portal_refresh_token";
  const STORAGE_ORIGIN = "qb_portal_api_origin";
  const STORAGE_PKCE_VERIFIER = "qb_portal_pkce_verifier";
  const STORAGE_PKCE_STATE = "qb_portal_pkce_state";

  const originInput = document.getElementById("portal-origin");
  const healthPill = document.getElementById("server-health-pill");
  const profileBadge = document.getElementById("portal-profile-badge");
  const userPill = document.getElementById("portal-user-pill");
  const refreshBtn = document.getElementById("portal-refresh-btn");
  const signoutBtn = document.getElementById("portal-signout-btn");
  const signinCard = document.getElementById("portal-signin-card");
  const bannerEl = document.getElementById("portal-banner");

  let activeTeamId = null;
  let unlockedFeatures = new Set();

  function validateOrigin(raw) {
    const trimmed = (raw || "").trim().replace(/\/+$/, "");
    let u;
    try {
      u = new URL(trimmed);
    } catch {
      return null;
    }
    if ((u.pathname && u.pathname !== "/") || u.search || u.hash || u.username || u.password) {
      return null;
    }
    const host = u.hostname.toLowerCase();
    const isLoopback = host === "localhost" || host === "127.0.0.1" || host === "[::1]" || host === "::1";
    if (u.protocol !== "https:" && !(u.protocol === "http:" && isLoopback)) {
      return null;
    }
    return u.origin;
  }

  // Resolve initial API origin: validated ?origin= > saved sessionStorage > localhost dev default > api.qrybase.dev
  const urlParams = new URLSearchParams(window.location.search);
  const queryOrigin = validateOrigin(urlParams.get("origin"));
  const savedOrigin = validateOrigin(sessionStorage.getItem(STORAGE_ORIGIN));
  if (queryOrigin) {
    originInput.value = queryOrigin;
  } else if (savedOrigin) {
    originInput.value = savedOrigin;
  } else if (window.location.hostname === "account.qrybase.dev") {
    originInput.value = "https://api.qrybase.dev";
  } else if (window.location.hostname === "127.0.0.1" || window.location.hostname === "localhost") {
    originInput.value = "http://127.0.0.1:8080";
  } else {
    originInput.value = "https://api.qrybase.dev";
  }

  function getOrigin() {
    const valid = validateOrigin(originInput.value);
    if (!valid) {
      throw new Error("Server origin must be https://host[:port] (or loopback http://) with no path.");
    }
    return valid;
  }

  function getAccessToken() {
    return sessionStorage.getItem(STORAGE_ACCESS) || "";
  }

  function getRefreshToken() {
    return sessionStorage.getItem(STORAGE_REFRESH) || "";
  }

  function showBanner(msg, kind = "info") {
    bannerEl.style.display = "block";
    bannerEl.textContent = msg;
    bannerEl.className = kind === "error"
      ? "alert-banner alert-error"
      : (kind === "ok" ? "alert-banner alert-ok" : "alert-banner");
  }

  function clearBanner() {
    bannerEl.style.display = "none";
  }

  async function apiFetch(path, options = {}) {
    const origin = getOrigin();
    const headers = Object.assign({}, options.headers || {});
    const token = getAccessToken();
    if (token && !headers["Authorization"] && !options.noAuth) {
      headers["Authorization"] = `Bearer ${token}`;
    }
    const resp = await fetch(`${origin}${path}`, Object.assign({}, options, { headers }));
    const raw = await resp.text();
    let data = null;
    if (raw) {
      try { data = JSON.parse(raw); } catch { data = { detail: raw }; }
    }
    if (!resp.ok) {
      const msg = (data && (data.detail || data.title || data.code)) || `HTTP ${resp.status}`;
      const err = new Error(`${resp.status}: ${msg}`);
      err.status = resp.status;
      err.data = data;
      throw err;
    }
    return { resp, data };
  }

  // ================= Navigation Tabs =================
  function activatePane(name) {
    document.querySelectorAll(".portal-nav-btn").forEach((b) => {
      b.classList.toggle("active", b.dataset.pane === name);
    });
    document.querySelectorAll(".portal-pane").forEach((p) => {
      p.classList.toggle("active", p.id === `pane-${name}`);
    });
  }

  document.querySelectorAll(".portal-nav-btn").forEach((btn) => {
    btn.addEventListener("click", () => activatePane(btn.dataset.pane));
  });

  // ================= Server Health & Discovery =================
  async function checkServer() {
    let origin;
    try {
      origin = getOrigin();
    } catch (err) {
      healthPill.className = "badge badge-danger mono";
      healthPill.textContent = "Invalid Origin";
      showBanner(err.message, "error");
      return false;
    }
    const prevOrigin = sessionStorage.getItem(STORAGE_ORIGIN);
    if (prevOrigin && prevOrigin !== origin) {
      // Zero-trust isolation: never reuse tokens issued by a different server origin.
      sessionStorage.removeItem(STORAGE_ACCESS);
      sessionStorage.removeItem(STORAGE_REFRESH);
      sessionStorage.removeItem(STORAGE_PKCE_VERIFIER);
      sessionStorage.removeItem(STORAGE_PKCE_STATE);
      clearAuthenticatedDOM();
      updateAuthChrome(null);
    }
    sessionStorage.setItem(STORAGE_ORIGIN, origin);
    healthPill.className = "badge badge-neutral mono";
    healthPill.textContent = "Checking…";
    try {
      const [hz, rz, oidc, jwks, pricing] = await Promise.all([
        apiFetch("/healthz", { noAuth: true }),
        apiFetch("/readyz", { noAuth: true }),
        apiFetch("/.well-known/openid-configuration", { noAuth: true }),
        apiFetch("/v2/entitlement-keys", { noAuth: true }),
        apiFetch("/v2/pricing", { noAuth: true }),
      ]);
      const prof = (hz.data && hz.data.profile) || "unknown";
      const ver = (hz.data && hz.data.version) || "0.1.0";
      healthPill.className = "badge mono";
      healthPill.textContent = `Ready · ${rz.data.database || "pg18"} · v${ver}`;
      profileBadge.className = prof === "selfhosted" ? "badge mono" : "badge badge-warn mono";
      profileBadge.textContent = `PROFILE=${prof}`;

      document.getElementById("discovery-json").textContent = JSON.stringify(oidc.data, null, 2);

      const keys = (jwks.data && jwks.data.keys) || [];
      document.getElementById("ov-jwks-count").textContent = `${keys.length} Ed25519 key(s)`;
      document.getElementById("ov-jwks-kid").textContent = keys[0] ? `kid: ${keys[0].kid}` : "No signing keys";

      renderPricing(pricing.data);
      return true;
    } catch (err) {
      healthPill.className = "badge badge-danger mono";
      healthPill.textContent = "Unreachable";
      profileBadge.className = "badge badge-danger mono";
      profileBadge.textContent = "Offline";
      showBanner(`Could not reach ${origin}: ${err.message}`, "error");
      return false;
    }
  }

  function renderPricing(catalog) {
    const grid = document.getElementById("pricing-plans-grid");
    const pill = document.getElementById("pricing-profile-pill");
    if (!catalog) return;
    pill.textContent = `PROFILE=${catalog.profile}`;
    grid.innerHTML = "";
    const plans = catalog.plans || [];
    if (plans.length === 0) {
      const div = document.createElement("div");
      div.className = "card";
      div.innerHTML = `<h3>Self-Hosted Air-Gapped Mode</h3><p>Commercial billing is unmounted in <code>PROFILE=selfhosted</code>. Unlimited devices and all 12 feature codes are unlocked via your server's Ed25519 JWKS.</p>`;
      grid.appendChild(div);
      return;
    }
    for (const plan of plans) {
      const card = document.createElement("div");
      card.className = "card";
      const h3 = document.createElement("h3");
      h3.textContent = plan.name;
      const p = document.createElement("p");
      p.className = "mono";
      p.style.fontSize = "12px";
      p.textContent = `ID: ${plan.id} · Max devices: ${plan.max_devices == null ? "Unlimited" : plan.max_devices}`;
      const list = document.createElement("ul");
      list.className = "check-list";
      for (const f of plan.features || []) {
        const li = document.createElement("li");
        li.className = "mono";
        li.textContent = f;
        list.appendChild(li);
      }
      card.append(h3, p, list);
      grid.appendChild(card);
    }
  }

  // ================= OAuth2 PKCE (S256) Browser Flow =================
  function randomBase64Url(byteLen) {
    const bytes = new Uint8Array(byteLen);
    crypto.getRandomValues(bytes);
    let bin = "";
    bytes.forEach((b) => { bin += String.fromCharCode(b); });
    return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }

  async function sha256Base64Url(input) {
    const encoded = new TextEncoder().encode(input);
    const digest = await crypto.subtle.digest("SHA-256", encoded);
    let bin = "";
    new Uint8Array(digest).forEach((b) => { bin += String.fromCharCode(b); });
    return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }

  function portalRedirectURI() {
    return `${window.location.origin}${window.location.pathname}`;
  }

  async function startPKCESignIn(email) {
    let origin;
    try {
      origin = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }
    const prevOrigin = sessionStorage.getItem(STORAGE_ORIGIN);
    if (prevOrigin && prevOrigin !== origin) {
      sessionStorage.removeItem(STORAGE_ACCESS);
      sessionStorage.removeItem(STORAGE_REFRESH);
      sessionStorage.removeItem(STORAGE_PKCE_VERIFIER);
      sessionStorage.removeItem(STORAGE_PKCE_STATE);
      clearAuthenticatedDOM();
      updateAuthChrome(null);
    }
    sessionStorage.setItem(STORAGE_ORIGIN, origin);
    const verifier = randomBase64Url(48);
    const state = randomBase64Url(18);
    const challenge = await sha256Base64Url(verifier);
    sessionStorage.setItem(STORAGE_PKCE_VERIFIER, verifier);
    sessionStorage.setItem(STORAGE_PKCE_STATE, state);

    const qs = new URLSearchParams({
      response_type: "code",
      client_id: "qrybase-portal",
      redirect_uri: portalRedirectURI(),
      scope: "openid email offline_access app",
      state,
      code_challenge: challenge,
      code_challenge_method: "S256",
      login_hint: email,
    });
    window.location.assign(`${origin}/oauth/authorize?${qs.toString()}`);
  }

  async function handleOAuthCallbackIfPresent() {
    const code = urlParams.get("code");
    const state = urlParams.get("state");
    const iss = urlParams.get("iss");
    if (!code) return;

    // Clean OAuth params from browser address bar immediately before any fallible check
    window.history.replaceState({}, document.title, portalRedirectURI());

    const expectedState = sessionStorage.getItem(STORAGE_PKCE_STATE);
    const verifier = sessionStorage.getItem(STORAGE_PKCE_VERIFIER);
    sessionStorage.removeItem(STORAGE_PKCE_VERIFIER);
    sessionStorage.removeItem(STORAGE_PKCE_STATE);

    let expectedIss;
    try {
      expectedIss = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }

    if (!expectedState || state !== expectedState) {
      showBanner("OAuth state mismatch — sign-in aborted for CSRF safety.", "error");
      return;
    }
    if (!iss || iss.replace(/\/+$/, "") !== expectedIss) {
      showBanner(`RFC 9207 issuer mismatch: expected ${expectedIss}, got ${iss || "(missing)"}.`, "error");
      return;
    }
    if (!verifier) {
      showBanner("Missing PKCE verifier in sessionStorage; please retry sign-in.", "error");
      return;
    }

    try {
      const form = new URLSearchParams({
        grant_type: "authorization_code",
        client_id: "qrybase-portal",
        code,
        redirect_uri: portalRedirectURI(),
        code_verifier: verifier,
      });
      const { data } = await apiFetch("/oauth/token", {
        method: "POST",
        noAuth: true,
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: form.toString(),
      });
      sessionStorage.setItem(STORAGE_ACCESS, data.access_token);
      if (data.refresh_token) sessionStorage.setItem(STORAGE_REFRESH, data.refresh_token);
      showBanner("Authenticated via OAuth 2.0 PKCE (S256) + RFC 9207.", "ok");
    } catch (err) {
      showBanner(`Token exchange failed: ${err.message}`, "error");
    }
  }

  async function rotateRefreshToken() {
    const rt = getRefreshToken();
    if (!rt) {
      showBanner("No refresh token available in current session.", "error");
      return;
    }
    try {
      const form = new URLSearchParams({
        grant_type: "refresh_token",
        client_id: "qrybase-portal",
        refresh_token: rt,
      });
      const { data } = await apiFetch("/oauth/token", {
        method: "POST",
        noAuth: true,
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: form.toString(),
      });
      sessionStorage.setItem(STORAGE_ACCESS, data.access_token);
      if (data.refresh_token) sessionStorage.setItem(STORAGE_REFRESH, data.refresh_token);
      showBanner("Rotated refresh token cleanly (single-use family preserved).", "ok");
      await loadAllAuthenticatedData();
    } catch (err) {
      showBanner(`Refresh rotation failed: ${err.message}`, "error");
    }
  }

  function clearAuthenticatedDOM() {
    activeTeamId = null;
    unlockedFeatures = new Set();
    document.getElementById("ov-email").textContent = "Not signed in";
    document.getElementById("ov-account-id").textContent = "Sign in via PKCE above to load profile.";
    document.getElementById("ov-profile").textContent = "—";
    document.getElementById("ov-policies").textContent = "Password sync · History sync · Shares";
    document.getElementById("nav-device-count").textContent = "0";
    document.getElementById("devices-count-label").textContent = "0";
    document.getElementById("nav-scope-count").textContent = "0";
    document.getElementById("nav-team-count").textContent = "0";
    document.getElementById("nav-share-count").textContent = "0";
    document.getElementById("devices-tbody").innerHTML = `<tr><td colspan="6" class="null">Sign in to view registered devices.</td></tr>`;
    document.getElementById("entitlement-inspector").style.display = "none";
    document.getElementById("ent-jwt-json").textContent = "";
    document.getElementById("sync-tbody").innerHTML = `<tr><td colspan="6" class="null">Sign in to inspect sync scopes.</td></tr>`;
    document.getElementById("sync-etag-badge").textContent = "ETag: —";
    document.getElementById("teams-tbody").innerHTML = `<tr><td colspan="6" class="null">Sign in to view or create teams.</td></tr>`;
    document.getElementById("team-detail-panel").style.display = "none";
    document.getElementById("shares-tbody").innerHTML = `<tr><td colspan="6" class="null">Sign in to manage share links.</td></tr>`;
    document.getElementById("created-share-callout").style.display = "none";
    document.getElementById("created-share-token").textContent = "";
    renderFeatureGrid();
    activatePane("overview");
  }

  async function signOut() {
    const rt = getRefreshToken();
    if (rt) {
      try {
        await apiFetch("/oauth/revoke", {
          method: "POST",
          noAuth: true,
          headers: { "Content-Type": "application/x-www-form-urlencoded" },
          body: new URLSearchParams({ token: rt }).toString(),
        });
      } catch {
        // Proceed with local cleanup even if revoke fails
      }
    }
    sessionStorage.removeItem(STORAGE_ACCESS);
    sessionStorage.removeItem(STORAGE_REFRESH);
    clearAuthenticatedDOM();
    updateAuthChrome(null);
    showBanner("Signed out and revoked refresh token family.", "ok");
  }

  function updateAuthChrome(profile) {
    const signedIn = Boolean(profile);
    signinCard.style.display = signedIn ? "none" : "block";
    userPill.style.display = signedIn ? "inline-flex" : "none";
    refreshBtn.style.display = signedIn && getRefreshToken() ? "inline-flex" : "none";
    signoutBtn.style.display = signedIn ? "inline-flex" : "none";
    if (signedIn) {
      userPill.textContent = profile.email;
    }
  }

  // ================= Load Live Authenticated Portal Data =================
  async function loadAllAuthenticatedData(allowSilentRefresh = true) {
    if (!getAccessToken()) {
      clearAuthenticatedDOM();
      updateAuthChrome(null);
      return;
    }
    try {
      const [meRes, devRes, syncRes, teamsRes, sharesRes, limRes] = await Promise.all([
        apiFetch("/v2/me"),
        apiFetch("/v2/devices"),
        apiFetch("/v2/sync/scopes"),
        apiFetch("/v2/teams"),
        apiFetch("/v2/shares"),
        apiFetch("/v2/share-limits"),
      ]);

      renderOverview(meRes.data);
      renderDevices(devRes.data.devices || []);
      renderSyncScopes(syncRes.data, syncRes.resp.headers.get("ETag") || "—");
      renderTeams(teamsRes.data.teams || []);
      renderShares(sharesRes.data.shares || [], limRes.data);
      updateAuthChrome(meRes.data);
    } catch (err) {
      if (err.status === 401) {
        if (allowSilentRefresh && getRefreshToken()) {
          const rt = getRefreshToken();
          try {
            const form = new URLSearchParams({
              grant_type: "refresh_token",
              client_id: "qrybase-portal",
              refresh_token: rt,
            });
            const { data } = await apiFetch("/oauth/token", {
              method: "POST",
              noAuth: true,
              headers: { "Content-Type": "application/x-www-form-urlencoded" },
              body: form.toString(),
            });
            sessionStorage.setItem(STORAGE_ACCESS, data.access_token);
            if (data.refresh_token) sessionStorage.setItem(STORAGE_REFRESH, data.refresh_token);
            await loadAllAuthenticatedData(false);
            return;
          } catch {
            // Fall through to full sign-out state cleanup below.
          }
        }
        sessionStorage.removeItem(STORAGE_ACCESS);
        sessionStorage.removeItem(STORAGE_REFRESH);
        clearAuthenticatedDOM();
        updateAuthChrome(null);
        showBanner("Session expired — please sign in again.", "error");
      } else {
        showBanner(`Failed to load portal data: ${err.message}`, "error");
      }
    }
  }

  function renderOverview(me) {
    document.getElementById("ov-email").textContent = me.display_name
      ? `${me.display_name} (${me.email})`
      : me.email;
    document.getElementById("ov-account-id").textContent = `account_id: ${me.account_id}`;
    const caps = me.capabilities || {};
    document.getElementById("ov-profile").textContent = `PROFILE=${caps.profile || "selfhosted"}`;
    const maxDev = caps.max_devices == null ? "Unlimited devices" : `Max ${caps.max_devices} devices`;
    document.getElementById("ov-policies").textContent =
      `${maxDev} · Password Sync: ${caps.password_sync ? "ON" : "OFF"} · Shares: ${caps.shares_enabled ? "ON" : "OFF"}`;

    if (caps.profile === "selfhosted") {
      unlockedFeatures = new Set(ALL_12_FEATURES);
    }
    renderFeatureGrid();
  }

  function renderFeatureGrid() {
    const container = document.getElementById("ov-features");
    container.innerHTML = "";
    for (const code of ALL_12_FEATURES) {
      const active = unlockedFeatures.has(code);
      const chip = document.createElement("div");
      chip.className = "feature-chip mono";
      const nameSpan = document.createElement("span");
      nameSpan.textContent = code;
      const badge = document.createElement("span");
      badge.className = active ? "badge" : "badge badge-neutral";
      badge.textContent = active ? "UNLOCKED" : "SIGN IN";
      chip.append(nameSpan, badge);
      container.appendChild(chip);
    }
  }

  function renderDevices(devices) {
    document.getElementById("nav-device-count").textContent = String(devices.length);
    document.getElementById("devices-count-label").textContent = String(devices.length);
    const tbody = document.getElementById("devices-tbody");
    tbody.innerHTML = "";
    if (devices.length === 0) {
      tbody.innerHTML = `<tr><td colspan="6" class="null">No devices registered yet. Register one above to inspect its Ed25519 Entitlement JWT.</td></tr>`;
      return;
    }
    for (const d of devices) {
      const tr = document.createElement("tr");
      const cells = [
        { text: d.name },
        { text: d.platform },
        { text: `${d.os_version} · v${d.app_version}` },
        { text: d.device_id.slice(0, 13) + "…", title: d.device_id },
        { text: d.last_seen_at ? new Date(d.last_seen_at).toISOString().slice(0, 19) + "Z" : "—" },
      ];
      for (const c of cells) {
        const td = document.createElement("td");
        td.textContent = c.text;
        if (c.title) td.title = c.title;
        tr.appendChild(td);
      }
      const actTd = document.createElement("td");
      actTd.style.display = "flex";
      actTd.style.gap = "6px";

      const entBtn = document.createElement("button");
      entBtn.className = "btn btn-sm";
      entBtn.type = "button";
      entBtn.textContent = "Issue JWT";
      entBtn.addEventListener("click", () => inspectDeviceEntitlement(d.device_id));

      const revBtn = document.createElement("button");
      revBtn.className = "btn btn-sm btn-danger";
      revBtn.type = "button";
      revBtn.textContent = "Revoke";
      revBtn.addEventListener("click", () => revokeDevice(d.device_id));

      actTd.append(entBtn, revBtn);
      tr.appendChild(actTd);
      tbody.appendChild(tr);
    }
  }

  async function inspectDeviceEntitlement(deviceId) {
    try {
      const { data } = await apiFetch(`/v2/devices/${encodeURIComponent(deviceId)}/entitlement`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ offline_requested: false }),
      });
      unlockedFeatures = new Set(data.features || []);
      renderFeatureGrid();

      const parts = (data.token || "").split(".");
      let decoded = {};
      if (parts.length === 3) {
        const b64 = parts[1].replace(/-/g, "+").replace(/_/g, "/");
        const padded = b64.padEnd(Math.ceil(b64.length / 4) * 4, "=");
        const bin = atob(padded);
        const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
        decoded = JSON.parse(new TextDecoder().decode(bytes));
      }
      document.getElementById("entitlement-inspector").style.display = "block";
      document.getElementById("ent-kid-badge").textContent = `kid: ${data.kid}`;
      document.getElementById("ent-jwt-json").textContent = JSON.stringify({
        issued_at: data.issued_at,
        expires_at: data.expires_at,
        features_count: (data.features || []).length,
        jwt_claims: decoded,
      }, null, 2);
      showBanner(`Issued Ed25519 entitlement JWT (${(data.features || []).length} features unlocked).`, "ok");
    } catch (err) {
      showBanner(`Entitlement issuance failed: ${err.message}`, "error");
    }
  }

  async function revokeDevice(deviceId) {
    try {
      await apiFetch(`/v2/devices/${encodeURIComponent(deviceId)}`, { method: "DELETE" });
      showBanner(`Revoked device ${deviceId}.`, "ok");
      await loadAllAuthenticatedData();
    } catch (err) {
      showBanner(`Revoke device failed: ${err.message}`, "error");
    }
  }

  function renderSyncScopes(syncResp, etag) {
    const scopes = syncResp.scopes || [];
    document.getElementById("nav-scope-count").textContent = String(scopes.length);
    document.getElementById("sync-etag-badge").textContent = `ETag: ${etag}`;
    const lim = syncResp.limits || {};
    document.getElementById("sync-limits-line").textContent =
      `Limits: ${lim.max_changes_per_push || 500} changes/push · ${Math.round((lim.max_record_bytes || 262144) / 1024)} KiB/record · Poll ${syncResp.poll_interval_seconds || 60}s`;
    const tbody = document.getElementById("sync-tbody");
    tbody.innerHTML = "";
    for (const sc of scopes) {
      const tr = document.createElement("tr");
      [sc.scope, sc.scope_type, sc.role, String(sc.epoch), String(sc.horizon), sc.stopped ? "STOPPED" : "ACTIVE"].forEach((val, idx) => {
        const td = document.createElement("td");
        td.textContent = val;
        if (idx === 5) td.style.color = sc.stopped ? "var(--qb-prod-accent)" : "var(--qb-emerald)";
        tr.appendChild(td);
      });
      tbody.appendChild(tr);
    }
  }

  function renderTeams(teams) {
    document.getElementById("nav-team-count").textContent = String(teams.length);
    const tbody = document.getElementById("teams-tbody");
    tbody.innerHTML = "";
    if (teams.length === 0) {
      tbody.innerHTML = `<tr><td colspan="6" class="null">No teams yet. Create one above to enable shared E2EE Team Libraries.</td></tr>`;
      return;
    }
    for (const tm of teams) {
      const tr = document.createElement("tr");
      [
        tm.name,
        tm.slug,
        tm.password_sync_enabled ? "Enabled" : "Disabled",
        tm.seat_limit == null ? "Unlimited" : String(tm.seat_limit),
        tm.team_id,
      ].forEach((val) => {
        const td = document.createElement("td");
        td.textContent = val;
        tr.appendChild(td);
      });
      const act = document.createElement("td");
      const openBtn = document.createElement("button");
      openBtn.className = "btn btn-sm";
      openBtn.type = "button";
      openBtn.textContent = "Manage";
      openBtn.addEventListener("click", () => loadTeamDetail(tm.team_id));
      act.appendChild(openBtn);
      tr.appendChild(act);
      tbody.appendChild(tr);
    }
  }

  async function loadTeamDetail(teamId) {
    activeTeamId = teamId;
    try {
      const detRes = await apiFetch(`/v2/teams/${encodeURIComponent(teamId)}`);
      let invs = [];
      let invForbidden = false;
      try {
        const invRes = await apiFetch(`/v2/teams/${encodeURIComponent(teamId)}/invitations`);
        invs = invRes.data.invitations || [];
      } catch (invErr) {
        if (invErr.status === 403) {
          invForbidden = true;
        } else {
          throw invErr;
        }
      }
      const det = detRes.data;
      document.getElementById("team-detail-panel").style.display = "block";
      document.getElementById("team-detail-title").textContent = `${det.team.name} (${det.team.slug})`;
      const seatLimitLabel = det.seats.unlimited || det.seats.seat_limit == null ? "Unlimited" : String(det.seats.seat_limit);
      document.getElementById("team-seats-line").textContent =
        `Seats used: ${det.seats.seats_used} · Available: ${det.seats.seats_available == null ? "∞" : det.seats.seats_available} · Limit: ${seatLimitLabel}`;

      const mBody = document.getElementById("team-members-tbody");
      mBody.innerHTML = "";
      for (const m of det.members || []) {
        const tr = document.createElement("tr");
        const tdE = document.createElement("td"); tdE.textContent = m.email;
        const tdR = document.createElement("td"); tdR.textContent = m.role;
        tr.append(tdE, tdR);
        mBody.appendChild(tr);
      }

      const iBody = document.getElementById("team-invites-tbody");
      iBody.innerHTML = "";
      if (invForbidden) {
        iBody.innerHTML = `<tr><td colspan="4" class="null">Owner or Admin role required to manage invitations.</td></tr>`;
      } else if (invs.length === 0) {
        iBody.innerHTML = `<tr><td colspan="4" class="null">No invitations.</td></tr>`;
      } else {
        for (const inv of invs) {
          const invStatus = inv.accepted_at
            ? "ACCEPTED"
            : (new Date(inv.expires_at) < new Date() ? "EXPIRED" : "PENDING");
          const tr = document.createElement("tr");
          [inv.email, inv.role, invStatus].forEach((v) => {
            const td = document.createElement("td"); td.textContent = v; tr.appendChild(td);
          });
          const actTd = document.createElement("td");
          if (invStatus === "PENDING") {
            const btn = document.createElement("button");
            btn.className = "btn btn-sm btn-danger";
            btn.type = "button";
            btn.textContent = "Revoke";
            btn.addEventListener("click", async () => {
              try {
                await apiFetch(`/v2/teams/${encodeURIComponent(teamId)}/invitations/${encodeURIComponent(inv.invitation_id)}`, { method: "DELETE" });
                showBanner(`Revoked invitation for ${inv.email}.`, "ok");
                await loadTeamDetail(teamId);
              } catch (err) {
                showBanner(`Revoke invitation failed: ${err.message}`, "error");
              }
            });
            actTd.appendChild(btn);
          } else {
            actTd.textContent = "—";
          }
          tr.appendChild(actTd);
          iBody.appendChild(tr);
        }
      }
    } catch (err) {
      showBanner(`Failed to load team details: ${err.message}`, "error");
    }
  }

  function renderShares(shares, limits) {
    document.getElementById("nav-share-count").textContent = String(shares.length);
    if (limits) {
      document.getElementById("share-limits-badge").textContent =
        `Active: ${limits.active_links} / ${limits.max_links == null ? "∞" : limits.max_links} · Max ${Math.round((limits.max_snapshot_bytes || 8388608) / 1048576)} MiB`;
    }
    const tbody = document.getElementById("shares-tbody");
    tbody.innerHTML = "";
    if (shares.length === 0) {
      tbody.innerHTML = `<tr><td colspan="6" class="null">No share snapshots created yet.</td></tr>`;
      return;
    }
    for (const s of shares) {
      const tr = document.createElement("tr");
      const status = s.revoked_at ? "REVOKED" : (s.expires_at && new Date(s.expires_at) < new Date() ? "EXPIRED" : "ACTIVE");
      [
        s.title,
        s.password_protected ? "Password" : "Public",
        s.allow_download ? "Yes" : "No",
        new Date(s.created_at).toISOString().slice(0, 19) + "Z",
        status,
      ].forEach((val, idx) => {
        const td = document.createElement("td");
        td.textContent = val;
        if (idx === 4) td.style.color = status === "ACTIVE" ? "var(--qb-emerald)" : "var(--qb-prod-accent)";
        tr.appendChild(td);
      });
      const act = document.createElement("td");
      if (status === "ACTIVE") {
        const btn = document.createElement("button");
        btn.className = "btn btn-sm btn-danger";
        btn.type = "button";
        btn.textContent = "Revoke";
        btn.addEventListener("click", async () => {
          try {
            await apiFetch(`/v2/shares/${encodeURIComponent(s.share_id)}`, { method: "DELETE" });
            showBanner(`Revoked share "${s.title}". Public links now return 410 Gone.`, "ok");
            await loadAllAuthenticatedData();
          } catch (err) {
            showBanner(`Revoke share failed: ${err.message}`, "error");
          }
        });
        act.appendChild(btn);
      } else {
        act.textContent = "—";
      }
      tr.appendChild(act);
      tbody.appendChild(tr);
    }
  }

  // ================= Event Handlers =================
  document.getElementById("btn-use-cloud").addEventListener("click", () => {
    originInput.value = "https://api.qrybase.dev";
    checkServer();
  });

  document.getElementById("btn-check-server").addEventListener("click", checkServer);
  document.getElementById("btn-reload-all").addEventListener("click", loadAllAuthenticatedData);
  refreshBtn.addEventListener("click", rotateRefreshToken);
  signoutBtn.addEventListener("click", signOut);

  document.getElementById("signin-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const email = document.getElementById("signin-email").value.trim();
    if (!email) return;
    await startPKCESignIn(email);
  });

  document.getElementById("register-device-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    try {
      const name = document.getElementById("dev-name").value.trim();
      const platform = document.getElementById("dev-platform").value;
      const osVersion = document.getElementById("dev-os").value.trim() || "Unknown OS";
      const payload = {
        name,
        platform,
        app_version: "0.1.0",
        os_version: osVersion,
        install_id: crypto.randomUUID(),
        machine_id_hash: `portal-${randomBase64Url(24)}`,
      };
      const { data } = await apiFetch("/v2/devices", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      showBanner(`Registered device "${data.name}" (${data.device_id}).`, "ok");
      await loadAllAuthenticatedData();
    } catch (err) {
      showBanner(`Register device failed: ${err.message}`, "error");
    }
  });

  document.getElementById("create-team-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    try {
      const name = document.getElementById("team-name").value.trim();
      const slug = document.getElementById("team-slug").value.trim().toLowerCase();
      const { data } = await apiFetch("/v2/teams", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name, slug }),
      });
      document.getElementById("team-name").value = "";
      document.getElementById("team-slug").value = "";
      showBanner(`Created Team "${data.name}" with encrypted sync scope team:${data.team_id}.`, "ok");
      await loadAllAuthenticatedData();
      await loadTeamDetail(data.team_id);
    } catch (err) {
      showBanner(`Create team failed: ${err.message}`, "error");
    }
  });

  document.getElementById("invite-member-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!activeTeamId) return;
    try {
      const email = document.getElementById("invite-email").value.trim();
      const role = document.getElementById("invite-role").value;
      await apiFetch(`/v2/teams/${encodeURIComponent(activeTeamId)}/invitations`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ email, role }),
      });
      document.getElementById("invite-email").value = "";
      showBanner(`Invited ${email} as ${role}.`, "ok");
      await loadTeamDetail(activeTeamId);
    } catch (err) {
      showBanner(`Invite failed: ${err.message}`, "error");
    }
  });

  document.getElementById("create-share-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    try {
      const title = document.getElementById("new-share-title").value.trim();
      const sqlText = document.getElementById("new-share-sql").value.trim();
      const pw = document.getElementById("new-share-pw").value;
      const hours = parseInt(document.getElementById("new-share-hours").value, 10) || 24;
      const allowDownload = document.getElementById("new-share-dl").checked;

      const body = {
        title,
        sql_text: sqlText,
        allow_download: allowDownload,
        expires_in_hours: hours,
        snapshot: {
          columns: [
            { name: "email", type: "text" },
            { name: "plan", type: "text" },
            { name: "mrr_cents", type: "int8" },
          ],
          rows: [
            ["maya@pixelhaven.dev", "team", 15000],
            ["liam@pixelhaven.dev", "pro", 900],
          ],
        },
      };
      if (pw) body.password = pw;

      const { data } = await apiFetch("/v2/shares", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      });
      const callout = document.getElementById("created-share-callout");
      callout.style.display = "block";
      document.getElementById("created-share-token").textContent = data.token;
      const viewerUrl = `share.html?token=${encodeURIComponent(data.token)}&origin=${encodeURIComponent(getOrigin())}`;
      document.getElementById("created-share-viewer-link").href = viewerUrl;
      document.getElementById("new-share-pw").value = "";
      showBanner(`Created hosted share "${title}".`, "ok");
      await loadAllAuthenticatedData();
    } catch (err) {
      showBanner(`Create share failed: ${err.message}`, "error");
    }
  });

  document.getElementById("bootstrap-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    try {
      const code = document.getElementById("bs-code").value.trim();
      const email = document.getElementById("bs-email").value.trim();
      const display_name = document.getElementById("bs-name").value.trim();
      const { data } = await apiFetch("/bootstrap/redeem", {
        method: "POST",
        noAuth: true,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ code, email, display_name }),
      });
      document.getElementById("bs-code").value = "";
      showBanner(`Bootstrap claimed! ${data.email} is now Server Admin (${data.account_id}).`, "ok");
    } catch (err) {
      showBanner(`Bootstrap redeem failed: ${err.message}`, "error");
    }
  });

  // Boot sequence
  (async () => {
    clearBanner();
    await handleOAuthCallbackIfPresent();
    await checkServer();
    await loadAllAuthenticatedData();
  })();
})();
