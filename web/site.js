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

  // Enable progressive scroll-reveal animations only when JS runs
  document.documentElement.classList.add("js-ready");

  // Interactive 5-Zone Workbench Preview on index.html (PostgreSQL, Apache Kafka & Redis)
  const banner = document.getElementById("wb-env-banner");
  const safePill = document.getElementById("demo-safe-pill");
  const gridBody = document.getElementById("demo-grid-body");
  const tabTableBtn = document.getElementById("wb-tab-table");
  const inspTable = document.getElementById("insp-table");
  const inspEngine = document.getElementById("insp-engine");
  const inspRows = document.getElementById("insp-rows");
  const inspStatus = document.getElementById("insp-status");
  const wbStageWrap = document.getElementById("wb-stage-wrap");
  const wbSqlTabLabel = document.getElementById("wb-tab-sql-label");
  const wbSectionLabel = document.getElementById("wb-section-tables-label");
  const wbSidebarCount = document.getElementById("wb-sidebar-count");
  const wbAiPromptEl = document.getElementById("demo-ai-prompt");
  const wbSqlResultHead = document.getElementById("demo-sql-result-head");
  const wbSqlResultBody = document.getElementById("demo-sql-result-body");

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

  const dialectPresets = {
    postgres: {
      engineTitle: "PostgreSQL 17.9",
      bannerSuffix: "PostgreSQL 17.9 : TLS",
      namespace: "billing",
      tabTitle: "SQL Query",
      sectionTitle: "Tables",
      countLabel: "4 tables",
      aiPrompt: 'Ask AI (⌘⇧K): “Top 10 paid customers in the last 30 days”',
      statusText: "3 rows · 1.2 ms",
      compactCode: [
        "-- Paid customer revenue leaderboard (PostgreSQL)",
        "SELECT u.email, count(o.id) AS orders, sum(o.total_cents) AS revenue",
        "FROM users u",
        "JOIN orders o ON o.customer_id = u.id",
        "WHERE o.status = 'paid'",
        "GROUP BY u.email",
        "ORDER BY revenue DESC",
        "LIMIT 25;",
      ].join("\n"),
      prettyCode: [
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
      ].join("\n"),
      aiCode: [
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
      ].join("\n"),
      resultCols: ["#", "email", "orders", "revenue"],
      resultRows: [
        ["1", "maya@pixelhaven.dev", "1", "184200"],
        ["2", "liam@pixelhaven.dev", "1", "96500"],
        ["3", "sora@pixelhaven.dev", "1", "54000"],
      ],
      inspStatus: "active",
    },
    kafka: {
      engineTitle: "Apache Kafka 3.8",
      bannerSuffix: "Kafka 3.8 : SASL_SSL (SCRAM-SHA-256)",
      namespace: "events",
      tabTitle: "Kafka Console",
      sectionTitle: "Topics",
      countLabel: "12 topics · 36 partitions",
      aiPrompt: 'Ask AI (⌘⇧K): “Inspect latest 25 settled payment events from partition 0”',
      statusText: "3 records · 2.4 ms · CRC32C ok",
      compactCode: [
        "-- Native Kafka binary wire protocol (Redpanda / Lenses.io compatible)",
        "CONSUME orders.events PARTITION 0 OFFSET LATEST LIMIT 25;",
        "",
        "-- Stage a test event (Safe Mode confirms writes in prod)",
        "PRODUCE orders.events PARTITION 0 KEY 'ord-9042' VALUE '{\"paid\":true}';",
      ].join("\n"),
      prettyCode: [
        "-- Native Kafka binary wire protocol (Redpanda / Lenses.io compatible)",
        "CONSUME orders.events",
        "  PARTITION 0",
        "  OFFSET LATEST",
        "  LIMIT 25;",
        "",
        "PRODUCE orders.events",
        "  PARTITION 0",
        "  KEY 'ord-9042'",
        "  VALUE '{\"status\":\"paid\",\"cents\":184200}';",
      ].join("\n"),
      aiCode: [
        "-- AI generated · Safe Mode: READ_ONLY verified",
        "CONSUME payments.settled",
        "  PARTITION 0",
        "  OFFSET -25",
        "  LIMIT 25;",
      ].join("\n"),
      resultCols: ["offset", "partition", "key", "payload"],
      resultRows: [
        ["481920", "0", "ord-9042", '{"status":"paid","cents":184200}'],
        ["481919", "0", "ord-9041", '{"status":"paid","cents":96500}'],
        ["481918", "0", "ord-9040", '{"status":"settled","cents":54000}'],
      ],
      inspStatus: "in-sync (ISR 3/3)",
    },
    redis: {
      engineTitle: "Redis / Valkey 7.4",
      bannerSuffix: "Redis 7.4 : TLS",
      namespace: "db0",
      tabTitle: "Redis Console",
      sectionTitle: "Keys",
      countLabel: "14,280 keys",
      aiPrompt: 'Ask AI (⌘⇧K): “List top 5 active API rate-limit buckets with TTL”',
      statusText: "3 keys · 0.4 ms · RESP3",
      compactCode: [
        "-- Fast native RESP3 console with Safe Mode protection",
        "ZREVRANGE leaderboard:revenue 0 4 WITHSCORES",
        "HGETALL session:u_019ae6e1",
        "TTL rate:api:billing:prod",
      ].join("\n"),
      prettyCode: [
        "-- Fast native RESP3 console with Safe Mode protection",
        "ZREVRANGE leaderboard:revenue 0 4 WITHSCORES",
        "",
        "HGETALL session:u_019ae6e1",
        "",
        "TTL rate:api:billing:prod",
      ].join("\n"),
      aiCode: [
        "-- AI generated · Safe Mode: READ_ONLY verified",
        "SCAN 0 MATCH 'rate:api:*' COUNT 50",
        "ZREVRANGE rate:api:top 0 4 WITHSCORES",
      ].join("\n"),
      resultCols: ["#", "key", "type", "value / ttl"],
      resultRows: [
        ["1", "maya@pixelhaven.dev", "zset", "184200 (ttl: -1)"],
        ["2", "liam@pixelhaven.dev", "zset", "96500 (ttl: -1)"],
        ["3", "rate:api:billing:prod", "string", "42 req/min (ttl: 38s)"],
      ],
      inspStatus: "connected · 0.4 ms",
    },
  };

  let currentEnv = "production";
  let currentTable = "users";
  let currentDialect = "postgres";

  const envMeta = {
    production: {
      label: "PRODUCTION",
      conn: "PixelHaven Prod",
      bannerClass: "env-production",
      activeTreeClass: "active-prod",
      safeText: "Safe Mode: GUARDED",
      safeBadgeClass: "badge badge-danger mono",
      pulseColor: "#E5484D",
    },
    staging: {
      label: "STAGING",
      conn: "Billing Staging",
      bannerClass: "env-staging",
      activeTreeClass: "active-stg",
      safeText: "Safe Mode: ALERT",
      safeBadgeClass: "badge badge-warn mono",
      pulseColor: "#D97706",
    },
    local: {
      label: "LOCAL",
      conn: "QryBase Local",
      bannerClass: "env-local",
      activeTreeClass: "active-local",
      safeText: "Safe Mode: OFF",
      safeBadgeClass: "badge mono",
      pulseColor: "#22C55E",
    },
  };

  let triggerHeroRipple = null;

  function renderDemoWorkbench() {
    if (!banner || !gridBody) return;
    const meta = envMeta[currentEnv];
    const preset = dialectPresets[currentDialect] || dialectPresets.postgres;
    const wbFrame = document.getElementById("wb-frame");
    const safeShield = document.getElementById("wb-safe-shield");
    const commitBtn = document.getElementById("wb-toolbar-commit");
    const tabTableLabel = document.getElementById("wb-tab-table-label");
    const accentCls = currentEnv === "production" ? "accent-prod" : currentEnv === "staging" ? "accent-stg" : "accent-local";

    if (wbStageWrap) {
      wbStageWrap.className = `wb-stage-wrap ${meta.bannerClass}`;
    }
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
    banner.textContent = `${meta.label}  |  ${preset.bannerSuffix} : ${meta.conn} : ${preset.namespace}`;
    if (safePill) {
      safePill.className = meta.safeBadgeClass;
      safePill.textContent = meta.safeText;
    }
    if (wbSqlTabLabel) wbSqlTabLabel.textContent = preset.tabTitle;
    if (wbSectionLabel) wbSectionLabel.textContent = preset.sectionTitle;
    if (wbSidebarCount) wbSidebarCount.textContent = preset.countLabel;
    if (wbAiPromptEl) wbAiPromptEl.textContent = preset.aiPrompt;
    if (inspEngine) inspEngine.textContent = preset.engineTitle;
    if (inspStatus) inspStatus.textContent = preset.inspStatus;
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

    // Update SQL/Console results table for active dialect
    if (wbSqlResultHead && wbSqlResultBody) {
      wbSqlResultHead.innerHTML = "";
      const trH = document.createElement("tr");
      for (const col of preset.resultCols) {
        const th = document.createElement("th");
        th.textContent = col;
        trH.appendChild(th);
      }
      wbSqlResultHead.appendChild(trH);

      wbSqlResultBody.innerHTML = "";
      for (const row of preset.resultRows) {
        const tr = document.createElement("tr");
        row.forEach((cell, idx) => {
          const td = document.createElement("td");
          if (idx === 0) td.classList.add("null");
          td.textContent = cell;
          tr.appendChild(td);
        });
        wbSqlResultBody.appendChild(tr);
      }
    }

    const data = demoTables[currentTable] || demoTables.users;
    if (inspRows) inspRows.textContent = String(data.rows.length);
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
      if (typeof triggerHeroRipple === "function") {
        triggerHeroRipple(envMeta[currentEnv].pulseColor);
      }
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

  // Wire interactive SQL/Kafka/Redis tab buttons (Vivid Syntax Highlighting, Line Gutter, AI Composer, Beautify & Run Current)
  const demoSqlEditor = document.getElementById("demo-sql-editor");
  const demoSqlEditorWrap = document.querySelector(".wb-sql-editor");
  const demoSqlGutter = document.getElementById("demo-sql-gutter");
  const demoBeautifyBtn = document.getElementById("demo-beautify");
  const demoRunBtn = document.getElementById("demo-run-sql");
  const demoAiBtn = document.getElementById("demo-ai-btn");
  const demoAiBar = document.getElementById("demo-ai-bar");
  const demoAiApplyBtn = document.getElementById("demo-ai-apply");
  const demoSqlStatus = document.getElementById("demo-sql-status");

  const SQL_TABLES = new Set(["users", "orders", "invoices", "audit_logs", "u", "o", "events", "settled"]);

  function highlightSqlHtml(sql) {
    const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    const tokenRe = /(--[^\n]*)|('(?:''|[^'])*')|("(?:""|[^"])*")|\b(SELECT|FROM|JOIN|LEFT|RIGHT|INNER|ON|WHERE|AND|OR|GROUP\s+BY|ORDER\s+BY|DESC|ASC|AS|LIMIT|INTERVAL|HAVING|BEGIN|COMMIT|UPDATE|SET|INSERT|INTO|VALUES|WITH|OVER|PARTITION|CONSUME|PRODUCE|CREATE\s+TOPIC|DELETE\s+TOPIC|LIST\s+TOPICS|DESCRIBE|OFFSET|LATEST|KEY|VALUE|ZREVRANGE|HGETALL|TTL|SCAN|MATCH|COUNT|WITHSCORES|GET|DEL|EXPIRE)\b|\b(count|sum|coalesce|now|date_trunc|rank)\b(?=\s*\()|\b(-?\d+(?:\.\d+)?)\b|(>=|<=|<>|!=|[=+\-*/<>])|([.,;():])|\b([A-Za-z_][A-Za-z0-9_]*)\b/gi;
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

  function flashSqlEditor() {
    if (!demoSqlEditorWrap) return;
    demoSqlEditorWrap.classList.remove("exec-flash");
    void demoSqlEditorWrap.offsetWidth;
    demoSqlEditorWrap.classList.add("exec-flash");
  }

  let demoSqlPretty = false;
  let demoRunCount = 1;

  function setDialect(dialect) {
    if (!dialectPresets[dialect]) return;
    currentDialect = dialect;
    demoSqlPretty = false;
    document.querySelectorAll("[data-dialect]").forEach((btn) => {
      btn.classList.toggle("active", btn.dataset.dialect === dialect);
    });
    document.querySelectorAll("[data-try-dialect]").forEach((pill) => {
      pill.classList.toggle("active-dialect", pill.dataset.tryDialect === dialect);
    });
    const preset = dialectPresets[dialect];
    renderDemoWorkbench();
    renderHighlightedSql(preset.compactCode);
    switchWbTab("sql");
    if (demoSqlStatus) demoSqlStatus.textContent = preset.statusText;
    flashSqlEditor();
  }

  document.querySelectorAll("[data-dialect]").forEach((btn) => {
    btn.addEventListener("click", () => setDialect(btn.dataset.dialect));
  });

  document.querySelectorAll("[data-try-dialect]").forEach((pill) => {
    pill.addEventListener("click", () => {
      setDialect(pill.dataset.tryDialect);
      const wb = document.getElementById("workbench");
      if (wb) wb.scrollIntoView({ behavior: "smooth", block: "center" });
    });
  });

  if (demoSqlEditor) {
    renderHighlightedSql(dialectPresets.postgres.compactCode);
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
      const preset = dialectPresets[currentDialect] || dialectPresets.postgres;
      renderHighlightedSql(preset.aiCode);
      flashSqlEditor();
      if (demoAiBar) demoAiBar.style.display = "none";
      if (demoSqlStatus) {
        demoSqlStatus.textContent = `Applied AI query · EXPLAIN verified (${preset.engineTitle})`;
      }
    });
  }

  if (demoBeautifyBtn && demoSqlEditor) {
    demoBeautifyBtn.addEventListener("click", () => {
      const preset = dialectPresets[currentDialect] || dialectPresets.postgres;
      demoSqlPretty = !demoSqlPretty;
      renderHighlightedSql(demoSqlPretty ? preset.prettyCode : preset.compactCode);
      flashSqlEditor();
      if (demoSqlStatus) {
        demoSqlStatus.textContent = demoSqlPretty
          ? `Formatted via qb-sql · ${preset.engineTitle}`
          : `Compact format · ${preset.engineTitle}`;
      }
    });
  }

  if (demoRunBtn && demoSqlStatus) {
    demoRunBtn.addEventListener("click", () => {
      demoRunCount += 1;
      const ms = (0.6 + ((demoRunCount * 0.3) % 1.1)).toFixed(1);
      const envLabel = (envMeta[currentEnv] && envMeta[currentEnv].safeText) || "Safe Mode active";
      demoRunBtn.disabled = true;
      flashSqlEditor();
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
      if (manifest.version) {
        document.querySelectorAll("[data-live-version]").forEach((el) => {
          el.textContent = `v${manifest.version}`;
        });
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

  // ================= Interactive 3D Isometric Voxel Stage (Pixel Haven Inspired) =================
  function initHeroVoxelWorld() {
    const canvas = document.getElementById("hero-voxel-canvas");
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const prefersReduced = Boolean(window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches);

    // Build 3D isometric stacked data layers (echoing QryBase's 3-tier diamond logo) + orbiting query stream cubes
    const paletteDark = [
      { top: "#4ADE80", left: "#22C55E", right: "#15803D" }, // QryBase Emerald
      { top: "#2DD4BF", left: "#0EA5A4", right: "#0F766E" }, // Kafka Teal
      { top: "#60A5FA", left: "#2563EB", right: "#1D4ED8" }, // Postgres Blue
      { top: "#FBBF24", left: "#D97706", right: "#B45309" }, // Staging Amber
      { top: "#F87171", left: "#E5484D", right: "#B91C1C" }, // Prod Crimson
      { top: "#C084FC", left: "#9333EA", right: "#7E22CE" }, // AI Violet
      { top: "#E5E5E5", left: "#A3A3A3", right: "#666666" }, // Pure Neutral Silver
      { top: "#666666", left: "#444444", right: "#2A2A2A" }, // Pure Neutral Charcoal
    ];

    const paletteLight = [
      { top: "#4ADE80", left: "#16A34A", right: "#15803D" },
      { top: "#2DD4BF", left: "#0D9488", right: "#115E59" },
      { top: "#60A5FA", left: "#2563EB", right: "#1E40AF" },
      { top: "#FBBF24", left: "#D97706", right: "#92400E" },
      { top: "#F87171", left: "#DC2626", right: "#991B1B" },
      { top: "#C084FC", left: "#7C3AED", right: "#5B21B6" },
      { top: "#525252", left: "#383838", right: "#1F1F1F" },
      { top: "#A3A3A3", left: "#737373", right: "#525252" },
    ];

    // Deterministic pseudo-random generator for stable, balanced cluster layout
    let seed = 42071;
    function rand() {
      seed = (seed * 1664525 + 1013904223) >>> 0;
      return seed / 4294967296;
    }

    const voxels = [];
    // 1. Core 3 stacked diamond planes (QryBase stacked data layers)
    const layerY = [-86, 0, 86];
    const layerColors = [
      [0, 1, 6, 0, 2], // Top layer: emerald / teal / silver
      [2, 3, 5, 0, 6], // Mid layer: postgres / amber / AI violet
      [4, 3, 7, 1, 0], // Bottom layer: crimson / amber / charcoal
    ];

    layerY.forEach((ly, li) => {
      const gridSpan = li === 1 ? 4 : 3;
      const step = 30;
      for (let gx = -gridSpan; gx <= gridSpan; gx++) {
        for (let gz = -gridSpan; gz <= gridSpan; gz++) {
          const manhattan = Math.abs(gx) + Math.abs(gz);
          if (manhattan > gridSpan + 1) continue;
          // Create crisp diamond silhouette with subtle organic gaps
          if (manhattan < gridSpan - 1 && rand() < 0.22) continue;
          const colors = layerColors[li];
          const colorIdx = colors[Math.floor(rand() * colors.length)];
          voxels.push({
            bx: gx * step + (rand() - 0.5) * 6,
            by: ly + (rand() - 0.5) * 10,
            bz: gz * step + (rand() - 0.5) * 6,
            size: 6.5 + rand() * 4.5,
            colorIdx,
            orbitSpeed: 0,
            orbitRadius: 0,
            orbitAngle: 0,
            phase: rand() * Math.PI * 2,
            bobAmp: 3.5 + rand() * 5,
            kind: "core",
          });
        }
      }
    });

    // 2. Orbiting colorful floating query/data cubes around the sculpture
    for (let i = 0; i < 95; i++) {
      const radius = 140 + rand() * 190;
      const angle = rand() * Math.PI * 2;
      const y = (rand() - 0.5) * 260;
      voxels.push({
        bx: Math.cos(angle) * radius,
        by: y,
        bz: Math.sin(angle) * radius,
        size: 3.6 + rand() * 5.2,
        colorIdx: Math.floor(rand() * 7),
        orbitSpeed: (0.08 + rand() * 0.16) * (rand() < 0.5 ? 1 : -1),
        orbitRadius: radius,
        orbitAngle: angle,
        phase: rand() * Math.PI * 2,
        bobAmp: 6 + rand() * 10,
        kind: "orbit",
      });
    }

    // 3. Ambient starfield dust points
    const stars = [];
    for (let i = 0; i < 85; i++) {
      stars.push({
        x: rand(),
        y: rand(),
        r: 0.7 + rand() * 1.4,
        a: 0.14 + rand() * 0.4,
        phase: rand() * Math.PI * 2,
      });
    }

    let width = 0;
    let height = 0;
    let dpr = 1;
    let rotY = -0.42;
    let rotX = 0.34;
    let velY = 0;
    let velX = 0;
    let targetTiltX = 0;
    let targetTiltY = 0;
    let isDragging = false;
    let dragStartX = 0;
    let dragStartY = 0;
    let lastPtrX = 0;
    let lastPtrY = 0;
    let dragMoved = false;
    let paused = prefersReduced;
    let inView = true;
    let lastTime = performance.now();
    let simTime = 0;
    const ripples = [];

    function resize() {
      const rect = canvas.getBoundingClientRect();
      width = Math.max(1, rect.width);
      height = Math.max(1, rect.height);
      dpr = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(width * dpr);
      canvas.height = Math.round(height * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    }

    function launchRipple(nx, ny, hexColor) {
      ripples.push({
        x: nx,
        y: ny,
        radius: 0,
        maxRadius: Math.max(width, height) * 0.72,
        color: hexColor || "#22C55E",
        alpha: 0.9,
      });
    }

    triggerHeroRipple = (hexColor) => {
      const cx = width >= 960 ? width * 0.67 : width * 0.5;
      const cy = height * 0.52;
      launchRipple(cx, cy, hexColor || "#22C55E");
    };

    function hexToRgba(hex, alpha) {
      const clean = hex.replace("#", "");
      const n = parseInt(clean, 16);
      const r = (n >> 16) & 255;
      const g = (n >> 8) & 255;
      const b = n & 255;
      return `rgba(${r}, ${g}, ${b}, ${alpha})`;
    }

    // Draw a crisp shaded 3D isometric cube centered at screen (sx, sy) with half-size s
    function drawIsoCube(sx, sy, s, colors, alpha) {
      const dx = s * 0.866;
      const dy = s * 0.5;
      ctx.globalAlpha = alpha;

      // Top face
      ctx.fillStyle = colors.top;
      ctx.beginPath();
      ctx.moveTo(sx, sy - s);
      ctx.lineTo(sx + dx, sy - dy);
      ctx.lineTo(sx, sy);
      ctx.lineTo(sx - dx, sy - dy);
      ctx.closePath();
      ctx.fill();

      // Left face
      ctx.fillStyle = colors.left;
      ctx.beginPath();
      ctx.moveTo(sx - dx, sy - dy);
      ctx.lineTo(sx, sy);
      ctx.lineTo(sx, sy + s);
      ctx.lineTo(sx - dx, sy + dy);
      ctx.closePath();
      ctx.fill();

      // Right face
      ctx.fillStyle = colors.right;
      ctx.beginPath();
      ctx.moveTo(sx + dx, sy - dy);
      ctx.lineTo(sx + dx, sy + dy);
      ctx.lineTo(sx, sy + s);
      ctx.lineTo(sx, sy);
      ctx.closePath();
      ctx.fill();
    }

    function renderFrame(now) {
      const dt = Math.min(0.05, Math.max(0.001, (now - lastTime) / 1000));
      lastTime = now;

      if (!paused) {
        simTime += dt;
        if (!isDragging) {
          rotY += 0.17 * dt + velY;
          rotX += velX;
          velY *= 0.93;
          velX *= 0.93;
          // Gently relax vertical pitch back toward pleasant isometric viewing angle
          rotX += (0.34 + targetTiltX - rotX) * 0.04;
        }
      }

      const isLight = document.documentElement.getAttribute("data-theme") === "light";
      const palette = isLight ? paletteLight : paletteDark;

      ctx.clearRect(0, 0, width, height);

      // Anchor 3D sculpture on the right half on desktop so left headline breathes cleanly
      const cx = width >= 960 ? width * 0.71 : width * 0.54;
      const cy = width >= 960 ? height * 0.50 : height * 0.44;
      const scaleFactor = Math.min(width, height) / 680;
      const fov = 720;

      // 1. Subtle ambient starfield
      for (const st of stars) {
        const twinkle = 0.65 + 0.35 * Math.sin(simTime * 1.4 + st.phase);
        ctx.globalAlpha = st.a * twinkle * (isLight ? 0.55 : 0.85);
        ctx.fillStyle = isLight ? "#444444" : "#E5E5E5";
        ctx.beginPath();
        ctx.arc(st.x * width, st.y * height, st.r, 0, Math.PI * 2);
        ctx.fill();
      }

      // 2. Crisp orbital hairline rings (signature Pixel Haven stage depth)
      ctx.save();
      ctx.translate(cx, cy);
      const ringAlpha = isLight ? 0.14 : 0.12;
      ctx.strokeStyle = isLight ? `rgba(0, 0, 0, ${ringAlpha})` : `rgba(255, 255, 255, ${ringAlpha})`;
      ctx.lineWidth = 1;
      [
        { rx: 235 * scaleFactor, ry: 72 * scaleFactor, tilt: -0.14 },
        { rx: 310 * scaleFactor, ry: 96 * scaleFactor, tilt: 0.18 },
      ].forEach((ring, idx) => {
        ctx.save();
        ctx.rotate(ring.tilt + targetTiltY * 0.15);
        ctx.beginPath();
        ctx.ellipse(0, 0, Math.max(40, ring.rx), Math.max(14, ring.ry), 0, 0, Math.PI * 2);
        ctx.stroke();

        // Traveling luminous data packet along each orbital ring
        const a = simTime * (idx === 0 ? 0.65 : -0.45) + idx * 2.1;
        const px = Math.cos(a) * Math.max(40, ring.rx);
        const py = Math.sin(a) * Math.max(14, ring.ry);
        ctx.globalAlpha = 0.9;
        ctx.fillStyle = idx === 0 ? "#22C55E" : "#0EA5A4";
        ctx.beginPath();
        ctx.arc(px, py, 3, 0, Math.PI * 2);
        ctx.fill();
        ctx.restore();
      });
      ctx.restore();

      // 3. Advance active click/env ripples
      for (let i = ripples.length - 1; i >= 0; i--) {
        const rp = ripples[i];
        rp.radius += 460 * dt;
        rp.alpha = Math.max(0, 1 - rp.radius / rp.maxRadius);
        if (rp.alpha <= 0.01) {
          ripples.splice(i, 1);
          continue;
        }
        ctx.save();
        ctx.globalAlpha = rp.alpha * 0.55;
        ctx.strokeStyle = hexToRgba(rp.color, rp.alpha);
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.arc(rp.x, rp.y, rp.radius, 0, Math.PI * 2);
        ctx.stroke();
        ctx.restore();
      }

      // 4. Project & depth-sort all 3D voxels
      const cosY = Math.cos(rotY + targetTiltY);
      const sinY = Math.sin(rotY + targetTiltY);
      const cosX = Math.cos(rotX);
      const sinX = Math.sin(rotX);

      const projected = [];
      for (const v of voxels) {
        let vx = v.bx;
        let vy = v.by + Math.sin(simTime * 1.35 + v.phase) * v.bobAmp;
        let vz = v.bz;

        if (v.kind === "orbit") {
          const ang = v.orbitAngle + simTime * v.orbitSpeed;
          vx = Math.cos(ang) * v.orbitRadius;
          vz = Math.sin(ang) * v.orbitRadius;
        }

        // Rotate around Y then X
        const x1 = vx * cosY - vz * sinY;
        const z1 = vx * sinY + vz * cosY;
        const y2 = vy * cosX - z1 * sinX;
        const z2 = vy * sinX + z1 * cosX;

        const depth = fov / Math.max(120, fov + z2);
        let sx = cx + x1 * depth * scaleFactor;
        let sy = cy + y2 * depth * scaleFactor;
        let sz = v.size * depth * scaleFactor;

        // Apply interactive shockwave lift from any active ripple
        let boostAlpha = 0;
        for (const rp of ripples) {
          const dist = Math.hypot(sx - rp.x, sy - rp.y);
          const band = Math.abs(dist - rp.radius);
          if (band < 64) {
            const wave = (1 - band / 64) * rp.alpha;
            sy -= wave * 18;
            sz *= 1 + wave * 0.42;
            boostAlpha = Math.max(boostAlpha, wave);
          }
        }

        let baseAlpha = Math.max(0.24, Math.min(0.98, (depth - 0.5) * 1.45));
        // Gently fade orbiting cubes if they drift behind the left-column hero text on desktop
        if (width >= 960 && sx < width * 0.48) {
          const fade = Math.max(0.14, (sx - width * 0.26) / (width * 0.22));
          baseAlpha *= Math.min(1, fade);
        }
        projected.push({
          sx,
          sy,
          sz: Math.max(2.2, sz),
          z: z2,
          colorIdx: v.colorIdx,
          alpha: Math.min(1, baseAlpha + boostAlpha * 0.35),
        });
      }

      projected.sort((a, b) => b.z - a.z);

      for (const p of projected) {
        drawIsoCube(p.sx, p.sy, p.sz, palette[p.colorIdx % palette.length], p.alpha);
      }

      ctx.globalAlpha = 1;
    }

    function loop(now) {
      if (inView) {
        renderFrame(now);
      } else {
        lastTime = now;
      }
      if (!prefersReduced) {
        window.requestAnimationFrame(loop);
      }
    }

    // Pointer interaction (drag to orbit + click to send ripple + subtle hover tilt)
    canvas.addEventListener("pointerdown", (ev) => {
      isDragging = true;
      dragMoved = false;
      dragStartX = ev.clientX;
      dragStartY = ev.clientY;
      lastPtrX = ev.clientX;
      lastPtrY = ev.clientY;
      canvas.setPointerCapture(ev.pointerId);
    });

    canvas.addEventListener("pointermove", (ev) => {
      const rect = canvas.getBoundingClientRect();
      if (isDragging) {
        const dx = ev.clientX - lastPtrX;
        const dy = ev.clientY - lastPtrY;
        lastPtrX = ev.clientX;
        lastPtrY = ev.clientY;
        if (Math.hypot(ev.clientX - dragStartX, ev.clientY - dragStartY) > 5) {
          dragMoved = true;
        }
        rotY += dx * 0.0085;
        rotX = Math.max(-0.85, Math.min(1.05, rotX + dy * 0.0065));
        velY = dx * 0.0028;
        velX = dy * 0.0018;
        if (prefersReduced || paused) renderFrame(performance.now());
      } else {
        const nx = (ev.clientX - rect.left) / Math.max(1, rect.width) - 0.5;
        const ny = (ev.clientY - rect.top) / Math.max(1, rect.height) - 0.5;
        targetTiltY = nx * 0.24;
        targetTiltX = ny * 0.16;
      }
    });

    function endDrag(ev) {
      if (!isDragging) return;
      isDragging = false;
      if (!dragMoved) {
        const rect = canvas.getBoundingClientRect();
        launchRipple(ev.clientX - rect.left, ev.clientY - rect.top, "#22C55E");
        if (prefersReduced) renderFrame(performance.now());
      }
    }
    canvas.addEventListener("pointerup", endDrag);
    canvas.addEventListener("pointercancel", () => { isDragging = false; });

    // Corner stage control buttons (Rotate Left / Rotate Right / Ripple / Play-Pause)
    const rotLeftBtn = document.getElementById("stage-rot-left");
    const rotRightBtn = document.getElementById("stage-rot-right");
    const rippleBtn = document.getElementById("stage-ripple");
    const playToggleBtn = document.getElementById("stage-toggle-play");

    if (rotLeftBtn) {
      rotLeftBtn.addEventListener("click", () => {
        velY -= 0.065;
        if (paused || prefersReduced) { rotY -= 0.35; renderFrame(performance.now()); }
      });
    }
    if (rotRightBtn) {
      rotRightBtn.addEventListener("click", () => {
        velY += 0.065;
        if (paused || prefersReduced) { rotY += 0.35; renderFrame(performance.now()); }
      });
    }
    if (rippleBtn) {
      rippleBtn.addEventListener("click", () => {
        if (triggerHeroRipple) triggerHeroRipple("#22C55E");
      });
    }
    if (playToggleBtn) {
      const syncPlayIcon = () => {
        playToggleBtn.setAttribute("aria-label", paused ? "Resume 3D motion" : "Pause 3D motion");
        playToggleBtn.setAttribute("title", paused ? "Resume motion" : "Pause motion");
        playToggleBtn.textContent = paused ? "▶" : "⏸";
      };
      syncPlayIcon();
      playToggleBtn.addEventListener("click", () => {
        paused = !paused;
        syncPlayIcon();
      });
    }

    // Pause rendering automatically when scrolled out of the hero viewport
    if ("IntersectionObserver" in window) {
      const heroObserver = new IntersectionObserver(
        (entries) => {
          inView = Boolean(entries[0] && entries[0].isIntersecting);
        },
        { threshold: 0.02 }
      );
      heroObserver.observe(canvas);
    }

    resize();
    window.addEventListener("resize", resize);
    renderFrame(performance.now());
    if (!prefersReduced) {
      window.requestAnimationFrame(loop);
    }
  }

  // ================= Pointer-Tracking Card Spotlight =================
  function initCardSpotlights() {
    document.querySelectorAll(".card, .pricing-card").forEach((card) => {
      card.addEventListener("pointermove", (ev) => {
        const rect = card.getBoundingClientRect();
        card.style.setProperty("--mx", `${ev.clientX - rect.left}px`);
        card.style.setProperty("--my", `${ev.clientY - rect.top}px`);
      });
    });
  }

  // ================= Scroll-Reveal Choreography =================
  function initScrollReveals() {
    const items = document.querySelectorAll(".reveal");
    if (!items.length) return;
    if (!("IntersectionObserver" in window)) {
      items.forEach((el) => el.classList.add("is-visible"));
      return;
    }
    const io = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) {
            entry.target.classList.add("is-visible");
            io.unobserve(entry.target);
          }
        }
      },
      { threshold: 0.08, rootMargin: "0px 0px -30px 0px" }
    );
    items.forEach((el) => io.observe(el));
  }

  // ================= Right-Edge Editorial Chapter Rail Scrollspy =================
  function initChapterRail() {
    const railItems = Array.from(document.querySelectorAll(".chapter-rail-item"));
    if (!railItems.length || !("IntersectionObserver" in window)) return;
    const sections = railItems
      .map((item) => {
        const id = (item.getAttribute("href") || "").replace("#", "");
        const el = id ? document.getElementById(id) : null;
        return el ? { item, el } : null;
      })
      .filter(Boolean);

    const setActive = (activeEl) => {
      sections.forEach(({ item, el }) => {
        item.classList.toggle("active", el === activeEl);
      });
    };

    const observer = new IntersectionObserver(
      (entries) => {
        const visible = entries.filter((e) => e.isIntersecting).sort((a, b) => b.intersectionRatio - a.intersectionRatio);
        if (visible[0]) {
          setActive(visible[0].target);
        }
      },
      { rootMargin: "-25% 0px -55% 0px", threshold: [0.05, 0.25, 0.5] }
    );
    sections.forEach(({ el }) => observer.observe(el));
  }

  renderDemoWorkbench();
  loadReleaseDownloads();
  initHeroVoxelWorld();
  initCardSpotlights();
  initScrollReveals();
  initChapterRail();
})();
