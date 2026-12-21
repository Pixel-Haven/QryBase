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
  const STORAGE_TOKEN_ORIGIN = "qb_portal_token_origin";
  const STORAGE_ORIGIN = "qb_portal_api_origin";
  const STORAGE_PROFILE_CACHE = "qb_portal_profile_cache";
  const STORAGE_PROVIDERS_CACHE = "qb_portal_providers_cache";
  const STORAGE_ACTIVE_PANE = "qb_portal_active_pane";
  const STORAGE_PKCE_VERIFIER = "qb_portal_pkce_verifier";
  const STORAGE_PKCE_STATE = "qb_portal_pkce_state";
  const STORAGE_PKCE_ORIGIN = "qb_portal_pkce_origin";
  const STORAGE_DESIRED_PLAN = "qb_portal_desired_plan";
  const STORAGE_DESIRED_BILLING = "qb_portal_desired_billing";
  const STORAGE_DESIRED_CURRENCY = "qb_portal_desired_currency";
  const AUTH_HINT_COOKIE = "qb_authed";

  function safeLocalGet(key) {
    try { return window.localStorage.getItem(key); } catch { return null; }
  }
  function safeLocalSet(key, val) {
    try { window.localStorage.setItem(key, val); } catch {}
  }
  function safeLocalRemove(key) {
    try { window.localStorage.removeItem(key); } catch {}
  }

  function setAuthHintCookie(signedIn) {
    try {
      const host = (window.location.hostname || "").toLowerCase();
      const secure = window.location.protocol === "https:" ? "; Secure" : "";
      const isQryBaseHost = host === "qrybase.dev" || host.endsWith(".qrybase.dev");
      const domainAttr = isQryBaseHost ? "; Domain=.qrybase.dev" : "";
      if (signedIn) {
        document.cookie = `${AUTH_HINT_COOKIE}=1${domainAttr}; Path=/; Max-Age=2592000${secure}; SameSite=Lax`;
      } else {
        document.cookie = `${AUTH_HINT_COOKIE}=${domainAttr}; Path=/; Max-Age=0${secure}; SameSite=Lax`;
        if (domainAttr) {
          document.cookie = `${AUTH_HINT_COOKIE}=; Path=/; Max-Age=0${secure}; SameSite=Lax`;
        }
      }
      document.documentElement.classList.toggle("is-signed-in", Boolean(signedIn));
    } catch {}
  }

  function loadCachedProfile(forOrigin) {
    try {
      const raw = safeLocalGet(STORAGE_PROFILE_CACHE);
      if (!raw) return null;
      const parsed = JSON.parse(raw);
      if (!parsed || parsed.origin !== forOrigin || !parsed.email) return null;
      return parsed;
    } catch {
      return null;
    }
  }

  function saveCachedProfile(origin, me) {
    if (!origin || !me || !me.email) return;
    const caps = me.capabilities || {};
    safeLocalSet(STORAGE_PROFILE_CACHE, JSON.stringify({
      origin,
      email: me.email,
      display_name: me.display_name || "",
      account_id: me.account_id || "",
      profile: caps.profile || "",
    }));
  }

  function clearCachedProfile() {
    safeLocalRemove(STORAGE_PROFILE_CACHE);
  }

  function setGoogleButtonVisible(enabled, originForCache) {
    document.documentElement.classList.toggle("portal-google-ready", Boolean(enabled));
    if (googleWrap) {
      googleWrap.style.display = "";
    }
    if (originForCache) {
      safeLocalSet(STORAGE_PROVIDERS_CACHE, JSON.stringify({
        origin: originForCache,
        google: Boolean(enabled),
      }));
    }
  }

  function setSyncingState(syncing) {
    document.documentElement.classList.toggle("portal-syncing", Boolean(syncing));
  }

  const FEATURE_LABELS = {
    compare_sync: "Schema & Data Compare + Sync",
    data_rewind: "Data Rewind (point-in-time undo)",
    query_insights: "Query Insights & plan analyzer",
    result_charts: "Native result charts",
    encrypted_export: "Encrypted exports",
    env_var_references: "Environment variable references",
    linked_folders: "Linked workspace folders",
    team_catalog: "Git / shared-drive Team Catalog",
    icloud_sync: "iCloud / Apple sync",
    service_sync: "End-to-End Encrypted Cloud Sync",
    team_library: "Shared E2EE Team Library",
    shared_links: "Hosted read-only Share Links",
  };

  const PLAN_META = {
    free: {
      monthly: "$0",
      annual: "$0",
      periodMonthly: "forever",
      periodAnnual: "forever",
      desc: "Full native database client on your machine with no account required.",
      highlights: [
        "Unlimited local connections & databases",
        "Safe Mode, staged edits & tunnel scripts",
        "All AI providers + local MCP server",
      ],
    },
    pro: {
      monthly: "$9",
      annual: "$7",
      periodMonthly: "/ month",
      periodAnnual: "/ mo · billed annually",
      desc: "Managed end-to-end encrypted sync and power tools across up to 3 devices.",
      highlights: [
        "Everything in Local / Free",
        "E2EE Cloud Sync across 3 devices",
        "Compare & Sync, Data Rewind, Charts & Share Links",
      ],
    },
    team: {
      monthly: "$19",
      annual: "$15",
      periodMonthly: "/ seat / month",
      periodAnnual: "/ seat / mo · billed annually",
      desc: "Zero-knowledge shared connections, team libraries, and seat RBAC.",
      highlights: [
        "Everything in QryBase Pro",
        "Shared E2EE Team Library & Team Catalog",
        "Role-based access control & audit logs",
      ],
    },
  };

  const originInput = document.getElementById("portal-origin");
  const healthPill = document.getElementById("server-health-pill");
  const profileBadge = document.getElementById("portal-profile-badge");
  const userPill = document.getElementById("portal-user-pill");
  const refreshBtn = document.getElementById("portal-refresh-btn");
  const signoutBtn = document.getElementById("portal-signout-btn");
  const signinCard = document.getElementById("portal-signin-card");
  const googleWrap = document.getElementById("portal-google-wrap");
  const googleSignInBtn = document.getElementById("btn-google-signin");
  const bannerEl = document.getElementById("portal-banner");

  let activeTeamId = null;
  let requestedTeamId = null;
  let teamDetailSeq = 0;
  let activeOrgId = null;
  let requestedOrgId = null;
  let orgDetailSeq = 0;
  let cachedOrgs = [];
  let cachedTeams = [];
  let checkServerSeq = 0;
  let authSessionSeq = 0;
  let loadDataSeq = 0;
  let entitlementSeq = 0;
  let unlockedFeatures = new Set();
  let isSignedIn = false;
  let refreshInFlight = null;
  let lastPricingCatalog = null;
  let currentBillingCadence = "annual";
  let currentBillingCurrency = "USD";
  let currentMvrPerUsd = 15.42;
  let currentAccountEmail = "";
  let currentServerProfile = "saas";
  let billingOverview = null;
  let activeCheckoutPlan = null;
  let activeSwipePayment = null;
  let swipePollTimer = null;
  let swipePollCount = 0;

  function formatUtcTimestamp(raw) {
    if (!raw) return "—";
    const dt = new Date(raw);
    return Number.isFinite(dt.getTime()) ? dt.toISOString().slice(0, 19) + "Z" : "—";
  }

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

  function resolveDefaultOrigin() {
    const host = window.location.hostname.toLowerCase();
    if (host === "account.qrybase.dev" || host === "qrybase.dev") {
      return "https://api.qrybase.dev";
    }
    if (host === "127.0.0.1" || host === "localhost") {
      return "http://127.0.0.1:8080";
    }
    if (window.location.protocol === "https:" || window.location.protocol === "http:") {
      // Self-hosted air-gapped portal defaults to its own origin with zero calls to *.qrybase.dev
      return window.location.origin;
    }
    return "https://api.qrybase.dev";
  }

  const urlParams = new URLSearchParams(window.location.search);
  const queryOrigin = validateOrigin(urlParams.get("origin"));
  const savedOrigin = validateOrigin(safeLocalGet(STORAGE_ORIGIN) || sessionStorage.getItem(STORAGE_ORIGIN));
  const defaultOrigin = resolveDefaultOrigin();
  const hasOAuthCallback = Boolean(urlParams.get("code") || urlParams.get("error"));

  let pendingUntrustedOrigin = null;
  if (hasOAuthCallback) {
    // During an OAuth callback, ignore ?origin= completely; handleOAuthCallbackIfPresent binds to pkceOrigin
    originInput.value = savedOrigin || defaultOrigin;
  } else if (queryOrigin && queryOrigin !== defaultOrigin && queryOrigin !== savedOrigin) {
    // Require explicit user confirmation before connecting to an untrusted ?origin= URL parameter
    originInput.value = savedOrigin || defaultOrigin;
    pendingUntrustedOrigin = queryOrigin;
  } else if (queryOrigin) {
    originInput.value = queryOrigin;
  } else if (savedOrigin) {
    originInput.value = savedOrigin;
  } else {
    originInput.value = defaultOrigin;
  }

  function getOrigin() {
    const valid = validateOrigin(originInput.value);
    if (!valid) {
      throw new Error("Server origin must be https://host[:port] (or loopback http://) with no path.");
    }
    return valid;
  }

  function clearTokens() {
    authSessionSeq += 1;
    refreshInFlight = null;
    safeLocalRemove(STORAGE_ACCESS);
    safeLocalRemove(STORAGE_REFRESH);
    safeLocalRemove(STORAGE_TOKEN_ORIGIN);
    sessionStorage.removeItem(STORAGE_ACCESS);
    sessionStorage.removeItem(STORAGE_REFRESH);
    sessionStorage.removeItem(STORAGE_TOKEN_ORIGIN);
    clearCachedProfile();
    setAuthHintCookie(false);
  }

  function clearPkce() {
    sessionStorage.removeItem(STORAGE_PKCE_VERIFIER);
    sessionStorage.removeItem(STORAGE_PKCE_STATE);
    sessionStorage.removeItem(STORAGE_PKCE_ORIGIN);
  }

  function storeTokens(origin, accessToken, refreshToken, { isRefresh = false } = {}) {
    if (!isRefresh) {
      authSessionSeq += 1;
      refreshInFlight = null;
    }
    safeLocalSet(STORAGE_TOKEN_ORIGIN, origin);
    safeLocalSet(STORAGE_ACCESS, accessToken);
    if (typeof refreshToken === "string" && refreshToken.length > 0) {
      safeLocalSet(STORAGE_REFRESH, refreshToken);
    } else if (!isRefresh) {
      safeLocalRemove(STORAGE_REFRESH);
    }
    // Remove any legacy sessionStorage duplicates once persisted cleanly in localStorage
    sessionStorage.removeItem(STORAGE_ACCESS);
    sessionStorage.removeItem(STORAGE_REFRESH);
    sessionStorage.removeItem(STORAGE_TOKEN_ORIGIN);
    setAuthHintCookie(true);
  }

  // Strictly bind tokens to the exact origin that minted them (prevents cross-origin token exfiltration)
  function getAccessToken(forOrigin) {
    const target = forOrigin || validateOrigin(originInput.value);
    if (!target || safeLocalGet(STORAGE_TOKEN_ORIGIN) !== target) return "";
    return safeLocalGet(STORAGE_ACCESS) || "";
  }

  function getRefreshToken(forOrigin) {
    const target = forOrigin || validateOrigin(originInput.value);
    if (!target || safeLocalGet(STORAGE_TOKEN_ORIGIN) !== target) return "";
    return safeLocalGet(STORAGE_REFRESH) || "";
  }

  function showBanner(msg, kind = "info") {
    bannerEl.style.display = "block";
    bannerEl.textContent = msg;
    bannerEl.className = kind === "error"
      ? "alert-banner alert-error"
      : (kind === "ok" ? "alert-banner alert-ok" : "alert-banner");
  }

  function showUntrustedOriginPrompt(candidateOrigin) {
    bannerEl.style.display = "block";
    bannerEl.className = "alert-banner";
    bannerEl.textContent = "";
    const wrap = document.createElement("div");
    wrap.style.display = "flex";
    wrap.style.flexWrap = "wrap";
    wrap.style.alignItems = "center";
    wrap.style.justifyContent = "space-between";
    wrap.style.gap = "10px";

    const msg = document.createElement("span");
    msg.textContent = `URL requested switching server origin to ${candidateOrigin}. Only confirm if you trust this server.`;

    const actions = document.createElement("div");
    actions.style.display = "flex";
    actions.style.gap = "8px";

    const confirmBtn = document.createElement("button");
    confirmBtn.type = "button";
    confirmBtn.className = "btn btn-sm btn-primary";
    confirmBtn.textContent = "Trust & Connect";
    confirmBtn.addEventListener("click", async () => {
      pendingUntrustedOrigin = null;
      originInput.value = candidateOrigin;
      clearBanner();
      await checkServer();
      await loadAllAuthenticatedData();
    });

    const dismissBtn = document.createElement("button");
    dismissBtn.type = "button";
    dismissBtn.className = "btn btn-sm";
    dismissBtn.textContent = "Keep Current Server";
    dismissBtn.addEventListener("click", () => {
      pendingUntrustedOrigin = null;
      clearBanner();
    });

    actions.append(confirmBtn, dismissBtn);
    wrap.append(msg, actions);
    bannerEl.appendChild(wrap);
  }

  function clearBanner() {
    bannerEl.style.display = "none";
    bannerEl.textContent = "";
  }

  async function apiFetch(path, options = {}) {
    const origin = options.originOverride || getOrigin();
    const headers = Object.assign({}, options.headers || {});
    const token = getAccessToken(origin);
    if (token && !headers["Authorization"] && !options.noAuth) {
      headers["Authorization"] = `Bearer ${token}`;
    }
    const fetchOpts = Object.assign({}, options, { headers });
    delete fetchOpts.noAuth;
    delete fetchOpts.originOverride;
    const resp = await fetch(`${origin}${path}`, fetchOpts);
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
  const PANE_TITLES = {
    overview: "Overview",
    devices: "Connected Devices",
    sync: "Encrypted Sync Vaults",
    teams: "Orgs & Teams",
    shares: "Shared Query Links",
    pricing: "Plan & Swipe Billing",
    bootstrap: "Self-Host Setup",
  };

  function computeInitials(email, displayName) {
    const src = (displayName || email || "Q").trim();
    const parts = src.split(/[\s@._-]+/).filter(Boolean);
    if (parts.length >= 2) return (parts[0][0] + parts[1][0]).toUpperCase();
    return src.slice(0, 2).toUpperCase() || "Q";
  }

  function syncIdentityChrome(email, displayName, profile) {
    const initials = computeInitials(email, displayName);
    ["portal-topbar-avatar", "portal-sidebar-avatar", "portal-hero-avatar"].forEach((id) => {
      const el = document.getElementById(id);
      if (el) el.textContent = initials;
    });
    const sideEmail = document.getElementById("portal-sidebar-email");
    if (sideEmail) sideEmail.textContent = displayName || email || "QryBase Account";
    const sideEnv = document.getElementById("portal-sidebar-env");
    if (sideEnv) {
      sideEnv.textContent = profile === "selfhosted" ? "Self-Hosted Server" : "QryBase Cloud";
    }
  }

  function activatePane(name, { persist = true } = {}) {
    const target = document.getElementById(`pane-${name}`) ? name : "overview";
    document.querySelectorAll(".portal-nav-btn").forEach((b) => {
      b.classList.toggle("active", b.dataset.pane === target);
    });
    document.querySelectorAll(".portal-pane").forEach((p) => {
      p.classList.toggle("active", p.id === `pane-${target}`);
    });
    const crumb = document.getElementById("portal-breadcrumb-label");
    if (crumb) crumb.textContent = PANE_TITLES[target] || "Overview";
    if (persist) {
      try { sessionStorage.setItem(STORAGE_ACTIVE_PANE, target); } catch {}
    }
  }

  document.querySelectorAll(".portal-nav-btn").forEach((btn) => {
    btn.addEventListener("click", () => activatePane(btn.dataset.pane));
  });

  // ================= Server Health & Discovery =================
  async function checkServer() {
    const myCheckSeq = ++checkServerSeq;
    let origin;
    try {
      origin = getOrigin();
    } catch (err) {
      healthPill.className = "badge badge-danger mono";
      healthPill.textContent = "Invalid Origin";
      showBanner(err.message, "error");
      return false;
    }
    const tokenOrigin = safeLocalGet(STORAGE_TOKEN_ORIGIN);
    if (tokenOrigin && tokenOrigin !== origin) {
      // Zero-trust isolation: never reuse tokens issued by a different server origin.
      clearTokens();
      clearPkce();
      clearAuthenticatedDOM();
      updateAuthChrome(null);
    }
    safeLocalSet(STORAGE_ORIGIN, origin);
    healthPill.className = "badge badge-neutral mono";
    healthPill.textContent = "Checking…";
    try {
      const [hz, rz, oidc, jwks, pricing, providers] = await Promise.all([
        apiFetch("/healthz", { noAuth: true, originOverride: origin }),
        apiFetch("/readyz", { noAuth: true, originOverride: origin }),
        apiFetch("/.well-known/openid-configuration", { noAuth: true, originOverride: origin }),
        apiFetch("/v2/entitlement-keys", { noAuth: true, originOverride: origin }),
        apiFetch("/v2/pricing", { noAuth: true, originOverride: origin }),
        apiFetch("/v2/auth/providers", { noAuth: true, originOverride: origin }).catch(() => null),
      ]);
      if (myCheckSeq !== checkServerSeq) return false;
      const googleEnabled = Boolean(providers && providers.data && providers.data.google === true);
      setGoogleButtonVisible(googleEnabled, origin);
      const prof = (hz.data && hz.data.profile) || "unknown";
      const ver = (hz.data && hz.data.version) || "0.1.0";
      healthPill.className = "badge mono";
      healthPill.textContent = `Ready · ${(rz.data && rz.data.database) || "pg18"} · v${ver}`;
      profileBadge.className = prof === "selfhosted" ? "badge mono portal-topbar-authed" : "badge badge-warn mono portal-topbar-authed";
      profileBadge.textContent = prof === "selfhosted" ? "Self-Hosted" : "Cloud";

      document.getElementById("discovery-json").textContent = JSON.stringify(oidc.data, null, 2);

      const keys = (jwks.data && jwks.data.keys) || [];
      document.getElementById("ov-jwks-count").textContent = `${keys.length} Ed25519 key(s)`;
      document.getElementById("ov-jwks-kid").textContent = keys[0] ? `kid: ${keys[0].kid}` : "No signing keys";

      renderPricing(pricing.data);
      return true;
    } catch (err) {
      if (myCheckSeq !== checkServerSeq) return false;
      setGoogleButtonVisible(false);
      healthPill.className = "badge badge-danger mono";
      healthPill.textContent = "Unreachable";
      profileBadge.className = "badge badge-danger mono portal-topbar-authed";
      profileBadge.textContent = "Offline";
      document.getElementById("discovery-json").textContent = "Server unreachable.";
      document.getElementById("ov-jwks-count").textContent = "—";
      document.getElementById("ov-jwks-kid").textContent = "/v2/entitlement-keys";
      document.getElementById("pricing-profile-pill").textContent = "—";
      document.getElementById("pricing-plans-grid").innerHTML = "";
      showBanner(`Could not reach ${origin}: ${err.message}`, "error");
      return false;
    }
  }

  function stopSwipePolling() {
    if (swipePollTimer) {
      clearInterval(swipePollTimer);
      swipePollTimer = null;
    }
    swipePollCount = 0;
  }

  function formatMoney(amount, currency) {
    const val = Number(amount || 0);
    if (currency === "MVR") {
      return `MVR ${val.toFixed(2)}`;
    }
    return `$${val.toFixed(2)} USD`;
  }

  function formatDisplayPrice(planId, cadence, currency) {
    if (planId === "free") return "$0";
    let usdMonth = 0;
    if (planId === "pro") usdMonth = cadence === "monthly" ? 9 : 7;
    else if (planId === "team") usdMonth = cadence === "monthly" ? 19 : 15;
    if (currency === "MVR") {
      return `MVR ${Math.round(usdMonth * currentMvrPerUsd)}`;
    }
    return `$${usdMonth}`;
  }

  function computeCheckoutTotal(planId, cadence, seats, currency) {
    const s = planId === "team" ? Math.max(1, Math.min(500, parseInt(seats, 10) || 1)) : 1;
    let usd = 0;
    if (planId === "pro") usd = cadence === "monthly" ? 9 : 84;
    else if (planId === "team") usd = (cadence === "monthly" ? 19 : 180) * s;
    if (currency === "MVR") {
      return Math.round(usd * currentMvrPerUsd * 100) / 100;
    }
    return Math.round(usd * 100) / 100;
  }

  function inferCurrentPlanId() {
    if (currentServerProfile === "selfhosted") return "selfhosted";
    if (billingOverview && billingOverview.subscription && billingOverview.subscription.status === "active") {
      return billingOverview.subscription.plan_id || "free";
    }
    if (unlockedFeatures.has("team_library") || unlockedFeatures.has("team_catalog")) return "team";
    if (unlockedFeatures.has("service_sync") || unlockedFeatures.has("compare_sync")) return "pro";
    return "free";
  }

  function updateSubscriptionSummary() {
    const planEl = document.getElementById("sub-current-plan");
    const statusEl = document.getElementById("sub-current-status");
    const detailEl = document.getElementById("sub-current-detail");
    const gwPill = document.getElementById("sub-gateway-pill");
    const historyCard = document.getElementById("billing-history-card");
    if (!planEl || !statusEl || !detailEl) return;

    const planId = inferCurrentPlanId();
    const sub = billingOverview && billingOverview.subscription;
    if (gwPill) {
      if (currentServerProfile === "selfhosted") {
        gwPill.textContent = "Self-Hosted · No Billing";
      } else if (billingOverview && billingOverview.checkout_ready) {
        gwPill.textContent = billingOverview.environment === "sandbox" ? "Swipe Sandbox" : "Swipe · Live";
      } else {
        gwPill.textContent = "Swipe · Setup Pending";
      }
    }
    if (historyCard) {
      historyCard.style.display = currentServerProfile === "selfhosted" ? "none" : "block";
    }

    if (planId === "selfhosted") {
      planEl.textContent = "Self-Hosted (Unlimited)";
      statusEl.textContent = "All Features Unlocked";
      detailEl.textContent = "Running on your own server under Apache-2.0 — unlimited devices and all 12 Pro & Team features enabled.";
    } else if (planId === "team") {
      planEl.textContent = `QryBase Team${sub && sub.seats > 1 ? ` (${sub.seats} seats)` : ""}`;
      statusEl.textContent = "Active";
      const endNote = sub && sub.current_period_end ? ` Active through ${formatUtcTimestamp(sub.current_period_end).slice(0, 10)}.` : "";
      detailEl.textContent = `Includes all Pro tools, Shared E2EE Team Libraries, Team Catalog publishing, and seat RBAC.${endNote}`;
    } else if (planId === "pro") {
      planEl.textContent = "QryBase Pro";
      statusEl.textContent = "Active";
      const endNote = sub && sub.current_period_end ? ` Active through ${formatUtcTimestamp(sub.current_period_end).slice(0, 10)}.` : "";
      detailEl.textContent = `Includes E2EE Cloud Sync (up to 3 devices), Compare & Sync, Data Rewind, Charts, Insights, and Share Links.${endNote}`;
    } else {
      planEl.textContent = "Local / Free";
      statusEl.textContent = "Active";
      detailEl.textContent = "Full native client included forever. Pay with Swipe (USD or MVR) below to unlock managed encrypted sync and team sharing.";
    }
  }

  function updateSwipeCheckoutPreview() {
    if (!activeCheckoutPlan) return;
    const titleEl = document.getElementById("swipe-checkout-title");
    const seatsWrap = document.getElementById("swipe-seats-wrap");
    const seatsInput = document.getElementById("swipe-seats-input");
    const methodSelect = document.getElementById("swipe-method-select");
    const vpaWrap = document.getElementById("swipe-vpa-wrap");
    const totalEl = document.getElementById("swipe-total-amount");
    const submitBtn = document.getElementById("swipe-checkout-submit");
    const hintEl = document.getElementById("swipe-checkout-hint");
    if (!titleEl || !totalEl) return;

    const isTeam = activeCheckoutPlan === "team";
    const cadenceLabel = currentBillingCadence === "monthly" ? "Monthly" : "Annual";
    titleEl.textContent = `Subscribe to ${isTeam ? "QryBase Team" : "QryBase Pro"} (${cadenceLabel})`;
    if (seatsWrap) seatsWrap.style.display = isTeam ? "flex" : "none";
    const method = methodSelect ? methodSelect.value : "LINK";
    if (vpaWrap) vpaWrap.style.display = method === "CONTACT" ? "flex" : "none";

    const seats = isTeam && seatsInput ? Math.max(1, parseInt(seatsInput.value, 10) || 1) : 1;
    const total = computeCheckoutTotal(activeCheckoutPlan, currentBillingCadence, seats, currentBillingCurrency);
    totalEl.textContent = formatMoney(total, currentBillingCurrency);

    const ready = Boolean(billingOverview && billingOverview.checkout_ready);
    if (submitBtn) {
      submitBtn.textContent = `Pay ${formatMoney(total, currentBillingCurrency)} with Swipe`;
      submitBtn.disabled = false;
    }
    if (hintEl) {
      hintEl.textContent = ready
        ? "Creates a verified Swipe Merchant payment request (USD or MVR) and unlocks your subscription immediately upon confirmation."
        : "Swipe is configured as the default payment processor. Add SWIPE_CLIENT_ID, SWIPE_CLIENT_SECRET, and SWIPE_WEBHOOK_SECRET on the server to process live checkouts.";
    }
  }

  function openSwipeCheckout(planId) {
    activeCheckoutPlan = planId;
    const card = document.getElementById("swipe-checkout-card");
    if (card) {
      card.style.display = "block";
      updateSwipeCheckoutPreview();
      card.scrollIntoView({ behavior: "smooth", block: "nearest" });
    }
  }

  function isSafeExternalURL(raw) {
    if (!raw) return false;
    try {
      const u = new URL(raw);
      return u.protocol === "https:" || (u.protocol === "http:" && (u.hostname === "127.0.0.1" || u.hostname === "localhost"));
    } catch {
      return false;
    }
  }

  function renderActiveSwipePayment(payment) {
    activeSwipePayment = payment;
    const box = document.getElementById("swipe-active-payment");
    const badge = document.getElementById("swipe-pay-status-badge");
    const refLine = document.getElementById("swipe-pay-ref-line");
    const openLink = document.getElementById("swipe-pay-open-link");
    const qrBox = document.getElementById("swipe-pay-qr-box");
    const helpText = document.getElementById("swipe-pay-help-text");
    if (!box || !badge || !refLine || !openLink || !qrBox || !helpText) return;

    if (!payment) {
      box.style.display = "none";
      stopSwipePolling();
      return;
    }

    box.style.display = "block";
    badge.textContent = payment.status || "PENDING";
    badge.className = payment.status === "COMPLETED"
      ? "badge mono"
      : (payment.status === "EXPIRED" || payment.status === "CANCELLED" ? "badge badge-danger mono" : "badge badge-warn mono");

    const refParts = [];
    if (payment.reference) refParts.push(`Ref: ${payment.reference}`);
    if (payment.short_code) refParts.push(`Short Code: ${payment.short_code}`);
    refParts.push(formatMoney(payment.amount, payment.currency));
    refLine.textContent = refParts.join(" · ");

    if (payment.payment_url && isSafeExternalURL(payment.payment_url) && payment.status === "PENDING") {
      openLink.href = payment.payment_url;
      openLink.style.display = "inline-flex";
    } else {
      openLink.style.display = "none";
      openLink.href = "#";
    }

    qrBox.innerHTML = "";
    if (payment.payment_type === "QR" && payment.status === "PENDING") {
      qrBox.style.display = "block";
      const wrap = document.createElement("div");
      wrap.style.display = "flex";
      wrap.style.flexDirection = "column";
      wrap.style.gap = "8px";
      if (payment.qr_data && (/^iVBORw0KGgo/.test(payment.qr_data) || /^\/9j\//.test(payment.qr_data))) {
        const img = document.createElement("img");
        img.alt = "Swipe Payment QR Code";
        img.style.maxWidth = "220px";
        img.style.borderRadius = "8px";
        img.style.background = "#FFFFFF";
        img.style.padding = "8px";
        const mime = payment.qr_data.startsWith("/9j/") ? "image/jpeg" : "image/png";
        img.src = `data:${mime};base64,${payment.qr_data}`;
        wrap.appendChild(img);
      } else if (payment.qr_data) {
        const pre = document.createElement("pre");
        pre.className = "code-box mono";
        pre.style.fontSize = "11px";
        pre.style.maxHeight = "92px";
        pre.textContent = payment.qr_data;
        wrap.appendChild(pre);
      }
      qrBox.appendChild(wrap);
    } else {
      qrBox.style.display = "none";
    }

    if (payment.status === "COMPLETED") {
      helpText.textContent = "Payment confirmed by Swipe! Your subscription and entitlements are active immediately.";
      stopSwipePolling();
    } else if (payment.status === "EXPIRED" || payment.status === "CANCELLED") {
      helpText.textContent = `This Swipe payment is ${payment.status.toLowerCase()}. Create a fresh payment request above to try again.`;
      stopSwipePolling();
    } else if (payment.payment_type === "CONTACT") {
      helpText.textContent = `Payment request sent to ${payment.recipient_vpa || "your Swipe VPA"}. Approve it inside your Swipe app — checking automatically every few seconds…`;
    } else if (payment.payment_type === "QR") {
      helpText.textContent = `Scan or enter Short Code ${payment.short_code || "(see above)"} inside the Swipe app — checking automatically every few seconds…`;
    } else {
      helpText.textContent = "Click Open Swipe Payment Portal above to complete payment in Swipe — checking automatically every few seconds…";
    }
  }

  async function pollSwipePaymentStatus(paymentID, silent = false) {
    if (!paymentID || !isSignedIn) return;
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try {
      reqOrigin = getOrigin();
    } catch {
      return;
    }
    try {
      const { data } = await apiFetch(`/v2/billing/payments/${encodeURIComponent(paymentID)}`, {
        originOverride: reqOrigin,
      });
      if (myAuthSeq !== authSessionSeq || !data) return;
      if (data.payment) {
        renderActiveSwipePayment(data.payment);
      }
      if (data.subscription && billingOverview) {
        billingOverview.subscription = data.subscription;
        if (Array.isArray(data.subscription.features) && currentServerProfile !== "selfhosted") {
          unlockedFeatures = new Set(data.subscription.features);
          renderFeatureGrid();
        }
        renderPricing(lastPricingCatalog);
      }
      if (data.payment && data.payment.status === "COMPLETED") {
        stopSwipePolling();
        showBanner(`Swipe payment confirmed! ${data.subscription && data.subscription.plan_id === "team" ? "QryBase Team" : "QryBase Pro"} is now active.`, "ok");
        await loadBillingOverview();
      } else if (!silent && data.payment) {
        showBanner(`Swipe payment status: ${data.payment.status}.`, "ok");
      }
    } catch (err) {
      if (!silent && myAuthSeq === authSessionSeq) {
        showBanner(`Status check failed: ${err.message}`, "error");
      }
    }
  }

  function startSwipePolling(paymentID) {
    stopSwipePolling();
    if (!paymentID) return;
    swipePollCount = 0;
    swipePollTimer = setInterval(() => {
      swipePollCount += 1;
      if (!isSignedIn || swipePollCount > 120) {
        stopSwipePolling();
        return;
      }
      pollSwipePaymentStatus(paymentID, true);
    }, 3500);
  }

  function renderBillingPayments(payments) {
    const tbody = document.getElementById("billing-payments-tbody");
    if (!tbody) return;
    tbody.innerHTML = "";
    if (!payments || payments.length === 0) {
      tbody.innerHTML = `<tr><td colspan="7" class="null">No Swipe payments yet.</td></tr>`;
      return;
    }
    for (const p of payments) {
      const tr = document.createElement("tr");
      const tdDate = document.createElement("td");
      tdDate.className = "mono";
      tdDate.textContent = formatUtcTimestamp(p.created_at).slice(0, 16);

      const tdPlan = document.createElement("td");
      tdPlan.textContent = `${p.plan_id === "team" ? "Team" : "Pro"} (${p.billing_interval})${p.seats > 1 ? ` ×${p.seats}` : ""}`;

      const tdMethod = document.createElement("td");
      tdMethod.className = "mono";
      tdMethod.textContent = p.payment_type || "LINK";

      const tdRef = document.createElement("td");
      tdRef.className = "mono";
      tdRef.textContent = p.reference || p.short_code || p.id.slice(0, 8);

      const tdAmt = document.createElement("td");
      tdAmt.className = "mono";
      tdAmt.textContent = formatMoney(p.amount, p.currency);

      const tdStatus = document.createElement("td");
      const st = document.createElement("span");
      st.className = p.status === "COMPLETED"
        ? "badge mono"
        : (p.status === "PENDING" ? "badge badge-warn mono" : "badge badge-danger mono");
      st.textContent = p.status;
      tdStatus.appendChild(st);

      const tdAct = document.createElement("td");
      if (p.status === "PENDING") {
        const chk = document.createElement("button");
        chk.type = "button";
        chk.className = "btn btn-sm";
        chk.textContent = "Check";
        chk.addEventListener("click", () => {
          openSwipeCheckout(p.plan_id);
          renderActiveSwipePayment(p);
          pollSwipePaymentStatus(p.id, false);
        });
        tdAct.appendChild(chk);
      } else {
        tdAct.className = "null";
        tdAct.textContent = "—";
      }

      tr.append(tdDate, tdPlan, tdMethod, tdRef, tdAmt, tdStatus, tdAct);
      tbody.appendChild(tr);
    }
  }

  async function loadBillingOverview() {
    if (!isSignedIn) return;
    let origin;
    try {
      origin = getOrigin();
    } catch {
      return;
    }
    const myAuthSeq = authSessionSeq;
    try {
      const { data } = await apiFetch("/v2/billing/subscription", { originOverride: origin });
      if (myAuthSeq !== authSessionSeq || !data) return;
      billingOverview = data;
      if (typeof data.mvr_per_usd === "number" && data.mvr_per_usd > 0) {
        currentMvrPerUsd = data.mvr_per_usd;
      }
      if (data.subscription && Array.isArray(data.subscription.features) && currentServerProfile !== "selfhosted") {
        unlockedFeatures = new Set(data.subscription.features);
        renderFeatureGrid();
      }
      renderBillingPayments(data.payments || []);
      renderPricing(lastPricingCatalog);
      updateSwipeCheckoutPreview();
    } catch (err) {
      // 404/403 is expected on PROFILE=selfhosted where commercial billing is unmounted.
      if (err && (err.status === 404 || err.status === 403)) {
        billingOverview = null;
        renderPricing(lastPricingCatalog);
      }
    }
  }

  function renderPricing(catalog) {
    lastPricingCatalog = catalog || lastPricingCatalog;
    const data = lastPricingCatalog;
    const grid = document.getElementById("pricing-plans-grid");
    const pill = document.getElementById("pricing-profile-pill");
    if (!data || !grid || !pill) return;
    currentServerProfile = data.profile || currentServerProfile;
    pill.textContent = data.profile === "selfhosted" ? "Self-Hosted" : "QryBase Cloud";
    updateSubscriptionSummary();
    grid.innerHTML = "";
    const plans = data.plans || [];
    if (plans.length === 0 || currentServerProfile === "selfhosted") {
      const div = document.createElement("div");
      div.className = "pricing-card featured";
      div.innerHTML = `<div class="pricing-head"><div class="pricing-tier">Self-Hosted Edition</div><div class="pricing-price"><span class="amount">$0</span><span class="period">Apache-2.0</span></div><p class="pricing-desc">Commercial billing is disabled in <code>PROFILE=selfhosted</code>. Unlimited devices and all 12 Pro &amp; Team features are unlocked automatically via your server's signing key.</p></div>`;
      grid.appendChild(div);
      return;
    }

    const activePlanId = inferCurrentPlanId();
    const desiredPlan = sessionStorage.getItem(STORAGE_DESIRED_PLAN) || "";

    for (const plan of plans) {
      const meta = PLAN_META[plan.id] || {
        monthly: "—",
        annual: "—",
        periodMonthly: "",
        periodAnnual: "",
        desc: "",
        highlights: [],
      };
      const isCurrent = plan.id === activePlanId;
      const isHighlighted = plan.id === desiredPlan || (!desiredPlan && plan.id === "pro");

      const card = document.createElement("div");
      card.className = "pricing-card" + (isHighlighted ? " featured" : "");

      const head = document.createElement("div");
      head.className = "pricing-head";

      const tierRow = document.createElement("div");
      tierRow.className = "pricing-tier-row";
      const tierName = document.createElement("span");
      tierName.className = "pricing-tier";
      tierName.textContent = plan.name;
      tierRow.appendChild(tierName);
      if (isCurrent) {
        const curBadge = document.createElement("span");
        curBadge.className = "badge";
        curBadge.textContent = "Current Plan";
        tierRow.appendChild(curBadge);
      } else if (plan.id === desiredPlan) {
        const selBadge = document.createElement("span");
        selBadge.className = "badge badge-warn";
        selBadge.textContent = "Selected";
        tierRow.appendChild(selBadge);
      }

      const priceWrap = document.createElement("div");
      priceWrap.className = "pricing-price";
      const amount = document.createElement("span");
      amount.className = "amount";
      amount.textContent = formatDisplayPrice(plan.id, currentBillingCadence, currentBillingCurrency);
      const period = document.createElement("span");
      period.className = "period";
      period.textContent = currentBillingCadence === "monthly" ? meta.periodMonthly : meta.periodAnnual;
      priceWrap.append(amount, period);

      const desc = document.createElement("p");
      desc.className = "pricing-desc";
      desc.textContent = meta.desc || `Up to ${plan.max_devices == null ? "unlimited" : plan.max_devices} devices.`;

      head.append(tierRow, priceWrap, desc);

      const cta = document.createElement("button");
      cta.type = "button";
      cta.style.width = "100%";
      if (plan.id === "free") {
        cta.className = "btn";
        cta.textContent = isCurrent ? "Your Active Plan" : "Included with Account";
        cta.disabled = true;
      } else {
        cta.className = isHighlighted ? "btn btn-primary" : "btn";
        const cadenceLabel = currentBillingCadence === "monthly" ? "Monthly" : "Annual";
        cta.textContent = isCurrent
          ? `Extend ${plan.name} with Swipe`
          : `Pay with Swipe — ${plan.name} (${cadenceLabel})`;
        cta.addEventListener("click", () => {
          openSwipeCheckout(plan.id);
        });
      }

      const list = document.createElement("ul");
      list.className = "pricing-list";
      const items = (plan.features && plan.features.length > 0)
        ? plan.features.map((code) => FEATURE_LABELS[code] || code)
        : meta.highlights;
      for (const text of items) {
        const li = document.createElement("li");
        li.textContent = text;
        list.appendChild(li);
      }

      card.append(head, cta, list);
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

  async function startPKCESignIn(email, { provider = "" } = {}) {
    let origin;
    try {
      origin = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }
    const hasExistingSession = Boolean(
      safeLocalGet(STORAGE_TOKEN_ORIGIN)
      || safeLocalGet(STORAGE_ACCESS)
      || safeLocalGet(STORAGE_REFRESH)
    );
    if (hasExistingSession) {
      clearTokens();
      clearPkce();
      clearAuthenticatedDOM();
      updateAuthChrome(null);
    }
    safeLocalSet(STORAGE_ORIGIN, origin);
    const verifier = randomBase64Url(48);
    const state = randomBase64Url(18);
    const challenge = await sha256Base64Url(verifier);
    sessionStorage.setItem(STORAGE_PKCE_VERIFIER, verifier);
    sessionStorage.setItem(STORAGE_PKCE_STATE, state);
    sessionStorage.setItem(STORAGE_PKCE_ORIGIN, origin);

    const qs = new URLSearchParams({
      response_type: "code",
      client_id: "qrybase-portal",
      redirect_uri: portalRedirectURI(),
      scope: "openid email offline_access app",
      state,
      code_challenge: challenge,
      code_challenge_method: "S256",
    });
    if (email) {
      qs.set("login_hint", email);
    }
    if (provider) {
      qs.set("provider", provider);
    }
    window.location.assign(`${origin}/oauth/authorize?${qs.toString()}`);
  }

  async function handleOAuthCallbackIfPresent() {
    const oauthErr = urlParams.get("error");
    const oauthErrDesc = urlParams.get("error_description");
    const code = urlParams.get("code");
    const state = urlParams.get("state");
    const iss = urlParams.get("iss");
    if (!code && !oauthErr) return;

    // Clean OAuth params from browser address bar immediately before any fallible check
    window.history.replaceState({}, document.title, portalRedirectURI());

    const expectedState = sessionStorage.getItem(STORAGE_PKCE_STATE);
    const verifier = sessionStorage.getItem(STORAGE_PKCE_VERIFIER);
    const pkceOrigin = validateOrigin(sessionStorage.getItem(STORAGE_PKCE_ORIGIN));
    clearPkce();

    if (oauthErr) {
      // Only trust attacker-controlled error_description text when CSRF state matches an active PKCE attempt
      if (expectedState && state === expectedState) {
        const detail = oauthErrDesc ? `${oauthErr}: ${oauthErrDesc}` : oauthErr;
        showBanner(`Sign-in declined or failed (${detail}).`, "error");
      } else {
        showBanner("Ignored unverified OAuth error callback (state mismatch).", "error");
      }
      return;
    }

    if (!pkceOrigin) {
      showBanner("Missing PKCE server origin in sessionStorage; please retry sign-in.", "error");
      return;
    }

    if (!expectedState || state !== expectedState) {
      showBanner("OAuth state mismatch — sign-in aborted for CSRF safety.", "error");
      return;
    }
    if (!iss || iss.replace(/\/+$/, "") !== pkceOrigin) {
      showBanner(`RFC 9207 issuer mismatch: expected ${pkceOrigin}, got ${iss || "(missing)"}.`, "error");
      return;
    }
    if (!verifier) {
      showBanner("Missing PKCE verifier in sessionStorage; please retry sign-in.", "error");
      return;
    }

    originInput.value = pkceOrigin;
    safeLocalSet(STORAGE_ORIGIN, pkceOrigin);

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
        originOverride: pkceOrigin,
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: form.toString(),
      });
      if (!data || typeof data.access_token !== "string" || data.access_token.length === 0) {
        throw new Error("Server returned an empty or malformed access_token.");
      }
      storeTokens(pkceOrigin, data.access_token, data.refresh_token);
      showBanner("Authenticated via OAuth 2.0 PKCE (S256) + RFC 9207.", "ok");
    } catch (err) {
      showBanner(`Token exchange failed: ${err.message}`, "error");
    }
  }

  // Single-flight refresh-token rotation mutex prevents concurrent 401s from double-spending a single-use token
  async function performTokenRefresh(origin) {
    const myAuthSeq = authSessionSeq;
    if (refreshInFlight && refreshInFlight.origin === origin && refreshInFlight.authSeq === myAuthSeq) {
      return refreshInFlight.promise;
    }
    const rt = getRefreshToken(origin);
    if (!rt) {
      throw Object.assign(new Error("No refresh token available in current session."), { status: 401 });
    }
    const flight = { origin, authSeq: myAuthSeq, promise: null };
    flight.promise = (async () => {
      try {
        const form = new URLSearchParams({
          grant_type: "refresh_token",
          client_id: "qrybase-portal",
          refresh_token: rt,
        });
        const { data } = await apiFetch("/oauth/token", {
          method: "POST",
          noAuth: true,
          originOverride: origin,
          headers: { "Content-Type": "application/x-www-form-urlencoded" },
          body: form.toString(),
        });
        if (myAuthSeq !== authSessionSeq) {
          throw Object.assign(new Error("Session changed during token refresh."), { status: 401 });
        }
        if (!data || typeof data.access_token !== "string" || data.access_token.length === 0) {
          throw Object.assign(new Error("Malformed token response during refresh."), { status: 401 });
        }
        storeTokens(origin, data.access_token, data.refresh_token, { isRefresh: true });
        return data;
      } finally {
        if (refreshInFlight === flight) {
          refreshInFlight = null;
        }
      }
    })();
    refreshInFlight = flight;
    return flight.promise;
  }

  async function rotateRefreshToken() {
    let origin;
    try {
      origin = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }
    const myAuthSeq = authSessionSeq;
    try {
      await performTokenRefresh(origin);
      if (myAuthSeq !== authSessionSeq) return;
      showBanner("Rotated refresh token cleanly (single-use family preserved).", "ok");
      await loadAllAuthenticatedData(false);
    } catch (err) {
      if (myAuthSeq !== authSessionSeq) return;
      if (err.status === 401 || err.status === 400) {
        clearTokens();
        clearAuthenticatedDOM();
        updateAuthChrome(null);
      }
      showBanner(`Refresh rotation failed: ${err.message}`, "error");
    }
  }

  function clearTeamDetailDOM() {
    document.getElementById("team-detail-panel").style.display = "none";
    document.getElementById("team-detail-title").textContent = "Team Details";
    document.getElementById("team-seats-line").textContent = "";
    document.getElementById("team-members-tbody").innerHTML = "";
    document.getElementById("team-invites-tbody").innerHTML = "";
  }

  function clearOrgDetailDOM() {
    const panel = document.getElementById("org-detail-panel");
    if (panel) panel.style.display = "none";
    const title = document.getElementById("org-detail-title");
    if (title) title.textContent = "Organization Details";
    const scope = document.getElementById("org-detail-scope");
    if (scope) scope.textContent = "";
    const meta = document.getElementById("org-detail-meta");
    if (meta) meta.textContent = "";
    const mb = document.getElementById("org-members-tbody");
    if (mb) mb.innerHTML = "";
    const ib = document.getElementById("org-invites-tbody");
    if (ib) ib.innerHTML = "";
    const tb = document.getElementById("org-teams-tbody");
    if (tb) tb.innerHTML = "";
  }

  function clearAuthenticatedDOM() {
    authSessionSeq += 1;
    loadDataSeq += 1;
    entitlementSeq += 1;
    activeTeamId = null;
    requestedTeamId = null;
    teamDetailSeq += 1;
    activeOrgId = null;
    requestedOrgId = null;
    orgDetailSeq += 1;
    cachedOrgs = [];
    cachedTeams = [];
    isSignedIn = false;
    unlockedFeatures = new Set();
    billingOverview = null;
    activeCheckoutPlan = null;
    currentAccountEmail = "";
    stopSwipePolling();
    const swipeCard = document.getElementById("swipe-checkout-card");
    if (swipeCard) swipeCard.style.display = "none";
    renderActiveSwipePayment(null);
    renderBillingPayments([]);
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
    document.getElementById("ent-kid-badge").textContent = "";
    document.getElementById("ent-jwt-json").textContent = "";
    document.getElementById("sync-limits-line").textContent = "Sign in to inspect personal, organization, team, and history scopes.";
    document.getElementById("sync-tbody").innerHTML = `<tr><td colspan="6" class="null">Sign in to inspect sync scopes.</td></tr>`;
    document.getElementById("sync-etag-badge").textContent = "ETag: —";
    const incCard = document.getElementById("incoming-invites-card");
    if (incCard) incCard.style.display = "none";
    const orgsBody = document.getElementById("orgs-tbody");
    if (orgsBody) orgsBody.innerHTML = `<tr><td colspan="7" class="null">Sign in to view or create organizations.</td></tr>`;
    document.getElementById("teams-tbody").innerHTML = `<tr><td colspan="6" class="null">Sign in to view or create teams.</td></tr>`;
    clearOrgDetailDOM();
    clearTeamDetailDOM();
    document.getElementById("share-limits-badge").textContent = "Limits: —";
    document.getElementById("shares-tbody").innerHTML = `<tr><td colspan="6" class="null">Sign in to manage share links.</td></tr>`;
    document.getElementById("created-share-callout").style.display = "none";
    document.getElementById("created-share-token").textContent = "";
    document.getElementById("created-share-viewer-link").href = "share.html";
    renderFeatureGrid();
    activatePane("overview");
  }

  async function signOut() {
    const tokenOrigin = safeLocalGet(STORAGE_TOKEN_ORIGIN);
    const rt = tokenOrigin ? getRefreshToken(tokenOrigin) : "";
    // Clear local session state first so in-flight requests/refreshes immediately observe the authSessionSeq bump
    clearTokens();
    clearPkce();
    clearAuthenticatedDOM();
    updateAuthChrome(null);
    let serverRevoked = !rt;
    if (rt && tokenOrigin) {
      try {
        await apiFetch("/oauth/revoke", {
          method: "POST",
          noAuth: true,
          originOverride: tokenOrigin,
          headers: { "Content-Type": "application/x-www-form-urlencoded" },
          body: new URLSearchParams({ token: rt }).toString(),
        });
        serverRevoked = true;
      } catch {
        serverRevoked = false;
      }
    }
    if (serverRevoked) {
      showBanner("Signed out and revoked refresh token family.", "ok");
    } else {
      showBanner("Signed out locally, but server token revocation could not be confirmed.", "error");
    }
  }

  function updateAuthChrome(profile) {
    const signedIn = Boolean(profile);
    isSignedIn = signedIn;
    document.documentElement.classList.remove("portal-booting");
    document.documentElement.classList.toggle("portal-authed", signedIn);
    document.body.classList.toggle("portal-authed", signedIn);
    document.title = signedIn ? "Account Portal — QryBase" : "Sign In — QryBase";
    signinCard.style.display = "";
    userPill.style.display = "";
    refreshBtn.style.display = "";
    signoutBtn.style.display = "";
    refreshBtn.classList.toggle("is-hidden", !(signedIn && getRefreshToken()));
    if (signedIn) {
      userPill.textContent = profile.email || "";
      syncIdentityChrome(profile.email, profile.display_name, (profile.capabilities && profile.capabilities.profile) || currentServerProfile);
      setAuthHintCookie(true);
    } else {
      userPill.textContent = "";
      syncIdentityChrome("", "", "");
    }
  }

  function preHydrateFromCache() {
    let origin;
    try {
      origin = getOrigin();
    } catch {
      return false;
    }
    if (!getAccessToken(origin)) return false;
    const cached = loadCachedProfile(origin);
    document.documentElement.classList.remove("portal-booting");
    document.documentElement.classList.add("portal-authed");
    document.body.classList.add("portal-authed");
    document.title = "Account Portal — QryBase";
    isSignedIn = true;
    setAuthHintCookie(true);
    refreshBtn.classList.toggle("is-hidden", !getRefreshToken(origin));
    if (cached) {
      userPill.textContent = cached.email;
      syncIdentityChrome(cached.email, cached.display_name, cached.profile);
      document.getElementById("ov-email").textContent = cached.display_name
        ? `${cached.display_name} (${cached.email})`
        : cached.email;
      if (cached.account_id) {
        const accEl = document.getElementById("ov-account-id");
        accEl.textContent = cached.account_id;
        accEl.dataset.rawId = cached.account_id;
      }
      if (cached.profile) {
        document.getElementById("ov-profile").textContent = cached.profile === "selfhosted" ? "Self-Hosted" : "QryBase Cloud";
        profileBadge.className = cached.profile === "selfhosted"
          ? "badge mono portal-topbar-authed"
          : "badge badge-warn mono portal-topbar-authed";
        profileBadge.textContent = cached.profile === "selfhosted" ? "Self-Hosted" : "Cloud";
      }
      currentAccountEmail = cached.email;
      if (cached.profile) currentServerProfile = cached.profile;
    }
    const hashPane = (window.location.hash || "").replace(/^#/, "").toLowerCase();
    const savedPane = sessionStorage.getItem(STORAGE_ACTIVE_PANE);
    const initialPane = (hashPane === "teams" || hashPane === "orgs")
      ? "teams"
      : (hashPane && document.getElementById(`pane-${hashPane}`) ? hashPane : (savedPane || "overview"));
    activatePane(initialPane, { persist: false });
    return true;
  }

  // ================= Load Live Authenticated Portal Data =================
  async function loadAllAuthenticatedData(allowSilentRefresh = true) {
    let origin;
    try {
      origin = getOrigin();
    } catch {
      setSyncingState(false);
      clearAuthenticatedDOM();
      updateAuthChrome(null);
      return;
    }
    if (!getAccessToken(origin)) {
      setSyncingState(false);
      clearAuthenticatedDOM();
      updateAuthChrome(null);
      return;
    }
    const myAuthSeq = authSessionSeq;
    const myLoadSeq = ++loadDataSeq;
    setSyncingState(true);
    try {
      // Kick off all requests in parallel, but resolve /v2/me immediately so auth chrome never waits on slower panes.
      const mePromise = apiFetch("/v2/me", { originOverride: origin });
      const restPromise = Promise.all([
        apiFetch("/v2/devices", { originOverride: origin }),
        apiFetch("/v2/sync/scopes", { originOverride: origin }),
        apiFetch("/v2/orgs", { originOverride: origin }).catch(() => ({ data: { organizations: [] } })),
        apiFetch("/v2/teams", { originOverride: origin }),
        apiFetch("/v2/invitations", { originOverride: origin }).catch(() => ({ data: { invitations: [] } })),
        apiFetch("/v2/shares", { originOverride: origin }),
        apiFetch("/v2/share-limits", { originOverride: origin }),
      ]);

      const meRes = await mePromise;
      if (myAuthSeq !== authSessionSeq || myLoadSeq !== loadDataSeq) return;
      saveCachedProfile(origin, meRes.data);
      updateAuthChrome(meRes.data);
      renderOverview(meRes.data);

      const [devRes, syncRes, orgsRes, teamsRes, invRes, sharesRes, limRes] = await restPromise;
      if (myAuthSeq !== authSessionSeq || myLoadSeq !== loadDataSeq) return;

      renderDevices((devRes.data && devRes.data.devices) || []);
      renderSyncScopes(syncRes.data || {}, syncRes.resp.headers.get("ETag") || "—");
      renderIncomingInvitations((invRes.data && invRes.data.invitations) || []);
      renderOrganizations((orgsRes.data && orgsRes.data.organizations) || []);
      renderTeams((teamsRes.data && teamsRes.data.teams) || []);
      renderShares((sharesRes.data && sharesRes.data.shares) || [], limRes.data);
      await loadBillingOverview();
      setSyncingState(false);
    } catch (err) {
      if (myAuthSeq !== authSessionSeq || myLoadSeq !== loadDataSeq) return;
      if (err.status === 401) {
        if (allowSilentRefresh && getRefreshToken(origin)) {
          try {
            await performTokenRefresh(origin);
            await loadAllAuthenticatedData(false);
            return;
          } catch (refreshErr) {
            if (myAuthSeq !== authSessionSeq) return;
            if (refreshErr && refreshErr.status !== 401 && refreshErr.status !== 400) {
              setSyncingState(false);
              showBanner(`Failed to refresh session: ${refreshErr.message}`, "error");
              return;
            }
            // Fall through to full sign-out state cleanup below for terminal 400/401 refresh rejection.
          }
        }
        if (myAuthSeq !== authSessionSeq) return;
        setSyncingState(false);
        clearTokens();
        clearAuthenticatedDOM();
        updateAuthChrome(null);
        showBanner("Session expired — please sign in again.", "error");
      } else {
        setSyncingState(false);
        document.documentElement.classList.remove("portal-booting");
        showBanner(`Failed to load portal data: ${err.message}`, "error");
      }
    }
  }

  const FEATURE_META = {
    compare_sync: { title: "Schema & Data Compare", desc: "Diff schemas or table rows safely", color: "blue" },
    data_rewind: { title: "Data Rewind", desc: "Point-in-time undo for accidental edits", color: "amber" },
    query_insights: { title: "Query Insights", desc: "EXPLAIN plan & bottleneck visualizer", color: "violet" },
    result_charts: { title: "Native Result Charts", desc: "Instant bar, line & pie visualizations", color: "emerald" },
    encrypted_export: { title: "Encrypted Exports", desc: "Zero-knowledge encrypted snapshots", color: "emerald" },
    env_var_references: { title: "Env Var References", desc: "Bind secrets cleanly from environment", color: "amber" },
    linked_folders: { title: "Linked Folders", desc: "Organize SQL files alongside connections", color: "blue" },
    team_catalog: { title: "Team Catalog", desc: "Publish vetted connections via Git", color: "violet" },
    icloud_sync: { title: "iCloud / Apple Sync", desc: "Native Apple device sync bridge", color: "blue" },
    service_sync: { title: "E2EE Cloud Sync", desc: "Suite qb1 encrypted multi-device sync", color: "emerald" },
    team_library: { title: "Shared Team Vaults", desc: "Role-based org & team connection vaults", color: "violet" },
    shared_links: { title: "Hosted Share Links", desc: "Expiring read-only SQL result snapshots", color: "blue" },
  };

  function renderOverview(me) {
    document.getElementById("ov-email").textContent = me.display_name
      ? `${me.display_name} (${me.email})`
      : me.email;
    const accEl = document.getElementById("ov-account-id");
    accEl.textContent = me.account_id;
    accEl.dataset.rawId = me.account_id;
    const caps = me.capabilities || {};
    const profLabel = caps.profile === "selfhosted" ? "Self-Hosted" : "QryBase Cloud";
    document.getElementById("ov-profile").textContent = profLabel;
    syncIdentityChrome(me.email, me.display_name, caps.profile);
    const maxDevVal = caps.max_devices_per_account !== undefined ? caps.max_devices_per_account : caps.max_devices;
    const maxDev = (maxDevVal == null || maxDevVal <= 0) ? "Unlimited devices" : `Up to ${maxDevVal} devices`;
    document.getElementById("ov-policies").textContent =
      `${maxDev} · Password Sync ${caps.password_sync ? "ON" : "OFF"} · Shares ${caps.shares_enabled ? "ON" : "OFF"}`;

    if (caps.profile === "selfhosted") {
      unlockedFeatures = new Set(ALL_12_FEATURES);
    }
    currentAccountEmail = me.email || "";
    currentServerProfile = caps.profile || currentServerProfile;
    renderFeatureGrid();
    renderPricing(lastPricingCatalog);
  }

  function renderFeatureGrid() {
    const container = document.getElementById("ov-features");
    container.innerHTML = "";
    for (const code of ALL_12_FEATURES) {
      const active = unlockedFeatures.has(code);
      const meta = FEATURE_META[code] || { title: FEATURE_LABELS[code] || code, desc: code, color: "emerald" };
      const card = document.createElement("div");
      card.className = "portal-feature-card";

      const left = document.createElement("div");
      left.className = "portal-feature-left";

      const dotIcon = document.createElement("span");
      dotIcon.className = `portal-tile-icon sm ${active ? meta.color : ""}`;
      dotIcon.style.width = "28px";
      dotIcon.style.height = "28px";
      if (!active) {
        dotIcon.style.background = "var(--qb-hover)";
        dotIcon.style.color = "var(--qb-muted)";
        dotIcon.style.borderColor = "var(--qb-border)";
      }
      dotIcon.innerHTML = active
        ? '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"/></svg>'
        : '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="11" width="18" height="11" rx="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>';

      const textWrap = document.createElement("div");
      textWrap.style.minWidth = "0";
      const titleEl = document.createElement("div");
      titleEl.className = "portal-feature-name";
      titleEl.textContent = meta.title;
      const descEl = document.createElement("div");
      descEl.className = "portal-feature-desc";
      descEl.textContent = meta.desc;
      textWrap.append(titleEl, descEl);
      left.append(dotIcon, textWrap);

      const pill = document.createElement("span");
      pill.className = `portal-status-pill ${active ? "on" : "off"}`;
      const sDot = document.createElement("span");
      sDot.className = "portal-status-dot";
      const sTxt = document.createElement("span");
      sTxt.textContent = active ? "Active" : (isSignedIn ? "Pro" : "Sign in");
      pill.append(sDot, sTxt);

      card.append(left, pill);
      container.appendChild(card);
    }
  }

  function renderDevices(devices) {
    document.getElementById("nav-device-count").textContent = String(devices.length);
    document.getElementById("devices-count-label").textContent = String(devices.length);
    const kpiDev = document.getElementById("kpi-devices");
    if (kpiDev) kpiDev.textContent = String(devices.length);
    const tbody = document.getElementById("devices-tbody");
    tbody.innerHTML = "";
    if (devices.length === 0) {
      tbody.innerHTML = `<tr><td colspan="6" class="null">No devices registered yet. Register one above to inspect its Ed25519 Entitlement JWT.</td></tr>`;
      return;
    }
    for (const d of devices) {
      const tr = document.createElement("tr");
      const devId = String(d && d.device_id ? d.device_id : "");
      const cells = [
        { text: (d && d.name) || "—" },
        { text: (d && d.platform) || "—" },
        { text: `${(d && d.os_version) || "—"} · v${(d && d.app_version) || "—"}` },
        { text: devId ? devId.slice(0, 13) + "…" : "—", title: devId },
        { text: formatUtcTimestamp(d && d.last_seen_at) },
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
      entBtn.disabled = !devId;
      entBtn.addEventListener("click", () => inspectDeviceEntitlement(devId));

      const revBtn = document.createElement("button");
      revBtn.className = "btn btn-sm btn-danger";
      revBtn.type = "button";
      revBtn.textContent = "Revoke";
      revBtn.disabled = !devId;
      revBtn.addEventListener("click", () => revokeDevice(devId));

      actTd.append(entBtn, revBtn);
      tr.appendChild(actTd);
      tbody.appendChild(tr);
    }
  }

  async function inspectDeviceEntitlement(deviceId) {
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try {
      reqOrigin = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }
    const myEntSeq = ++entitlementSeq;
    try {
      const { data } = await apiFetch(`/v2/devices/${encodeURIComponent(deviceId)}/entitlement`, {
        method: "POST",
        originOverride: reqOrigin,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ offline_requested: false }),
      });
      if (myAuthSeq !== authSessionSeq || myEntSeq !== entitlementSeq) return;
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
      if (myAuthSeq !== authSessionSeq || myEntSeq !== entitlementSeq) return;
      showBanner(`Entitlement issuance failed: ${err.message}`, "error");
    }
  }

  async function revokeDevice(deviceId) {
    if (!deviceId) return;
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try {
      reqOrigin = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }
    try {
      await apiFetch(`/v2/devices/${encodeURIComponent(deviceId)}`, {
        method: "DELETE",
        originOverride: reqOrigin,
      });
      if (myAuthSeq !== authSessionSeq) return;
      showBanner(`Revoked device ${deviceId}.`, "ok");
      await loadAllAuthenticatedData();
    } catch (err) {
      if (myAuthSeq !== authSessionSeq) return;
      showBanner(`Revoke device failed: ${err.message}`, "error");
    }
  }

  function renderSyncScopes(syncResp, etag) {
    const scopes = syncResp.scopes || [];
    document.getElementById("nav-scope-count").textContent = String(scopes.length);
    const kpiSc = document.getElementById("kpi-scopes");
    if (kpiSc) kpiSc.textContent = String(scopes.length);
    document.getElementById("sync-etag-badge").textContent = `ETag: ${etag}`;
    const lim = syncResp.limits || {};
    document.getElementById("sync-limits-line").textContent =
      `Limits: ${lim.max_changes_per_push || 500} changes/push · ${Math.round((lim.max_record_bytes || 262144) / 1024)} KiB/record · Poll ${syncResp.poll_interval_seconds || 60}s`;
    const tbody = document.getElementById("sync-tbody");
    tbody.innerHTML = "";
    for (const sc of scopes) {
      const tr = document.createElement("tr");
      const typeLabel = sc.scope_type === "org"
        ? "Organization"
        : sc.scope_type === "team"
          ? "Team"
          : sc.scope_type === "personal"
            ? "Personal"
            : "History";
      [sc.scope, typeLabel, sc.role, String(sc.epoch), String(sc.horizon), sc.stopped ? "STOPPED" : "ACTIVE"].forEach((val, idx) => {
        const td = document.createElement("td");
        if (idx === 1) {
          const b = document.createElement("span");
          b.className = sc.scope_type === "org" || sc.scope_type === "team" ? "badge mono" : "badge badge-neutral mono";
          b.textContent = val;
          td.appendChild(b);
        } else {
          td.textContent = val;
        }
        if (idx === 5) td.style.color = sc.stopped ? "var(--qb-prod-accent)" : "var(--qb-emerald)";
        tr.appendChild(td);
      });
      tbody.appendChild(tr);
    }
  }

  function updateOrgTeamCountBadge() {
    const total = cachedOrgs.length + cachedTeams.length;
    const el = document.getElementById("nav-team-count");
    if (el) el.textContent = String(total);
    const kpiTeams = document.getElementById("kpi-teams");
    if (kpiTeams) kpiTeams.textContent = String(total);
  }

  function renderIncomingInvitations(invitations) {
    const card = document.getElementById("incoming-invites-card");
    const badge = document.getElementById("incoming-invites-badge");
    const tbody = document.getElementById("incoming-invites-tbody");
    const kpiSub = document.getElementById("kpi-teams-sub");
    if (kpiSub) {
      if (invitations && invitations.length > 0) {
        kpiSub.textContent = `${invitations.length} pending invite(s) →`;
        kpiSub.style.color = "var(--qb-emerald)";
      } else {
        kpiSub.textContent = "Shared team vaults →";
        kpiSub.style.color = "";
      }
    }
    if (!card || !tbody) return;
    tbody.innerHTML = "";
    if (!invitations || invitations.length === 0) {
      card.style.display = "none";
      return;
    }
    card.style.display = "block";
    if (badge) badge.textContent = `${invitations.length} pending`;
    for (const inv of invitations) {
      const tr = document.createElement("tr");
      const tdType = document.createElement("td");
      const typeBadge = document.createElement("span");
      typeBadge.className = "badge mono";
      typeBadge.textContent = inv.kind === "org" ? "ORG" : "TEAM";
      tdType.appendChild(typeBadge);

      const tdName = document.createElement("td");
      tdName.textContent = `${inv.target_name} (${inv.target_slug})`;

      const tdRole = document.createElement("td");
      tdRole.className = "mono";
      tdRole.textContent = inv.role;

      const tdBy = document.createElement("td");
      tdBy.textContent = inv.invited_by_email || "—";

      const tdAct = document.createElement("td");
      tdAct.style.display = "flex";
      tdAct.style.gap = "6px";

      const acceptBtn = document.createElement("button");
      acceptBtn.className = "btn btn-sm btn-primary";
      acceptBtn.type = "button";
      acceptBtn.textContent = "Accept";
      acceptBtn.addEventListener("click", () => respondToInvitation(inv, "accept"));

      const declineBtn = document.createElement("button");
      declineBtn.className = "btn btn-sm btn-danger";
      declineBtn.type = "button";
      declineBtn.textContent = "Decline";
      declineBtn.addEventListener("click", () => respondToInvitation(inv, "decline"));

      tdAct.append(acceptBtn, declineBtn);
      tr.append(tdType, tdName, tdRole, tdBy, tdAct);
      tbody.appendChild(tr);
    }
  }

  async function respondToInvitation(inv, action) {
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try {
      reqOrigin = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }
    try {
      await apiFetch(`/v2/invitations/${encodeURIComponent(inv.kind)}/${encodeURIComponent(inv.invitation_id)}/${action}`, {
        method: "POST",
        originOverride: reqOrigin,
      });
      if (myAuthSeq !== authSessionSeq) return;
      showBanner(
        action === "accept"
          ? `Joined ${inv.kind === "org" ? "organization" : "team"} "${inv.target_name}" — encrypted sync vault unlocked!`
          : `Declined invitation to "${inv.target_name}".`,
        "ok",
      );
      await loadAllAuthenticatedData();
    } catch (err) {
      if (myAuthSeq !== authSessionSeq) return;
      showBanner(`Invitation ${action} failed: ${err.message}`, "error");
    }
  }

  function renderOrganizations(orgs) {
    cachedOrgs = orgs || [];
    updateOrgTeamCountBadge();
    if (activeOrgId && !cachedOrgs.some((o) => o && o.organization_id === activeOrgId)) {
      activeOrgId = null;
      clearOrgDetailDOM();
    }
    if (requestedOrgId && !cachedOrgs.some((o) => o && o.organization_id === requestedOrgId)) {
      requestedOrgId = activeOrgId;
      orgDetailSeq += 1;
    }

    // Populate optional parent org selector on Create Team form
    const parentSel = document.getElementById("team-parent-org");
    if (parentSel) {
      const prev = parentSel.value;
      parentSel.innerHTML = `<option value="">Standalone Team</option>`;
      for (const o of cachedOrgs) {
        if (o.role === "owner" || o.role === "admin") {
          const opt = document.createElement("option");
          opt.value = o.organization_id;
          opt.textContent = `Org: ${o.name}`;
          parentSel.appendChild(opt);
        }
      }
      if (prev && Array.from(parentSel.options).some((opt) => opt.value === prev)) {
        parentSel.value = prev;
      }
    }

    const tbody = document.getElementById("orgs-tbody");
    if (!tbody) return;
    tbody.innerHTML = "";
    if (cachedOrgs.length === 0) {
      tbody.innerHTML = `<tr><td colspan="7" class="null">No organizations yet. Create one above to enable org-wide E2EE sync vaults and grouped teams.</td></tr>`;
      return;
    }
    for (const org of cachedOrgs) {
      const tr = document.createElement("tr");
      [
        org.name,
        org.slug,
        org.role,
        String(org.member_count ?? 1),
        String(org.team_count ?? 0),
        org.sync_scope || `org:${org.organization_id}`,
      ].forEach((val, idx) => {
        const td = document.createElement("td");
        if (idx === 1 || idx === 2 || idx === 5) td.className = "mono";
        td.textContent = val;
        tr.appendChild(td);
      });
      const act = document.createElement("td");
      const openBtn = document.createElement("button");
      openBtn.className = "btn btn-sm";
      openBtn.type = "button";
      openBtn.textContent = "Manage";
      openBtn.addEventListener("click", () => loadOrgDetail(org.organization_id));
      act.appendChild(openBtn);
      tr.appendChild(act);
      tbody.appendChild(tr);
    }
  }

  async function loadOrgDetail(orgId) {
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try {
      reqOrigin = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }
    const reqSeq = ++orgDetailSeq;
    requestedOrgId = orgId;
    try {
      const { data: det } = await apiFetch(`/v2/orgs/${encodeURIComponent(orgId)}`, {
        originOverride: reqOrigin,
      });
      if (reqSeq !== orgDetailSeq || myAuthSeq !== authSessionSeq || !det) return;
      activeOrgId = orgId;
      const org = det.organization;
      const isAdmin = org.role === "owner" || org.role === "admin";
      document.getElementById("org-detail-panel").style.display = "block";
      document.getElementById("org-detail-title").textContent = `${org.name} (${org.slug})`;
      document.getElementById("org-detail-scope").textContent = org.sync_scope;
      document.getElementById("org-detail-meta").textContent =
        `Your Role: ${org.role} · Members: ${(det.members || []).length} · Teams: ${(det.teams || []).length} · Password Sync: ${org.password_sync_enabled ? "ON" : "OFF"}`;

      const inviteForm = document.getElementById("invite-org-member-form");
      if (inviteForm) inviteForm.style.display = isAdmin ? "flex" : "none";
      const createTeamForm = document.getElementById("create-org-team-form");
      if (createTeamForm) createTeamForm.style.display = isAdmin ? "flex" : "none";

      // Members
      const mBody = document.getElementById("org-members-tbody");
      mBody.innerHTML = "";
      for (const m of det.members || []) {
        const tr = document.createElement("tr");
        const tdE = document.createElement("td"); tdE.textContent = m.email;
        const tdR = document.createElement("td");
        const tdA = document.createElement("td");
        if (isAdmin && m.email !== currentAccountEmail) {
          const sel = document.createElement("select");
          sel.className = "select";
          sel.style.padding = "3px 6px";
          sel.style.fontSize = "11.5px";
          const roles = org.role === "owner" ? ["owner", "admin", "editor", "viewer"] : ["admin", "editor", "viewer"];
          for (const r of roles) {
            const opt = document.createElement("option");
            opt.value = r;
            opt.textContent = r;
            if (r === m.role) opt.selected = true;
            sel.appendChild(opt);
          }
          sel.addEventListener("change", async () => {
            try {
              await apiFetch(`/v2/orgs/${encodeURIComponent(orgId)}/members/${encodeURIComponent(m.member_id)}`, {
                method: "PATCH",
                originOverride: reqOrigin,
                headers: { "Content-Type": "application/json" },
                body: JSON.stringify({ role: sel.value }),
              });
              showBanner(`Updated ${m.email} to ${sel.value}.`, "ok");
              await loadOrgDetail(orgId);
            } catch (err) {
              showBanner(`Update role failed: ${err.message}`, "error");
              await loadOrgDetail(orgId);
            }
          });
          tdR.appendChild(sel);

          const remBtn = document.createElement("button");
          remBtn.className = "btn btn-sm btn-danger";
          remBtn.type = "button";
          remBtn.textContent = "Remove";
          remBtn.addEventListener("click", async () => {
            try {
              await apiFetch(`/v2/orgs/${encodeURIComponent(orgId)}/members/${encodeURIComponent(m.member_id)}`, {
                method: "DELETE",
                originOverride: reqOrigin,
              });
              showBanner(`Removed ${m.email} from ${org.name}.`, "ok");
              await loadOrgDetail(orgId);
            } catch (err) {
              showBanner(`Remove member failed: ${err.message}`, "error");
            }
          });
          tdA.appendChild(remBtn);
        } else {
          tdR.className = "mono";
          tdR.textContent = m.role;
          tdA.className = "null";
          tdA.textContent = "—";
        }
        tr.append(tdE, tdR, tdA);
        mBody.appendChild(tr);
      }

      // Invitations
      const iBody = document.getElementById("org-invites-tbody");
      iBody.innerHTML = "";
      const invs = det.invitations || [];
      if (!isAdmin) {
        iBody.innerHTML = `<tr><td colspan="4" class="null">Owner or Admin role required to manage org invitations.</td></tr>`;
      } else if (invs.length === 0) {
        iBody.innerHTML = `<tr><td colspan="4" class="null">No pending org invitations.</td></tr>`;
      } else {
        for (const inv of invs) {
          const tr = document.createElement("tr");
          [inv.email, inv.role, "PENDING"].forEach((v) => {
            const td = document.createElement("td"); td.textContent = v; tr.appendChild(td);
          });
          const actTd = document.createElement("td");
          const btn = document.createElement("button");
          btn.className = "btn btn-sm btn-danger";
          btn.type = "button";
          btn.textContent = "Revoke";
          btn.addEventListener("click", async () => {
            try {
              await apiFetch(`/v2/orgs/${encodeURIComponent(orgId)}/invitations/${encodeURIComponent(inv.invitation_id)}`, {
                method: "DELETE",
                originOverride: reqOrigin,
              });
              showBanner(`Revoked org invitation for ${inv.email}.`, "ok");
              await loadOrgDetail(orgId);
            } catch (err) {
              showBanner(`Revoke org invitation failed: ${err.message}`, "error");
            }
          });
          actTd.appendChild(btn);
          tr.appendChild(actTd);
          iBody.appendChild(tr);
        }
      }

      // Nested Org Teams
      const tBody = document.getElementById("org-teams-tbody");
      tBody.innerHTML = "";
      const orgTeams = det.teams || [];
      if (orgTeams.length === 0) {
        tBody.innerHTML = `<tr><td colspan="5" class="null">No teams in this organization yet. Add one above.</td></tr>`;
      } else {
        for (const tm of orgTeams) {
          const tr = document.createElement("tr");
          [tm.name, tm.slug, String(tm.member_count ?? 1), tm.sync_scope].forEach((v, idx) => {
            const td = document.createElement("td");
            if (idx === 1 || idx === 3) td.className = "mono";
            td.textContent = v;
            tr.appendChild(td);
          });
          const tdAct = document.createElement("td");
          if (tm.is_member) {
            const mBtn = document.createElement("button");
            mBtn.className = "btn btn-sm";
            mBtn.type = "button";
            mBtn.textContent = "Manage Team";
            mBtn.addEventListener("click", () => loadTeamDetail(tm.team_id));
            tdAct.appendChild(mBtn);
          } else {
            tdAct.className = "null";
            tdAct.textContent = "Not a member";
          }
          tr.appendChild(tdAct);
          tBody.appendChild(tr);
        }
      }
    } catch (err) {
      if (reqSeq !== orgDetailSeq || myAuthSeq !== authSessionSeq) return;
      requestedOrgId = activeOrgId;
      showBanner(`Failed to load organization details: ${err.message}`, "error");
    }
  }

  function renderTeams(teams) {
    cachedTeams = teams || [];
    updateOrgTeamCountBadge();
    if (activeTeamId && !teams.some((tm) => tm && tm.team_id === activeTeamId)) {
      activeTeamId = null;
      clearTeamDetailDOM();
    }
    if (requestedTeamId && !teams.some((tm) => tm && tm.team_id === requestedTeamId)) {
      requestedTeamId = activeTeamId;
      teamDetailSeq += 1;
    }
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
        `team:${tm.team_id}`,
      ].forEach((val, idx) => {
        const td = document.createElement("td");
        if (idx === 1 || idx === 4) td.className = "mono";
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
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try {
      reqOrigin = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }
    const reqSeq = ++teamDetailSeq;
    requestedTeamId = teamId;
    try {
      const detRes = await apiFetch(`/v2/teams/${encodeURIComponent(teamId)}`, {
        originOverride: reqOrigin,
      });
      if (reqSeq !== teamDetailSeq || myAuthSeq !== authSessionSeq) return;
      let invs = [];
      let invForbidden = false;
      try {
        const invRes = await apiFetch(`/v2/teams/${encodeURIComponent(teamId)}/invitations`, {
          originOverride: reqOrigin,
        });
        invs = (invRes.data && invRes.data.invitations) || [];
      } catch (invErr) {
        if (invErr.status === 403) {
          invForbidden = true;
        } else {
          throw invErr;
        }
      }
      if (reqSeq !== teamDetailSeq || myAuthSeq !== authSessionSeq) return;

      activeTeamId = teamId;
      const det = detRes.data;
      document.getElementById("team-detail-panel").style.display = "block";
      document.getElementById("team-detail-title").textContent = `${det.team.name} (${det.team.slug})`;
      const seatLimitLabel = det.seats.unlimited || det.seats.seat_limit == null ? "Unlimited" : String(det.seats.seat_limit);
      document.getElementById("team-seats-line").textContent =
        `Seats used: ${det.seats.seats_used} · Available: ${det.seats.seats_available == null ? "∞" : det.seats.seats_available} · Limit: ${seatLimitLabel}`;

      const mBody = document.getElementById("team-members-tbody");
      mBody.innerHTML = "";
      const myMember = (det.members || []).find((m) => m.email === currentAccountEmail);
      const isTeamAdmin = myMember && (myMember.role === "owner" || myMember.role === "admin");
      for (const m of det.members || []) {
        const tr = document.createElement("tr");
        const tdE = document.createElement("td"); tdE.textContent = m.email;
        const tdR = document.createElement("td");
        const tdA = document.createElement("td");
        if (isTeamAdmin && m.email !== currentAccountEmail) {
          const sel = document.createElement("select");
          sel.className = "select";
          sel.style.padding = "3px 6px";
          sel.style.fontSize = "11.5px";
          const roles = myMember.role === "owner" ? ["owner", "admin", "editor", "viewer"] : ["admin", "editor", "viewer"];
          for (const r of roles) {
            const opt = document.createElement("option");
            opt.value = r;
            opt.textContent = r;
            if (r === m.role) opt.selected = true;
            sel.appendChild(opt);
          }
          sel.addEventListener("change", async () => {
            try {
              await apiFetch(`/v2/teams/${encodeURIComponent(teamId)}/members/${encodeURIComponent(m.member_id)}`, {
                method: "PATCH",
                originOverride: reqOrigin,
                headers: { "Content-Type": "application/json" },
                body: JSON.stringify({ role: sel.value }),
              });
              showBanner(`Updated ${m.email} to ${sel.value}.`, "ok");
              await loadTeamDetail(teamId);
            } catch (err) {
              showBanner(`Update member failed: ${err.message}`, "error");
              await loadTeamDetail(teamId);
            }
          });
          tdR.appendChild(sel);

          const remBtn = document.createElement("button");
          remBtn.className = "btn btn-sm btn-danger";
          remBtn.type = "button";
          remBtn.textContent = "Remove";
          remBtn.addEventListener("click", async () => {
            try {
              await apiFetch(`/v2/teams/${encodeURIComponent(teamId)}/members/${encodeURIComponent(m.member_id)}`, {
                method: "DELETE",
                originOverride: reqOrigin,
              });
              showBanner(`Removed ${m.email} from team.`, "ok");
              await loadTeamDetail(teamId);
            } catch (err) {
              showBanner(`Remove member failed: ${err.message}`, "error");
            }
          });
          tdA.appendChild(remBtn);
        } else {
          tdR.className = "mono";
          tdR.textContent = m.role;
          tdA.className = "null";
          tdA.textContent = "—";
        }
        tr.append(tdE, tdR, tdA);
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
          const expDate = inv && inv.expires_at ? new Date(inv.expires_at) : null;
          const isExpired = Boolean(expDate && Number.isFinite(expDate.getTime()) && expDate < new Date());
          const invStatus = inv && inv.accepted_at
            ? "ACCEPTED"
            : (isExpired ? "EXPIRED" : "PENDING");
          const tr = document.createElement("tr");
          [inv.email, inv.role, invStatus].forEach((v) => {
            const td = document.createElement("td"); td.textContent = v; tr.appendChild(td);
          });
          const actTd = document.createElement("td");
          if (invStatus === "PENDING" || invStatus === "EXPIRED") {
            const btn = document.createElement("button");
            btn.className = "btn btn-sm btn-danger";
            btn.type = "button";
            btn.textContent = "Revoke";
            btn.addEventListener("click", async () => {
              const revAuthSeq = authSessionSeq;
              let revOrigin;
              try {
                revOrigin = getOrigin();
              } catch (err) {
                showBanner(err.message, "error");
                return;
              }
              try {
                await apiFetch(`/v2/teams/${encodeURIComponent(teamId)}/invitations/${encodeURIComponent(inv.invitation_id)}`, {
                  method: "DELETE",
                  originOverride: revOrigin,
                });
                if (revAuthSeq !== authSessionSeq) return;
                showBanner(`Revoked invitation for ${inv.email}.`, "ok");
                if (requestedTeamId === teamId) {
                  await loadTeamDetail(teamId);
                }
              } catch (err) {
                if (revAuthSeq !== authSessionSeq) return;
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
      if (reqSeq !== teamDetailSeq || myAuthSeq !== authSessionSeq) return;
      requestedTeamId = activeTeamId;
      showBanner(`Failed to load team details: ${err.message}`, "error");
    }
  }

  function renderShares(shares, limits) {
    document.getElementById("nav-share-count").textContent = String(shares.length);
    if (limits) {
      const maxLinksLabel = (limits.max_links == null || limits.max_links <= 0) ? "∞" : String(limits.max_links);
      document.getElementById("share-limits-badge").textContent =
        `Active: ${limits.active_links} / ${maxLinksLabel} · Max ${Math.round((limits.max_snapshot_bytes || 8388608) / 1048576)} MiB`;
    }
    const tbody = document.getElementById("shares-tbody");
    tbody.innerHTML = "";
    if (shares.length === 0) {
      tbody.innerHTML = `<tr><td colspan="6" class="null">No share snapshots created yet.</td></tr>`;
      return;
    }
    for (const s of shares) {
      const tr = document.createElement("tr");
      const expDate = s && s.expires_at ? new Date(s.expires_at) : null;
      const isExpired = Boolean(expDate && Number.isFinite(expDate.getTime()) && expDate < new Date());
      const status = (s && s.revoked_at) ? "REVOKED" : (isExpired ? "EXPIRED" : "ACTIVE");
      [
        (s && s.title) || "—",
        s && s.password_protected ? "Password" : "Public",
        s && s.allow_download ? "Yes" : "No",
        formatUtcTimestamp(s && s.created_at),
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
          const myAuthSeq = authSessionSeq;
          let reqOrigin;
          try {
            reqOrigin = getOrigin();
          } catch (err) {
            showBanner(err.message, "error");
            return;
          }
          try {
            await apiFetch(`/v2/shares/${encodeURIComponent(s.share_id)}`, {
              method: "DELETE",
              originOverride: reqOrigin,
            });
            if (myAuthSeq !== authSessionSeq) return;
            showBanner(`Revoked share "${s.title}". Public links now return 410 Gone.`, "ok");
            await loadAllAuthenticatedData();
          } catch (err) {
            if (myAuthSeq !== authSessionSeq) return;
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
    pendingUntrustedOrigin = null;
    clearBanner();
    originInput.value = "https://api.qrybase.dev";
    checkServer();
  });

  document.getElementById("btn-check-server").addEventListener("click", () => {
    pendingUntrustedOrigin = null;
    clearBanner();
    checkServer();
  });
  document.getElementById("btn-reload-all").addEventListener("click", () => loadAllAuthenticatedData(true));
  const copyNativeTokenBtn = document.getElementById("btn-copy-native-token");
  if (copyNativeTokenBtn) {
    copyNativeTokenBtn.addEventListener("click", async () => {
      const tok = getAccessToken();
      if (!tok) {
        showBanner("Sign in first before copying a desktop sync token.", "error");
        return;
      }
      try {
        await navigator.clipboard.writeText(tok);
        showBanner("Copied session access token to clipboard — paste it in QryBase Desktop (Account → Orgs & Sync). Keep it private.", "ok");
      } catch {
        showBanner("Clipboard blocked by browser; please allow clipboard access and retry.", "error");
      }
    });
  }
  refreshBtn.addEventListener("click", rotateRefreshToken);
  signoutBtn.addEventListener("click", signOut);

  document.getElementById("signin-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const email = document.getElementById("signin-email").value.trim();
    if (!email) return;
    await startPKCESignIn(email);
  });

  if (googleSignInBtn) {
    googleSignInBtn.addEventListener("click", async () => {
      const email = document.getElementById("signin-email").value.trim();
      await startPKCESignIn(email, { provider: "google" });
    });
  }

  document.getElementById("register-device-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try {
      reqOrigin = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }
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
        originOverride: reqOrigin,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      if (myAuthSeq !== authSessionSeq) return;
      showBanner(`Registered device "${data.name}" (${data.device_id}).`, "ok");
      await loadAllAuthenticatedData();
    } catch (err) {
      if (myAuthSeq !== authSessionSeq) return;
      showBanner(`Register device failed: ${err.message}`, "error");
    }
  });

  const createOrgForm = document.getElementById("create-org-form");
  if (createOrgForm) {
    createOrgForm.addEventListener("submit", async (e) => {
      e.preventDefault();
      const myAuthSeq = authSessionSeq;
      let reqOrigin;
      try {
        reqOrigin = getOrigin();
      } catch (err) {
        showBanner(err.message, "error");
        return;
      }
      try {
        const name = document.getElementById("org-name").value.trim();
        const slug = document.getElementById("org-slug").value.trim().toLowerCase();
        const { data } = await apiFetch("/v2/orgs", {
          method: "POST",
          originOverride: reqOrigin,
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ name, slug }),
        });
        if (myAuthSeq !== authSessionSeq) return;
        document.getElementById("org-name").value = "";
        document.getElementById("org-slug").value = "";
        showBanner(`Created Organization "${data.name}" with E2EE sync scope ${data.sync_scope}.`, "ok");
        await loadAllAuthenticatedData();
        if (myAuthSeq !== authSessionSeq) return;
        await loadOrgDetail(data.organization_id);
      } catch (err) {
        if (myAuthSeq !== authSessionSeq) return;
        showBanner(`Create organization failed: ${err.message}`, "error");
      }
    });
  }

  const inviteOrgForm = document.getElementById("invite-org-member-form");
  if (inviteOrgForm) {
    inviteOrgForm.addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!activeOrgId) return;
      const orgId = activeOrgId;
      const myAuthSeq = authSessionSeq;
      let reqOrigin;
      try {
        reqOrigin = getOrigin();
      } catch (err) {
        showBanner(err.message, "error");
        return;
      }
      try {
        const email = document.getElementById("invite-org-email").value.trim();
        const role = document.getElementById("invite-org-role").value;
        await apiFetch(`/v2/orgs/${encodeURIComponent(orgId)}/invitations`, {
          method: "POST",
          originOverride: reqOrigin,
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ email, role }),
        });
        if (myAuthSeq !== authSessionSeq) return;
        document.getElementById("invite-org-email").value = "";
        showBanner(`Invited ${email} to organization as ${role}.`, "ok");
        if (requestedOrgId === orgId) {
          await loadOrgDetail(orgId);
        }
      } catch (err) {
        if (myAuthSeq !== authSessionSeq) return;
        showBanner(`Org invite failed: ${err.message}`, "error");
      }
    });
  }

  const createOrgTeamForm = document.getElementById("create-org-team-form");
  if (createOrgTeamForm) {
    createOrgTeamForm.addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!activeOrgId) return;
      const orgId = activeOrgId;
      const myAuthSeq = authSessionSeq;
      let reqOrigin;
      try {
        reqOrigin = getOrigin();
      } catch (err) {
        showBanner(err.message, "error");
        return;
      }
      try {
        const name = document.getElementById("org-team-name").value.trim();
        const slug = document.getElementById("org-team-slug").value.trim().toLowerCase();
        const { data } = await apiFetch(`/v2/orgs/${encodeURIComponent(orgId)}/teams`, {
          method: "POST",
          originOverride: reqOrigin,
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ name, slug }),
        });
        if (myAuthSeq !== authSessionSeq) return;
        document.getElementById("org-team-name").value = "";
        document.getElementById("org-team-slug").value = "";
        showBanner(`Added team "${data.name}" (team:${data.team_id}) to organization.`, "ok");
        await loadAllAuthenticatedData();
        if (myAuthSeq !== authSessionSeq) return;
        await loadOrgDetail(orgId);
      } catch (err) {
        if (myAuthSeq !== authSessionSeq) return;
        showBanner(`Create org team failed: ${err.message}`, "error");
      }
    });
  }

  document.getElementById("create-team-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try {
      reqOrigin = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }
    try {
      const name = document.getElementById("team-name").value.trim();
      const slug = document.getElementById("team-slug").value.trim().toLowerCase();
      const parentOrgId = (document.getElementById("team-parent-org") || {}).value || "";
      const path = parentOrgId
        ? `/v2/orgs/${encodeURIComponent(parentOrgId)}/teams`
        : "/v2/teams";
      const { data } = await apiFetch(path, {
        method: "POST",
        originOverride: reqOrigin,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name, slug }),
      });
      if (myAuthSeq !== authSessionSeq) return;
      document.getElementById("team-name").value = "";
      document.getElementById("team-slug").value = "";
      showBanner(`Created Team "${data.name}" with encrypted sync scope team:${data.team_id}.`, "ok");
      await loadAllAuthenticatedData();
      if (myAuthSeq !== authSessionSeq) return;
      await loadTeamDetail(data.team_id);
    } catch (err) {
      if (myAuthSeq !== authSessionSeq) return;
      showBanner(`Create team failed: ${err.message}`, "error");
    }
  });

  document.getElementById("invite-member-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!activeTeamId) return;
    const teamId = activeTeamId;
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try {
      reqOrigin = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }
    try {
      const email = document.getElementById("invite-email").value.trim();
      const role = document.getElementById("invite-role").value;
      await apiFetch(`/v2/teams/${encodeURIComponent(teamId)}/invitations`, {
        method: "POST",
        originOverride: reqOrigin,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ email, role }),
      });
      if (myAuthSeq !== authSessionSeq) return;
      showBanner(`Invited ${email} as ${role}.`, "ok");
      if (requestedTeamId === teamId) {
        const emailInp = document.getElementById("invite-email");
        if (emailInp.value.trim() === email) {
          emailInp.value = "";
        }
        await loadTeamDetail(teamId);
      }
    } catch (err) {
      if (myAuthSeq !== authSessionSeq) return;
      showBanner(`Invite failed: ${err.message}`, "error");
    }
  });

  document.getElementById("create-share-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try {
      reqOrigin = getOrigin();
    } catch (err) {
      showBanner(err.message, "error");
      return;
    }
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
            { name: "email", type_name: "text" },
            { name: "plan", type_name: "text" },
            { name: "mrr_cents", type_name: "int8" },
          ],
          rows: [
            ["maya@pixelhaven.dev", "team", 15000],
            ["liam@pixelhaven.dev", "pro", 900],
          ],
          truncated: false,
        },
      };
      if (pw) body.password = pw;

      const { data } = await apiFetch("/v2/shares", {
        method: "POST",
        originOverride: reqOrigin,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      });
      if (myAuthSeq !== authSessionSeq) return;
      const callout = document.getElementById("created-share-callout");
      callout.style.display = "block";
      document.getElementById("created-share-token").textContent = data.token;
      const viewerUrl = `share.html?origin=${encodeURIComponent(reqOrigin)}#token=${encodeURIComponent(data.token)}`;
      document.getElementById("created-share-viewer-link").href = viewerUrl;
      document.getElementById("new-share-pw").value = "";
      showBanner(`Created hosted share "${title}".`, "ok");
      await loadAllAuthenticatedData();
    } catch (err) {
      if (myAuthSeq !== authSessionSeq) return;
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

  document.querySelectorAll("[data-portal-billing]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const mode = btn.dataset.portalBilling === "monthly" ? "monthly" : "annual";
      currentBillingCadence = mode;
      sessionStorage.setItem(STORAGE_DESIRED_BILLING, mode);
      document.querySelectorAll("[data-portal-billing]").forEach((b) => {
        b.classList.toggle("active", b.dataset.portalBilling === mode);
      });
      renderPricing(lastPricingCatalog);
      updateSwipeCheckoutPreview();
    });
  });

  document.querySelectorAll("[data-portal-currency]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const curr = btn.dataset.portalCurrency === "MVR" ? "MVR" : "USD";
      currentBillingCurrency = curr;
      sessionStorage.setItem(STORAGE_DESIRED_CURRENCY, curr);
      document.querySelectorAll("[data-portal-currency]").forEach((b) => {
        b.classList.toggle("active", b.dataset.portalCurrency === curr);
      });
      renderPricing(lastPricingCatalog);
      updateSwipeCheckoutPreview();
    });
  });

  const swipeCloseBtn = document.getElementById("swipe-checkout-close");
  if (swipeCloseBtn) {
    swipeCloseBtn.addEventListener("click", () => {
      stopSwipePolling();
      activeCheckoutPlan = null;
      const card = document.getElementById("swipe-checkout-card");
      if (card) card.style.display = "none";
      renderActiveSwipePayment(null);
    });
  }

  const swipeMethodSel = document.getElementById("swipe-method-select");
  if (swipeMethodSel) {
    swipeMethodSel.addEventListener("change", updateSwipeCheckoutPreview);
  }
  const swipeSeatsInp = document.getElementById("swipe-seats-input");
  if (swipeSeatsInp) {
    swipeSeatsInp.addEventListener("input", updateSwipeCheckoutPreview);
  }
  const swipeCheckBtn = document.getElementById("swipe-pay-check-btn");
  if (swipeCheckBtn) {
    swipeCheckBtn.addEventListener("click", () => {
      if (activeSwipePayment && activeSwipePayment.id) {
        pollSwipePaymentStatus(activeSwipePayment.id, false);
      }
    });
  }
  const refreshBillingBtn = document.getElementById("btn-refresh-billing");
  if (refreshBillingBtn) {
    refreshBillingBtn.addEventListener("click", () => {
      loadBillingOverview();
    });
  }

  const swipeForm = document.getElementById("swipe-checkout-form");
  if (swipeForm) {
    swipeForm.addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!activeCheckoutPlan) return;
      const myAuthSeq = authSessionSeq;
      let reqOrigin;
      try {
        reqOrigin = getOrigin();
      } catch (err) {
        showBanner(err.message, "error");
        return;
      }
      const method = (document.getElementById("swipe-method-select") || {}).value || "LINK";
      const seats = activeCheckoutPlan === "team"
        ? Math.max(1, parseInt((document.getElementById("swipe-seats-input") || {}).value, 10) || 1)
        : 1;
      const vpa = ((document.getElementById("swipe-vpa-input") || {}).value || "").trim();
      const submitBtn = document.getElementById("swipe-checkout-submit");
      if (submitBtn) submitBtn.disabled = true;
      try {
        const body = {
          plan_id: activeCheckoutPlan,
          billing_interval: currentBillingCadence,
          seats,
          currency: currentBillingCurrency,
          payment_type: method,
        };
        if (method === "CONTACT") {
          body.recipient_vpa = vpa;
        }
        const { data } = await apiFetch("/v2/billing/checkout", {
          method: "POST",
          originOverride: reqOrigin,
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(body),
        });
        if (myAuthSeq !== authSessionSeq) return;
        if (data && data.payment) {
          renderActiveSwipePayment(data.payment);
          if (data.payment.status === "PENDING") {
            startSwipePolling(data.payment.id);
            showBanner(`Swipe payment created (${data.payment.reference || data.payment.short_code || "PENDING"}). Complete payment in Swipe to activate immediately.`, "ok");
          } else if (data.payment.status === "COMPLETED") {
            showBanner("Swipe payment completed and subscription activated!", "ok");
          }
          await loadBillingOverview();
        }
      } catch (err) {
        if (myAuthSeq !== authSessionSeq) return;
        showBanner(`Swipe checkout failed: ${err.message}`, "error");
      } finally {
        if (submitBtn) submitBtn.disabled = false;
      }
    });
  }

  function capturePlanIntentFromURL() {
    const params = new URLSearchParams(window.location.search);
    const plan = (params.get("plan") || "").toLowerCase();
    const billing = (params.get("billing") || "").toLowerCase();
    const currency = (params.get("currency") || "").toUpperCase();
    const tab = (params.get("tab") || "").toLowerCase();
    if (plan === "pro" || plan === "team" || plan === "free") {
      sessionStorage.setItem(STORAGE_DESIRED_PLAN, plan);
    }
    if (billing === "monthly" || billing === "annual") {
      sessionStorage.setItem(STORAGE_DESIRED_BILLING, billing);
    }
    if (currency === "USD" || currency === "MVR") {
      sessionStorage.setItem(STORAGE_DESIRED_CURRENCY, currency);
    }
    const savedBilling = sessionStorage.getItem(STORAGE_DESIRED_BILLING);
    if (savedBilling === "monthly" || savedBilling === "annual") {
      currentBillingCadence = savedBilling;
      document.querySelectorAll("[data-portal-billing]").forEach((b) => {
        b.classList.toggle("active", b.dataset.portalBilling === savedBilling);
      });
    }
    const savedCurrency = sessionStorage.getItem(STORAGE_DESIRED_CURRENCY);
    if (savedCurrency === "USD" || savedCurrency === "MVR") {
      currentBillingCurrency = savedCurrency;
      document.querySelectorAll("[data-portal-currency]").forEach((b) => {
        b.classList.toggle("active", b.dataset.portalCurrency === savedCurrency);
      });
    }
    const savedPlan = sessionStorage.getItem(STORAGE_DESIRED_PLAN);
    const note = document.getElementById("signin-plan-note");
    if (note && (savedPlan === "pro" || savedPlan === "team")) {
      const label = savedPlan === "team" ? "QryBase Team" : "QryBase Pro";
      const cadence = currentBillingCadence === "monthly" ? "Monthly" : "Annual";
      note.textContent = `Selected: ${label} (${cadence} · ${currentBillingCurrency} via Swipe) — sign in to continue`;
      note.style.display = "inline-flex";
    }
    return tab === "pricing" || savedPlan === "pro" || savedPlan === "team";
  }

  // Quick-jump buttons, account ID copy, Overview copy-token, and Portal Cmd+K Command Palette
  document.querySelectorAll("[data-jump-pane]").forEach((btn) => {
    btn.addEventListener("click", () => {
      activatePane(btn.dataset.jumpPane);
      if (btn.dataset.jumpPane === "teams") {
        const orgInp = document.getElementById("org-name");
        if (orgInp && btn.textContent.includes("New Org")) {
          setTimeout(() => orgInp.focus(), 60);
        }
      }
    });
  });

  const ovCopyTokenBtn = document.getElementById("ov-copy-token-btn");
  if (ovCopyTokenBtn) {
    ovCopyTokenBtn.addEventListener("click", () => {
      const nativeBtn = document.getElementById("btn-copy-native-token");
      if (nativeBtn) nativeBtn.click();
    });
  }

  const copyAccIdBtn = document.getElementById("btn-copy-account-id");
  if (copyAccIdBtn) {
    copyAccIdBtn.addEventListener("click", async () => {
      const accEl = document.getElementById("ov-account-id");
      const raw = (accEl && (accEl.dataset.rawId || accEl.textContent)) || "";
      if (!raw || raw === "—") return;
      try {
        await navigator.clipboard.writeText(raw.trim());
        showBanner("Account ID copied to clipboard.", "ok");
      } catch {
        showBanner("Could not copy Account ID.", "error");
      }
    });
  }

  (function initPortalCmdK() {
    const backdrop = document.getElementById("portal-cmdk");
    const input = document.getElementById("portal-cmdk-input");
    const list = document.getElementById("portal-cmdk-list");
    const trigger = document.getElementById("portal-cmdk-btn");
    if (!backdrop || !input || !list) return;

    const actions = [
      { label: "Overview", hint: "Account summary", run: () => activatePane("overview") },
      { label: "Connected Devices", hint: "Manage & revoke devices", run: () => activatePane("devices") },
      { label: "Encrypted Sync Vaults", hint: "Suite qb1 scopes", run: () => activatePane("sync") },
      { label: "Organizations & Teams", hint: "Workspaces & invites", run: () => activatePane("teams") },
      { label: "Shared Query Links", hint: "share.qrybase.dev", run: () => activatePane("shares") },
      { label: "Plan & Swipe Billing", hint: "USD / MVR subscriptions", run: () => activatePane("pricing") },
      { label: "Self-Host Setup & Discovery", hint: "OIDC & bootstrap", run: () => activatePane("bootstrap") },
      { label: "Copy Desktop App Token", hint: "Pair macOS / Linux / Windows", run: () => document.getElementById("btn-copy-native-token")?.click() },
      { label: "Refresh Portal Data", hint: "Sync now", run: () => loadAllAuthenticatedData() },
      { label: "Toggle Dark / Light Theme", hint: "Appearance", run: () => document.getElementById("theme-toggle")?.click() },
      { label: "Open Documentation", hint: "docs.qrybase.dev", run: () => window.open("docs.html", "_blank", "noopener") },
      { label: "Sign Out", hint: "Revoke session", run: () => signOut() },
    ];

    let activeIdx = 0;
    let filtered = actions;

    function render() {
      const q = (input.value || "").trim().toLowerCase();
      filtered = q ? actions.filter((a) => (a.label + " " + a.hint).toLowerCase().includes(q)) : actions;
      if (activeIdx >= filtered.length) activeIdx = 0;
      list.innerHTML = "";
      if (filtered.length === 0) {
        const empty = document.createElement("div");
        empty.style.padding = "14px 12px";
        empty.style.fontSize = "12.5px";
        empty.style.color = "var(--qb-muted)";
        empty.textContent = "No matching commands.";
        list.appendChild(empty);
        return;
      }
      filtered.forEach((item, idx) => {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "portal-cmdk-item" + (idx === activeIdx ? " active" : "");
        const left = document.createElement("span");
        left.textContent = item.label;
        const right = document.createElement("span");
        right.className = "portal-cmdk-item-hint";
        right.textContent = item.hint;
        btn.append(left, right);
        btn.addEventListener("click", () => { close(); item.run(); });
        list.appendChild(btn);
      });
    }

    function open() {
      if (!isSignedIn) return;
      backdrop.classList.add("open");
      input.value = "";
      activeIdx = 0;
      render();
      setTimeout(() => input.focus(), 10);
    }
    function close() {
      backdrop.classList.remove("open");
    }

    if (trigger) trigger.addEventListener("click", open);
    backdrop.addEventListener("click", (e) => { if (e.target === backdrop) close(); });
    input.addEventListener("input", () => { activeIdx = 0; render(); });
    input.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown") { e.preventDefault(); activeIdx = (activeIdx + 1) % Math.max(1, filtered.length); render(); }
      else if (e.key === "ArrowUp") { e.preventDefault(); activeIdx = (activeIdx - 1 + Math.max(1, filtered.length)) % Math.max(1, filtered.length); render(); }
      else if (e.key === "Enter" && filtered[activeIdx]) { e.preventDefault(); const fn = filtered[activeIdx].run; close(); fn(); }
      else if (e.key === "Escape") { close(); }
    });
    document.addEventListener("keydown", (e) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k" && isSignedIn) {
        e.preventDefault();
        if (backdrop.classList.contains("open")) close();
        else open();
      } else if (e.key === "Escape" && backdrop.classList.contains("open")) {
        close();
      }
    });
  })();

  // Cross-tab sign-out / sign-in synchronization
  window.addEventListener("storage", (ev) => {
    if (ev.key === STORAGE_ACCESS && !ev.newValue && isSignedIn) {
      clearAuthenticatedDOM();
      updateAuthChrome(null);
      showBanner("Signed out in another tab.", "info");
    } else if (ev.key === STORAGE_ACCESS && ev.newValue && !isSignedIn) {
      preHydrateFromCache();
      loadAllAuthenticatedData();
    }
  });

  // Boot sequence (zero-flash: pre-hydrate from cache immediately, run checkServer + /v2/me in parallel)
  (async () => {
    clearBanner();
    const openPricingAfterAuth = capturePlanIntentFromURL();
    if (!hasOAuthCallback) {
      preHydrateFromCache();
    }
    await handleOAuthCallbackIfPresent();
    if (hasOAuthCallback) {
      preHydrateFromCache();
    }
    await Promise.all([
      checkServer(),
      loadAllAuthenticatedData(),
    ]);
    document.documentElement.classList.remove("portal-booting");
    if (isSignedIn && openPricingAfterAuth) {
      activatePane("pricing");
      const savedPlan = sessionStorage.getItem(STORAGE_DESIRED_PLAN);
      if ((savedPlan === "pro" || savedPlan === "team") && currentServerProfile !== "selfhosted") {
        openSwipeCheckout(savedPlan);
      }
    }
    if (pendingUntrustedOrigin) {
      showUntrustedOriginPrompt(pendingUntrustedOrigin);
    }
  })();
})();
