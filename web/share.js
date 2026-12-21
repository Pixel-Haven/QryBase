(() => {
  const formEl = document.getElementById("share-form");
  const originEl = document.getElementById("api-origin");
  const tokenEl = document.getElementById("share-token");
  const pwEl = document.getElementById("share-password");
  const statusEl = document.getElementById("status-line");
  const viewEl = document.getElementById("snapshot-view");
  const titleEl = document.getElementById("share-title");
  const metaEl = document.getElementById("share-meta");
  const sqlEl = document.getElementById("share-sql");
  const tableEl = document.getElementById("result-table");
  const deepLinkEl = document.getElementById("deep-link-btn");
  const downloadBtn = document.getElementById("download-csv-btn");
  const reportBtn = document.getElementById("report-btn");

  let lastSnapshot = null;
  let loadSeq = 0;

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

  function defaultOriginForHost() {
    const host = window.location.hostname.toLowerCase();
    if (host === "share.qrybase.dev" || host === "account.qrybase.dev" || host === "qrybase.dev") {
      return "https://api.qrybase.dev";
    }
    if (window.location.protocol === "http:" || window.location.protocol === "https:") {
      return window.location.origin;
    }
    return "http://127.0.0.1:8080";
  }

  // Extract token from /s/<token>, ?token=, or #token= and scrub sensitive query/hash params from URL
  const params = new URLSearchParams(window.location.search);
  const hashParams = new URLSearchParams((window.location.hash || "").replace(/^#/, ""));
  const pathMatch = window.location.pathname.match(/\/s\/([0-9A-Za-z]{43})/);
  const initialToken = (pathMatch ? pathMatch[1] : (params.get("token") || hashParams.get("token") || "")).trim();
  const rawQueryOrigin = params.get("origin");
  const queryOrigin = rawQueryOrigin ? validateOrigin(rawQueryOrigin) : null;
  const defaultOrigin = defaultOriginForHost();

  // Scrub ?token= / #token= from address bar immediately so tokens do not persist in browser history
  if (params.has("token") || hashParams.has("token")) {
    const cleanParams = new URLSearchParams(window.location.search);
    cleanParams.delete("token");
    const qs = cleanParams.toString();
    const cleanUrl = `${window.location.pathname}${qs ? `?${qs}` : ""}`;
    window.history.replaceState({}, document.title, cleanUrl);
  }

  const requiresOriginConfirmation = Boolean(queryOrigin && queryOrigin !== defaultOrigin);
  if (queryOrigin) {
    originEl.value = queryOrigin;
  } else {
    originEl.value = defaultOrigin;
  }
  if (initialToken) tokenEl.value = initialToken;

  function setStatus(message, isError = false) {
    statusEl.textContent = message;
    statusEl.style.color = isError ? "var(--qb-prod-accent)" : "var(--qb-muted)";
  }

  // Clear password whenever user switches token or API origin to prevent accidental credential reuse
  originEl.addEventListener("input", () => { pwEl.value = ""; });
  tokenEl.addEventListener("input", () => { pwEl.value = ""; });

  async function safeParseJSON(resp) {
    const text = await resp.text();
    if (!text) return null;
    try {
      return JSON.parse(text);
    } catch {
      return { detail: text.slice(0, 200) };
    }
  }

  async function loadSnapshot(event) {
    if (event) event.preventDefault();
    const myLoadSeq = ++loadSeq;
    const origin = validateOrigin(originEl.value);
    if (!origin) {
      setStatus("API origin must use https:// (or loopback http://) with no path.", true);
      return;
    }
    let token = tokenEl.value.trim();
    const pastedMatch = token.match(/\/s\/([0-9A-Za-z]{43})/) || token.match(/[?&#]token=([0-9A-Za-z]{43})/);
    if (pastedMatch) {
      token = pastedMatch[1];
      tokenEl.value = token;
    }
    if (!token) {
      setStatus("Paste a share link or code to view the query.", true);
      return;
    }
    const originSuffix = origin !== "https://api.qrybase.dev"
      ? `&origin=${encodeURIComponent(origin)}`
      : "";
    deepLinkEl.href = `qrybase://share?token=${encodeURIComponent(token)}${originSuffix}`;
    setStatus("Fetching snapshot...");

    const headers = {};
    if (pwEl.value) headers["X-Share-Password"] = pwEl.value;

    try {
      const resp = await fetch(`${origin}/v2/shared/${encodeURIComponent(token)}`, { headers });
      const data = await safeParseJSON(resp);
      if (myLoadSeq !== loadSeq) return;
      if (!resp.ok || !data || !data.snapshot || !Array.isArray(data.snapshot.columns) || !Array.isArray(data.snapshot.rows)) {
        document.documentElement.classList.remove("share-loading", "share-loaded");
        viewEl.style.display = "none";
        lastSnapshot = null;
        const code = (data && data.code) || "error";
        const detail = (data && data.detail) || resp.statusText || "Unexpected server response";
        if (resp.status === 401 && code === "share_password_required") {
          const opts = document.getElementById("share-options");
          if (opts) opts.open = true;
          setStatus("This shared link is password-protected. Enter the password below and click Open.", true);
          pwEl.focus();
        } else if (resp.status === 410) {
          setStatus("410 Gone: This share link has expired or been revoked.", true);
        } else {
          setStatus(`${resp.status} ${code}: ${detail}`, true);
        }
        return;
      }
      lastSnapshot = { origin, token, data };
      pwEl.value = "";
      renderSnapshot(data);
      setStatus(`Loaded ${data.snapshot.rows.length} rows (${data.snapshot.columns.length} columns).`);
    } catch (err) {
      if (myLoadSeq !== loadSeq) return;
      document.documentElement.classList.remove("share-loading", "share-loaded");
      viewEl.style.display = "none";
      lastSnapshot = null;
      setStatus(`Network error: ${err.message}`, true);
    }
  }

  function safeIsoDate(raw) {
    if (!raw) return null;
    const dt = new Date(raw);
    return Number.isFinite(dt.getTime()) ? dt.toISOString() : null;
  }

  function renderSnapshot(data) {
    document.documentElement.classList.remove("share-loading");
    document.documentElement.classList.add("share-loaded");
    viewEl.style.display = "block";
    titleEl.textContent = data.title || "Untitled Share";
    const metaParts = [
      `${data.snapshot.rows.length} rows`,
      `${data.snapshot.columns.length} columns`,
    ];
    const createdIso = safeIsoDate(data.created_at);
    const expiresIso = safeIsoDate(data.expires_at);
    if (createdIso) metaParts.push(`Created ${createdIso}`);
    if (expiresIso) metaParts.push(`Expires ${expiresIso}`);
    metaEl.textContent = metaParts.join(" · ");

    sqlEl.textContent = data.sql_text || "";
    downloadBtn.style.display = data.allow_download ? "inline-flex" : "none";
    reportBtn.disabled = false;

    const thead = tableEl.querySelector("thead");
    const tbody = tableEl.querySelector("tbody");
    thead.innerHTML = "";
    tbody.innerHTML = "";

    const htr = document.createElement("tr");
    const gutterTh = document.createElement("th");
    gutterTh.textContent = "#";
    htr.appendChild(gutterTh);
    for (const col of data.snapshot.columns) {
      const th = document.createElement("th");
      const safeCol = col && typeof col === "object" ? col : { name: "" };
      const colName = safeCol.name == null ? "" : String(safeCol.name);
      th.textContent = safeCol.masked ? `${colName} [masked]` : colName;
      htr.appendChild(th);
    }
    thead.appendChild(htr);

    data.snapshot.rows.forEach((row, idx) => {
      const tr = document.createElement("tr");
      const numTd = document.createElement("td");
      numTd.className = "null";
      numTd.textContent = String(idx + 1);
      tr.appendChild(numTd);
      const cells = Array.isArray(row) ? row : [];
      for (const cell of cells) {
        const td = document.createElement("td");
        if (cell === null || cell === undefined) {
          td.className = "null";
          td.textContent = "NULL";
        } else {
          td.textContent = typeof cell === "object" ? JSON.stringify(cell) : String(cell);
        }
        tr.appendChild(td);
      }
      tbody.appendChild(tr);
    });
  }

  downloadBtn.addEventListener("click", () => {
    const snap = lastSnapshot && lastSnapshot.data;
    if (!snap || !snap.allow_download) return;
    const esc = (v) => {
      let s = v === null || v === undefined
        ? ""
        : (typeof v === "object" ? JSON.stringify(v) : String(v));
      // Guard against CSV formula injection (including leading whitespace/BOM/newlines) while preserving finite negative numbers
      if ((/^[\t\r\n]/.test(s) || /^[\s\uFEFF]*[=+\-@]/.test(s)) && !/^-\d+(\.\d+)?$/.test(s)) s = `'${s}`;
      return /[",\n\r]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
    };
    const lines = [snap.snapshot.columns.map((c) => esc(c && typeof c === "object" ? c.name : "")).join(",")];
    for (const r of snap.snapshot.rows) {
      const cells = Array.isArray(r) ? r : [];
      lines.push(cells.map(esc).join(","));
    }
    const safeName = (snap.title || "qrybase-share")
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "") || "qrybase-share";
    const blob = new Blob([lines.join("\n") + "\n"], { type: "text/csv;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `${safeName}.csv`;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  });

  reportBtn.addEventListener("click", async () => {
    const origin = (lastSnapshot && lastSnapshot.origin) || validateOrigin(originEl.value);
    const token = (lastSnapshot && lastSnapshot.token) || tokenEl.value.trim();
    if (!origin || !token) {
      setStatus("Provide a valid API origin and share token before reporting.", true);
      return;
    }
    const myLoadSeq = loadSeq;
    reportBtn.disabled = true;
    try {
      const resp = await fetch(`${origin}/v2/shared/${encodeURIComponent(token)}/report`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ reason: "leaked_secret", details: "Reported via QryBase Share Viewer" }),
      });
      if (myLoadSeq !== loadSeq) return;
      if (resp.ok) {
        setStatus("Report submitted for review.");
      } else {
        setStatus(`Report failed (${resp.status}).`, true);
        reportBtn.disabled = false;
      }
    } catch (err) {
      if (myLoadSeq !== loadSeq) return;
      setStatus(`Report failed: ${err.message}`, true);
      reportBtn.disabled = false;
    }
  });

  formEl.addEventListener("submit", loadSnapshot);
  if (rawQueryOrigin && !queryOrigin) {
    document.documentElement.classList.remove("share-loading");
    setStatus("Ignored invalid ?origin= parameter; using default server origin.", true);
  } else if (requiresOriginConfirmation) {
    document.documentElement.classList.remove("share-loading");
    setStatus(`Link requests external server origin ${queryOrigin}. Verify it above and click "Load Snapshot" to confirm.`);
  } else if (initialToken) {
    loadSnapshot();
  } else {
    document.documentElement.classList.remove("share-loading");
  }
})();
