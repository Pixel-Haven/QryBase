// Synchronous pre-paint boot script (CSP script-src 'self' compliant).
// Runs in <head> before first paint to eliminate dark/light theme FOUC,
// Sign-In <-> Account topbar flash, Portal login-screen flash, Google button
// layout jump, and Share Viewer gate flash.
(() => {
  const root = document.documentElement;

  function safeGet(store, key) {
    try { return store.getItem(key); } catch { return null; }
  }
  function safeSet(store, key, val) {
    try { store.setItem(key, val); } catch {}
  }

  // 1. Pre-paint pure-neutral Dark / Light theme
  if (safeGet(window.localStorage, "qb_theme") === "light") {
    root.setAttribute("data-theme", "light");
  } else {
    root.removeAttribute("data-theme");
  }

  // 2. Transparent one-time migration of legacy sessionStorage portal tokens -> localStorage
  if (!safeGet(window.localStorage, "qb_portal_access_token") && safeGet(window.sessionStorage, "qb_portal_access_token")) {
    const sAccess = safeGet(window.sessionStorage, "qb_portal_access_token");
    const sRefresh = safeGet(window.sessionStorage, "qb_portal_refresh_token");
    const sTokOrigin = safeGet(window.sessionStorage, "qb_portal_token_origin");
    const sOrigin = safeGet(window.sessionStorage, "qb_portal_api_origin");
    if (sAccess && sTokOrigin) {
      safeSet(window.localStorage, "qb_portal_access_token", sAccess);
      safeSet(window.localStorage, "qb_portal_token_origin", sTokOrigin);
      if (sRefresh) safeSet(window.localStorage, "qb_portal_refresh_token", sRefresh);
      if (sOrigin) safeSet(window.localStorage, "qb_portal_api_origin", sOrigin);
    }
  }

  // 3. Cross-subdomain non-secret signed-in hint (qb_authed=1 cookie or local token)
  const hasCookieHint = /(?:^|;\s*)qb_authed=1(?:;|$)/.test(document.cookie || "");
  const localAccess = safeGet(window.localStorage, "qb_portal_access_token");
  if (hasCookieHint || localAccess) {
    root.classList.add("is-signed-in");
  }

  const host = (window.location.hostname || "").toLowerCase();
  const path = (window.location.pathname || "").toLowerCase();

  // 4. Portal pre-paint state machine (account.qrybase.dev or /portal[.html])
  const isPortal = host === "account.qrybase.dev" || path === "/portal" || path === "/portal.html";
  if (isPortal) {
    const params = new URLSearchParams(window.location.search || "");
    const hasOAuthCode = Boolean(params.get("code") && !params.get("error"));

    const validateOrigin = (raw) => {
      const trimmed = (raw || "").trim().replace(/\/+$/, "");
      if (!trimmed) return null;
      try {
        const u = new URL(trimmed);
        if ((u.pathname && u.pathname !== "/") || u.search || u.hash || u.username || u.password) return null;
        const h = u.hostname.toLowerCase();
        const isLoopback = h === "localhost" || h === "127.0.0.1" || h === "[::1]" || h === "::1";
        if (u.protocol !== "https:" && !(u.protocol === "http:" && isLoopback)) return null;
        return u.origin;
      } catch {
        return null;
      }
    };

    const defaultOrigin = () => {
      if (host === "account.qrybase.dev" || host === "qrybase.dev") return "https://api.qrybase.dev";
      if (host === "127.0.0.1" || host === "localhost") return "http://127.0.0.1:8080";
      if (window.location.protocol === "https:" || window.location.protocol === "http:") return window.location.origin;
      return "https://api.qrybase.dev";
    };

    const savedOrigin = validateOrigin(safeGet(window.localStorage, "qb_portal_api_origin"));
    const queryOrigin = validateOrigin(params.get("origin"));
    const defOrigin = defaultOrigin();
    const targetOrigin = hasOAuthCode
      ? (savedOrigin || defOrigin)
      : (queryOrigin && (queryOrigin === defOrigin || queryOrigin === savedOrigin)
          ? queryOrigin
          : (savedOrigin || defOrigin));

    const tokenOrigin = validateOrigin(safeGet(window.localStorage, "qb_portal_token_origin"));
    const hasMatchingSession = Boolean(localAccess && tokenOrigin === targetOrigin);

    if (hasOAuthCode) {
      root.classList.add("portal-booting");
      document.title = "Signing in… — QryBase";
    } else if (hasMatchingSession) {
      root.classList.add("portal-authed");
      document.title = "Account Portal — QryBase";
    } else {
      let googleReady = targetOrigin === "https://api.qrybase.dev";
      try {
        const rawProv = safeGet(window.localStorage, "qb_portal_providers_cache");
        if (rawProv) {
          const parsed = JSON.parse(rawProv);
          if (parsed && parsed.origin === targetOrigin && typeof parsed.google === "boolean") {
            googleReady = parsed.google;
          }
        }
      } catch {}
      if (googleReady) {
        root.classList.add("portal-google-ready");
      }
    }
  }

  // 5. Share Viewer pre-paint state (share.qrybase.dev or /share[.html] or /s/<token>)
  const isShare = host === "share.qrybase.dev" || path === "/share" || path === "/share.html" || path.startsWith("/s/");
  if (isShare) {
    const params = new URLSearchParams(window.location.search || "");
    const hashParams = new URLSearchParams((window.location.hash || "").replace(/^#/, ""));
    const pathMatch = (window.location.pathname || "").match(/\/s\/([0-9A-Za-z]{43})/);
    const hasToken = Boolean((pathMatch && pathMatch[1]) || params.get("token") || hashParams.get("token"));
    const queryOrigin = params.get("origin");
    if (hasToken && !queryOrigin) {
      root.classList.add("share-loading");
    }
  }
})();
