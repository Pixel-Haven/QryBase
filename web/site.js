(() => {
  // Pure-neutral Dark / Light theme toggle shared across qrybase.dev, docs, portal & share
  function safeGetStorage(key, fallback) {
    try {
      return window.localStorage.getItem(key) || fallback;
    } catch {
      return fallback;
    }
  }

  function safeSetStorage(key, val) {
    try {
      window.localStorage.setItem(key, val);
    } catch {
      // Ignore storage failures in private browsing or restricted contexts
    }
  }

  const themeBtn = document.getElementById("theme-toggle");
  const savedTheme = safeGetStorage("qb_theme", "dark");
  function applyTheme(mode) {
    const isLight = mode === "light";
    if (isLight) {
      document.documentElement.setAttribute("data-theme", "light");
    } else {
      document.documentElement.removeAttribute("data-theme");
    }
    if (themeBtn) {
      const nextLabel = isLight ? "Dark Mode" : "Light Mode";
      themeBtn.setAttribute("aria-label", `Switch to ${nextLabel}`);
      themeBtn.setAttribute("title", `Switch to ${nextLabel}`);
      const labelEl = themeBtn.querySelector(".icon-label");
      if (labelEl) {
        labelEl.textContent = nextLabel;
      } else if (!themeBtn.querySelector("svg")) {
        themeBtn.textContent = nextLabel;
      }
    }
    safeSetStorage("qb_theme", mode);
  }
  applyTheme(savedTheme);
  if (themeBtn) {
    themeBtn.addEventListener("click", () => {
      const next = document.documentElement.getAttribute("data-theme") === "light" ? "dark" : "light";
      applyTheme(next);
    });
  }

  // Mobile Slide-In Side Navigation Drawers (Right primary nav + Left Docs/Portal side nav)
  const topbar = document.querySelector(".topbar");
  const navToggle = document.querySelector(".nav-toggle");
  const topNav = topbar ? topbar.querySelector(".nav") : null;
  const sidebarToggle = document.querySelector(".sidebar-toggle");
  const sideDrawer = document.querySelector(".docs-nav, .portal-sidebar");

  if (topbar || sideDrawer) {
    const backdrop = document.createElement("div");
    backdrop.className = "nav-backdrop";
    backdrop.setAttribute("aria-hidden", "true");
    document.body.appendChild(backdrop);

    function makeDrawerHeader(titleText, onClose) {
      const hdr = document.createElement("div");
      hdr.className = "drawer-header";
      const title = document.createElement("span");
      title.textContent = titleText;
      const closeBtn = document.createElement("button");
      closeBtn.type = "button";
      closeBtn.className = "drawer-close";
      closeBtn.setAttribute("aria-label", "Close navigation");
      closeBtn.textContent = "✕";
      closeBtn.addEventListener("click", onClose);
      hdr.appendChild(title);
      hdr.appendChild(closeBtn);
      return hdr;
    }

    function syncBackdropAndLock() {
      const navOpen = Boolean(topbar && topbar.classList.contains("nav-open"));
      const sideOpen = Boolean(sideDrawer && sideDrawer.classList.contains("drawer-open"));
      const anyOpen = navOpen || sideOpen;
      backdrop.classList.toggle("open", anyOpen);
      document.body.classList.toggle("drawer-lock", anyOpen);
    }

    function setNavOpen(open) {
      if (!topbar || !navToggle) return;
      if (open && sideDrawer && sideDrawer.classList.contains("drawer-open")) {
        sideDrawer.classList.remove("drawer-open");
        if (sidebarToggle) sidebarToggle.setAttribute("aria-expanded", "false");
      }
      topbar.classList.toggle("nav-open", open);
      navToggle.setAttribute("aria-expanded", open ? "true" : "false");
      syncBackdropAndLock();
    }

    function setSideOpen(open) {
      if (!sideDrawer || !sidebarToggle) return;
      if (open && topbar && topbar.classList.contains("nav-open")) {
        topbar.classList.remove("nav-open");
        if (navToggle) navToggle.setAttribute("aria-expanded", "false");
      }
      sideDrawer.classList.toggle("drawer-open", open);
      sidebarToggle.setAttribute("aria-expanded", open ? "true" : "false");
      syncBackdropAndLock();
    }

    function closeAllDrawers() {
      setNavOpen(false);
      setSideOpen(false);
    }

    if (topNav && navToggle) {
      if (!topNav.querySelector(".drawer-header")) {
        topNav.prepend(makeDrawerHeader("Navigation", () => setNavOpen(false)));
      }
      navToggle.addEventListener("click", () => {
        setNavOpen(!topbar.classList.contains("nav-open"));
      });
      topNav.querySelectorAll("a").forEach((link) => {
        link.addEventListener("click", () => setNavOpen(false));
      });
    }

    if (sideDrawer && sidebarToggle) {
      const sideTitle = sideDrawer.classList.contains("docs-nav") ? "Documentation" : "Portal Menu";
      if (!sideDrawer.querySelector(".drawer-header")) {
        sideDrawer.prepend(makeDrawerHeader(sideTitle, () => setSideOpen(false)));
      }
      sidebarToggle.addEventListener("click", () => {
        setSideOpen(!sideDrawer.classList.contains("drawer-open"));
      });
      sideDrawer.querySelectorAll("a, .portal-nav-btn").forEach((el) => {
        el.addEventListener("click", () => {
          if (sideDrawer.classList.contains("docs-nav")) {
            sideDrawer.querySelectorAll("a").forEach((a) => a.classList.remove("active"));
            el.classList.add("active");
          }
          setSideOpen(false);
        });
      });
    }

    backdrop.addEventListener("click", closeAllDrawers);

    document.addEventListener("keydown", (ev) => {
      if (ev.key === "Escape") {
        if (topbar && topbar.classList.contains("nav-open")) {
          setNavOpen(false);
          if (navToggle) navToggle.focus();
        } else if (sideDrawer && sideDrawer.classList.contains("drawer-open")) {
          setSideOpen(false);
          if (sidebarToggle) sidebarToggle.focus();
        }
      }
    });

    window.addEventListener("resize", () => {
      if (window.innerWidth > 920) {
        closeAllDrawers();
      } else if (window.innerWidth > 880 && topbar && topbar.classList.contains("nav-open")) {
        setNavOpen(false);
      }
    });
  }

  document.querySelectorAll(".docs-content pre.code-box, .agent-content pre.code-box").forEach((pre) => {
    if (pre.parentElement && pre.parentElement.classList.contains("code-wrap")) return;
    const wrap = document.createElement("div");
    wrap.className = "code-wrap";
    pre.parentNode.insertBefore(wrap, pre);
    wrap.appendChild(pre);

    const copyBtn = document.createElement("button");
    copyBtn.type = "button";
    copyBtn.className = "btn btn-sm copy-btn";
    copyBtn.textContent = "Copy";
    copyBtn.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(pre.textContent || "");
        copyBtn.textContent = "Copied";
        setTimeout(() => { copyBtn.textContent = "Copy"; }, 1400);
      } catch {
        copyBtn.textContent = "Failed";
        setTimeout(() => { copyBtn.textContent = "Copy"; }, 1400);
      }
    });
    wrap.appendChild(copyBtn);
  });

  document.querySelectorAll("[data-copy-text]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const orig = btn.textContent;
      try {
        await navigator.clipboard.writeText(btn.dataset.copyText || "");
        btn.textContent = "Copied!";
        setTimeout(() => { btn.textContent = orig; }, 1600);
      } catch {
        btn.textContent = "Copy failed";
        setTimeout(() => { btn.textContent = orig; }, 1600);
      }
    });
  });

  // Interactive 5-Zone Workbench Preview on index.html
  const banner = document.getElementById("wb-env-banner");
  const safePill = document.getElementById("demo-safe-pill");
  const gridBody = document.getElementById("demo-grid-body");
  const tabTableBtn = document.getElementById("wb-tab-table");
  const inspTable = document.getElementById("insp-table");

  const demoTables = {
    users: {
      cols: ["id", "name", "role", "email", "verified_at", "status"],
      rows: [
        ["019ae6e1-d1af", "Maya Lin", "owner", "maya@pixelhaven.dev", "2026-12-04 01:02:30", "active"],
        ["019ae6e2-8b3c", "Liam Vance", "admin", "liam@pixelhaven.dev", "2026-12-04 04:18:12", "active"],
        ["019ae6e3-4f90", "Sora Takahashi", "principal", "sora@pixelhaven.dev", "2026-12-05 09:41:05", "active"],
        ["019ae6e4-c217", "Elena Rostova", "member", "elena@pixelhaven.dev", null, "pending"],
        ["019ae6e7-2c10", "Ari Patel", "member", "ari@pixelhaven.dev", null, "active"],
      ],
      stagedEdit: { row: 2, col: 2 },
      stagedInsertRow: 4,
    },
    orders: {
      cols: ["id", "customer_id", "status", "total_cents", "created_at"],
      rows: [
        ["1", "019ae6e1-d1af", "paid", "184200", "2026-12-01 09:10:00"],
        ["2", "019ae6e2-8b3c", "paid", "96500", "2026-12-02 11:20:00"],
        ["3", "019ae6e3-4f90", "paid", "54000", "2026-12-03 16:45:00"],
      ],
    },
    invoices: {
      cols: ["id", "customer_id", "amount_cents", "status"],
      rows: [
        ["inv_901", "019ae6e1-d1af", "184200", "settled"],
        ["inv_902", "019ae6e2-8b3c", "96500", "settled"],
      ],
    },
    audit_logs: {
      cols: ["id", "actor", "action", "created_at"],
      rows: [
        ["1801", "maya@pixelhaven.dev", "sync.push", "2026-12-10 08:12:00"],
        ["1802", "liam@pixelhaven.dev", "share.created", "2026-12-10 09:04:15"],
      ],
    },
  };

  let currentEnv = "production";
  let currentTable = "users";

  const envMeta = {
    production: {
      label: "PRODUCTION",
      conn: "PixelHaven Prod",
      bannerClass: "env-production",
      activeTreeClass: "active-prod",
      safeText: "Safe Mode: GUARDED",
      safeBadgeClass: "badge badge-danger mono",
    },
    staging: {
      label: "STAGING",
      conn: "Billing Staging",
      bannerClass: "env-staging",
      activeTreeClass: "active-stg",
      safeText: "Safe Mode: ALERT",
      safeBadgeClass: "badge badge-warn mono",
    },
    local: {
      label: "LOCAL",
      conn: "QryBase Local",
      bannerClass: "env-local",
      activeTreeClass: "active-local",
      safeText: "Safe Mode: OFF",
      safeBadgeClass: "badge mono",
    },
  };

  function renderDemoWorkbench() {
    if (!banner || !gridBody) return;
    const meta = envMeta[currentEnv];
    const wbFrame = document.getElementById("wb-frame");
    const safeShield = document.getElementById("wb-safe-shield");
    const commitBtn = document.getElementById("wb-toolbar-commit");
    const tabTableLabel = document.getElementById("wb-tab-table-label");
    const accentCls = currentEnv === "production" ? "accent-prod" : currentEnv === "staging" ? "accent-stg" : "accent-local";

    if (wbFrame) {
      wbFrame.className = `wb-frame ${meta.bannerClass}`;
    }
    if (safeShield) {
      safeShield.className = `wb-pill-btn ${accentCls}`;
    }
    if (commitBtn) {
      commitBtn.className = `wb-pill-btn ${accentCls} mono`;
    }
    banner.className = `wb-banner ${meta.bannerClass} mono`;
    banner.textContent = `${meta.label}  |  PostgreSQL 17.9 : TLS : ${meta.conn} : billing`;
    if (safePill) {
      safePill.className = meta.safeBadgeClass;
      safePill.textContent = meta.safeText;
    }
    if (tabTableLabel) {
      tabTableLabel.textContent = currentTable;
    } else if (tabTableBtn) {
      tabTableBtn.textContent = `${currentTable} ×`;
    }
    if (inspTable) inspTable.textContent = currentTable;

    document.querySelectorAll(".wb-tree-row").forEach((el) => {
      el.classList.remove("active-prod", "active-stg", "active-local");
      if (el.dataset.table === currentTable) {
        el.classList.add(meta.activeTreeClass);
      }
    });

    const data = demoTables[currentTable] || demoTables.users;
    const thead = document.querySelector("#demo-grid-table thead");
    if (thead) {
      thead.innerHTML = "";
      const tr = document.createElement("tr");
      const thNum = document.createElement("th");
      thNum.textContent = "#";
      tr.appendChild(thNum);
      for (const c of data.cols) {
        const th = document.createElement("th");
        th.textContent = c;
        tr.appendChild(th);
      }
      thead.appendChild(tr);
    }

    gridBody.innerHTML = "";
    data.rows.forEach((row, rIdx) => {
      const tr = document.createElement("tr");
      const isInsert = data.stagedInsertRow === rIdx;
      if (isInsert) tr.classList.add("diff-insert");
      const tdNum = document.createElement("td");
      tdNum.classList.add("null");
      tdNum.textContent = isInsert ? "+" : String(rIdx + 1);
      tr.appendChild(tdNum);
      row.forEach((cell, cIdx) => {
        const td = document.createElement("td");
        if (data.stagedEdit && data.stagedEdit.row === rIdx && data.stagedEdit.col === cIdx) {
          td.classList.add("diff-edit");
        }
        if (cell === null) {
          td.classList.add("null");
          td.textContent = "NULL";
        } else {
          td.textContent = cell;
        }
        tr.appendChild(td);
      });
      gridBody.appendChild(tr);
    });
  }

  document.querySelectorAll("[data-env]").forEach((btn) => {
    btn.addEventListener("click", () => {
      currentEnv = btn.dataset.env;
      document.querySelectorAll("[data-env]").forEach((b) => b.classList.remove("active"));
      btn.classList.add("active");
      renderDemoWorkbench();
    });
  });

  document.querySelectorAll(".wb-tree-row").forEach((row) => {
    row.addEventListener("click", () => {
      currentTable = row.dataset.table;
      switchWbTab("grid");
      renderDemoWorkbench();
    });
  });

  function switchWbTab(which) {
    const gridView = document.getElementById("wb-view-grid");
    const sqlView = document.getElementById("wb-view-sql");
    if (!gridView || !sqlView) return;
    document.querySelectorAll("[data-wbtab]").forEach((b) => {
      b.classList.toggle("active", b.dataset.wbtab === which);
    });
    gridView.style.display = which === "grid" ? "block" : "none";
    sqlView.style.display = which === "sql" ? "flex" : "none";
  }

  document.querySelectorAll("[data-wbtab]").forEach((btn) => {
    btn.addEventListener("click", () => switchWbTab(btn.dataset.wbtab));
  });

  // Wire interactive SQL tab buttons (Vivid Syntax Highlighting, Line Gutter, AI Composer, Beautify & Run Current)
  const demoSqlEditor = document.getElementById("demo-sql-editor");
  const demoSqlGutter = document.getElementById("demo-sql-gutter");
  const demoBeautifyBtn = document.getElementById("demo-beautify");
  const demoRunBtn = document.getElementById("demo-run-sql");
  const demoAiBtn = document.getElementById("demo-ai-btn");
  const demoAiBar = document.getElementById("demo-ai-bar");
  const demoAiApplyBtn = document.getElementById("demo-ai-apply");
  const demoSqlStatus = document.getElementById("demo-sql-status");

  const SQL_TABLES = new Set(["users", "orders", "invoices", "audit_logs", "u", "o"]);

  function highlightSqlHtml(sql) {
    const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    const tokenRe = /(--[^\n]*)|('(?:''|[^'])*')|("(?:""|[^"])*")|\b(SELECT|FROM|JOIN|LEFT|RIGHT|INNER|ON|WHERE|AND|OR|GROUP\s+BY|ORDER\s+BY|DESC|ASC|AS|LIMIT|INTERVAL|HAVING|BEGIN|COMMIT|UPDATE|SET|INSERT|INTO|VALUES|WITH|OVER|PARTITION)\b|\b(count|sum|coalesce|now|date_trunc|rank)\b(?=\s*\()|\b(\d+(?:\.\d+)?)\b|(>=|<=|<>|!=|[=+\-*/<>])|([.,;()])|\b([A-Za-z_][A-Za-z0-9_]*)\b/gi;
    let out = "";
    let last = 0;
    let m;
    while ((m = tokenRe.exec(sql)) !== null) {
      if (m.index > last) out += esc(sql.slice(last, m.index));
      const [full, cmt, str, qident, kw, fn, num, op, pnc, ident] = m;
      if (cmt) out += `<span class="sql-cmt">${esc(cmt)}</span>`;
      else if (str) out += `<span class="sql-str">${esc(str)}</span>`;
      else if (qident) out += `<span class="sql-tbl">${esc(qident)}</span>`;
      else if (kw) out += `<span class="sql-kw">${esc(kw)}</span>`;
      else if (fn) out += `<span class="sql-fn">${esc(fn)}</span>`;
      else if (num) out += `<span class="sql-num">${esc(num)}</span>`;
      else if (op) out += `<span class="sql-op">${esc(op)}</span>`;
      else if (pnc) out += `<span class="sql-pnc">${esc(pnc)}</span>`;
      else if (ident) {
        const cls = SQL_TABLES.has(ident.toLowerCase()) ? "sql-tbl" : "sql-col";
        out += `<span class="${cls}">${esc(ident)}</span>`;
      } else out += esc(full);
      last = tokenRe.lastIndex;
    }
    if (last < sql.length) out += esc(sql.slice(last));
    return out;
  }

  function renderHighlightedSql(sql) {
    if (!demoSqlEditor) return;
    demoSqlEditor.innerHTML = highlightSqlHtml(sql);
    if (demoSqlGutter) {
      const lineCount = sql.split("\n").length;
      demoSqlGutter.innerHTML = Array.from({ length: lineCount }, (_, i) => String(i + 1)).join("<br>");
    }
  }

  const prettyDemoSql = [
    "-- Paid customer revenue leaderboard (PostgreSQL)",
    "SELECT",
    "  u.email,",
    "  count(o.id) AS orders,",
    "  sum(o.total_cents) AS revenue",
    "FROM users u",
    "JOIN orders o ON o.customer_id = u.id",
    "WHERE o.status = 'paid'",
    "GROUP BY u.email",
    "ORDER BY revenue DESC",
    "LIMIT 25;",
  ].join("\n");
  const compactDemoSql =
    "-- Paid customer revenue leaderboard (PostgreSQL)\n" +
    "SELECT u.email, count(o.id) AS orders, sum(o.total_cents) AS revenue\n" +
    "FROM users u\n" +
    "JOIN orders o ON o.customer_id = u.id\n" +
    "WHERE o.status = 'paid'\n" +
    "GROUP BY u.email\n" +
    "ORDER BY revenue DESC\n" +
    "LIMIT 25;";
  const aiGeneratedDemoSql = [
    "-- AI generated (verified via EXPLAIN · 0.9 ms est.)",
    "SELECT",
    "  u.email,",
    "  count(o.id) AS paid_orders,",
    "  sum(o.total_cents) AS revenue_cents",
    "FROM users u",
    "JOIN orders o ON o.customer_id = u.id",
    "WHERE o.status = 'paid'",
    "  AND o.created_at >= now() - INTERVAL '30 days'",
    "GROUP BY u.email",
    "ORDER BY revenue_cents DESC",
    "LIMIT 10;",
  ].join("\n");
  let demoSqlPretty = false;
  let demoRunCount = 1;

  if (demoSqlEditor) {
    renderHighlightedSql(compactDemoSql);
  }

  const previewSqlCode = document.getElementById("demo-preview-sql-code");
  if (previewSqlCode) {
    previewSqlCode.innerHTML = highlightSqlHtml(previewSqlCode.textContent || "");
  }

  // Wire authentic macOS workbench toolbar pill buttons
  const wbToolbarSql = document.getElementById("wb-toolbar-sql");
  if (wbToolbarSql) {
    wbToolbarSql.addEventListener("click", () => switchWbTab("sql"));
  }
  const wbToolbarTheme = document.getElementById("wb-toolbar-theme");
  if (wbToolbarTheme) {
    wbToolbarTheme.addEventListener("click", () => {
      const next = document.documentElement.getAttribute("data-theme") === "light" ? "dark" : "light";
      applyTheme(next);
    });
  }
  const wbToolbarPreview = document.getElementById("wb-toolbar-preview");
  const wbToolbarCommit = document.getElementById("wb-toolbar-commit");
  [wbToolbarPreview, wbToolbarCommit].forEach((b) => {
    if (b) {
      b.addEventListener("click", () => {
        const box = document.getElementById("demo-sql-preview-box");
        if (box) box.style.display = box.style.display === "none" ? "block" : "none";
      });
    }
  });

  if (demoAiBtn && demoAiBar) {
    demoAiBtn.addEventListener("click", () => {
      const open = demoAiBar.style.display !== "none";
      demoAiBar.style.display = open ? "none" : "flex";
    });
  }

  if (demoAiApplyBtn && demoSqlEditor) {
    demoAiApplyBtn.addEventListener("click", () => {
      renderHighlightedSql(aiGeneratedDemoSql);
      if (demoAiBar) demoAiBar.style.display = "none";
      if (demoSqlStatus) {
        demoSqlStatus.textContent = "Applied AI query · EXPLAIN verified (PostgreSQL)";
      }
    });
  }

  if (demoBeautifyBtn && demoSqlEditor) {
    demoBeautifyBtn.addEventListener("click", () => {
      demoSqlPretty = !demoSqlPretty;
      renderHighlightedSql(demoSqlPretty ? prettyDemoSql : compactDemoSql);
      if (demoSqlStatus) {
        demoSqlStatus.textContent = demoSqlPretty
          ? "Formatted via qb-sql · Safe Mode active"
          : "Compact SQL · Safe Mode active";
      }
    });
  }

  if (demoRunBtn && demoSqlStatus) {
    demoRunBtn.addEventListener("click", () => {
      demoRunCount += 1;
      const ms = (0.8 + ((demoRunCount * 0.3) % 1.1)).toFixed(1);
      const envLabel = (envMeta[currentEnv] && envMeta[currentEnv].safeText) || "Safe Mode active";
      demoRunBtn.disabled = true;
      demoSqlStatus.textContent = `Executed (run #${demoRunCount}) · 3 rows in ${ms} ms · ${envLabel} (read_only)`;
      setTimeout(() => { demoRunBtn.disabled = false; }, 180);
    });
  }

  const previewBtn = document.getElementById("demo-preview-sql");
  const previewBox = document.getElementById("demo-sql-preview-box");
  const closePreview = document.getElementById("demo-close-preview");
  if (previewBtn && previewBox) {
    previewBtn.addEventListener("click", () => {
      previewBox.style.display = previewBox.style.display === "none" ? "block" : "none";
    });
  }
  if (closePreview && previewBox) {
    closePreview.addEventListener("click", () => { previewBox.style.display = "none"; });
  }

  // Engine filter pills
  document.querySelectorAll("[data-engine-filter]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const f = btn.dataset.engineFilter;
      document.querySelectorAll("[data-engine-filter]").forEach((b) => b.classList.remove("active"));
      btn.classList.add("active");
      document.querySelectorAll("#engine-pills .engine-pill").forEach((pill) => {
        pill.style.display = f === "all" || pill.dataset.tier === f ? "inline-flex" : "none";
      });
    });
  });

  // Self-host deploy tabs & Copy button
  const deploySnippets = {
    compose: `cd cloud/deploy
cp .env.example .env
# Set SIGNING_ED25519_SEED_B64 and POSTGRES_PASSWORD in .env
docker compose up -d --build --wait
docker compose exec qrybase-cloud /qrybase-cloud bootstrap`,
    helm: `helm upgrade --install qrybase cloud/deploy/helm/qrybase-cloud \\
  --namespace qrybase --create-namespace \\
  --set config.profile=selfhosted \\
  --set config.publicApiOrigin=https://qrybase.acme.internal \\
  --set config.publicAccountOrigin=https://account.qrybase.acme.internal \\
  --set networkPolicy.allowExternalEgress=false`,
    cli: `# Query SQLite or PostgreSQL 18 headlessly with Safe Mode guardrails
qrybase query postgres://user@127.0.0.1:5432/billing "SELECT count(*) FROM users;" --safe-mode --format json

# Start Safe-Mode-gated stdio MCP server for Claude Code / Cursor / Codex
qrybase mcp ./local.sqlite`,
  };

  const deployCode = document.getElementById("deploy-code");
  const copyDeployBtn = document.getElementById("copy-deploy-btn");
  document.querySelectorAll("[data-deploy-tab]").forEach((btn) => {
    btn.addEventListener("click", () => {
      document.querySelectorAll("[data-deploy-tab]").forEach((b) => b.classList.remove("active"));
      btn.classList.add("active");
      if (deployCode) deployCode.textContent = deploySnippets[btn.dataset.deployTab] || "";
    });
  });

  if (copyDeployBtn && deployCode) {
    copyDeployBtn.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(deployCode.textContent);
        copyDeployBtn.textContent = "Copied!";
        setTimeout(() => { copyDeployBtn.textContent = "Copy"; }, 1400);
      } catch {
        copyDeployBtn.textContent = "Copy failed";
      }
    });
  }

  // Live Release Downloads & OS auto-detection from downloads/manifest.json
  const dlTableBody = document.getElementById("dl-artifacts-body");
  const dlVersionTag = document.getElementById("dl-version-tag");
  const dlReleaseMeta = document.getElementById("dl-release-meta");
  const dlRecTitle = document.getElementById("dl-rec-title");
  const dlRecSub = document.getElementById("dl-rec-sub");
  const dlRecBtn = document.getElementById("dl-rec-btn");
  const dlRecAlt = document.getElementById("dl-rec-alt");
  const copyShaBtn = document.getElementById("copy-sha256-btn");

  if (copyShaBtn) {
    copyShaBtn.addEventListener("click", async () => {
      const cmd = "shasum -a 256 -c SHA256SUMS.txt";
      try {
        await navigator.clipboard.writeText(cmd);
        copyShaBtn.textContent = "Copied!";
        setTimeout(() => { copyShaBtn.textContent = "Copy Verify Cmd"; }, 1400);
      } catch {
        copyShaBtn.textContent = "Copy failed";
      }
    });
  }

  function detectVisitorPlatform() {
    const ua = (navigator.userAgent || "").toLowerCase();
    const plat = (navigator.platform || "").toLowerCase();
    if (ua.includes("win") || plat.includes("win")) return "windows";
    if (ua.includes("linux") && !ua.includes("android")) return "linux";
    return "macos";
  }

  async function loadReleaseDownloads() {
    const heroDlBtn = document.getElementById("hero-dl-btn");
    const hasArtifactEls = Boolean(document.querySelector("[data-artifact]"));
    if (!dlTableBody && !dlRecBtn && !heroDlBtn && !hasArtifactEls) return;
    try {
      const res = await fetch("downloads/manifest.json", { cache: "no-store" });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const manifest = await res.json();
      const artifacts = Array.isArray(manifest.artifacts) ? manifest.artifacts : [];
      const byName = new Map(artifacts.map((a) => [a.filename, a]));

      if (dlVersionTag && manifest.version) {
        dlVersionTag.textContent = `v${manifest.version}`;
      }
      if (dlReleaseMeta && manifest.version) {
        dlReleaseMeta.textContent = `v${manifest.version} · Open Source`;
      }

      // Populate size badges on individual download buttons & metadata captions
      document.querySelectorAll("[data-artifact]").forEach((el) => {
        const art = byName.get(el.dataset.artifact);
        if (art) {
          el.href = art.url;
          if (!el.textContent.includes(art.size_human)) {
            el.textContent = `${el.textContent} (${art.size_human})`;
          }
        }
      });
      document.querySelectorAll("[data-artifact-meta]").forEach((el) => {
        const art = byName.get(el.dataset.artifactMeta);
        if (art) {
          el.textContent = `${art.size_human} · Verified`;
        }
      });

      // Configure hero + recommended download button based on visitor OS
      const visitorOs = detectVisitorPlatform();
      const pick = (name) => byName.get(name);
      if (heroDlBtn) {
        if (visitorOs === "linux") {
          const amd = pick(`QryBase-${manifest.version}-linux-amd64.tar.gz`);
          if (amd) {
            heroDlBtn.href = amd.url;
            heroDlBtn.setAttribute("download", amd.filename);
            heroDlBtn.textContent = `Download for Linux (${amd.size_human})`;
          }
        } else if (visitorOs === "windows") {
          const win = pick(`QryBase-${manifest.version}-windows-x86_64.zip`) || pick(`qrybase-cli-${manifest.version}-windows-x86_64.zip`);
          if (win) {
            heroDlBtn.href = win.url;
            heroDlBtn.setAttribute("download", win.filename);
            heroDlBtn.textContent = `Download for Windows (${win.size_human})`;
          }
        } else {
          const dmg = pick(`QryBase-${manifest.version}-macos-arm64.dmg`);
          if (dmg) {
            heroDlBtn.href = dmg.url;
            heroDlBtn.setAttribute("download", dmg.filename);
            heroDlBtn.textContent = `Download for macOS (${dmg.size_human})`;
          }
        }
      }

      if (dlRecTitle && dlRecSub && dlRecBtn && dlRecAlt) {
        if (visitorOs === "linux") {
          const amd = pick(`QryBase-${manifest.version}-linux-amd64.tar.gz`);
          const arm = pick(`QryBase-${manifest.version}-linux-arm64.tar.gz`);
          dlRecTitle.textContent = "QryBase for Linux";
          dlRecSub.textContent = `Native GTK 4 app${amd ? ` · ${amd.size_human}` : ""}`;
          if (amd) {
            dlRecBtn.href = amd.url;
            dlRecBtn.textContent = `Download Linux x86_64 (${amd.size_human})`;
          }
          if (arm) {
            dlRecAlt.href = arm.url;
            dlRecAlt.textContent = `ARM64 (${arm.size_human})`;
          }
        } else if (visitorOs === "windows") {
          const win = pick(`QryBase-${manifest.version}-windows-x86_64.zip`) || pick(`qrybase-cli-${manifest.version}-windows-x86_64.zip`);
          const cli = pick(`qrybase-cli-${manifest.version}-windows-x86_64.zip`);
          dlRecTitle.textContent = "QryBase for Windows";
          dlRecSub.textContent = `Native WinUI 3 app (Windows 10/11 x64)${win ? ` · ${win.size_human}` : ""}`;
          if (win) {
            dlRecBtn.href = win.url;
            dlRecBtn.textContent = `Download Windows (.zip · ${win.size_human})`;
          }
          if (cli && cli !== win) {
            dlRecAlt.href = cli.url;
            dlRecAlt.textContent = `CLI (${cli.size_human})`;
          } else {
            dlRecAlt.href = "downloads/SHA256SUMS.txt";
            dlRecAlt.textContent = "Checksums";
          }
        } else {
          const dmg = pick(`QryBase-${manifest.version}-macos-arm64.dmg`);
          const zip = pick(`QryBase-${manifest.version}-macos-arm64.zip`);
          dlRecTitle.textContent = "QryBase for macOS";
          dlRecSub.textContent = `Apple Silicon (macOS 14+)${dmg ? ` · ${dmg.size_human}` : ""}`;
          if (dmg) {
            dlRecBtn.href = dmg.url;
            dlRecBtn.textContent = `Download .dmg (${dmg.size_human})`;
          }
          if (zip) {
            dlRecAlt.href = zip.url;
            dlRecAlt.textContent = `.zip (${zip.size_human})`;
          }
        }
      }

      if (!dlTableBody) return;

      // Render complete verified artifact inventory table safely via DOM APIs
      dlTableBody.textContent = "";
      if (artifacts.length === 0) {
        const tr = document.createElement("tr");
        const td = document.createElement("td");
        td.colSpan = 5;
        td.className = "null";
        td.textContent = "No release artifacts built yet — run ./scripts/build-releases.sh";
        tr.appendChild(td);
        dlTableBody.appendChild(tr);
        return;
      }

      for (const art of artifacts) {
        const tr = document.createElement("tr");

        const tdFile = document.createElement("td");
        tdFile.className = "mono";
        tdFile.textContent = art.filename;
        tr.appendChild(tdFile);

        const tdPlat = document.createElement("td");
        tdPlat.className = "mono";
        tdPlat.textContent = `${art.platform} / ${art.arch} (${art.kind})`;
        tr.appendChild(tdPlat);

        const tdSize = document.createElement("td");
        tdSize.className = "mono";
        tdSize.textContent = art.size_human;
        tr.appendChild(tdSize);

        const tdHash = document.createElement("td");
        tdHash.className = "mono";
        tdHash.style.fontSize = "11px";
        tdHash.title = art.sha256;
        tdHash.textContent = `${art.sha256.slice(0, 16)}…${art.sha256.slice(-8)}`;
        tr.appendChild(tdHash);

        const tdLink = document.createElement("td");
        const a = document.createElement("a");
        a.className = "btn btn-sm";
        a.href = art.url;
        a.setAttribute("download", art.filename);
        a.textContent = "Download";
        tdLink.appendChild(a);
        tr.appendChild(tdLink);

        dlTableBody.appendChild(tr);
      }
    } catch {
      if (!dlTableBody) return;
      dlTableBody.textContent = "";
      const tr = document.createElement("tr");
      const td = document.createElement("td");
      td.colSpan = 5;
      td.className = "null";
      td.textContent = "Direct download links above are ready; checksum manifest loads when served over HTTP.";
      tr.appendChild(td);
      dlTableBody.appendChild(tr);
    }
  }

  renderDemoWorkbench();
  loadReleaseDownloads();
})();
