(() => {
  "use strict";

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
  const STORAGE_ACTIVE_WS = "qb_portal_active_ws";
  const STORAGE_THEME = "qb_theme";
  const STORAGE_PKCE_VERIFIER = "qb_portal_pkce_verifier";
  const STORAGE_PKCE_STATE = "qb_portal_pkce_state";
  const STORAGE_PKCE_ORIGIN = "qb_portal_pkce_origin";
  const STORAGE_DESIRED_PLAN = "qb_portal_desired_plan";
  const STORAGE_DESIRED_BILLING = "qb_portal_desired_billing";
  const STORAGE_DESIRED_CURRENCY = "qb_portal_desired_currency";
  const AUTH_HINT_COOKIE = "qb_authed";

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

  const FEATURE_META = {
    compare_sync: { title: "Schema & Data Compare", desc: "Diff schemas or table rows safely" },
    data_rewind: { title: "Data Rewind", desc: "Point-in-time undo for accidental edits" },
    query_insights: { title: "Query Insights", desc: "EXPLAIN plan & bottleneck visualizer" },
    result_charts: { title: "Native Result Charts", desc: "Instant bar, line & pie visualizations" },
    encrypted_export: { title: "Encrypted Exports", desc: "Zero-knowledge encrypted snapshots" },
    env_var_references: { title: "Env Var References", desc: "Bind secrets cleanly from environment" },
    linked_folders: { title: "Linked Folders", desc: "Organize SQL files alongside connections" },
    team_catalog: { title: "Team Catalog", desc: "Publish vetted connections via Git" },
    icloud_sync: { title: "iCloud / Apple Sync", desc: "Native Apple device sync bridge" },
    service_sync: { title: "E2EE Cloud Sync", desc: "Suite qb1 encrypted multi-device sync" },
    team_library: { title: "Shared Team Vaults", desc: "Role-based org & team connection vaults" },
    shared_links: { title: "Hosted Share Links", desc: "Expiring read-only SQL result snapshots" },
  };

  const PLAN_META = {
    free: {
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

  const PANE_TITLES = {
    overview: "Overview",
    members: "Members",
    teams: "Teams",
    devices: "Devices",
    sync: "Sync Vaults",
    shares: "Shared Links",
    security: "Security",
    pricing: "Billing",
    bootstrap: "Self-Host",
    superadmin: "Superadmin",
  };

  function el(id) { return document.getElementById(id); }
  function safeLocalGet(key) { try { return window.localStorage.getItem(key); } catch { return null; } }
  function safeLocalSet(key, val) { try { window.localStorage.setItem(key, val); } catch {} }
  function safeLocalRemove(key) { try { window.localStorage.removeItem(key); } catch {} }

  function slugify(str) {
    return String(str || "")
      .toLowerCase()
      .trim()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 48);
  }

  function formatUtcTimestamp(raw) {
    if (!raw) return "—";
    const dt = new Date(raw);
    return Number.isFinite(dt.getTime()) ? dt.toISOString().slice(0, 16).replace("T", " ") + " UTC" : "—";
  }

  function computeInitials(label, fallback = "Q") {
    const src = String(label || fallback).trim();
    const parts = src.split(/[\s@._-]+/).filter(Boolean);
    if (parts.length >= 2) return (parts[0][0] + parts[1][0]).toUpperCase();
    return src.slice(0, 2).toUpperCase() || fallback;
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
    } catch { return null; }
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
      is_superadmin: Boolean(me.is_superadmin),
    }));
  }

  function clearCachedProfile() {
    safeLocalRemove(STORAGE_PROFILE_CACHE);
  }

  function setGoogleButtonVisible(enabled, originForCache) {
    document.documentElement.classList.toggle("portal-google-ready", Boolean(enabled));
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

  function validateOrigin(raw) {
    const trimmed = (raw || "").trim().replace(/\/+$/, "");
    let u;
    try { u = new URL(trimmed); } catch { return null; }
    if ((u.pathname && u.pathname !== "/") || u.search || u.hash || u.username || u.password) return null;
    const host = u.hostname.toLowerCase();
    const isLoopback = host === "localhost" || host === "127.0.0.1" || host === "[::1]" || host === "::1";
    if (u.protocol !== "https:" && !(u.protocol === "http:" && isLoopback)) return null;
    return u.origin;
  }

  function resolveDefaultOrigin() {
    const host = window.location.hostname.toLowerCase();
    if (host === "account.qrybase.dev" || host === "qrybase.dev") return "https://api.qrybase.dev";
    if (host === "127.0.0.1" || host === "localhost") return "http://127.0.0.1:8080";
    if (window.location.protocol === "https:" || window.location.protocol === "http:") return window.location.origin;
    return "https://api.qrybase.dev";
  }

  // DOM References
  const originInput = el("portal-origin");
  const healthPill = el("server-health-pill");
  const userPill = el("portal-user-pill");
  const refreshBtn = el("portal-refresh-btn");
  const signoutBtn = el("portal-signout-btn");
  const googleSignInBtn = el("btn-google-signin");
  const bannerEl = el("portal-banner");
  const sidebarEl = el("portal-sidebar");
  const sidebarToggle = el("sidebar-toggle");
  const navBackdrop = el("nav-backdrop");
  const wsPopover = el("ws-popover");
  const wsSwitcherBtn = el("ws-switcher-btn");
  const topbarWsBtn = el("topbar-ws-btn");

  // Application State
  let activePane = "overview";
  let activeMemberTab = "active";
  // activeWorkspace: { kind: "personal" } | { kind: "org", id } | { kind: "team", id }
  let activeWorkspace = loadSavedWorkspace();
  let cachedMe = null;
  let cachedDevices = [];
  let cachedSyncResp = { scopes: [], limits: {} };
  let cachedOrgs = [];
  let cachedTeams = [];
  let cachedShares = [];
  let cachedShareLimits = null;
  let cachedInvitations = [];
  let activeWorkspaceDetail = null; // { kind: "org"|"team", data, invForbidden }
  let detailFetchSeq = 0;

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
  let isSuperadmin = false;
  let activeSuperadminTab = "adjustments";
  let cachedUserInvoices = [];
  let cachedAdminAdjustments = [];
  let cachedAdminInvoices = [];
  let cachedAdminAccounts = [];
  let cachedAdminOrgs = [];
  let cachedAdminAccess = null;

  function loadSavedWorkspace() {
    try {
      const raw = safeLocalGet(STORAGE_ACTIVE_WS);
      if (!raw) return { kind: "personal" };
      const parsed = JSON.parse(raw);
      if (parsed && (parsed.kind === "org" || parsed.kind === "team") && parsed.id) {
        return { kind: parsed.kind, id: String(parsed.id) };
      }
    } catch {}
    return { kind: "personal" };
  }

  function saveWorkspaceSelection(ws) {
    activeWorkspace = ws;
    safeLocalSet(STORAGE_ACTIVE_WS, JSON.stringify(ws));
  }

  // Origin resolution
  const urlParams = new URLSearchParams(window.location.search);
  const queryOrigin = validateOrigin(urlParams.get("origin"));
  const savedOrigin = validateOrigin(safeLocalGet(STORAGE_ORIGIN) || sessionStorage.getItem(STORAGE_ORIGIN));
  const defaultOrigin = resolveDefaultOrigin();
  const hasOAuthCallback = Boolean(urlParams.get("code") || urlParams.get("error"));

  let pendingUntrustedOrigin = null;
  if (hasOAuthCallback) {
    originInput.value = savedOrigin || defaultOrigin;
  } else if (queryOrigin && queryOrigin !== defaultOrigin && queryOrigin !== savedOrigin) {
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
    if (!valid) throw new Error("Server origin must be https://host[:port] (or loopback http://) with no path.");
    return valid;
  }

  // Theme & Mobile Drawer Controls (portal.html does not load marketing site.js)
  const themeToggleBtn = el("theme-toggle");
  if (themeToggleBtn) {
    themeToggleBtn.addEventListener("click", () => {
      const isLight = document.documentElement.getAttribute("data-theme") === "light";
      if (isLight) {
        document.documentElement.removeAttribute("data-theme");
        safeLocalSet(STORAGE_THEME, "dark");
      } else {
        document.documentElement.setAttribute("data-theme", "light");
        safeLocalSet(STORAGE_THEME, "light");
      }
    });
  }

  function setDrawerOpen(open) {
    if (!sidebarEl) return;
    sidebarEl.classList.toggle("drawer-open", Boolean(open));
    navBackdrop?.classList.toggle("open", Boolean(open));
    sidebarToggle?.setAttribute("aria-expanded", String(Boolean(open)));
  }
  sidebarToggle?.addEventListener("click", () => {
    setDrawerOpen(!sidebarEl.classList.contains("drawer-open"));
  });
  navBackdrop?.addEventListener("click", () => setDrawerOpen(false));

  // Native <dialog> Modals
  function openModal(id) {
    const dlg = el(id);
    if (!dlg || typeof dlg.showModal !== "function") return;
    closeWorkspacePopover();
    dlg.showModal();
    const firstInput = dlg.querySelector("input:not([type=hidden]), select, textarea");
    if (firstInput) setTimeout(() => firstInput.focus(), 20);
  }
  function closeModal(id) {
    const dlg = el(id);
    if (dlg && dlg.open) dlg.close();
  }
  document.querySelectorAll("[data-close-modal]").forEach((btn) => {
    btn.addEventListener("click", () => closeModal(btn.dataset.closeModal));
  });
  document.querySelectorAll("dialog.p-modal").forEach((dlg) => {
    dlg.addEventListener("click", (e) => {
      if (e.target === dlg) dlg.close();
    });
  });

  // Auto-slug helpers for Create Org / Create Team modals
  function bindAutoSlug(nameId, slugId) {
    const nameEl = el(nameId);
    const slugEl = el(slugId);
    if (!nameEl || !slugEl) return;
    let manual = false;
    slugEl.addEventListener("input", () => {
      manual = slugEl.value.trim().length > 0;
    });
    nameEl.addEventListener("input", () => {
      if (!manual) slugEl.value = slugify(nameEl.value);
    });
    nameEl.form?.addEventListener("reset", () => { manual = false; });
  }
  bindAutoSlug("org-name", "org-slug");
  bindAutoSlug("team-name", "team-slug");

  // Token Helpers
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
    sessionStorage.removeItem(STORAGE_ACCESS);
    sessionStorage.removeItem(STORAGE_REFRESH);
    sessionStorage.removeItem(STORAGE_TOKEN_ORIGIN);
    setAuthHintCookie(true);
  }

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

  // Banners
  function showBanner(msg, kind = "info") {
    if (!bannerEl) return;
    bannerEl.style.display = "block";
    bannerEl.textContent = msg;
    bannerEl.className = kind === "error"
      ? "alert-banner alert-error"
      : (kind === "ok" ? "alert-banner alert-ok" : "alert-banner");
  }

  function clearBanner() {
    if (!bannerEl) return;
    bannerEl.style.display = "none";
    bannerEl.textContent = "";
  }

  function showUntrustedOriginPrompt(candidateOrigin) {
    bannerEl.style.display = "block";
    bannerEl.className = "alert-banner";
    bannerEl.textContent = "";
    const wrap = document.createElement("div");
    wrap.style.cssText = "display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:10px;";
    const msg = document.createElement("span");
    msg.textContent = `URL requested switching server origin to ${candidateOrigin}. Only confirm if you trust this server.`;
    const actions = document.createElement("div");
    actions.style.cssText = "display:flex;gap:8px;";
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

  // ================= Workspace / Org / Team Switcher =================
  function resolveActiveWorkspaceMeta() {
    if (activeWorkspace.kind === "org") {
      const org = cachedOrgs.find((o) => o.organization_id === activeWorkspace.id);
      if (org) {
        return {
          kind: "org",
          id: org.organization_id,
          name: org.name,
          slug: org.slug,
          role: org.role || "member",
          sub: `Organization · ${org.role || "member"}`,
          avatar: computeInitials(org.name, "O"),
          org,
        };
      }
    } else if (activeWorkspace.kind === "team") {
      const tm = cachedTeams.find((t) => t.team_id === activeWorkspace.id);
      if (tm) {
        return {
          kind: "team",
          id: tm.team_id,
          name: tm.name,
          slug: tm.slug,
          role: tm.role || "member",
          sub: "Team vault",
          avatar: computeInitials(tm.name, "T"),
          team: tm,
        };
      }
    }
    return {
      kind: "personal",
      id: "personal",
      name: "Personal",
      slug: "personal",
      role: "owner",
      sub: currentServerProfile === "selfhosted" ? "Self-Hosted account" : "Personal account",
      avatar: computeInitials((cachedMe && (cachedMe.display_name || cachedMe.email)) || currentAccountEmail || "Personal", "P"),
    };
  }

  function validateWorkspaceSelection() {
    if (activeWorkspace.kind === "org" && !cachedOrgs.some((o) => o.organization_id === activeWorkspace.id)) {
      saveWorkspaceSelection({ kind: "personal" });
    } else if (activeWorkspace.kind === "team" && !cachedTeams.some((t) => t.team_id === activeWorkspace.id)) {
      saveWorkspaceSelection({ kind: "personal" });
    }
  }

  function updateWorkspaceChrome() {
    const meta = resolveActiveWorkspaceMeta();
    const swName = el("ws-switcher-name");
    const swRole = el("ws-switcher-role");
    const swAv = el("ws-switcher-avatar");
    const topLabel = el("topbar-ws-label");
    if (swName) swName.textContent = meta.name;
    if (swRole) swRole.textContent = meta.sub;
    if (swAv) swAv.textContent = meta.avatar;
    if (topLabel) topLabel.textContent = meta.name;

    // Contextual sidebar visibility
    const isPersonal = meta.kind === "personal";
    const isOrg = meta.kind === "org";
    const isTeam = meta.kind === "team";

    const scopeHeading = el("nav-scope-heading");
    if (scopeHeading) {
      scopeHeading.textContent = isPersonal ? "Personal" : (isOrg ? "Organization" : "Team");
    }
    const teamsLabel = el("nav-teams-label");
    if (teamsLabel) {
      teamsLabel.textContent = isPersonal ? "Organizations & Teams" : "Teams";
    }

    document.querySelectorAll(".portal-nav-btn[data-scope-only]").forEach((btn) => {
      const only = btn.dataset.scopeOnly;
      const show = (only === "personal" && isPersonal) || (only === "org-team" && (isOrg || isTeam));
      btn.classList.toggle("is-hidden", !show);
    });
    // Hide Teams nav when already scoped inside a specific Team
    const teamsNavBtn = document.querySelector('.portal-nav-btn[data-pane="teams"]');
    if (teamsNavBtn) {
      teamsNavBtn.classList.toggle("is-hidden", isTeam);
    }

    // If current pane is now hidden for this workspace scope, fall back cleanly
    const currentBtn = document.querySelector(`.portal-nav-btn[data-pane="${activePane}"]`);
    if (currentBtn && currentBtn.classList.contains("is-hidden")) {
      activatePane(isPersonal ? "overview" : "members", { persist: false });
    }

    // Update Teams count badge contextually
    const teamCountEl = el("nav-team-count");
    if (teamCountEl) {
      if (isPersonal) {
        teamCountEl.textContent = String(cachedOrgs.length + cachedTeams.length);
      } else if (isOrg && activeWorkspaceDetail && activeWorkspaceDetail.kind === "org") {
        teamCountEl.textContent = String((activeWorkspaceDetail.data.teams || []).length);
      } else if (isOrg && meta.org && meta.org.team_count != null) {
        teamCountEl.textContent = String(meta.org.team_count);
      }
    }

    // Update Overview contextual header, metrics & CTAs
    renderOverviewWorkspaceContext();
  }

  function renderWorkspacePopover() {
    if (!wsPopover) return;
    wsPopover.innerHTML = "";
    const meta = resolveActiveWorkspaceMeta();

    function addGroupLabel(text) {
      const g = document.createElement("div");
      g.className = "ws-pop-group";
      g.textContent = text;
      wsPopover.appendChild(g);
    }

    function addItem({ label, rightText, active, nested, isCreate, onClick }) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "ws-pop-item" + (active ? " active" : "") + (nested ? " nested" : "") + (isCreate ? " ws-pop-create" : "");
      btn.setAttribute("role", "menuitem");
      const left = document.createElement("span");
      left.style.cssText = "overflow:hidden;text-overflow:ellipsis;white-space:nowrap;";
      left.textContent = label;
      btn.appendChild(left);
      if (rightText) {
        const r = document.createElement("span");
        r.className = "mono";
        r.style.cssText = "font-size:12px;color:var(--p-muted);flex-shrink:0;";
        r.textContent = rightText;
        btn.appendChild(r);
      } else if (active) {
        const chk = document.createElement("span");
        chk.textContent = "✓";
        chk.style.cssText = "font-weight:800;flex-shrink:0;";
        btn.appendChild(chk);
      }
      btn.addEventListener("click", () => {
        closeWorkspacePopover();
        onClick();
      });
      wsPopover.appendChild(btn);
    }

    addGroupLabel("Personal");
    addItem({
      label: "Personal account",
      active: meta.kind === "personal",
      onClick: () => selectWorkspace({ kind: "personal" }),
    });

    if (cachedOrgs.length > 0) {
      const div = document.createElement("div");
      div.className = "ws-pop-divider";
      wsPopover.appendChild(div);
      addGroupLabel("Organizations");
      for (const org of cachedOrgs) {
        const isActiveOrg = meta.kind === "org" && meta.id === org.organization_id;
        addItem({
          label: org.name,
          rightText: isActiveOrg ? "✓" : org.role,
          active: isActiveOrg,
          onClick: () => selectWorkspace({ kind: "org", id: org.organization_id }),
        });
        // Show child teams of this org if known
        const orgChildTeams = cachedTeams.filter((t) => t.organization_id === org.organization_id);
        for (const tm of orgChildTeams) {
          const isActiveTm = meta.kind === "team" && meta.id === tm.team_id;
          addItem({
            label: `↳ ${tm.name}`,
            rightText: isActiveTm ? "✓" : "team",
            active: isActiveTm,
            nested: true,
            onClick: () => selectWorkspace({ kind: "team", id: tm.team_id }),
          });
        }
      }
    }

    const standaloneTeams = cachedTeams.filter((t) => !t.organization_id || !cachedOrgs.some((o) => o.organization_id === t.organization_id));
    if (standaloneTeams.length > 0) {
      const div = document.createElement("div");
      div.className = "ws-pop-divider";
      wsPopover.appendChild(div);
      addGroupLabel("Teams");
      for (const tm of standaloneTeams) {
        const isActiveTm = meta.kind === "team" && meta.id === tm.team_id;
        addItem({
          label: tm.name,
          rightText: isActiveTm ? "✓" : "team",
          active: isActiveTm,
          onClick: () => selectWorkspace({ kind: "team", id: tm.team_id }),
        });
      }
    }

    const divBottom = document.createElement("div");
    divBottom.className = "ws-pop-divider";
    wsPopover.appendChild(divBottom);
    addItem({
      label: "+ Create organization",
      isCreate: true,
      onClick: () => openModal("modal-create-org"),
    });
    addItem({
      label: "+ Create team",
      isCreate: true,
      onClick: () => openCreateTeamModal(),
    });
  }

  function openWorkspacePopover(anchorEl) {
    if (!wsPopover || !isSignedIn) return;
    renderWorkspacePopover();
    const rect = anchorEl.getBoundingClientRect();
    wsPopover.style.top = `${Math.min(window.innerHeight - 120, rect.bottom + 6)}px`;
    wsPopover.style.left = `${Math.max(12, Math.min(window.innerWidth - 280, rect.left))}px`;
    wsPopover.classList.add("open");
    wsSwitcherBtn?.setAttribute("aria-expanded", "true");
    topbarWsBtn?.setAttribute("aria-expanded", "true");
  }

  function closeWorkspacePopover() {
    if (!wsPopover) return;
    wsPopover.classList.remove("open");
    wsSwitcherBtn?.setAttribute("aria-expanded", "false");
    topbarWsBtn?.setAttribute("aria-expanded", "false");
  }

  wsSwitcherBtn?.addEventListener("click", (e) => {
    e.stopPropagation();
    if (wsPopover.classList.contains("open")) closeWorkspacePopover();
    else openWorkspacePopover(wsSwitcherBtn);
  });
  topbarWsBtn?.addEventListener("click", (e) => {
    e.stopPropagation();
    if (wsPopover.classList.contains("open")) closeWorkspacePopover();
    else openWorkspacePopover(topbarWsBtn);
  });
  document.addEventListener("click", (e) => {
    if (wsPopover && wsPopover.classList.contains("open") && !wsPopover.contains(e.target) && e.target !== wsSwitcherBtn && e.target !== topbarWsBtn) {
      closeWorkspacePopover();
    }
  });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && wsPopover && wsPopover.classList.contains("open")) {
      closeWorkspacePopover();
    }
  });

  async function selectWorkspace(ws, { targetPane } = {}) {
    saveWorkspaceSelection(ws);
    activeWorkspaceDetail = null;
    updateWorkspaceChrome();
    renderTeamsPane();
    renderSyncScopes(cachedSyncResp);
    if (targetPane) {
      activatePane(targetPane);
    } else if ((ws.kind === "org" || ws.kind === "team") && (activePane === "devices" || activePane === "shares")) {
      activatePane("members");
    }
    if (ws.kind === "org") {
      await fetchOrgDetail(ws.id);
    } else if (ws.kind === "team") {
      await fetchTeamDetail(ws.id);
    }
  }

  // ================= Navigation =================
  function activatePane(name, { persist = true } = {}) {
    const target = el(`pane-${name}`) ? name : "overview";
    activePane = target;
    document.querySelectorAll(".portal-nav-btn").forEach((b) => {
      b.classList.toggle("active", b.dataset.pane === target);
    });
    document.querySelectorAll(".portal-pane").forEach((p) => {
      p.classList.toggle("active", p.id === `pane-${target}`);
    });
    const crumb = el("portal-breadcrumb-label");
    if (crumb) {
      if (target === "teams" && activeWorkspace.kind === "personal") {
        crumb.textContent = "Organizations & Teams";
      } else {
        crumb.textContent = PANE_TITLES[target] || "Overview";
      }
    }
    if (persist) {
      try { sessionStorage.setItem(STORAGE_ACTIVE_PANE, target); } catch {}
    }
    if (target === "security" && isSignedIn) {
      loadSecurityData();
    }
    if (target === "superadmin" && isSuperadmin) {
      loadSuperadminData();
    }
    setDrawerOpen(false);
  }

  document.querySelectorAll(".portal-nav-btn").forEach((btn) => {
    btn.addEventListener("click", () => activatePane(btn.dataset.pane));
  });

  // Member underline tabs
  document.querySelectorAll("[data-member-tab]").forEach((btn) => {
    btn.addEventListener("click", () => {
      activeMemberTab = btn.dataset.memberTab === "pending" ? "pending" : "active";
      document.querySelectorAll("[data-member-tab]").forEach((b) => {
        b.classList.toggle("active", b.dataset.memberTab === activeMemberTab);
      });
      el("members-active-wrap")?.classList.toggle("is-hidden", activeMemberTab !== "active");
      el("members-pending-wrap")?.classList.toggle("is-hidden", activeMemberTab !== "pending");
    });
  });

  // ================= Server Health & Discovery =================
  async function checkServer() {
    const myCheckSeq = ++checkServerSeq;
    let origin;
    try {
      origin = getOrigin();
    } catch (err) {
      if (healthPill) { healthPill.className = "pill pill-danger mono"; healthPill.textContent = "Invalid Origin"; }
      showBanner(err.message, "error");
      return false;
    }
    const tokenOrigin = safeLocalGet(STORAGE_TOKEN_ORIGIN);
    if (tokenOrigin && tokenOrigin !== origin) {
      clearTokens();
      clearPkce();
      clearAuthenticatedDOM();
      updateAuthChrome(null);
    }
    safeLocalSet(STORAGE_ORIGIN, origin);
    if (healthPill) { healthPill.className = "pill mono"; healthPill.textContent = "Checking…"; }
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
      const prof = (hz.data && hz.data.profile) || "saas";
      const ver = (hz.data && hz.data.version) || "0.1.0";
      currentServerProfile = prof;
      if (healthPill) {
        healthPill.className = "pill pill-accent mono";
        healthPill.textContent = `Ready · ${(rz.data && rz.data.database) || "pg18"} · v${ver}`;
      }
      const discEl = el("discovery-json");
      if (discEl) discEl.textContent = JSON.stringify(oidc.data, null, 2);

      const keys = (jwks.data && jwks.data.keys) || [];
      const jc = el("ov-jwks-count");
      const jk = el("ov-jwks-kid");
      if (jc) jc.textContent = `${keys.length} key${keys.length === 1 ? "" : "s"}`;
      if (jk) jk.textContent = keys[0] ? `kid: ${keys[0].kid}` : "No signing keys";

      renderPricing(pricing.data);
      return true;
    } catch (err) {
      if (myCheckSeq !== checkServerSeq) return false;
      setGoogleButtonVisible(false);
      if (healthPill) { healthPill.className = "pill pill-danger mono"; healthPill.textContent = "Unreachable"; }
      const discEl = el("discovery-json");
      if (discEl) discEl.textContent = "Server unreachable.";
      showBanner(`Could not reach ${origin}: ${err.message}`, "error");
      return false;
    }
  }

  // ================= Billing & Swipe =================
  function stopSwipePolling() {
    if (swipePollTimer) { clearInterval(swipePollTimer); swipePollTimer = null; }
    swipePollCount = 0;
  }

  function formatMoney(amount, currency) {
    const val = Number(amount || 0);
    const formatted = val.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
    return currency === "MVR" ? `MVR ${formatted}` : `$${formatted} USD`;
  }

  function formatCents(cents, currency) {
    return formatMoney(Number(cents || 0) / 100, currency || "USD");
  }

  function parseListInput(raw) {
    return String(raw || "")
      .split(/[\s,;]+/)
      .map((s) => s.trim())
      .filter(Boolean);
  }

  function formatDisplayPrice(planId, cadence, currency) {
    if (planId === "free") return "$0";
    let usdMonth = 0;
    if (planId === "pro") usdMonth = cadence === "monthly" ? 9 : 7;
    else if (planId === "team") usdMonth = cadence === "monthly" ? 19 : 15;
    return currency === "MVR" ? `MVR ${Math.round(usdMonth * currentMvrPerUsd)}` : `$${usdMonth}`;
  }

  function computeCheckoutTotal(planId, cadence, seats, currency) {
    const s = planId === "team" ? Math.max(1, Math.min(500, parseInt(seats, 10) || 1)) : 1;
    let usd = 0;
    if (planId === "pro") usd = cadence === "monthly" ? 9 : 84;
    else if (planId === "team") usd = (cadence === "monthly" ? 19 : 180) * s;
    return currency === "MVR"
      ? Math.round(usd * currentMvrPerUsd * 100) / 100
      : Math.round(usd * 100) / 100;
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

  function planDisplayLabel(planId) {
    if (planId === "selfhosted") return "Self-Hosted";
    if (planId === "team") return "Team";
    if (planId === "pro") return "Pro";
    return "Free";
  }

  function updateSubscriptionSummary() {
    const planEl = el("sub-current-plan");
    const statusEl = el("sub-current-status");
    const detailEl = el("sub-current-detail");
    const gwPill = el("sub-gateway-pill");
    const historyCard = el("billing-history-card");
    const sum4 = el("sum-4-val");
    const sum4Note = el("sum-4-note");

    const planId = inferCurrentPlanId();
    const sub = billingOverview && billingOverview.subscription;
    if (sum4) sum4.textContent = planDisplayLabel(planId);
    if (sum4Note) sum4Note.textContent = planId === "selfhosted" ? "All features unlocked" : "Manage billing";

    if (!planEl || !statusEl || !detailEl) return;
    if (gwPill) {
      if (currentServerProfile === "selfhosted") gwPill.textContent = "Self-Hosted";
      else if (billingOverview && billingOverview.checkout_ready) gwPill.textContent = billingOverview.environment === "sandbox" ? "Swipe Sandbox" : "Swipe Live";
      else gwPill.textContent = "Swipe Pending";
    }
    if (historyCard) historyCard.style.display = currentServerProfile === "selfhosted" ? "none" : "block";

    if (planId === "selfhosted") {
      planEl.textContent = "Self-Hosted (Unlimited)";
      statusEl.textContent = "Unlocked";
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
    const titleEl = el("swipe-checkout-title");
    const seatsWrap = el("swipe-seats-wrap");
    const seatsInput = el("swipe-seats-input");
    const methodSelect = el("swipe-method-select");
    const vpaWrap = el("swipe-vpa-wrap");
    const totalEl = el("swipe-total-amount");
    const submitBtn = el("swipe-checkout-submit");
    const hintEl = el("swipe-checkout-hint");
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
        ? "Creates a verified Swipe payment request (USD or MVR) and activates immediately on confirmation."
        : "Configure Swipe merchant credentials on the server to process live checkouts.";
    }
  }

  function openSwipeCheckout(planId) {
    activeCheckoutPlan = planId;
    const card = el("swipe-checkout-card");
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
    } catch { return false; }
  }

  function renderActiveSwipePayment(payment) {
    activeSwipePayment = payment;
    const box = el("swipe-active-payment");
    const badge = el("swipe-pay-status-badge");
    const refLine = el("swipe-pay-ref-line");
    const openLink = el("swipe-pay-open-link");
    const qrBox = el("swipe-pay-qr-box");
    const helpText = el("swipe-pay-help-text");
    if (!box || !badge || !refLine || !openLink || !qrBox || !helpText) return;

    if (!payment) {
      box.style.display = "none";
      stopSwipePolling();
      return;
    }

    box.style.display = "block";
    badge.textContent = payment.status || "PENDING";
    badge.className = payment.status === "COMPLETED"
      ? "pill pill-accent mono"
      : (payment.status === "EXPIRED" || payment.status === "CANCELLED" ? "pill pill-danger mono" : "pill pill-warn mono");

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
      if (payment.qr_data && (/^iVBORw0KGgo/.test(payment.qr_data) || /^\/9j\//.test(payment.qr_data))) {
        const img = document.createElement("img");
        img.alt = "Swipe Payment QR Code";
        img.style.cssText = "max-width:210px;border-radius:8px;background:#FFFFFF;padding:8px;";
        const mime = payment.qr_data.startsWith("/9j/") ? "image/jpeg" : "image/png";
        img.src = `data:${mime};base64,${payment.qr_data}`;
        qrBox.appendChild(img);
      } else if (payment.qr_data) {
        const pre = document.createElement("pre");
        pre.className = "code-box mono";
        pre.textContent = payment.qr_data;
        qrBox.appendChild(pre);
      }
    } else {
      qrBox.style.display = "none";
    }

    if (payment.status === "COMPLETED") {
      helpText.textContent = "Payment confirmed by Swipe. Your subscription and entitlements are active.";
      stopSwipePolling();
    } else if (payment.status === "EXPIRED" || payment.status === "CANCELLED") {
      helpText.textContent = `This Swipe payment is ${payment.status.toLowerCase()}. Create a new payment request above.`;
      stopSwipePolling();
    } else if (payment.payment_type === "CONTACT") {
      helpText.textContent = `Payment request sent to ${payment.recipient_vpa || "your Swipe VPA"}. Approve it in the Swipe app…`;
    } else if (payment.payment_type === "QR") {
      helpText.textContent = `Scan or enter Short Code ${payment.short_code || "(see above)"} inside the Swipe app…`;
    } else {
      helpText.textContent = "Open the Swipe portal above to finish payment — checking status automatically…";
    }
  }

  async function pollSwipePaymentStatus(paymentID, silent = false) {
    if (!paymentID || !isSignedIn) return;
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try { reqOrigin = getOrigin(); } catch { return; }
    try {
      const { data } = await apiFetch(`/v2/billing/payments/${encodeURIComponent(paymentID)}`, { originOverride: reqOrigin });
      if (myAuthSeq !== authSessionSeq || !data) return;
      if (data.payment) renderActiveSwipePayment(data.payment);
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
      if (!silent && myAuthSeq === authSessionSeq) showBanner(`Status check failed: ${err.message}`, "error");
    }
  }

  function startSwipePolling(paymentID) {
    stopSwipePolling();
    if (!paymentID) return;
    swipePollCount = 0;
    swipePollTimer = setInterval(() => {
      swipePollCount += 1;
      if (!isSignedIn || swipePollCount > 120) { stopSwipePolling(); return; }
      pollSwipePaymentStatus(paymentID, true);
    }, 3500);
  }

  function renderBillingPayments(payments) {
    const tbody = el("billing-payments-tbody");
    if (!tbody) return;
    tbody.innerHTML = "";
    if (!payments || payments.length === 0) {
      tbody.innerHTML = `<tr><td colspan="7" class="cell-muted" style="text-align:center;padding:28px;">No Swipe payments yet.</td></tr>`;
      return;
    }
    for (const p of payments) {
      const tr = document.createElement("tr");
      const tdDate = document.createElement("td"); tdDate.className = "mono"; tdDate.textContent = formatUtcTimestamp(p.created_at).slice(0, 16);
      const tdPlan = document.createElement("td"); tdPlan.textContent = `${p.plan_id === "team" ? "Team" : "Pro"} (${p.billing_interval})${p.seats > 1 ? ` ×${p.seats}` : ""}`;
      const tdMethod = document.createElement("td"); tdMethod.className = "mono"; tdMethod.textContent = p.payment_type || "LINK";
      const tdRef = document.createElement("td"); tdRef.className = "mono"; tdRef.textContent = p.reference || p.short_code || p.id.slice(0, 8);
      const tdAmt = document.createElement("td"); tdAmt.className = "mono"; tdAmt.textContent = formatMoney(p.amount, p.currency);
      const tdStatus = document.createElement("td");
      const st = document.createElement("span");
      st.className = p.status === "COMPLETED" ? "pill pill-accent mono" : (p.status === "PENDING" ? "pill pill-warn mono" : "pill pill-danger mono");
      st.textContent = p.status;
      tdStatus.appendChild(st);
      const tdAct = document.createElement("td");
      tdAct.className = "cell-actions";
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
        tdAct.className = "cell-actions cell-muted";
        tdAct.textContent = "—";
      }
      tr.append(tdDate, tdPlan, tdMethod, tdRef, tdAmt, tdStatus, tdAct);
      tbody.appendChild(tr);
    }
  }

  async function loadBillingOverview() {
    if (!isSignedIn) return;
    let origin;
    try { origin = getOrigin(); } catch { return; }
    const myAuthSeq = authSessionSeq;
    try {
      const { data } = await apiFetch("/v2/billing/subscription", { originOverride: origin });
      if (myAuthSeq !== authSessionSeq || !data) return;
      billingOverview = data;
      if (typeof data.mvr_per_usd === "number" && data.mvr_per_usd > 0) currentMvrPerUsd = data.mvr_per_usd;
      if (data.subscription && Array.isArray(data.subscription.features) && currentServerProfile !== "selfhosted") {
        unlockedFeatures = new Set(data.subscription.features);
        renderFeatureGrid();
      }
      renderActiveAdjustmentSummary(data.active_adjustment || null);
      cachedUserInvoices = Array.isArray(data.invoices) ? data.invoices : [];
      renderUserInvoices(cachedUserInvoices);
      renderBillingPayments(data.payments || []);
      renderPricing(lastPricingCatalog);
      updateSwipeCheckoutPreview();
    } catch (err) {
      if (err && (err.status === 404 || err.status === 403)) {
        billingOverview = null;
        renderActiveAdjustmentSummary(null);
        try {
          const invRes = await apiFetch("/v2/billing/invoices", { originOverride: origin });
          cachedUserInvoices = (invRes.data && invRes.data.invoices) || [];
        } catch {
          cachedUserInvoices = [];
        }
        renderUserInvoices(cachedUserInvoices);
        renderPricing(lastPricingCatalog);
      }
    }
  }

  function renderActiveAdjustmentSummary(adj) {
    const row = el("sub-adjustment-row");
    const titleEl = el("sub-adjustment-title");
    const descEl = el("sub-adjustment-desc");
    const pillEl = el("sub-adjustment-pill");
    if (!row || !titleEl || !descEl || !pillEl) return;
    if (!adj) {
      row.classList.add("is-hidden");
      return;
    }
    row.classList.remove("is-hidden");
    const scopeLabel = adj.target_type === "org" ? `Organization (${adj.target_name || "Org"})` : `Account (${adj.target_email || currentAccountEmail})`;
    const planName = adj.plan_id === "team" ? "QryBase Team" : (adj.plan_id === "pro" ? "QryBase Pro" : "Local / Free");
    titleEl.textContent = `Adjusted Plan Active · ${planName} (${adj.billing_interval}${adj.seats > 1 ? ` × ${adj.seats} seats` : ""})`;
    const reasonPart = adj.reason ? `${adj.reason} · ` : "";
    descEl.textContent = `${reasonPart}${scopeLabel} · List ${formatCents(adj.subtotal_cents, adj.currency)} → Net ${formatCents(adj.final_total_cents, adj.currency)}`;
    pillEl.textContent = adj.discount_type === "comp"
      ? "100% Comp ($0.00)"
      : (adj.discount_type === "percent" ? `${Math.round(adj.discount_percent || 0)}% Off` : formatCents(adj.final_total_cents, adj.currency));
  }

  function openInvoiceModal(inv) {
    if (!inv) return;
    const statusUpper = String(inv.status || "paid").toUpperCase();
    const statusPill = el("inv-modal-status");
    if (statusPill) {
      statusPill.textContent = statusUpper;
      statusPill.className = statusUpper === "PAID" ? "pill pill-accent mono" : (statusUpper === "VOID" ? "pill pill-danger mono" : "pill pill-warn mono");
    }
    if (el("modal-inv-title")) el("modal-inv-title").textContent = `Bill ${inv.invoice_number || ""}`;
    if (el("inv-modal-number")) el("inv-modal-number").textContent = inv.invoice_number || inv.id || "—";
    if (el("inv-modal-issued")) el("inv-modal-issued").textContent = formatUtcTimestamp(inv.issued_at).slice(0, 10);
    if (el("inv-modal-billed-to")) {
      const name = inv.billed_to_name && inv.billed_to_name !== inv.billed_to_email ? `${inv.billed_to_name} (${inv.billed_to_email || "—"})` : (inv.billed_to_email || inv.billed_to_name || "—");
      el("inv-modal-billed-to").textContent = name;
    }
    if (el("inv-modal-period")) {
      const pStart = inv.period_start ? String(inv.period_start).slice(0, 10) : "—";
      const pEnd = inv.period_end ? String(inv.period_end).slice(0, 10) : "—";
      el("inv-modal-period").textContent = `${pStart} → ${pEnd}`;
    }
    if (el("inv-modal-method")) el("inv-modal-method").textContent = inv.payment_method || "—";
    if (el("inv-modal-scope")) el("inv-modal-scope").textContent = inv.target_type === "org" ? "Organization Plan" : "Account Plan";
    const interval = inv.billing_interval || inv.billing_cycle || "annual";
    const seatsStr = inv.seats > 1 ? ` × ${inv.seats} seats` : "";
    if (el("inv-modal-plan-line")) el("inv-modal-plan-line").textContent = `${inv.plan_name || inv.plan_id || "Plan"} (${interval}${seatsStr})`;
    if (el("inv-modal-subtotal")) el("inv-modal-subtotal").textContent = formatCents(inv.subtotal_cents, inv.currency);

    const discRow = el("inv-modal-discount-row");
    const hasDiscount = Number(inv.discount_cents || 0) > 0 || Boolean(inv.discount_label);
    if (discRow) discRow.classList.toggle("is-hidden", !hasDiscount);
    if (el("inv-modal-discount-label")) {
      el("inv-modal-discount-label").textContent = inv.discount_label || `Plan Discount (${Math.round(inv.discount_percent || 0)}% off)`;
    }
    if (el("inv-modal-discount-amt")) el("inv-modal-discount-amt").textContent = `-${formatCents(inv.discount_cents, inv.currency)}`;
    if (el("inv-modal-total")) el("inv-modal-total").textContent = formatCents(inv.total_cents, inv.currency);
    if (el("inv-modal-notes")) {
      el("inv-modal-notes").textContent = inv.notes || "Generated automatically by QryBase Cloud billing ledger.";
    }
    openModal("modal-view-invoice");
  }

  function renderUserInvoices(invoices) {
    const tbody = el("billing-invoices-tbody");
    if (!tbody) return;
    tbody.innerHTML = "";
    if (!invoices || invoices.length === 0) {
      tbody.innerHTML = `<tr><td colspan="8" class="cell-muted" style="text-align:center;padding:28px;">No bills generated yet.</td></tr>`;
      return;
    }
    for (const inv of invoices) {
      const tr = document.createElement("tr");
      const tdNum = document.createElement("td"); tdNum.className = "mono";
      const strong = document.createElement("strong"); strong.textContent = inv.invoice_number || "—";
      tdNum.appendChild(strong);

      const tdPeriod = document.createElement("td"); tdPeriod.className = "mono cell-muted";
      tdPeriod.textContent = `${String(inv.period_start || "").slice(0, 10)} → ${String(inv.period_end || "").slice(0, 10)}`;

      const tdPlan = document.createElement("td");
      tdPlan.textContent = `${inv.plan_name || inv.plan_id}${inv.seats > 1 ? ` ×${inv.seats}` : ""}`;

      const tdSub = document.createElement("td"); tdSub.className = "mono cell-muted";
      tdSub.textContent = formatCents(inv.subtotal_cents, inv.currency);

      const tdDisc = document.createElement("td");
      if (Number(inv.discount_cents || 0) > 0 || inv.discount_label) {
        const amt = document.createElement("div");
        amt.className = "mono";
        amt.style.color = "var(--p-accent)";
        amt.textContent = `-${formatCents(inv.discount_cents, inv.currency)}`;
        const lbl = document.createElement("div");
        lbl.className = "cell-muted";
        lbl.style.fontSize = "12px";
        lbl.textContent = inv.discount_label || `${Math.round(inv.discount_percent || 0)}% off`;
        tdDisc.append(amt, lbl);
      } else {
        tdDisc.className = "cell-muted";
        tdDisc.textContent = "—";
      }

      const tdTot = document.createElement("td"); tdTot.className = "mono";
      const totStrong = document.createElement("strong"); totStrong.textContent = formatCents(inv.total_cents, inv.currency);
      tdTot.appendChild(totStrong);

      const tdSt = document.createElement("td");
      const st = document.createElement("span");
      const stUp = String(inv.status || "paid").toUpperCase();
      st.className = stUp === "PAID" ? "pill pill-accent mono" : (stUp === "VOID" ? "pill pill-danger mono" : "pill pill-warn mono");
      st.textContent = stUp;
      tdSt.appendChild(st);

      const tdAct = document.createElement("td"); tdAct.className = "cell-actions";
      const viewBtn = document.createElement("button");
      viewBtn.type = "button";
      viewBtn.className = "btn btn-sm";
      viewBtn.textContent = "View bill";
      viewBtn.addEventListener("click", () => openInvoiceModal(inv));
      tdAct.appendChild(viewBtn);

      tr.append(tdNum, tdPeriod, tdPlan, tdSub, tdDisc, tdTot, tdSt, tdAct);
      tbody.appendChild(tr);
    }
  }

  // ================= Superadmin Governance =================
  function updateSuperadminChrome(enabled) {
    isSuperadmin = Boolean(enabled);
    el("nav-admin-label")?.classList.toggle("is-hidden", !isSuperadmin);
    el("nav-superadmin-btn")?.classList.toggle("is-hidden", !isSuperadmin);
    if (!isSuperadmin && activePane === "superadmin") {
      activatePane("overview", { persist: false });
    }
  }

  async function loadSuperadminData() {
    if (!isSignedIn || !isSuperadmin) return;
    let origin;
    try { origin = getOrigin(); } catch { return; }
    try {
      const [adjRes, invRes, accRes, acctRes, orgRes] = await Promise.all([
        apiFetch("/v2/admin/plan-adjustments", { originOverride: origin }),
        apiFetch("/v2/admin/invoices", { originOverride: origin }),
        apiFetch("/v2/admin/access", { originOverride: origin }),
        apiFetch("/v2/admin/accounts", { originOverride: origin }).catch(() => ({ data: { accounts: [] } })),
        apiFetch("/v2/admin/orgs", { originOverride: origin }).catch(() => ({ data: { organizations: [] } })),
      ]);
      cachedAdminAdjustments = (adjRes.data && adjRes.data.adjustments) || [];
      cachedAdminInvoices = (invRes.data && invRes.data.invoices) || [];
      cachedAdminAccess = accRes.data || null;
      cachedAdminAccounts = (acctRes.data && acctRes.data.accounts) || [];
      cachedAdminOrgs = (orgRes.data && orgRes.data.organizations) || [];
      renderSuperadminAdjustments();
      renderSuperadminInvoices();
      renderSuperadminAccess();
      populateAdjustmentTargetPickers();
    } catch (err) {
      showBanner(`Failed to load superadmin data: ${err.message}`, "error");
    }
  }

  function populateAdjustmentTargetPickers() {
    const dl = el("sa-accounts-datalist");
    if (dl) {
      dl.innerHTML = "";
      for (const a of cachedAdminAccounts) {
        const opt = document.createElement("option");
        opt.value = a.email;
        opt.textContent = a.display_name ? `${a.display_name} (${a.email})` : a.email;
        dl.appendChild(opt);
      }
    }
    const orgSel = el("adj-target-org");
    if (orgSel) {
      orgSel.innerHTML = "";
      if (cachedAdminOrgs.length === 0) {
        const opt = document.createElement("option");
        opt.value = "";
        opt.textContent = "No organizations created yet";
        orgSel.appendChild(opt);
      } else {
        for (const o of cachedAdminOrgs) {
          const opt = document.createElement("option");
          opt.value = o.organization_id;
          opt.textContent = `${o.name} (${o.slug}) · ${o.member_count} member${o.member_count === 1 ? "" : "s"}`;
          orgSel.appendChild(opt);
        }
      }
    }
  }

  function updateAdjustmentPreview() {
    const targetType = el("adj-target-type")?.value || "account";
    el("adj-email-wrap")?.classList.toggle("is-hidden", targetType !== "account");
    el("adj-org-wrap")?.classList.toggle("is-hidden", targetType !== "org");

    const discType = el("adj-discount-type")?.value || "comp";
    el("adj-percent-wrap")?.classList.toggle("is-hidden", discType !== "percent");
    el("adj-fixed-wrap")?.classList.toggle("is-hidden", discType !== "fixed");

    const planId = el("adj-plan")?.value || "team";
    const interval = el("adj-interval")?.value || "annual";
    const seats = planId === "team" ? Math.max(1, parseInt(el("adj-seats")?.value, 10) || 1) : 1;
    const currency = el("adj-currency")?.value || "USD";
    const listMajor = computeCheckoutTotal(planId, interval, seats, currency);
    const subCents = Math.round(listMajor * 100);

    let discCents = 0;
    let totalCents = subCents;
    if (discType === "comp") {
      discCents = subCents;
      totalCents = 0;
    } else if (discType === "percent") {
      const pct = Math.max(0, Math.min(100, parseFloat(el("adj-discount-percent")?.value) || 0));
      discCents = Math.round(subCents * (pct / 100));
      totalCents = Math.max(0, subCents - discCents);
    } else if (discType === "fixed") {
      const fixedMajor = Math.max(0, parseFloat(el("adj-fixed-price")?.value) || 0);
      totalCents = Math.round(fixedMajor * 100);
      discCents = Math.max(0, subCents - totalCents);
    }
    if (el("adj-prev-sub")) el("adj-prev-sub").textContent = formatCents(subCents, currency);
    if (el("adj-prev-disc")) el("adj-prev-disc").textContent = `-${formatCents(discCents, currency)}`;
    if (el("adj-prev-total")) el("adj-prev-total").textContent = formatCents(totalCents, currency);
  }

  function renderSuperadminAdjustments() {
    const tbody = el("sa-adjustments-tbody");
    const countEl = el("sa-tab-adj-count");
    if (countEl) countEl.textContent = String(cachedAdminAdjustments.length);
    if (!tbody) return;
    tbody.innerHTML = "";
    if (cachedAdminAdjustments.length === 0) {
      tbody.innerHTML = `<tr><td colspan="7"><div class="empty-state"><h3>No plan adjustments yet</h3><p>Grant complimentary or discounted plans to specific accounts or organizations with automatic itemized bills.</p><button class="btn btn-primary btn-sm" type="button" id="empty-create-adj-btn">New plan adjustment</button></div></td></tr>`;
      el("empty-create-adj-btn")?.addEventListener("click", () => { updateAdjustmentPreview(); openModal("modal-create-adjustment"); });
      return;
    }
    for (const adj of cachedAdminAdjustments) {
      const tr = document.createElement("tr");

      const tdTarget = document.createElement("td");
      const strong = document.createElement("strong");
      strong.textContent = adj.target_type === "org" ? (adj.target_name || "Organization") : (adj.target_email || adj.target_name || "Account");
      const sub = document.createElement("div");
      sub.className = "cell-muted mono";
      sub.style.fontSize = "12px";
      sub.textContent = adj.target_type === "org" ? "Organization" : (adj.target_account_id ? "Linked account" : "Pre-assigned email");
      tdTarget.append(strong, sub);

      const tdPlan = document.createElement("td");
      tdPlan.textContent = `${planDisplayLabel(adj.plan_id)} (${adj.billing_interval})${adj.seats > 1 ? ` ×${adj.seats}` : ""}`;

      const tdDisc = document.createElement("td");
      const dPill = document.createElement("span");
      dPill.className = "pill pill-accent mono";
      dPill.textContent = adj.discount_type === "comp" ? "100% Comp" : (adj.discount_type === "percent" ? `${Math.round(adj.discount_percent || 0)}% Off` : "Custom Rate");
      tdDisc.appendChild(dPill);

      const tdNet = document.createElement("td"); tdNet.className = "mono";
      const netMain = document.createElement("strong"); netMain.textContent = formatCents(adj.final_total_cents, adj.currency);
      const netList = document.createElement("div"); netList.className = "cell-muted"; netList.style.fontSize = "12px"; netList.textContent = `List ${formatCents(adj.subtotal_cents, adj.currency)}`;
      tdNet.append(netMain, netList);

      const tdReason = document.createElement("td"); tdReason.className = "cell-muted"; tdReason.textContent = adj.reason || "—";

      const tdStatus = document.createElement("td");
      const st = document.createElement("span");
      st.className = adj.active ? "pill pill-accent mono" : "pill mono";
      st.textContent = adj.active ? "ACTIVE" : "REVOKED";
      tdStatus.appendChild(st);

      const tdAct = document.createElement("td"); tdAct.className = "cell-actions";
      const actWrap = document.createElement("div"); actWrap.className = "inline-actions";
      if (adj.active) {
        const billBtn = document.createElement("button");
        billBtn.type = "button";
        billBtn.className = "btn btn-sm";
        billBtn.textContent = "Issue bill";
        billBtn.addEventListener("click", async () => {
          try {
            const { data } = await apiFetch(`/v2/admin/plan-adjustments/${encodeURIComponent(adj.id)}/generate-bill`, { method: "POST" });
            showBanner(`Generated itemized bill ${data.invoice?.invoice_number || ""}.`, "ok");
            await Promise.all([loadSuperadminData(), loadBillingOverview()]);
            if (data.invoice) openInvoiceModal(data.invoice);
          } catch (err) {
            showBanner(`Failed to generate bill: ${err.message}`, "error");
          }
        });
        const revBtn = document.createElement("button");
        revBtn.type = "button";
        revBtn.className = "btn btn-sm btn-danger";
        revBtn.textContent = "Revoke";
        revBtn.addEventListener("click", async () => {
          try {
            await apiFetch(`/v2/admin/plan-adjustments/${encodeURIComponent(adj.id)}`, { method: "DELETE" });
            showBanner("Plan adjustment revoked.", "ok");
            await Promise.all([loadSuperadminData(), loadBillingOverview()]);
          } catch (err) {
            showBanner(`Failed to revoke adjustment: ${err.message}`, "error");
          }
        });
        actWrap.append(billBtn, revBtn);
      } else {
        actWrap.textContent = "—";
        actWrap.className = "cell-muted";
      }
      tdAct.appendChild(actWrap);

      tr.append(tdTarget, tdPlan, tdDisc, tdNet, tdReason, tdStatus, tdAct);
      tbody.appendChild(tr);
    }
  }

  function renderSuperadminInvoices() {
    const tbody = el("sa-invoices-tbody");
    const countEl = el("sa-tab-inv-count");
    if (countEl) countEl.textContent = String(cachedAdminInvoices.length);
    if (!tbody) return;
    tbody.innerHTML = "";
    if (cachedAdminInvoices.length === 0) {
      tbody.innerHTML = `<tr><td colspan="8" class="cell-muted" style="text-align:center;padding:28px;">No bills generated yet.</td></tr>`;
      return;
    }
    for (const inv of cachedAdminInvoices) {
      const tr = document.createElement("tr");
      const tdNum = document.createElement("td"); tdNum.className = "mono";
      const sNum = document.createElement("strong"); sNum.textContent = inv.invoice_number || "—";
      tdNum.appendChild(sNum);

      const tdTo = document.createElement("td");
      const toMain = document.createElement("div"); toMain.textContent = inv.billed_to_email || inv.billed_to_name || "—";
      const toSub = document.createElement("div"); toSub.className = "cell-muted"; toSub.style.fontSize = "12px"; toSub.textContent = inv.target_type === "org" ? `Org · ${inv.billed_to_name}` : "Account";
      tdTo.append(toMain, toSub);

      const tdPlan = document.createElement("td");
      tdPlan.textContent = `${inv.plan_name || inv.plan_id}${inv.seats > 1 ? ` ×${inv.seats}` : ""}`;

      const tdSub = document.createElement("td"); tdSub.className = "mono cell-muted";
      tdSub.textContent = formatCents(inv.subtotal_cents, inv.currency);

      const tdDisc = document.createElement("td");
      if (Number(inv.discount_cents || 0) > 0 || inv.discount_label) {
        const amt = document.createElement("div"); amt.className = "mono"; amt.style.color = "var(--p-accent)";
        amt.textContent = `-${formatCents(inv.discount_cents, inv.currency)}`;
        const lbl = document.createElement("div"); lbl.className = "cell-muted"; lbl.style.fontSize = "12px";
        lbl.textContent = inv.discount_label || `${Math.round(inv.discount_percent || 0)}% off`;
        tdDisc.append(amt, lbl);
      } else {
        tdDisc.className = "cell-muted"; tdDisc.textContent = "—";
      }

      const tdTot = document.createElement("td"); tdTot.className = "mono";
      const tStr = document.createElement("strong"); tStr.textContent = formatCents(inv.total_cents, inv.currency);
      tdTot.appendChild(tStr);

      const tdSt = document.createElement("td");
      const st = document.createElement("span");
      const stUp = String(inv.status || "paid").toUpperCase();
      st.className = stUp === "PAID" ? "pill pill-accent mono" : (stUp === "VOID" ? "pill pill-danger mono" : "pill pill-warn mono");
      st.textContent = stUp;
      tdSt.appendChild(st);

      const tdAct = document.createElement("td"); tdAct.className = "cell-actions";
      const wrap = document.createElement("div"); wrap.className = "inline-actions";
      const viewBtn = document.createElement("button"); viewBtn.type = "button"; viewBtn.className = "btn btn-sm"; viewBtn.textContent = "View";
      viewBtn.addEventListener("click", () => openInvoiceModal(inv));
      wrap.appendChild(viewBtn);
      if (stUp !== "VOID") {
        const voidBtn = document.createElement("button"); voidBtn.type = "button"; voidBtn.className = "btn btn-sm btn-danger"; voidBtn.textContent = "Void";
        voidBtn.addEventListener("click", async () => {
          try {
            await apiFetch(`/v2/admin/invoices/${encodeURIComponent(inv.id)}/void`, { method: "POST" });
            showBanner(`Voided invoice ${inv.invoice_number}.`, "ok");
            await Promise.all([loadSuperadminData(), loadBillingOverview()]);
          } catch (err) {
            showBanner(`Failed to void invoice: ${err.message}`, "error");
          }
        });
        wrap.appendChild(voidBtn);
      }
      tdAct.appendChild(wrap);

      tr.append(tdNum, tdTo, tdPlan, tdSub, tdDisc, tdTot, tdSt, tdAct);
      tbody.appendChild(tr);
    }
  }

  function renderSuperadminAccess() {
    const s = cachedAdminAccess;
    if (!s) return;
    if (el("sa-profile-pill")) el("sa-profile-pill").textContent = s.profile || "saas";
    const envParts = [];
    if ((s.env_superadmin_domains || []).length) envParts.push(`Domains: ${s.env_superadmin_domains.join(", ")}`);
    if ((s.env_superadmin_emails || []).length) envParts.push(`Emails: ${s.env_superadmin_emails.join(", ")}`);
    if ((s.env_allowed_domains || []).length) envParts.push(`Allowed domains: ${s.env_allowed_domains.join(", ")}`);
    if (el("sa-env-baseline")) {
      el("sa-env-baseline").textContent = envParts.length ? envParts.join(" · ") : "No environment-level overrides (using server defaults & bootstrap admin)";
    }
    const effAdminParts = [
      ...(s.effective_superadmin_domains || []).map((d) => `*@${d}`),
      ...(s.effective_superadmin_emails || []),
    ];
    if (el("sa-effective-admins")) {
      el("sa-effective-admins").textContent = effAdminParts.length ? effAdminParts.join(", ") : "Bootstrapped Server Admin accounts only";
    }
    if (el("sa-effective-domains")) {
      el("sa-effective-domains").textContent = (s.effective_allowed_domains || []).length
        ? s.effective_allowed_domains.join(", ")
        : "Any email domain (unrestricted)";
    }
    if (el("sa-emails-input")) el("sa-emails-input").value = (s.superadmin_emails || []).join(", ");
    if (el("sa-domains-input")) el("sa-domains-input").value = (s.superadmin_domains || []).join(", ");
    if (el("sa-allowed-domains-input")) el("sa-allowed-domains-input").value = (s.allowed_domains || []).join(", ");

    const mailOn = Boolean(s.mail_enabled);
    const mailPill = el("sa-mail-pill");
    if (mailPill) {
      mailPill.textContent = mailOn ? (s.mail_driver || "ON").toUpperCase() : "NOT CONFIGURED";
      mailPill.className = mailOn ? "pill pill-accent mono" : "pill pill-warn mono";
    }
    if (el("sa-mail-status")) {
      const modeLabel = s.effective_email_login_mode === "magic_link" ? "Magic Link only" : (s.effective_email_login_mode === "both" ? "Password + Magic Link" : "Password only");
      el("sa-mail-status").textContent = mailOn
        ? `From ${s.mail_from_address || "configured sender"} · Active login mode: ${modeLabel}`
        : `Outbound email disabled · Active login mode: ${modeLabel} (configure MAIL_DRIVER + MAIL_FROM_ADDRESS first for Magic Links)`;
    }
    const modeSel = el("sa-email-login-mode-select");
    if (modeSel) {
      modeSel.value = s.effective_email_login_mode || "password";
      Array.from(modeSel.options).forEach((opt) => {
        if (opt.value === "magic_link" || opt.value === "both") {
          opt.disabled = !mailOn;
        }
      });
    }
    if (el("sa-mail-mode-hint")) {
      el("sa-mail-mode-hint").textContent = mailOn
        ? `Outbound email is active via ${s.mail_driver} (${s.mail_from_address}). Choose whether email sign-in uses Password, Magic Link, or both.`
        : "Outbound email is not configured on this server. Set MAIL_DRIVER=smtp or gmail-api and MAIL_FROM_ADDRESS before enabling Magic Link logins.";
    }
  }

  // ================= Account Security (Passkeys + TOTP MFA) =================
  let cachedSecurityState = null;
  let pendingMfaUri = "";
  let activeMfaActionMode = "";

  function b64uToArrayBuffer(b64u) {
    const pad = "=".repeat((4 - (b64u.length % 4)) % 4);
    const bin = atob((b64u + pad).replace(/-/g, "+").replace(/_/g, "/"));
    const arr = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
    return arr.buffer;
  }

  function arrayBufferToB64u(buf) {
    const bytes = new Uint8Array(buf);
    let bin = "";
    for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }

  async function loadSecurityData() {
    if (!isSignedIn) return;
    let origin;
    try { origin = getOrigin(); } catch { return; }
    try {
      const { data } = await apiFetch("/v2/account/security", { originOverride: origin });
      cachedSecurityState = data;
      renderSecurityPane();
    } catch (err) {
      showBanner(`Failed to load security settings: ${err.message}`, "error");
    }
  }

  function renderSecurityPane() {
    const s = cachedSecurityState;
    if (!s) return;
    if (el("sec-rpid-pill") && s.rp_id) el("sec-rpid-pill").textContent = s.rp_id;
    const mfa = s.mfa || { enabled: false, recovery_codes_remaining: 0 };
    const pill = el("sec-mfa-pill");
    if (pill) {
      pill.textContent = mfa.enabled ? "ENABLED" : "OFF";
      pill.className = mfa.enabled ? "pill pill-accent mono" : "pill mono";
    }
    if (el("sec-mfa-title")) {
      el("sec-mfa-title").textContent = mfa.enabled ? "Authenticator app MFA is active" : "Authenticator app not enabled";
    }
    if (el("sec-mfa-sub")) {
      el("sec-mfa-sub").textContent = mfa.enabled
        ? `Enabled ${mfa.enabled_at ? formatUtcTimestamp(mfa.enabled_at).slice(0, 10) : ""} · ${mfa.recovery_codes_remaining || 0} unused recovery codes remaining.`
        : "Add TOTP 2FA and store 10 single-use recovery codes for emergency access.";
    }
    el("btn-mfa-begin")?.classList.toggle("is-hidden", Boolean(mfa.enabled));
    el("btn-mfa-regen")?.classList.toggle("is-hidden", !mfa.enabled);
    el("btn-mfa-disable")?.classList.toggle("is-hidden", !mfa.enabled);

    const tbody = el("sec-passkeys-tbody");
    if (!tbody) return;
    const list = Array.isArray(s.passkeys) ? s.passkeys : [];
    tbody.innerHTML = "";
    if (list.length === 0) {
      tbody.innerHTML = '<tr><td colspan="4" class="cell-muted" style="text-align:center;padding:24px;">No passkeys registered yet. Register your device above for passwordless sign-in.</td></tr>';
      return;
    }
    for (const pk of list) {
      const tr = document.createElement("tr");
      const tdName = document.createElement("td");
      const st = document.createElement("strong"); st.textContent = pk.name || "Passkey";
      const sub = document.createElement("div"); sub.className = "cell-muted mono"; sub.style.fontSize = "11.5px";
      sub.textContent = (pk.transports && pk.transports.length) ? pk.transports.join(", ") : "WebAuthn";
      tdName.append(st, sub);
      const tdCreated = document.createElement("td"); tdCreated.className = "mono cell-muted"; tdCreated.textContent = formatUtcTimestamp(pk.created_at).slice(0, 16);
      const tdUsed = document.createElement("td"); tdUsed.className = "mono cell-muted"; tdUsed.textContent = pk.last_used_at ? formatUtcTimestamp(pk.last_used_at).slice(0, 16) : "Never";
      const tdAct = document.createElement("td"); tdAct.className = "cell-actions";
      const delBtn = document.createElement("button"); delBtn.type = "button"; delBtn.className = "btn btn-sm btn-danger"; delBtn.textContent = "Remove";
      delBtn.addEventListener("click", async () => {
        try {
          await apiFetch(`/v2/account/passkeys/${encodeURIComponent(pk.id)}`, { method: "DELETE" });
          showBanner(`Removed passkey "${pk.name}".`, "ok");
          await loadSecurityData();
        } catch (err) {
          showBanner(`Could not remove passkey: ${err.message}`, "error");
        }
      });
      tdAct.appendChild(delBtn);
      tr.append(tdName, tdCreated, tdUsed, tdAct);
      tbody.appendChild(tr);
    }
  }

  function renderPricing(catalog) {
    lastPricingCatalog = catalog || lastPricingCatalog;
    const data = lastPricingCatalog;
    const grid = el("pricing-plans-grid");
    const pill = el("pricing-profile-pill");
    if (!data || !grid || !pill) return;
    currentServerProfile = data.profile || currentServerProfile;
    pill.textContent = data.profile === "selfhosted" ? "Self-Hosted" : "QryBase Cloud";
    updateSubscriptionSummary();
    grid.innerHTML = "";
    const plans = data.plans || [];
    if (plans.length === 0 || currentServerProfile === "selfhosted") {
      const div = document.createElement("div");
      div.className = "pricing-card featured";
      div.innerHTML = `<div class="pricing-tier">Self-Hosted Edition</div><div class="pricing-price"><span class="amount">$0</span><span class="period">Apache-2.0</span></div><p class="pricing-desc">Commercial billing is disabled in <code>PROFILE=selfhosted</code>. Unlimited devices and all 12 Pro &amp; Team features are unlocked automatically.</p>`;
      grid.appendChild(div);
      return;
    }

    const activePlanId = inferCurrentPlanId();
    const desiredPlan = sessionStorage.getItem(STORAGE_DESIRED_PLAN) || "";
    for (const plan of plans) {
      const meta = PLAN_META[plan.id] || { periodMonthly: "", periodAnnual: "", desc: "", highlights: [] };
      const isCurrent = plan.id === activePlanId;
      const isHighlighted = plan.id === desiredPlan || (!desiredPlan && plan.id === "pro");

      const card = document.createElement("div");
      card.className = "pricing-card" + (isHighlighted ? " featured" : "");

      const tierRow = document.createElement("div");
      tierRow.className = "pricing-tier-row";
      const tierName = document.createElement("span");
      tierName.className = "pricing-tier";
      tierName.textContent = plan.name;
      tierRow.appendChild(tierName);
      if (isCurrent) {
        const curBadge = document.createElement("span");
        curBadge.className = "pill pill-accent";
        curBadge.textContent = "Current";
        tierRow.appendChild(curBadge);
      } else if (plan.id === desiredPlan) {
        const selBadge = document.createElement("span");
        selBadge.className = "pill pill-warn";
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

      const cta = document.createElement("button");
      cta.type = "button";
      cta.style.width = "100%";
      if (plan.id === "free") {
        cta.className = "btn";
        cta.textContent = isCurrent ? "Active plan" : "Included with account";
        cta.disabled = true;
      } else {
        cta.className = isHighlighted ? "btn btn-primary" : "btn";
        const cadenceLabel = currentBillingCadence === "monthly" ? "Monthly" : "Annual";
        cta.textContent = isCurrent ? `Extend ${plan.name}` : `Subscribe to ${plan.name} (${cadenceLabel})`;
        cta.addEventListener("click", () => openSwipeCheckout(plan.id));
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

      card.append(tierRow, priceWrap, desc, cta, list);
      grid.appendChild(card);
    }
  }

  // ================= OAuth2 PKCE (S256) =================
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
    try { origin = getOrigin(); } catch (err) { showBanner(err.message, "error"); return; }
    if (safeLocalGet(STORAGE_TOKEN_ORIGIN) || safeLocalGet(STORAGE_ACCESS) || safeLocalGet(STORAGE_REFRESH)) {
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
    if (email) qs.set("login_hint", email);
    if (provider) qs.set("provider", provider);
    window.location.assign(`${origin}/oauth/authorize?${qs.toString()}`);
  }

  async function handleOAuthCallbackIfPresent() {
    const oauthErr = urlParams.get("error");
    const oauthErrDesc = urlParams.get("error_description");
    const code = urlParams.get("code");
    const state = urlParams.get("state");
    const iss = urlParams.get("iss");
    if (!code && !oauthErr) return;

    window.history.replaceState({}, document.title, portalRedirectURI());
    const expectedState = sessionStorage.getItem(STORAGE_PKCE_STATE);
    const verifier = sessionStorage.getItem(STORAGE_PKCE_VERIFIER);
    const pkceOrigin = validateOrigin(sessionStorage.getItem(STORAGE_PKCE_ORIGIN));
    clearPkce();

    if (oauthErr) {
      if (expectedState && state === expectedState) {
        showBanner(`Sign-in declined or failed (${oauthErrDesc ? `${oauthErr}: ${oauthErrDesc}` : oauthErr}).`, "error");
      } else {
        showBanner("Ignored unverified OAuth error callback (state mismatch).", "error");
      }
      return;
    }
    if (!pkceOrigin || !expectedState || state !== expectedState || !verifier) {
      showBanner("Sign-in session expired or state mismatch; please try again.", "error");
      return;
    }
    if (!iss || iss.replace(/\/+$/, "") !== pkceOrigin) {
      showBanner(`Issuer mismatch: expected ${pkceOrigin}, got ${iss || "(missing)"}.`, "error");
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
      if (!data || typeof data.access_token !== "string" || !data.access_token) {
        throw new Error("Server returned an empty access token.");
      }
      storeTokens(pkceOrigin, data.access_token, data.refresh_token);
      showBanner("Signed in to QryBase.", "ok");
    } catch (err) {
      showBanner(`Token exchange failed: ${err.message}`, "error");
    }
  }

  async function performTokenRefresh(origin) {
    const myAuthSeq = authSessionSeq;
    if (refreshInFlight && refreshInFlight.origin === origin && refreshInFlight.authSeq === myAuthSeq) {
      return refreshInFlight.promise;
    }
    const rt = getRefreshToken(origin);
    if (!rt) throw Object.assign(new Error("No refresh token available."), { status: 401 });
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
        if (myAuthSeq !== authSessionSeq) throw Object.assign(new Error("Session changed."), { status: 401 });
        if (!data || typeof data.access_token !== "string" || !data.access_token) {
          throw Object.assign(new Error("Malformed token response."), { status: 401 });
        }
        storeTokens(origin, data.access_token, data.refresh_token, { isRefresh: true });
        return data;
      } finally {
        if (refreshInFlight === flight) refreshInFlight = null;
      }
    })();
    refreshInFlight = flight;
    return flight.promise;
  }

  // ================= Auth Chrome & Cache Hydration =================
  function updateAuthChrome(profile) {
    const signedIn = Boolean(profile);
    isSignedIn = signedIn;
    document.documentElement.classList.remove("portal-booting");
    document.documentElement.classList.toggle("portal-authed", signedIn);
    document.body.classList.toggle("portal-authed", signedIn);
    document.title = signedIn ? "Account Portal — QryBase" : "Sign In — QryBase";
    if (signedIn) {
      if (userPill) userPill.textContent = profile.email || "";
      const topAv = el("portal-topbar-avatar");
      if (topAv) topAv.textContent = computeInitials(profile.display_name || profile.email, "Q");
      setAuthHintCookie(true);
    } else {
      if (userPill) userPill.textContent = "";
      closeWorkspacePopover();
    }
  }

  function clearAuthenticatedDOM() {
    authSessionSeq += 1;
    loadDataSeq += 1;
    entitlementSeq += 1;
    detailFetchSeq += 1;
    cachedMe = null;
    cachedDevices = [];
    cachedSyncResp = { scopes: [], limits: {} };
    cachedOrgs = [];
    cachedTeams = [];
    cachedShares = [];
    cachedShareLimits = null;
    cachedInvitations = [];
    activeWorkspaceDetail = null;
    isSignedIn = false;
    unlockedFeatures = new Set();
    billingOverview = null;
    activeCheckoutPlan = null;
    currentAccountEmail = "";
    stopSwipePolling();
    const swipeCard = el("swipe-checkout-card");
    if (swipeCard) swipeCard.style.display = "none";
    renderActiveSwipePayment(null);
    renderBillingPayments([]);
    renderActiveAdjustmentSummary(null);
    cachedUserInvoices = [];
    renderUserInvoices([]);
    updateSuperadminChrome(false);
    el("incoming-invites-strip")?.classList.remove("visible");
    el("entitlement-inspector")?.classList.add("is-hidden");
    const callout = el("created-share-callout");
    if (callout) callout.style.display = "none";
    renderFeatureGrid();
    activatePane("overview", { persist: false });
  }

  async function signOut() {
    const tokenOrigin = safeLocalGet(STORAGE_TOKEN_ORIGIN);
    const rt = tokenOrigin ? getRefreshToken(tokenOrigin) : "";
    clearTokens();
    clearPkce();
    clearAuthenticatedDOM();
    updateAuthChrome(null);
    if (rt && tokenOrigin) {
      fetch(`${tokenOrigin}/oauth/revoke`, {
        method: "POST",
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: new URLSearchParams({ token: rt }).toString(),
      }).catch(() => {});
    }
    showBanner("Signed out cleanly.", "ok");
  }

  function preHydrateFromCache() {
    let origin;
    try { origin = getOrigin(); } catch { return false; }
    if (!getAccessToken(origin)) return false;
    const cached = loadCachedProfile(origin);
    document.documentElement.classList.remove("portal-booting");
    document.documentElement.classList.add("portal-authed");
    document.body.classList.add("portal-authed");
    document.title = "Account Portal — QryBase";
    isSignedIn = true;
    setAuthHintCookie(true);
    if (cached) {
      currentAccountEmail = cached.email;
      if (cached.profile) currentServerProfile = cached.profile;
      if (userPill) userPill.textContent = cached.email;
      const topAv = el("portal-topbar-avatar");
      if (topAv) topAv.textContent = computeInitials(cached.display_name || cached.email, "Q");
      const ovEmail = el("ov-email");
      if (ovEmail) ovEmail.textContent = cached.display_name ? `${cached.display_name} (${cached.email})` : cached.email;
      const accEl = el("ov-account-id");
      if (accEl && cached.account_id) { accEl.textContent = cached.account_id; accEl.dataset.rawId = cached.account_id; }
      const profEl = el("ov-profile");
      if (profEl && cached.profile) profEl.textContent = cached.profile === "selfhosted" ? "Self-Hosted" : "QryBase Cloud";
      updateSuperadminChrome(Boolean(cached.is_superadmin));
    }
    updateWorkspaceChrome();
    const hashPane = (window.location.hash || "").replace(/^#/, "").toLowerCase();
    const savedPane = sessionStorage.getItem(STORAGE_ACTIVE_PANE);
    const initialPane = (hashPane === "teams" || hashPane === "orgs")
      ? "teams"
      : (hashPane && el(`pane-${hashPane}`) ? hashPane : (savedPane || "overview"));
    activatePane(initialPane, { persist: false });
    return true;
  }

  // ================= Data Loading =================
  async function loadAllAuthenticatedData(allowSilentRefresh = true) {
    let origin;
    try { origin = getOrigin(); } catch {
      setSyncingState(false); clearAuthenticatedDOM(); updateAuthChrome(null); return;
    }
    if (!getAccessToken(origin)) {
      setSyncingState(false); clearAuthenticatedDOM(); updateAuthChrome(null); return;
    }
    const myAuthSeq = authSessionSeq;
    const myLoadSeq = ++loadDataSeq;
    setSyncingState(true);
    try {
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
      cachedMe = meRes.data;
      saveCachedProfile(origin, cachedMe);
      updateAuthChrome(cachedMe);
      renderAccountDetails(cachedMe);

      const [devRes, syncRes, orgsRes, teamsRes, invRes, sharesRes, limRes] = await restPromise;
      if (myAuthSeq !== authSessionSeq || myLoadSeq !== loadDataSeq) return;

      cachedDevices = (devRes.data && devRes.data.devices) || [];
      cachedSyncResp = syncRes.data || { scopes: [], limits: {} };
      cachedInvitations = (invRes.data && invRes.data.invitations) || [];
      cachedOrgs = (orgsRes.data && orgsRes.data.organizations) || [];
      cachedTeams = (teamsRes.data && teamsRes.data.teams) || [];
      cachedShares = (sharesRes.data && sharesRes.data.shares) || [];
      cachedShareLimits = limRes.data || null;

      validateWorkspaceSelection();
      populateParentOrgSelect();
      renderDevices(cachedDevices);
      renderIncomingInvitations(cachedInvitations);
      renderShares(cachedShares, cachedShareLimits);
      updateWorkspaceChrome();
      renderSyncScopes(cachedSyncResp);
      renderTeamsPane();

      const postTasks = [loadBillingOverview()];
      if (activeWorkspace.kind === "org") postTasks.push(fetchOrgDetail(activeWorkspace.id));
      else if (activeWorkspace.kind === "team") postTasks.push(fetchTeamDetail(activeWorkspace.id));
      if (cachedMe && cachedMe.is_superadmin && activePane === "superadmin") {
        postTasks.push(loadSuperadminData());
      }
      await Promise.all(postTasks);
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

  // ================= Renderers =================
  function renderAccountDetails(me) {
    if (!me) return;
    currentAccountEmail = me.email || "";
    const caps = me.capabilities || {};
    currentServerProfile = caps.profile || currentServerProfile;
    const ovEmail = el("ov-email");
    if (ovEmail) ovEmail.textContent = me.display_name ? `${me.display_name} (${me.email})` : me.email;
    const accEl = el("ov-account-id");
    if (accEl) { accEl.textContent = me.account_id; accEl.dataset.rawId = me.account_id; }
    const profEl = el("ov-profile");
    if (profEl) profEl.textContent = caps.profile === "selfhosted" ? "Self-Hosted" : "QryBase Cloud";

    const maxDevVal = caps.max_devices_per_account !== undefined ? caps.max_devices_per_account : caps.max_devices;
    const maxDev = (maxDevVal == null || maxDevVal <= 0) ? "Unlimited devices" : `Up to ${maxDevVal} devices`;
    const polEl = el("ov-policies");
    if (polEl) polEl.textContent = `${maxDev} · Password sync ${caps.password_sync ? "ON" : "OFF"} · Shared links ${caps.shares_enabled ? "ON" : "OFF"}`;

    if (caps.profile === "selfhosted") unlockedFeatures = new Set(ALL_12_FEATURES);
    updateSuperadminChrome(Boolean(me.is_superadmin));
    renderFeatureGrid();
    renderPricing(lastPricingCatalog);
  }

  function renderOverviewWorkspaceContext() {
    const meta = resolveActiveWorkspaceMeta();
    const title = el("ov-title");
    const sub = el("ov-subtitle");
    const primBtn = el("ov-primary-cta");
    const secBtn = el("ov-secondary-cta");
    const cells = document.querySelectorAll("#ov-summary-strip .summary-cell");

    if (meta.kind === "org") {
      const det = activeWorkspaceDetail && activeWorkspaceDetail.kind === "org" ? activeWorkspaceDetail.data : null;
      const memberCount = det ? (det.members || []).length : (meta.org?.member_count ?? 1);
      const teamCount = det ? (det.teams || []).length : (meta.org?.team_count ?? 0);
      const orgScopes = getScopedSyncVaults().length;

      if (title) title.textContent = meta.name;
      if (sub) sub.textContent = `Organization workspace · ${meta.slug} · Your role: ${meta.role}`;
      if (primBtn) {
        primBtn.textContent = "Invite member";
        primBtn.onclick = () => openInviteModal();
      }
      if (secBtn) {
        secBtn.textContent = "New team";
        secBtn.onclick = () => openCreateTeamModal(meta.id);
      }
      if (cells[0]) cells[0].dataset.jumpPane = "members";
      if (el("sum-1-label")) el("sum-1-label").textContent = "Members";
      if (el("sum-1-val")) el("sum-1-val").textContent = String(memberCount);
      if (el("sum-1-note")) el("sum-1-note").textContent = "Manage roles";

      if (cells[1]) cells[1].dataset.jumpPane = "sync";
      if (el("sum-2-label")) el("sum-2-label").textContent = "Sync Vaults";
      if (el("sum-2-val")) el("sum-2-val").textContent = String(orgScopes);
      if (el("sum-2-note")) el("sum-2-note").textContent = "Org & team vaults";

      if (cells[2]) cells[2].dataset.jumpPane = "teams";
      if (el("sum-3-label")) el("sum-3-label").textContent = "Teams";
      if (el("sum-3-val")) el("sum-3-val").textContent = String(teamCount);
      if (el("sum-3-note")) el("sum-3-note").textContent = "Grouped sub-vaults";
    } else if (meta.kind === "team") {
      const det = activeWorkspaceDetail && activeWorkspaceDetail.kind === "team" ? activeWorkspaceDetail.data : null;
      const memberCount = det ? (det.members || []).length : 1;
      const seatLimit = det && det.seats && det.seats.seat_limit != null && !det.seats.unlimited ? `${det.seats.seats_used} / ${det.seats.seat_limit}` : `${memberCount} / ∞`;
      const teamScopes = getScopedSyncVaults().length;

      if (title) title.textContent = meta.name;
      if (sub) sub.textContent = `Team vault · ${meta.slug}`;
      if (primBtn) {
        primBtn.textContent = "Invite member";
        primBtn.onclick = () => openInviteModal();
      }
      if (secBtn) {
        secBtn.textContent = "Copy desktop token";
        secBtn.onclick = () => copyDesktopToken();
      }
      if (cells[0]) cells[0].dataset.jumpPane = "members";
      if (el("sum-1-label")) el("sum-1-label").textContent = "Members";
      if (el("sum-1-val")) el("sum-1-val").textContent = String(memberCount);
      if (el("sum-1-note")) el("sum-1-note").textContent = "Team access";

      if (cells[1]) cells[1].dataset.jumpPane = "sync";
      if (el("sum-2-label")) el("sum-2-label").textContent = "Sync Vault";
      if (el("sum-2-val")) el("sum-2-val").textContent = String(teamScopes);
      if (el("sum-2-note")) el("sum-2-note").textContent = "Suite qb1 encrypted";

      if (cells[2]) cells[2].dataset.jumpPane = "members";
      if (el("sum-3-label")) el("sum-3-label").textContent = "Seats";
      if (el("sum-3-val")) el("sum-3-val").textContent = seatLimit;
      if (el("sum-3-note")) el("sum-3-note").textContent = "Active seats";
    } else {
      if (title) title.textContent = "Overview";
      if (sub) sub.textContent = currentAccountEmail ? `Signed in as ${currentAccountEmail}` : "Your personal QryBase workspace.";
      if (primBtn) {
        primBtn.textContent = "Copy desktop token";
        primBtn.onclick = () => copyDesktopToken();
      }
      if (secBtn) {
        secBtn.textContent = "New organization";
        secBtn.onclick = () => openModal("modal-create-org");
      }
      if (cells[0]) cells[0].dataset.jumpPane = "devices";
      if (el("sum-1-label")) el("sum-1-label").textContent = "Devices";
      if (el("sum-1-val")) el("sum-1-val").textContent = String(cachedDevices.length);
      if (el("sum-1-note")) el("sum-1-note").textContent = "Linked clients";

      if (cells[1]) cells[1].dataset.jumpPane = "sync";
      if (el("sum-2-label")) el("sum-2-label").textContent = "Sync Vaults";
      if (el("sum-2-val")) el("sum-2-val").textContent = String((cachedSyncResp.scopes || []).length);
      if (el("sum-2-note")) el("sum-2-note").textContent = "Suite qb1 encrypted";

      if (cells[2]) cells[2].dataset.jumpPane = "teams";
      if (el("sum-3-label")) el("sum-3-label").textContent = "Organizations & Teams";
      if (el("sum-3-val")) el("sum-3-val").textContent = String(cachedOrgs.length + cachedTeams.length);
      if (el("sum-3-note")) el("sum-3-note").textContent = cachedInvitations.length ? `${cachedInvitations.length} pending invite(s)` : "Shared workspaces";
    }
    updateSubscriptionSummary();
  }

  function renderFeatureGrid() {
    const container = el("ov-features");
    if (!container) return;
    container.innerHTML = "";
    for (const code of ALL_12_FEATURES) {
      const active = unlockedFeatures.has(code);
      const meta = FEATURE_META[code] || { title: FEATURE_LABELS[code] || code, desc: code };
      const row = document.createElement("div");
      row.className = "list-row";
      const left = document.createElement("div");
      const titleEl = document.createElement("div");
      titleEl.className = "list-row-title";
      titleEl.textContent = meta.title;
      const descEl = document.createElement("div");
      descEl.className = "list-row-sub";
      descEl.textContent = meta.desc;
      left.append(titleEl, descEl);

      const pill = document.createElement("span");
      pill.className = active ? "pill pill-accent" : "pill";
      pill.textContent = active ? "Included" : "Pro / Team";
      row.append(left, pill);
      container.appendChild(row);
    }
  }

  function renderDevices(devices) {
    const navDev = el("nav-device-count");
    if (navDev) navDev.textContent = String(devices.length);
    const tbody = el("devices-tbody");
    if (!tbody) return;
    tbody.innerHTML = "";
    if (devices.length === 0) {
      tbody.innerHTML = `<tr><td colspan="5"><div class="empty-state"><h3>No devices linked yet</h3><p>Sign in from QryBase on macOS, Linux, or Windows — or add a device manually to inspect its Ed25519 license token.</p><button class="btn btn-primary btn-sm" type="button" id="empty-add-device-btn">Add device</button></div></td></tr>`;
      el("empty-add-device-btn")?.addEventListener("click", () => openModal("modal-add-device"));
      return;
    }
    for (const d of devices) {
      const tr = document.createElement("tr");
      const devId = String(d && d.device_id ? d.device_id : "");

      const tdName = document.createElement("td");
      tdName.title = devId;
      const strong = document.createElement("strong");
      strong.textContent = (d && d.name) || "Unnamed device";
      tdName.appendChild(strong);

      const tdPlat = document.createElement("td");
      tdPlat.className = "mono";
      tdPlat.textContent = (d && d.platform) || "—";

      const tdVer = document.createElement("td");
      tdVer.className = "mono cell-muted";
      tdVer.textContent = `${(d && d.os_version) || "—"} · v${(d && d.app_version) || "—"}`;

      const tdSeen = document.createElement("td");
      tdSeen.className = "mono cell-muted";
      tdSeen.textContent = formatUtcTimestamp(d && d.last_seen_at);

      const actTd = document.createElement("td");
      actTd.className = "cell-actions";
      const actWrap = document.createElement("div");
      actWrap.style.cssText = "display:inline-flex;gap:6px;justify-content:flex-end;";

      const entBtn = document.createElement("button");
      entBtn.className = "btn btn-sm";
      entBtn.type = "button";
      entBtn.textContent = "Inspect JWT";
      entBtn.disabled = !devId;
      entBtn.addEventListener("click", () => inspectDeviceEntitlement(devId));

      const revBtn = document.createElement("button");
      revBtn.className = "btn btn-sm btn-danger";
      revBtn.type = "button";
      revBtn.textContent = "Revoke";
      revBtn.disabled = !devId;
      revBtn.addEventListener("click", () => revokeDevice(devId));

      actWrap.append(entBtn, revBtn);
      actTd.appendChild(actWrap);
      tr.append(tdName, tdPlat, tdVer, tdSeen, actTd);
      tbody.appendChild(tr);
    }
  }

  async function inspectDeviceEntitlement(deviceId) {
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try { reqOrigin = getOrigin(); } catch (err) { showBanner(err.message, "error"); return; }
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
      el("entitlement-inspector")?.classList.remove("is-hidden");
      const kidBadge = el("ent-kid-badge");
      if (kidBadge) kidBadge.textContent = `kid: ${data.kid}`;
      const jwtBox = el("ent-jwt-json");
      if (jwtBox) {
        jwtBox.textContent = JSON.stringify({
          issued_at: data.issued_at,
          expires_at: data.expires_at,
          features_count: (data.features || []).length,
          jwt_claims: decoded,
        }, null, 2);
      }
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
    try { reqOrigin = getOrigin(); } catch (err) { showBanner(err.message, "error"); return; }
    try {
      await apiFetch(`/v2/devices/${encodeURIComponent(deviceId)}`, { method: "DELETE", originOverride: reqOrigin });
      if (myAuthSeq !== authSessionSeq) return;
      showBanner("Device revoked.", "ok");
      await loadAllAuthenticatedData();
    } catch (err) {
      if (myAuthSeq !== authSessionSeq) return;
      showBanner(`Revoke device failed: ${err.message}`, "error");
    }
  }

  function getScopedSyncVaults() {
    const all = (cachedSyncResp && cachedSyncResp.scopes) || [];
    if (activeWorkspace.kind === "org") {
      const orgScope = `org:${activeWorkspace.id}`;
      const childTeamScopes = new Set(
        cachedTeams.filter((t) => t.organization_id === activeWorkspace.id).map((t) => `team:${t.team_id}`),
      );
      if (activeWorkspaceDetail && activeWorkspaceDetail.kind === "org") {
        for (const tm of activeWorkspaceDetail.data.teams || []) {
          childTeamScopes.add(tm.sync_scope || `team:${tm.team_id}`);
        }
      }
      const matched = all.filter((s) => s.scope === orgScope || childTeamScopes.has(s.scope));
      return matched.length ? matched : all;
    }
    if (activeWorkspace.kind === "team") {
      const tmScope = `team:${activeWorkspace.id}`;
      const matched = all.filter((s) => s.scope === tmScope);
      return matched.length ? matched : all;
    }
    return all;
  }

  function renderSyncScopes(syncResp) {
    const scopes = getScopedSyncVaults();
    const navSc = el("nav-scope-count");
    if (navSc) navSc.textContent = String(scopes.length);
    const lim = (syncResp && syncResp.limits) || {};
    const limEl = el("sync-limits-line");
    if (limEl) {
      limEl.textContent = `Suite qb1 encrypted · ${lim.max_changes_per_push || 500} changes/push · ${Math.round((lim.max_record_bytes || 262144) / 1024)} KiB max record · Poll ${syncResp.poll_interval_seconds || 60}s`;
    }
    const tbody = el("sync-tbody");
    if (!tbody) return;
    tbody.innerHTML = "";
    if (scopes.length === 0) {
      tbody.innerHTML = `<tr><td colspan="6" class="cell-muted" style="text-align:center;padding:28px;">No sync vaults active yet.</td></tr>`;
      return;
    }
    for (const sc of scopes) {
      const tr = document.createElement("tr");
      const typeLabel = sc.scope_type === "org" ? "Organization" : (sc.scope_type === "team" ? "Team" : (sc.scope_type === "personal" ? "Personal" : "History"));

      const tdScope = document.createElement("td"); tdScope.className = "mono"; tdScope.textContent = sc.scope;
      const tdType = document.createElement("td");
      const typePill = document.createElement("span");
      typePill.className = sc.scope_type === "org" || sc.scope_type === "team" ? "pill pill-accent" : "pill";
      typePill.textContent = typeLabel;
      tdType.appendChild(typePill);

      const tdRole = document.createElement("td"); tdRole.className = "mono"; tdRole.textContent = sc.role || "owner";
      const tdEpoch = document.createElement("td"); tdEpoch.className = "mono"; tdEpoch.textContent = String(sc.epoch ?? 1);
      const tdRev = document.createElement("td"); tdRev.className = "mono"; tdRev.textContent = String(sc.horizon ?? 0);
      const tdStatus = document.createElement("td"); tdStatus.className = "cell-actions";
      const stPill = document.createElement("span");
      stPill.className = sc.stopped ? "pill pill-danger mono" : "pill pill-accent mono";
      stPill.textContent = sc.stopped ? "Stopped" : "Active";
      tdStatus.appendChild(stPill);

      tr.append(tdScope, tdType, tdRole, tdEpoch, tdRev, tdStatus);
      tbody.appendChild(tr);
    }
  }

  function renderIncomingInvitations(invitations) {
    const strip = el("incoming-invites-strip");
    const countEl = el("incoming-invites-count");
    const tbody = el("incoming-invites-tbody");
    if (!strip || !tbody) return;
    tbody.innerHTML = "";
    if (!invitations || invitations.length === 0) {
      strip.classList.remove("visible");
      return;
    }
    strip.classList.add("visible");
    if (countEl) countEl.textContent = String(invitations.length);
    for (const inv of invitations) {
      const tr = document.createElement("tr");
      const tdName = document.createElement("td");
      const strong = document.createElement("strong");
      strong.textContent = inv.target_name;
      tdName.appendChild(strong);

      const tdType = document.createElement("td");
      const badge = document.createElement("span");
      badge.className = "pill pill-accent mono";
      badge.textContent = inv.kind === "org" ? "Organization" : "Team";
      tdType.appendChild(badge);

      const tdRole = document.createElement("td"); tdRole.className = "mono"; tdRole.textContent = inv.role;
      const tdBy = document.createElement("td"); tdBy.className = "cell-muted"; tdBy.textContent = inv.invited_by_email || "—";

      const tdAct = document.createElement("td");
      tdAct.className = "cell-actions";
      const wrap = document.createElement("div");
      wrap.style.cssText = "display:inline-flex;gap:6px;";
      const accBtn = document.createElement("button");
      accBtn.type = "button";
      accBtn.className = "btn btn-sm btn-primary";
      accBtn.textContent = "Accept";
      accBtn.addEventListener("click", () => respondToInvitation(inv, "accept"));

      const decBtn = document.createElement("button");
      decBtn.type = "button";
      decBtn.className = "btn btn-sm";
      decBtn.textContent = "Decline";
      decBtn.addEventListener("click", () => respondToInvitation(inv, "decline"));

      wrap.append(accBtn, decBtn);
      tdAct.appendChild(wrap);
      tr.append(tdName, tdType, tdRole, tdBy, tdAct);
      tbody.appendChild(tr);
    }
  }

  async function respondToInvitation(inv, action) {
    const myAuthSeq = authSessionSeq;
    let reqOrigin;
    try { reqOrigin = getOrigin(); } catch (err) { showBanner(err.message, "error"); return; }
    try {
      await apiFetch(`/v2/invitations/${encodeURIComponent(inv.kind)}/${encodeURIComponent(inv.invitation_id)}/${action}`, {
        method: "POST",
        originOverride: reqOrigin,
      });
      if (myAuthSeq !== authSessionSeq) return;
      showBanner(
        action === "accept"
          ? `Joined ${inv.kind === "org" ? "organization" : "team"} "${inv.target_name}".`
          : `Declined invitation to "${inv.target_name}".`,
        "ok",
      );
      await loadAllAuthenticatedData();
    } catch (err) {
      if (myAuthSeq !== authSessionSeq) return;
      showBanner(`Invitation ${action} failed: ${err.message}`, "error");
    }
  }

  // ================= Organizations, Teams & Members Panes =================
  function populateParentOrgSelect(preselectOrgId) {
    const parentSel = el("team-parent-org");
    if (!parentSel) return;
    parentSel.innerHTML = `<option value="">Standalone team</option>`;
    for (const o of cachedOrgs) {
      if (o.role === "owner" || o.role === "admin") {
        const opt = document.createElement("option");
        opt.value = o.organization_id;
        opt.textContent = o.name;
        parentSel.appendChild(opt);
      }
    }
    if (preselectOrgId && Array.from(parentSel.options).some((opt) => opt.value === preselectOrgId)) {
      parentSel.value = preselectOrgId;
    } else if (activeWorkspace.kind === "org" && Array.from(parentSel.options).some((opt) => opt.value === activeWorkspace.id)) {
      parentSel.value = activeWorkspace.id;
    }
  }

  function openCreateTeamModal(parentOrgId) {
    populateParentOrgSelect(parentOrgId || (activeWorkspace.kind === "org" ? activeWorkspace.id : ""));
    openModal("modal-create-team");
  }

  function openInviteModal() {
    const meta = resolveActiveWorkspaceMeta();
    const title = el("modal-invite-title");
    if (title) title.textContent = `Invite member to ${meta.name}`;
    openModal("modal-invite-member");
  }

  function renderTeamsPane() {
    const meta = resolveActiveWorkspaceMeta();
    const titleEl = el("teams-page-title");
    const subEl = el("teams-page-sub");
    const newOrgBtn = el("btn-open-create-org-modal");
    const newTeamBtn = el("btn-open-create-team-modal");
    const tbody = el("workspace-teams-tbody");
    if (!tbody) return;
    tbody.innerHTML = "";

    if (meta.kind === "org") {
      if (titleEl) titleEl.textContent = `${meta.name} · Teams`;
      if (subEl) subEl.textContent = "Teams inside this organization share encrypted sub-vaults for specific environments or projects.";
      if (newOrgBtn) newOrgBtn.style.display = "none";
      const isAdmin = meta.role === "owner" || meta.role === "admin";
      if (newTeamBtn) newTeamBtn.style.display = isAdmin ? "inline-flex" : "none";

      const orgTeams = (activeWorkspaceDetail && activeWorkspaceDetail.kind === "org" && activeWorkspaceDetail.data.teams) || [];
      if (orgTeams.length === 0) {
        tbody.innerHTML = `<tr><td colspan="5"><div class="empty-state"><h3>No teams in ${meta.name} yet</h3><p>Group engineers into teams with dedicated Suite qb1 connection vaults.</p>${isAdmin ? `<button class="btn btn-primary btn-sm" type="button" id="empty-create-team-btn">New team</button>` : ""}</div></td></tr>`;
        el("empty-create-team-btn")?.addEventListener("click", () => openCreateTeamModal(meta.id));
        return;
      }
      for (const tm of orgTeams) {
        const tr = document.createElement("tr");
        const tdName = document.createElement("td");
        const strong = document.createElement("strong"); strong.textContent = tm.name;
        tdName.appendChild(strong);
        const tdSlug = document.createElement("td"); tdSlug.className = "mono cell-muted"; tdSlug.textContent = tm.slug;
        const tdCount = document.createElement("td"); tdCount.className = "mono"; tdCount.textContent = `${tm.member_count ?? 1} member${(tm.member_count ?? 1) === 1 ? "" : "s"}`;
        const tdScope = document.createElement("td"); tdScope.className = "mono cell-muted"; tdScope.textContent = tm.sync_scope || `team:${tm.team_id}`;
        const tdAct = document.createElement("td"); tdAct.className = "cell-actions";
        if (tm.is_member !== false) {
          const openBtn = document.createElement("button");
          openBtn.type = "button";
          openBtn.className = "btn btn-sm";
          openBtn.textContent = "Open team";
          openBtn.addEventListener("click", () => selectWorkspace({ kind: "team", id: tm.team_id }, { targetPane: "members" }));
          tdAct.appendChild(openBtn);
        } else {
          tdAct.className = "cell-actions cell-muted";
          tdAct.textContent = "Not a member";
        }
        tr.append(tdName, tdSlug, tdCount, tdScope, tdAct);
        tbody.appendChild(tr);
      }
      return;
    }

    // Personal workspace view: clean directory of all Organizations & Teams with 1-click Switch!
    if (titleEl) titleEl.textContent = "Organizations & Teams";
    if (subEl) subEl.textContent = "Select a workspace to manage its members, teams, and shared vaults, or switch anytime from the top-left menu.";
    if (newOrgBtn) newOrgBtn.style.display = "inline-flex";
    if (newTeamBtn) newTeamBtn.style.display = "inline-flex";

    if (cachedOrgs.length === 0 && cachedTeams.length === 0) {
      tbody.innerHTML = `<tr><td colspan="5"><div class="empty-state"><h3>No organizations or teams yet</h3><p>Create an organization to share encrypted database connections with teammates and assign role-based permissions.</p><button class="btn btn-primary btn-sm" type="button" id="empty-create-org-btn">New organization</button></div></td></tr>`;
      el("empty-create-org-btn")?.addEventListener("click", () => openModal("modal-create-org"));
      return;
    }

    for (const org of cachedOrgs) {
      const tr = document.createElement("tr");
      const tdName = document.createElement("td");
      tdName.innerHTML = "";
      const wrap = document.createElement("div");
      wrap.className = "cell-user";
      const av = document.createElement("span");
      av.className = "avatar avatar-sq";
      av.textContent = computeInitials(org.name, "O");
      const nameBlock = document.createElement("div");
      const strong = document.createElement("strong"); strong.textContent = org.name;
      const badge = document.createElement("div"); badge.className = "cell-muted"; badge.style.fontSize = "12px"; badge.textContent = `Organization · ${org.member_count ?? 1} member${(org.member_count ?? 1) === 1 ? "" : "s"} · ${org.team_count ?? 0} team${(org.team_count ?? 0) === 1 ? "" : "s"}`;
      nameBlock.append(strong, badge);
      wrap.append(av, nameBlock);
      tdName.appendChild(wrap);

      const tdSlug = document.createElement("td"); tdSlug.className = "mono cell-muted"; tdSlug.textContent = org.slug;
      const tdRole = document.createElement("td");
      const rolePill = document.createElement("span"); rolePill.className = "pill pill-accent mono"; rolePill.textContent = org.role || "member";
      tdRole.appendChild(rolePill);
      const tdScope = document.createElement("td"); tdScope.className = "mono cell-muted"; tdScope.textContent = "Suite qb1 org vault";
      const tdAct = document.createElement("td"); tdAct.className = "cell-actions";
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "btn btn-sm";
      btn.textContent = "Open workspace";
      btn.addEventListener("click", () => selectWorkspace({ kind: "org", id: org.organization_id }, { targetPane: "members" }));
      tdAct.appendChild(btn);
      tr.append(tdName, tdSlug, tdRole, tdScope, tdAct);
      tbody.appendChild(tr);
    }

    for (const tm of cachedTeams) {
      const tr = document.createElement("tr");
      const tdName = document.createElement("td");
      const wrap = document.createElement("div");
      wrap.className = "cell-user";
      const av = document.createElement("span");
      av.className = "avatar avatar-sq";
      av.textContent = computeInitials(tm.name, "T");
      const nameBlock = document.createElement("div");
      const strong = document.createElement("strong"); strong.textContent = tm.name;
      const badge = document.createElement("div"); badge.className = "cell-muted"; badge.style.fontSize = "12px"; badge.textContent = "Team vault";
      nameBlock.append(strong, badge);
      wrap.append(av, nameBlock);
      tdName.appendChild(wrap);

      const tdSlug = document.createElement("td"); tdSlug.className = "mono cell-muted"; tdSlug.textContent = tm.slug;
      const tdSeats = document.createElement("td"); tdSeats.className = "mono"; tdSeats.textContent = tm.seat_limit == null ? "Unlimited seats" : `${tm.seat_limit} seats`;
      const tdScope = document.createElement("td"); tdScope.className = "mono cell-muted"; tdScope.textContent = "Suite qb1 team vault";
      const tdAct = document.createElement("td"); tdAct.className = "cell-actions";
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "btn btn-sm";
      btn.textContent = "Open team";
      btn.addEventListener("click", () => selectWorkspace({ kind: "team", id: tm.team_id }, { targetPane: "members" }));
      tdAct.appendChild(btn);
      tr.append(tdName, tdSlug, tdSeats, tdScope, tdAct);
      tbody.appendChild(tr);
    }
  }

  async function fetchOrgDetail(orgId) {
    const myAuthSeq = authSessionSeq;
    const reqSeq = ++detailFetchSeq;
    let reqOrigin;
    try { reqOrigin = getOrigin(); } catch { return; }
    try {
      const { data } = await apiFetch(`/v2/orgs/${encodeURIComponent(orgId)}`, { originOverride: reqOrigin });
      if (reqSeq !== detailFetchSeq || myAuthSeq !== authSessionSeq || !data) return;
      activeWorkspaceDetail = { kind: "org", data, invForbidden: false };
      renderWorkspaceMembersPane();
      renderTeamsPane();
      renderSyncScopes(cachedSyncResp);
      updateWorkspaceChrome();
    } catch (err) {
      if (reqSeq !== detailFetchSeq || myAuthSeq !== authSessionSeq) return;
      showBanner(`Failed to load organization details: ${err.message}`, "error");
    }
  }

  async function fetchTeamDetail(teamId) {
    const myAuthSeq = authSessionSeq;
    const reqSeq = ++detailFetchSeq;
    let reqOrigin;
    try { reqOrigin = getOrigin(); } catch { return; }
    try {
      const detRes = await apiFetch(`/v2/teams/${encodeURIComponent(teamId)}`, { originOverride: reqOrigin });
      if (reqSeq !== detailFetchSeq || myAuthSeq !== authSessionSeq) return;
      let invs = [];
      let invForbidden = false;
      try {
        const invRes = await apiFetch(`/v2/teams/${encodeURIComponent(teamId)}/invitations`, { originOverride: reqOrigin });
        invs = (invRes.data && invRes.data.invitations) || [];
      } catch (invErr) {
        if (invErr.status === 403) invForbidden = true;
        else throw invErr;
      }
      if (reqSeq !== detailFetchSeq || myAuthSeq !== authSessionSeq) return;
      activeWorkspaceDetail = { kind: "team", data: Object.assign({}, detRes.data, { invitations: invs }), invForbidden };
      renderWorkspaceMembersPane();
      updateWorkspaceChrome();
    } catch (err) {
      if (reqSeq !== detailFetchSeq || myAuthSeq !== authSessionSeq) return;
      showBanner(`Failed to load team details: ${err.message}`, "error");
    }
  }

  function renderWorkspaceMembersPane() {
    const mBody = el("workspace-members-tbody");
    const iBody = el("workspace-invites-tbody");
    const inviteBtn = el("btn-open-invite-modal");
    const titleEl = el("members-title");
    const subEl = el("members-sub");
    if (!mBody || !iBody || !activeWorkspaceDetail) return;

    const isOrg = activeWorkspaceDetail.kind === "org";
    const data = activeWorkspaceDetail.data;
    const wsId = isOrg ? data.organization.organization_id : data.team.team_id;
    const wsName = isOrg ? data.organization.name : data.team.name;
    const members = data.members || [];
    const invites = data.invitations || [];
    const myEmailLower = currentAccountEmail.toLowerCase();
    const myMember = members.find((m) => (m.email || "").toLowerCase() === myEmailLower);
    const callerRole = isOrg ? data.organization.role : (myMember ? myMember.role : "member");
    const isAdmin = callerRole === "owner" || callerRole === "admin";

    if (titleEl) titleEl.textContent = `${wsName} · Members`;
    if (subEl) subEl.textContent = isOrg
      ? `Manage access to ${wsName}'s organization vaults and roles.`
      : `Manage access to ${wsName}'s encrypted team vault.`;
    if (inviteBtn) inviteBtn.style.display = isAdmin ? "inline-flex" : "none";

    const navMemberCount = el("nav-member-count");
    if (navMemberCount) navMemberCount.textContent = String(members.length);
    const tabActive = el("tab-active-member-count");
    const tabPending = el("tab-pending-invite-count");
    if (tabActive) tabActive.textContent = String(members.length);
    if (tabPending) tabPending.textContent = String(invites.length);

    mBody.innerHTML = "";
    for (const m of members) {
      const isSelf = (m.email || "").toLowerCase() === myEmailLower;
      const tr = document.createElement("tr");

      const tdUser = document.createElement("td");
      const userWrap = document.createElement("div");
      userWrap.className = "cell-user";
      const av = document.createElement("span");
      av.className = "avatar";
      av.textContent = computeInitials(m.email, "U");
      const emailSpan = document.createElement("span");
      emailSpan.textContent = m.email;
      userWrap.append(av, emailSpan);
      tdUser.appendChild(userWrap);

      const tdRole = document.createElement("td");
      const tdAct = document.createElement("td");
      tdAct.className = "cell-actions";

      if (isAdmin && !isSelf) {
        const sel = document.createElement("select");
        sel.className = "select";
        sel.style.cssText = "width:auto;min-height:32px;padding:4px 10px;font-size:12.5px;";
        const roles = callerRole === "owner" ? ["owner", "admin", "editor", "viewer"] : ["admin", "editor", "viewer"];
        for (const r of roles) {
          const opt = document.createElement("option");
          opt.value = r;
          opt.textContent = r;
          if (r === m.role) opt.selected = true;
          sel.appendChild(opt);
        }
        sel.addEventListener("change", async () => {
          try {
            const path = isOrg
              ? `/v2/orgs/${encodeURIComponent(wsId)}/members/${encodeURIComponent(m.member_id)}`
              : `/v2/teams/${encodeURIComponent(wsId)}/members/${encodeURIComponent(m.member_id)}`;
            await apiFetch(path, {
              method: "PATCH",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify({ role: sel.value }),
            });
            showBanner(`Updated ${m.email} to ${sel.value}.`, "ok");
            if (isOrg) await fetchOrgDetail(wsId); else await fetchTeamDetail(wsId);
          } catch (err) {
            showBanner(`Update role failed: ${err.message}`, "error");
            if (isOrg) await fetchOrgDetail(wsId); else await fetchTeamDetail(wsId);
          }
        });
        tdRole.appendChild(sel);

        const remBtn = document.createElement("button");
        remBtn.className = "btn btn-sm btn-danger";
        remBtn.type = "button";
        remBtn.textContent = "Remove";
        remBtn.addEventListener("click", async () => {
          try {
            const path = isOrg
              ? `/v2/orgs/${encodeURIComponent(wsId)}/members/${encodeURIComponent(m.member_id)}`
              : `/v2/teams/${encodeURIComponent(wsId)}/members/${encodeURIComponent(m.member_id)}`;
            await apiFetch(path, { method: "DELETE" });
            showBanner(`Removed ${m.email} from ${wsName}.`, "ok");
            if (isOrg) await fetchOrgDetail(wsId); else await fetchTeamDetail(wsId);
          } catch (err) {
            showBanner(`Remove member failed: ${err.message}`, "error");
          }
        });
        tdAct.appendChild(remBtn);
      } else {
        const pill = document.createElement("span");
        pill.className = m.role === "owner" ? "pill pill-accent mono" : "pill mono";
        pill.textContent = m.role;
        tdRole.appendChild(pill);
        if (isSelf) {
          const youPill = document.createElement("span");
          youPill.className = "pill";
          youPill.textContent = "You";
          tdAct.appendChild(youPill);
        } else {
          tdAct.className = "cell-actions cell-muted";
          tdAct.textContent = "—";
        }
      }
      tr.append(tdUser, tdRole, tdAct);
      mBody.appendChild(tr);
    }

    // Pending invitations tab
    iBody.innerHTML = "";
    if (!isAdmin || activeWorkspaceDetail.invForbidden) {
      iBody.innerHTML = `<tr><td colspan="4" class="cell-muted" style="text-align:center;padding:28px;">Owner or admin role required to manage invitations.</td></tr>`;
    } else if (invites.length === 0) {
      iBody.innerHTML = `<tr><td colspan="4"><div class="empty-state"><h3>No pending invitations</h3><p>Invite teammates by email to share encrypted connection vaults.</p><button class="btn btn-primary btn-sm" type="button" id="empty-invite-btn">Invite member</button></div></td></tr>`;
      el("empty-invite-btn")?.addEventListener("click", () => openInviteModal());
    } else {
      for (const inv of invites) {
        const expDate = inv && inv.expires_at ? new Date(inv.expires_at) : null;
        const isExpired = Boolean(expDate && Number.isFinite(expDate.getTime()) && expDate < new Date());
        const status = inv.accepted_at ? "ACCEPTED" : (isExpired ? "EXPIRED" : "PENDING");
        const tr = document.createElement("tr");
        const tdE = document.createElement("td"); tdE.textContent = inv.email;
        const tdR = document.createElement("td"); tdR.className = "mono"; tdR.textContent = inv.role;
        const tdS = document.createElement("td");
        const sp = document.createElement("span");
        sp.className = status === "PENDING" ? "pill pill-warn mono" : "pill mono";
        sp.textContent = status;
        tdS.appendChild(sp);

        const tdA = document.createElement("td");
        tdA.className = "cell-actions";
        if (status === "PENDING" || status === "EXPIRED") {
          const revBtn = document.createElement("button");
          revBtn.type = "button";
          revBtn.className = "btn btn-sm btn-danger";
          revBtn.textContent = "Revoke";
          revBtn.addEventListener("click", async () => {
            try {
              const path = isOrg
                ? `/v2/orgs/${encodeURIComponent(wsId)}/invitations/${encodeURIComponent(inv.invitation_id)}`
                : `/v2/teams/${encodeURIComponent(wsId)}/invitations/${encodeURIComponent(inv.invitation_id)}`;
              await apiFetch(path, { method: "DELETE" });
              showBanner(`Revoked invitation for ${inv.email}.`, "ok");
              if (isOrg) await fetchOrgDetail(wsId); else await fetchTeamDetail(wsId);
            } catch (err) {
              showBanner(`Revoke invitation failed: ${err.message}`, "error");
            }
          });
          tdA.appendChild(revBtn);
        } else {
          tdA.className = "cell-actions cell-muted";
          tdA.textContent = "—";
        }
        tr.append(tdE, tdR, tdS, tdA);
        iBody.appendChild(tr);
      }
    }
  }

  function renderShares(shares, limits) {
    const navSh = el("nav-share-count");
    if (navSh) navSh.textContent = String(shares.length);
    const badge = el("share-limits-badge");
    if (badge && limits) {
      const maxLinksLabel = (limits.max_links == null || limits.max_links <= 0) ? "∞" : String(limits.max_links);
      badge.textContent = `${limits.active_links} / ${maxLinksLabel} active · ${Math.round((limits.max_snapshot_bytes || 8388608) / 1048576)} MiB max`;
    }
    const tbody = el("shares-tbody");
    if (!tbody) return;
    tbody.innerHTML = "";
    if (shares.length === 0) {
      tbody.innerHTML = `<tr><td colspan="6"><div class="empty-state"><h3>No shared links yet</h3><p>Publish expiring, read-only SQL snapshots on share.qrybase.dev with optional password protection.</p><button class="btn btn-primary btn-sm" type="button" id="empty-create-share-btn">New shared link</button></div></td></tr>`;
      el("empty-create-share-btn")?.addEventListener("click", () => openModal("modal-create-share"));
      return;
    }
    for (const s of shares) {
      const tr = document.createElement("tr");
      const expDate = s && s.expires_at ? new Date(s.expires_at) : null;
      const isExpired = Boolean(expDate && Number.isFinite(expDate.getTime()) && expDate < new Date());
      const status = (s && s.revoked_at) ? "REVOKED" : (isExpired ? "EXPIRED" : "ACTIVE");

      const tdTitle = document.createElement("td");
      const strong = document.createElement("strong"); strong.textContent = (s && s.title) || "—";
      tdTitle.appendChild(strong);
      const tdProt = document.createElement("td"); tdProt.textContent = s && s.password_protected ? "Password" : "Public link";
      const tdCsv = document.createElement("td"); tdCsv.textContent = s && s.allow_download ? "Allowed" : "Disabled";
      const tdDate = document.createElement("td"); tdDate.className = "mono cell-muted"; tdDate.textContent = formatUtcTimestamp(s && s.created_at);
      const tdStat = document.createElement("td");
      const stPill = document.createElement("span");
      stPill.className = status === "ACTIVE" ? "pill pill-accent mono" : "pill pill-danger mono";
      stPill.textContent = status;
      tdStat.appendChild(stPill);

      const tdAct = document.createElement("td");
      tdAct.className = "cell-actions";
      if (status === "ACTIVE") {
        const btn = document.createElement("button");
        btn.className = "btn btn-sm btn-danger";
        btn.type = "button";
        btn.textContent = "Revoke";
        btn.addEventListener("click", async () => {
          try {
            await apiFetch(`/v2/shares/${encodeURIComponent(s.share_id)}`, { method: "DELETE" });
            showBanner(`Revoked share "${s.title}".`, "ok");
            await loadAllAuthenticatedData();
          } catch (err) {
            showBanner(`Revoke share failed: ${err.message}`, "error");
          }
        });
        tdAct.appendChild(btn);
      } else {
        tdAct.className = "cell-actions cell-muted";
        tdAct.textContent = "—";
      }
      tr.append(tdTitle, tdProt, tdCsv, tdDate, tdStat, tdAct);
      tbody.appendChild(tr);
    }
  }

  // ================= Actions & Modal Form Handlers =================
  async function copyDesktopToken() {
    const tok = getAccessToken();
    if (!tok) { showBanner("Sign in first before copying a desktop token.", "error"); return; }
    try {
      await navigator.clipboard.writeText(tok);
      showBanner("Desktop sync token copied — paste it in QryBase Desktop (Account → Orgs & Sync).", "ok");
    } catch {
      showBanner("Clipboard blocked by browser; please allow clipboard access.", "error");
    }
  }

  el("btn-use-cloud")?.addEventListener("click", () => {
    pendingUntrustedOrigin = null;
    clearBanner();
    originInput.value = "https://api.qrybase.dev";
    checkServer();
  });
  el("btn-check-server")?.addEventListener("click", () => {
    pendingUntrustedOrigin = null;
    clearBanner();
    checkServer();
  });
  el("btn-copy-native-token")?.addEventListener("click", copyDesktopToken);
  refreshBtn?.addEventListener("click", () => loadAllAuthenticatedData(true));
  signoutBtn?.addEventListener("click", signOut);

  el("btn-open-invite-modal")?.addEventListener("click", () => openInviteModal());
  el("btn-open-create-org-modal")?.addEventListener("click", () => openModal("modal-create-org"));
  el("btn-open-create-team-modal")?.addEventListener("click", () => openCreateTeamModal());
  el("btn-open-device-modal")?.addEventListener("click", () => openModal("modal-add-device"));
  el("btn-open-share-modal")?.addEventListener("click", () => openModal("modal-create-share"));

  el("signin-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const email = el("signin-email").value.trim();
    if (!email) return;
    await startPKCESignIn(email);
  });
  googleSignInBtn?.addEventListener("click", async () => {
    await startPKCESignIn(el("signin-email").value.trim(), { provider: "google" });
  });

  el("create-org-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const name = el("org-name").value.trim();
    const slug = (el("org-slug").value.trim() || slugify(name)).toLowerCase();
    try {
      const { data } = await apiFetch("/v2/orgs", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name, slug }),
      });
      e.target.reset();
      closeModal("modal-create-org");
      showBanner(`Created organization "${data.name}".`, "ok");
      saveWorkspaceSelection({ kind: "org", id: data.organization_id });
      await loadAllAuthenticatedData();
      activatePane("members");
    } catch (err) {
      showBanner(`Create organization failed: ${err.message}`, "error");
    }
  });

  el("create-team-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const name = el("team-name").value.trim();
    const slug = (el("team-slug").value.trim() || slugify(name)).toLowerCase();
    const parentOrgId = el("team-parent-org")?.value || "";
    const path = parentOrgId ? `/v2/orgs/${encodeURIComponent(parentOrgId)}/teams` : "/v2/teams";
    try {
      const { data } = await apiFetch(path, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name, slug }),
      });
      e.target.reset();
      closeModal("modal-create-team");
      showBanner(`Created team "${data.name}".`, "ok");
      await loadAllAuthenticatedData();
    } catch (err) {
      showBanner(`Create team failed: ${err.message}`, "error");
    }
  });

  el("invite-workspace-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (activeWorkspace.kind !== "org" && activeWorkspace.kind !== "team") return;
    const wsKind = activeWorkspace.kind;
    const wsId = activeWorkspace.id;
    const email = el("invite-ws-email").value.trim();
    const role = el("invite-ws-role").value;
    const path = wsKind === "org"
      ? `/v2/orgs/${encodeURIComponent(wsId)}/invitations`
      : `/v2/teams/${encodeURIComponent(wsId)}/invitations`;
    try {
      await apiFetch(path, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ email, role }),
      });
      e.target.reset();
      closeModal("modal-invite-member");
      showBanner(`Invited ${email} as ${role}.`, "ok");
      if (wsKind === "org") await fetchOrgDetail(wsId); else await fetchTeamDetail(wsId);
    } catch (err) {
      showBanner(`Invite failed: ${err.message}`, "error");
    }
  });

  el("register-device-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const name = el("dev-name").value.trim();
    const platform = el("dev-platform").value;
    const osVersion = el("dev-os").value.trim() || "Unknown OS";
    try {
      const { data } = await apiFetch("/v2/devices", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          name,
          platform,
          app_version: "0.2.1",
          os_version: osVersion,
          install_id: crypto.randomUUID(),
          machine_id_hash: `portal-${randomBase64Url(24)}`,
        }),
      });
      e.target.reset();
      closeModal("modal-add-device");
      showBanner(`Registered device "${data.name}".`, "ok");
      await loadAllAuthenticatedData();
    } catch (err) {
      showBanner(`Register device failed: ${err.message}`, "error");
    }
  });

  el("create-share-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const reqOrigin = getOrigin();
    const title = el("new-share-title").value.trim();
    const sqlText = el("new-share-sql").value.trim();
    const pw = el("new-share-pw").value;
    const hours = parseInt(el("new-share-hours").value, 10) || 24;
    const allowDownload = el("new-share-dl").checked;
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
    try {
      const { data } = await apiFetch("/v2/shares", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      });
      e.target.reset();
      closeModal("modal-create-share");
      const callout = el("created-share-callout");
      if (callout) callout.style.display = "block";
      const tokEl = el("created-share-token");
      if (tokEl) tokEl.textContent = data.token;
      const linkEl = el("created-share-viewer-link");
      if (linkEl) linkEl.href = `share.html?origin=${encodeURIComponent(reqOrigin)}#token=${encodeURIComponent(data.token)}`;
      showBanner(`Created shared link "${title}".`, "ok");
      await loadAllAuthenticatedData();
    } catch (err) {
      showBanner(`Create share failed: ${err.message}`, "error");
    }
  });

  el("bootstrap-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    try {
      const { data } = await apiFetch("/bootstrap/redeem", {
        method: "POST",
        noAuth: true,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          code: el("bs-code").value.trim(),
          email: el("bs-email").value.trim(),
          display_name: el("bs-name").value.trim(),
        }),
      });
      el("bs-code").value = "";
      showBanner(`Bootstrap claimed! ${data.email} is now Server Admin.`, "ok");
    } catch (err) {
      showBanner(`Bootstrap redeem failed: ${err.message}`, "error");
    }
  });

  // Billing controls
  document.querySelectorAll("[data-portal-billing]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const mode = btn.dataset.portalBilling === "monthly" ? "monthly" : "annual";
      currentBillingCadence = mode;
      sessionStorage.setItem(STORAGE_DESIRED_BILLING, mode);
      document.querySelectorAll("[data-portal-billing]").forEach((b) => b.classList.toggle("active", b.dataset.portalBilling === mode));
      renderPricing(lastPricingCatalog);
      updateSwipeCheckoutPreview();
    });
  });

  document.querySelectorAll("[data-portal-currency]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const curr = btn.dataset.portalCurrency === "MVR" ? "MVR" : "USD";
      currentBillingCurrency = curr;
      sessionStorage.setItem(STORAGE_DESIRED_CURRENCY, curr);
      document.querySelectorAll("[data-portal-currency]").forEach((b) => b.classList.toggle("active", b.dataset.portalCurrency === curr));
      renderPricing(lastPricingCatalog);
      updateSwipeCheckoutPreview();
    });
  });

  el("swipe-checkout-close")?.addEventListener("click", () => {
    stopSwipePolling();
    activeCheckoutPlan = null;
    const card = el("swipe-checkout-card");
    if (card) card.style.display = "none";
    renderActiveSwipePayment(null);
  });
  el("swipe-method-select")?.addEventListener("change", updateSwipeCheckoutPreview);
  el("swipe-seats-input")?.addEventListener("input", updateSwipeCheckoutPreview);
  el("swipe-pay-check-btn")?.addEventListener("click", () => {
    if (activeSwipePayment && activeSwipePayment.id) pollSwipePaymentStatus(activeSwipePayment.id, false);
  });
  el("btn-refresh-billing")?.addEventListener("click", () => loadBillingOverview());
  el("btn-refresh-invoices")?.addEventListener("click", () => loadBillingOverview());
  el("btn-print-invoice")?.addEventListener("click", () => window.print());
  el("btn-sa-refresh")?.addEventListener("click", () => loadSuperadminData());
  el("btn-open-adjustment-modal")?.addEventListener("click", () => {
    populateAdjustmentTargetPickers();
    updateAdjustmentPreview();
    openModal("modal-create-adjustment");
  });

  document.querySelectorAll("[data-sa-tab]").forEach((btn) => {
    btn.addEventListener("click", () => {
      activeSuperadminTab = btn.dataset.saTab || "adjustments";
      document.querySelectorAll("[data-sa-tab]").forEach((b) => b.classList.toggle("active", b.dataset.saTab === activeSuperadminTab));
      el("sa-panel-adjustments")?.classList.toggle("is-hidden", activeSuperadminTab !== "adjustments");
      el("sa-panel-invoices")?.classList.toggle("is-hidden", activeSuperadminTab !== "invoices");
      el("sa-panel-access")?.classList.toggle("is-hidden", activeSuperadminTab !== "access");
    });
  });

  ["adj-target-type", "adj-plan", "adj-interval", "adj-seats", "adj-discount-type", "adj-discount-percent", "adj-fixed-price", "adj-currency"].forEach((id) => {
    el(id)?.addEventListener("input", updateAdjustmentPreview);
    el(id)?.addEventListener("change", updateAdjustmentPreview);
  });

  el("create-adjustment-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const targetType = el("adj-target-type")?.value || "account";
    const planId = el("adj-plan")?.value || "team";
    const interval = el("adj-interval")?.value || "annual";
    const seats = Math.max(1, parseInt(el("adj-seats")?.value, 10) || 1);
    const discountType = el("adj-discount-type")?.value || "comp";
    const currency = el("adj-currency")?.value || "USD";
    const reason = (el("adj-reason")?.value || "").trim();
    const generateBill = Boolean(el("adj-generate-bill")?.checked);

    const payload = {
      target_type: targetType,
      plan_id: planId,
      billing_interval: interval,
      seats,
      discount_type: discountType,
      currency,
      reason,
      generate_bill: generateBill,
    };
    if (targetType === "account") {
      payload.target_email = (el("adj-target-email")?.value || "").trim();
    } else {
      payload.target_org_id = el("adj-target-org")?.value || "";
    }
    if (discountType === "percent") {
      payload.discount_percent = parseFloat(el("adj-discount-percent")?.value) || 0;
    } else if (discountType === "fixed") {
      payload.fixed_price_cents = Math.round((parseFloat(el("adj-fixed-price")?.value) || 0) * 100);
    }

    try {
      const { data } = await apiFetch("/v2/admin/plan-adjustments", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      e.target.reset();
      closeModal("modal-create-adjustment");
      const billPart = data.invoice ? ` Bill ${data.invoice.invoice_number} generated.` : "";
      showBanner(`Plan adjustment saved.${billPart}`, "ok");
      await Promise.all([loadSuperadminData(), loadBillingOverview()]);
      if (data.invoice) openInvoiceModal(data.invoice);
    } catch (err) {
      showBanner(`Failed to save plan adjustment: ${err.message}`, "error");
    }
  });

  el("sa-access-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    try {
      const { data } = await apiFetch("/v2/admin/access", {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          superadmin_emails: parseListInput(el("sa-emails-input")?.value),
          superadmin_domains: parseListInput(el("sa-domains-input")?.value),
          allowed_domains: parseListInput(el("sa-allowed-domains-input")?.value),
          email_login_mode: el("sa-email-login-mode-select")?.value || "password",
        }),
      });
      cachedAdminAccess = data;
      renderSuperadminAccess();
      showBanner("Server access & mail login policy saved.", "ok");
    } catch (err) {
      showBanner(`Failed to save access policy: ${err.message}`, "error");
    }
  });

  // Security pane handlers (Passkeys + TOTP MFA)
  el("btn-sec-refresh")?.addEventListener("click", () => loadSecurityData());
  el("passkey-register-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!window.PublicKeyCredential || !navigator.credentials) {
      showBanner("WebAuthn Passkeys are not supported in this browser.", "error");
      return;
    }
    const nameInput = el("passkey-name-input");
    const submitBtn = el("btn-register-passkey");
    if (submitBtn) submitBtn.disabled = true;
    try {
      const { data: beginData } = await apiFetch("/v2/account/passkeys/begin", { method: "POST" });
      const pk = beginData.publicKey;
      pk.challenge = b64uToArrayBuffer(pk.challenge);
      pk.user.id = b64uToArrayBuffer(pk.user.id);
      if (Array.isArray(pk.excludeCredentials)) {
        pk.excludeCredentials = pk.excludeCredentials.map((c) => ({ ...c, id: b64uToArrayBuffer(c.id) }));
      }
      const cred = await navigator.credentials.create({ publicKey: pk });
      if (!cred) throw new Error("Passkey registration was cancelled.");
      const transports = typeof cred.response.getTransports === "function" ? cred.response.getTransports() : [];
      const label = (nameInput?.value || "").trim() || "Passkey";
      await apiFetch("/v2/account/passkeys/finish", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          challenge_id: beginData.challenge_id,
          name: label,
          id: cred.id,
          rawId: arrayBufferToB64u(cred.rawId),
          response: {
            clientDataJSON: arrayBufferToB64u(cred.response.clientDataJSON),
            attestationObject: arrayBufferToB64u(cred.response.attestationObject),
            transports,
          },
        }),
      });
      if (nameInput) nameInput.value = "";
      showBanner(`Passkey "${label}" registered.`, "ok");
      await loadSecurityData();
    } catch (err) {
      showBanner(err?.name === "NotAllowedError" ? "Passkey registration was cancelled." : `Passkey registration failed: ${err.message}`, "error");
    } finally {
      if (submitBtn) submitBtn.disabled = false;
    }
  });

  el("btn-mfa-begin")?.addEventListener("click", async () => {
    try {
      const { data } = await apiFetch("/v2/account/mfa/totp/setup", { method: "POST" });
      pendingMfaUri = data.otpauth_uri || "";
      if (el("sec-mfa-secret")) el("sec-mfa-secret").textContent = data.secret || "";
      el("sec-mfa-setup-box")?.classList.remove("is-hidden");
      el("sec-recovery-codes-box")?.classList.add("is-hidden");
      el("sec-mfa-confirm-code")?.focus();
    } catch (err) {
      showBanner(`Could not start MFA setup: ${err.message}`, "error");
    }
  });
  el("btn-mfa-cancel-setup")?.addEventListener("click", () => el("sec-mfa-setup-box")?.classList.add("is-hidden"));
  el("btn-copy-mfa-secret")?.addEventListener("click", async () => {
    const s = el("sec-mfa-secret")?.textContent?.trim();
    if (s) { await navigator.clipboard.writeText(s).catch(() => {}); showBanner("TOTP secret copied.", "ok"); }
  });
  el("btn-copy-mfa-uri")?.addEventListener("click", async () => {
    if (pendingMfaUri) { await navigator.clipboard.writeText(pendingMfaUri).catch(() => {}); showBanner("otpauth:// URI copied.", "ok"); }
  });
  el("mfa-confirm-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const code = (el("sec-mfa-confirm-code")?.value || "").trim();
    try {
      const { data } = await apiFetch("/v2/account/mfa/totp/confirm", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ code }),
      });
      el("sec-mfa-setup-box")?.classList.add("is-hidden");
      if (el("sec-mfa-confirm-code")) el("sec-mfa-confirm-code").value = "";
      if (Array.isArray(data.recovery_codes) && data.recovery_codes.length) {
        if (el("sec-recovery-codes-pre")) el("sec-recovery-codes-pre").textContent = data.recovery_codes.join("\n");
        el("sec-recovery-codes-box")?.classList.remove("is-hidden");
      }
      showBanner("Authenticator app MFA enabled! Save your recovery codes now.", "ok");
      await loadSecurityData();
    } catch (err) {
      showBanner(`MFA verification failed: ${err.message}`, "error");
    }
  });
  el("btn-mfa-regen")?.addEventListener("click", () => {
    activeMfaActionMode = "regen";
    if (el("sec-mfa-action-label")) el("sec-mfa-action-label").textContent = "Enter 6-digit authenticator code to regenerate recovery codes";
    if (el("btn-mfa-action-submit")) el("btn-mfa-action-submit").textContent = "Regenerate codes";
    el("sec-mfa-action-box")?.classList.remove("is-hidden");
    el("sec-mfa-action-code")?.focus();
  });
  el("btn-mfa-disable")?.addEventListener("click", () => {
    activeMfaActionMode = "disable";
    if (el("sec-mfa-action-label")) el("sec-mfa-action-label").textContent = "Enter authenticator or recovery code to disable MFA";
    if (el("btn-mfa-action-submit")) el("btn-mfa-action-submit").textContent = "Disable MFA";
    el("sec-mfa-action-box")?.classList.remove("is-hidden");
    el("sec-mfa-action-code")?.focus();
  });
  el("btn-mfa-action-cancel")?.addEventListener("click", () => {
    activeMfaActionMode = "";
    el("sec-mfa-action-box")?.classList.add("is-hidden");
  });
  el("mfa-action-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const code = (el("sec-mfa-action-code")?.value || "").trim();
    try {
      if (activeMfaActionMode === "regen") {
        const { data } = await apiFetch("/v2/account/mfa/recovery-codes/regenerate", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ code }),
        });
        if (el("sec-recovery-codes-pre")) el("sec-recovery-codes-pre").textContent = (data.recovery_codes || []).join("\n");
        el("sec-recovery-codes-box")?.classList.remove("is-hidden");
        showBanner("Generated 10 fresh recovery codes. Previous codes are invalidated.", "ok");
      } else if (activeMfaActionMode === "disable") {
        await apiFetch("/v2/account/mfa/totp/disable", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ code }),
        });
        el("sec-recovery-codes-box")?.classList.add("is-hidden");
        showBanner("Authenticator app MFA disabled.", "ok");
      }
      if (el("sec-mfa-action-code")) el("sec-mfa-action-code").value = "";
      el("sec-mfa-action-box")?.classList.add("is-hidden");
      await loadSecurityData();
    } catch (err) {
      showBanner(`MFA update failed: ${err.message}`, "error");
    }
  });
  el("btn-copy-recovery-codes")?.addEventListener("click", async () => {
    const txt = el("sec-recovery-codes-pre")?.textContent?.trim();
    if (txt) { await navigator.clipboard.writeText(txt).catch(() => {}); showBanner("Recovery codes copied to clipboard.", "ok"); }
  });

  el("swipe-checkout-form")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!activeCheckoutPlan) return;
    const method = el("swipe-method-select")?.value || "LINK";
    const seats = activeCheckoutPlan === "team" ? Math.max(1, parseInt(el("swipe-seats-input")?.value, 10) || 1) : 1;
    const vpa = (el("swipe-vpa-input")?.value || "").trim();
    const submitBtn = el("swipe-checkout-submit");
    if (submitBtn) submitBtn.disabled = true;
    try {
      const body = { plan_id: activeCheckoutPlan, billing_interval: currentBillingCadence, seats, currency: currentBillingCurrency, payment_type: method };
      if (method === "CONTACT") body.recipient_vpa = vpa;
      const { data } = await apiFetch("/v2/billing/checkout", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      });
      if (data && data.invoice && !data.payment) {
        showBanner(`Complimentary adjusted plan activated — Bill ${data.invoice.invoice_number} ($0.00) generated.`, "ok");
        await loadBillingOverview();
        openInvoiceModal(data.invoice);
      } else if (data && data.payment) {
        renderActiveSwipePayment(data.payment);
        if (data.payment.status === "PENDING") {
          startSwipePolling(data.payment.id);
          showBanner(`Swipe payment created (${data.payment.reference || data.payment.short_code || "PENDING"}).`, "ok");
        } else if (data.payment.status === "COMPLETED") {
          showBanner("Swipe payment completed and subscription activated!", "ok");
        }
        await loadBillingOverview();
      }
    } catch (err) {
      showBanner(`Swipe checkout failed: ${err.message}`, "error");
    } finally {
      if (submitBtn) submitBtn.disabled = false;
    }
  });

  // Quick-jump cells & account ID copy
  document.querySelectorAll("[data-jump-pane]").forEach((btn) => {
    btn.addEventListener("click", () => activatePane(btn.dataset.jumpPane));
  });
  el("btn-copy-account-id")?.addEventListener("click", async () => {
    const accEl = el("ov-account-id");
    const raw = (accEl && (accEl.dataset.rawId || accEl.textContent)) || "";
    if (!raw || raw === "—") return;
    try {
      await navigator.clipboard.writeText(raw.trim());
      showBanner("Account ID copied to clipboard.", "ok");
    } catch {
      showBanner("Could not copy Account ID.", "error");
    }
  });

  // ================= Command Palette (Cmd+K / Ctrl+K) =================
  (function initPortalCmdK() {
    const backdrop = el("portal-cmdk");
    const input = el("portal-cmdk-input");
    const list = el("portal-cmdk-list");
    const trigger = el("portal-cmdk-btn");
    if (!backdrop || !input || !list) return;

    function buildActions() {
      const items = [
        { label: "Switch to Personal account", hint: "Workspace", run: () => selectWorkspace({ kind: "personal" }) },
      ];
      for (const org of cachedOrgs) {
        items.push({ label: `Switch to ${org.name}`, hint: `Org · ${org.role}`, run: () => selectWorkspace({ kind: "org", id: org.organization_id }) });
      }
      for (const tm of cachedTeams) {
        items.push({ label: `Switch to ${tm.name}`, hint: "Team vault", run: () => selectWorkspace({ kind: "team", id: tm.team_id }) });
      }
      items.push(
        { label: "Create organization", hint: "New org", run: () => openModal("modal-create-org") },
        { label: "Create team", hint: "New team", run: () => openCreateTeamModal() },
        { label: "Overview", hint: "Page", run: () => activatePane("overview") },
        { label: "Sync Vaults", hint: "Suite qb1", run: () => activatePane("sync") },
        { label: "Security", hint: "Passkeys & TOTP MFA", run: () => activatePane("security") },
        { label: "Plan & Billing", hint: "Swipe USD/MVR", run: () => activatePane("pricing") },
        { label: "Self-Host Setup", hint: "OIDC & bootstrap", run: () => activatePane("bootstrap") },
        ...(isSuperadmin ? [{ label: "Superadmin", hint: "Adjusted plans, bills & domains", run: () => activatePane("superadmin") }] : []),
        { label: "Copy Desktop Token", hint: "Pair desktop app", run: copyDesktopToken },
        { label: "Refresh Data", hint: "Sync now", run: () => loadAllAuthenticatedData(true) },
        { label: "Toggle Dark / Light Theme", hint: "Appearance", run: () => themeToggleBtn?.click() },
        { label: "Sign Out", hint: "Revoke session", run: signOut },
      );
      return items;
    }

    let activeIdx = 0;
    let filtered = [];

    function render() {
      const all = buildActions();
      const q = (input.value || "").trim().toLowerCase();
      filtered = q ? all.filter((a) => (a.label + " " + a.hint).toLowerCase().includes(q)) : all;
      if (activeIdx >= filtered.length) activeIdx = 0;
      list.innerHTML = "";
      if (filtered.length === 0) {
        const empty = document.createElement("div");
        empty.style.cssText = "padding:14px 12px;font-size:13px;color:var(--p-muted);";
        empty.textContent = "No matching commands.";
        list.appendChild(empty);
        return;
      }
      filtered.forEach((item, idx) => {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "cmdk-item" + (idx === activeIdx ? " active" : "");
        const left = document.createElement("span"); left.textContent = item.label;
        const right = document.createElement("span"); right.className = "cmdk-hint"; right.textContent = item.hint;
        btn.append(left, right);
        btn.addEventListener("click", () => { close(); item.run(); });
        list.appendChild(btn);
      });
    }

    function open() {
      if (!isSignedIn) return;
      closeWorkspacePopover();
      backdrop.classList.add("open");
      input.value = "";
      activeIdx = 0;
      render();
      setTimeout(() => input.focus(), 10);
    }
    function close() { backdrop.classList.remove("open"); }

    trigger?.addEventListener("click", open);
    backdrop.addEventListener("click", (e) => { if (e.target === backdrop) close(); });
    input.addEventListener("input", () => { activeIdx = 0; render(); });
    input.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown") { e.preventDefault(); activeIdx = (activeIdx + 1) % Math.max(1, filtered.length); render(); }
      else if (e.key === "ArrowUp") { e.preventDefault(); activeIdx = (activeIdx - 1 + Math.max(1, filtered.length)) % Math.max(1, filtered.length); render(); }
      else if (e.key === "Enter" && filtered[activeIdx]) { e.preventDefault(); const fn = filtered[activeIdx].run; close(); fn(); }
      else if (e.key === "Escape") close();
    });
    document.addEventListener("keydown", (e) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k" && isSignedIn) {
        e.preventDefault();
        if (backdrop.classList.contains("open")) close(); else open();
      } else if (e.key === "Escape" && backdrop.classList.contains("open")) {
        close();
      }
    });
  })();

  function capturePlanIntentFromURL() {
    const params = new URLSearchParams(window.location.search);
    const plan = (params.get("plan") || "").toLowerCase();
    const billing = (params.get("billing") || "").toLowerCase();
    const currency = (params.get("currency") || "").toUpperCase();
    const tab = (params.get("tab") || "").toLowerCase();
    if (plan === "pro" || plan === "team" || plan === "free") sessionStorage.setItem(STORAGE_DESIRED_PLAN, plan);
    if (billing === "monthly" || billing === "annual") sessionStorage.setItem(STORAGE_DESIRED_BILLING, billing);
    if (currency === "USD" || currency === "MVR") sessionStorage.setItem(STORAGE_DESIRED_CURRENCY, currency);

    const savedBilling = sessionStorage.getItem(STORAGE_DESIRED_BILLING);
    if (savedBilling === "monthly" || savedBilling === "annual") {
      currentBillingCadence = savedBilling;
      document.querySelectorAll("[data-portal-billing]").forEach((b) => b.classList.toggle("active", b.dataset.portalBilling === savedBilling));
    }
    const savedCurrency = sessionStorage.getItem(STORAGE_DESIRED_CURRENCY);
    if (savedCurrency === "USD" || savedCurrency === "MVR") {
      currentBillingCurrency = savedCurrency;
      document.querySelectorAll("[data-portal-currency]").forEach((b) => b.classList.toggle("active", b.dataset.portalCurrency === savedCurrency));
    }
    const savedPlan = sessionStorage.getItem(STORAGE_DESIRED_PLAN);
    const note = el("signin-plan-note");
    if (note && (savedPlan === "pro" || savedPlan === "team")) {
      const label = savedPlan === "team" ? "QryBase Team" : "QryBase Pro";
      const cadence = currentBillingCadence === "monthly" ? "Monthly" : "Annual";
      note.textContent = `Selected: ${label} (${cadence} · ${currentBillingCurrency} via Swipe)`;
      note.style.display = "inline-flex";
    }
    return tab === "pricing" || savedPlan === "pro" || savedPlan === "team";
  }

  // Cross-tab sync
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

  // Boot sequence
  (async () => {
    clearBanner();
    const openPricingAfterAuth = capturePlanIntentFromURL();
    if (!hasOAuthCallback) preHydrateFromCache();
    await handleOAuthCallbackIfPresent();
    if (hasOAuthCallback) preHydrateFromCache();
    await Promise.all([checkServer(), loadAllAuthenticatedData()]);
    document.documentElement.classList.remove("portal-booting");
    if (isSignedIn && openPricingAfterAuth) {
      activatePane("pricing");
      const savedPlan = sessionStorage.getItem(STORAGE_DESIRED_PLAN);
      if ((savedPlan === "pro" || savedPlan === "team") && currentServerProfile !== "selfhosted") {
        openSwipeCheckout(savedPlan);
      }
    }
    if (pendingUntrustedOrigin) showUntrustedOriginPrompt(pendingUntrustedOrigin);
  })();
})();
