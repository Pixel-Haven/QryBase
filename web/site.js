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
  const stagedEdits = [];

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

    const footerStatusEl = document.getElementById("demo-footer-status");
    const safeOverlay = document.getElementById("wb-safe-overlay");
    const safeOverlaySql = document.getElementById("wb-safe-overlay-sql");
    const safeOverlayTitle = document.getElementById("wb-safe-overlay-title");
    const safeOverlaySub = document.getElementById("wb-safe-overlay-sub");

    function buildStagedSqlText() {
      const lines = ["BEGIN;"];
      if (data.stagedEdit) {
        const col = data.cols[data.stagedEdit.col] || "role";
        const val = data.rows[data.stagedEdit.row][data.stagedEdit.col] ?? "";
        const idVal = data.rows[data.stagedEdit.row][0] || "019ae6e3-4f90";
        lines.push(`UPDATE "${currentTable}" SET "${col}" = '${String(val).replace(/'/g, "''")}' WHERE "id" = '${idVal}';`);
      }
      for (const ed of stagedEdits) {
        lines.push(`UPDATE "${ed.table}" SET "${ed.col}" = '${String(ed.val).replace(/'/g, "''")}' WHERE "id" = '${ed.rowId}';`);
      }
      if (data.stagedInsertRow !== undefined && data.stagedInsertRow !== null) {
        lines.push(`INSERT INTO "users" ("id", "name", "role", "email", "status") VALUES ('019ae6e7-2c10', 'Ari Patel', 'member', 'ari@pixelhaven.dev', 'active');`);
      }
      lines.push("COMMIT;");
      return lines.join("\n");
    }

    function syncStagedCounters() {
      const baseCount = (data.stagedEdit ? 1 : 0) + (data.stagedInsertRow !== undefined && data.stagedInsertRow !== null ? 1 : 0);
      const total = baseCount + stagedEdits.length;
      const commitCountEl = document.getElementById("wb-commit-count");
      if (commitCountEl) commitCountEl.textContent = String(total);
      if (footerStatusEl) {
        footerStatusEl.textContent = total > 0
          ? `${total} unsaved edit${total === 1 ? "" : "s"} · ⌘S to save`
          : "All changes committed cleanly ✓";
      }
      const previewEl = document.getElementById("demo-preview-sql-code");
      const sqlTxt = buildStagedSqlText();
      if (previewEl) previewEl.innerHTML = highlightSqlHtml(sqlTxt);
      if (safeOverlaySql) safeOverlaySql.innerHTML = highlightSqlHtml(sqlTxt);
      return total;
    }

    window.__qbOpenSafeCommit = () => {
      const total = syncStagedCounters();
      if (!safeOverlay) return;
      if (safeOverlayTitle) {
        safeOverlayTitle.textContent = currentEnv === "production"
          ? `Production Safe Mode Guard (${total} staged)`
          : currentEnv === "staging"
            ? `Staging Confirmation (${total} staged)`
            : `Commit ${total} Local Change${total === 1 ? "" : "s"}`;
      }
      if (safeOverlaySub) {
        safeOverlaySub.textContent = currentEnv === "production"
          ? "PRODUCTION connection — review the exact transaction diff before committing."
          : currentEnv === "staging"
            ? "STAGING alert — verify transaction diff before applying."
            : "LOCAL connection — ready to commit transaction.";
      }
      safeOverlay.classList.add("open");
    };

    window.__qbCommitStaged = () => {
      data.stagedEdit = null;
      data.stagedInsertRow = null;
      stagedEdits.length = 0;
      if (safeOverlay) safeOverlay.classList.remove("open");
      renderDemoWorkbench();
      syncStagedCounters();
      if (demoSqlStatus) {
        demoSqlStatus.textContent = `Committed cleanly in 1.4 ms (${envMeta[currentEnv].label})`;
      }
    };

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
        if (cIdx > 0) {
          td.classList.add("qb-editable-cell");
          td.title = "Click to edit cell inline (stages locally until ⌘S)";
          td.addEventListener("click", () => {
            if (td.querySelector("input")) return;
            const prevVal = row[cIdx] === null ? "" : String(row[cIdx]);
            const inp = document.createElement("input");
            inp.type = "text";
            inp.className = "qb-cell-input";
            inp.value = prevVal;
            td.textContent = "";
            td.appendChild(inp);
            inp.focus();
            inp.select();
            const finishEdit = (cancel) => {
              const nextVal = cancel ? prevVal : inp.value.trim();
              if (!cancel && nextVal !== prevVal) {
                row[cIdx] = nextVal || null;
                td.classList.remove("null");
                td.classList.add("diff-edit");
                stagedEdits.push({
                  table: currentTable,
                  col: data.cols[cIdx],
                  rowId: row[0],
                  val: nextVal,
                });
                syncStagedCounters();
              }
              td.textContent = row[cIdx] === null ? "NULL" : String(row[cIdx]);
              if (row[cIdx] === null) td.classList.add("null");
            };
            inp.addEventListener("keydown", (ev) => {
              if (ev.key === "Enter") { ev.preventDefault(); finishEdit(false); }
              else if (ev.key === "Escape") { ev.preventDefault(); finishEdit(true); }
            });
            inp.addEventListener("blur", () => finishEdit(false));
          });
        }
        tr.appendChild(td);
      });
      gridBody.appendChild(tr);
    });
    syncStagedCounters();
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
  if (wbToolbarPreview) {
    wbToolbarPreview.addEventListener("click", () => {
      const box = document.getElementById("demo-sql-preview-box");
      if (box) box.style.display = box.style.display === "none" ? "block" : "none";
    });
  }
  if (wbToolbarCommit) {
    wbToolbarCommit.addEventListener("click", () => {
      if (typeof window.__qbOpenSafeCommit === "function") window.__qbOpenSafeCommit();
    });
  }
  const safeCancelBtn = document.getElementById("wb-safe-cancel");
  const safeConfirmBtn = document.getElementById("wb-safe-confirm");
  if (safeCancelBtn) {
    safeCancelBtn.addEventListener("click", () => {
      const ov = document.getElementById("wb-safe-overlay");
      if (ov) ov.classList.remove("open");
    });
  }
  if (safeConfirmBtn) {
    safeConfirmBtn.addEventListener("click", () => {
      if (typeof window.__qbCommitStaged === "function") window.__qbCommitStaged();
    });
  }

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

  // ================= Original QryBase Living Schema & Query-Flow Canvas =================
  function initSchemaPulseCanvas() {
    const canvas = document.getElementById("schema-pulse-canvas");
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const prefersReduced = Boolean(window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches);

    // Architectural relational + streaming schema nodes flanking the hero cleanly
    const nodeDefs = [
      { id: "users",    rx: 0.09, ry: 0.17, badge: "Pg", accent: "#1E88E5", title: "users",            cols: ["id uuid PK", "email text", "role text"] },
      { id: "orders",   rx: 0.14, ry: 0.44, badge: "Pg", accent: "#1E88E5", title: "orders",           cols: ["id bigint PK", "customer_id FK", "total_cents int"] },
      { id: "invoices", rx: 0.08, ry: 0.72, badge: "Pg", accent: "#1E88E5", title: "invoices",         cols: ["id text PK", "status text"] },
      { id: "events",   rx: 0.86, ry: 0.18, badge: "Kf", accent: "#0EA5A4", title: "orders.events",    cols: ["partition 0..5", "CRC32C · v2"] },
      { id: "settled",  rx: 0.89, ry: 0.46, badge: "Kf", accent: "#0EA5A4", title: "payments.settled", cols: ["offset 481920", "ISR 3/3"] },
      { id: "sessions", rx: 0.84, ry: 0.74, badge: "Rd", accent: "#E5484D", title: "sessions:prod",    cols: ["RESP3 · 0.4ms", "TTL 3600s"] },
    ];

    const edges = [
      { from: 0, to: 1, color: "#22C55E" },
      { from: 1, to: 2, color: "#38BDF8" },
      { from: 1, to: 3, color: "#0EA5A4" },
      { from: 3, to: 4, color: "#0EA5A4" },
      { from: 0, to: 5, color: "#F59E0B" },
      { from: 4, to: 5, color: "#22C55E" },
    ];

    const packets = edges.map((e, i) => ({
      edgeIdx: i,
      t: (i * 0.19) % 1,
      speed: 0.14 + (i % 3) * 0.045,
      color: e.color,
    }));

    const ripples = [];
    let width = 0;
    let height = 0;
    let dpr = 1;
    let ptrX = -9999;
    let ptrY = -9999;
    let inView = true;
    let lastTime = performance.now();

    function resize() {
      const rect = canvas.getBoundingClientRect();
      width = Math.max(1, rect.width);
      height = Math.max(1, rect.height);
      dpr = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(width * dpr);
      canvas.height = Math.round(height * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    }

    triggerHeroRipple = (hexColor) => {
      ripples.push({ x: width * 0.5, y: height * 0.28, r: 0, maxR: Math.max(width, height) * 0.72, color: hexColor || "#22C55E", a: 0.85 });
    };

    function bezierPoint(p0, p1, p2, p3, t) {
      const u = 1 - t;
      const tt = t * t;
      const uu = u * u;
      return {
        x: uu * u * p0.x + 3 * uu * t * p1.x + 3 * u * tt * p2.x + tt * t * p3.x,
        y: uu * u * p0.y + 3 * uu * t * p1.y + 3 * u * tt * p2.y + tt * t * p3.y,
      };
    }

    function drawRoundRect(x, y, w, h, r) {
      ctx.beginPath();
      ctx.moveTo(x + r, y);
      ctx.lineTo(x + w - r, y);
      ctx.quadraticCurveTo(x + w, y, x + w, y + r);
      ctx.lineTo(x + w, y + h - r);
      ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
      ctx.lineTo(x + r, y + h);
      ctx.quadraticCurveTo(x, y + h, x, y + h - r);
      ctx.lineTo(x, y + r);
      ctx.quadraticCurveTo(x, y, x + r, y);
      ctx.closePath();
    }

    function drawFrame(now) {
      const dt = Math.min(0.05, Math.max(0.001, (now - lastTime) / 1000));
      lastTime = now;
      const isLight = document.documentElement.getAttribute("data-theme") === "light";

      ctx.clearRect(0, 0, width, height);

      // Subtle architectural engineering grid lines
      const gridStep = 44;
      ctx.strokeStyle = isLight ? "rgba(0, 0, 0, 0.045)" : "rgba(255, 255, 255, 0.032)";
      ctx.lineWidth = 1;
      ctx.beginPath();
      for (let x = gridStep; x < width; x += gridStep) {
        ctx.moveTo(x, 0);
        ctx.lineTo(x, height);
      }
      for (let y = gridStep; y < height; y += gridStep) {
        ctx.moveTo(0, y);
        ctx.lineTo(width, y);
      }
      ctx.stroke();

      // Hide flanking schema cards on very narrow phones so hero stays clean
      const showNodes = width >= 860;
      const cardW = 148;
      const nodes = nodeDefs.map((n) => {
        const x = n.rx * width;
        const y = n.ry * height;
        const h = 28 + n.cols.length * 16 + 6;
        const dist = Math.hypot(ptrX - x, ptrY - y);
        const proximity = Math.max(0, 1 - dist / 240);
        return { ...n, x, y, w: cardW, h, proximity };
      });

      // Draw connecting foreign-key & streaming bezier edges
      edges.forEach((e) => {
        const a = nodes[e.from];
        const b = nodes[e.to];
        const midX = (a.x + b.x) * 0.5;
        const p0 = { x: a.x, y: a.y };
        const p1 = { x: midX, y: a.y };
        const p2 = { x: midX, y: b.y };
        const p3 = { x: b.x, y: b.y };
        const boost = Math.max(a.proximity, b.proximity);

        ctx.save();
        ctx.strokeStyle = boost > 0.1
          ? e.color
          : (isLight ? "rgba(0, 0, 0, 0.14)" : "rgba(255, 255, 255, 0.10)");
        ctx.globalAlpha = boost > 0.1 ? 0.35 + boost * 0.45 : 0.7;
        ctx.lineWidth = 1 + boost * 1.1;
        ctx.setLineDash([4, 5]);
        ctx.beginPath();
        ctx.moveTo(p0.x, p0.y);
        ctx.bezierCurveTo(p1.x, p1.y, p2.x, p2.y, p3.x, p3.y);
        ctx.stroke();
        ctx.restore();
      });

      // Animate luminous query packets traveling along edges
      for (const pk of packets) {
        if (!prefersReduced) {
          pk.t = (pk.t + pk.speed * dt) % 1;
        }
        const e = edges[pk.edgeIdx];
        const a = nodes[e.from];
        const b = nodes[e.to];
        const midX = (a.x + b.x) * 0.5;
        const pt = bezierPoint(
          { x: a.x, y: a.y },
          { x: midX, y: a.y },
          { x: midX, y: b.y },
          { x: b.x, y: b.y },
          pk.t
        );

        ctx.save();
        ctx.fillStyle = pk.color;
        ctx.shadowColor = pk.color;
        ctx.shadowBlur = 12;
        ctx.globalAlpha = 0.92;
        ctx.beginPath();
        ctx.arc(pt.x, pt.y, 3.2, 0, Math.PI * 2);
        ctx.fill();
        ctx.restore();
      }

      // Draw active click/env INDEX SCAN ripples
      for (let i = ripples.length - 1; i >= 0; i--) {
        const rp = ripples[i];
        rp.r += 480 * dt;
        rp.a = Math.max(0, 1 - rp.r / rp.maxR);
        if (rp.a <= 0.01) {
          ripples.splice(i, 1);
          continue;
        }
        ctx.save();
        ctx.strokeStyle = rp.color;
        ctx.globalAlpha = rp.a * 0.45;
        ctx.lineWidth = 1.8;
        ctx.beginPath();
        ctx.arc(rp.x, rp.y, rp.r, 0, Math.PI * 2);
        ctx.stroke();
        ctx.restore();
      }

      // Draw crisp pure-neutral schema table cards on desktop flanks
      if (showNodes) {
        for (const n of nodes) {
          const lx = n.x - n.w * 0.5;
          const ly = n.y - n.h * 0.5;

          ctx.save();
          ctx.globalAlpha = 0.52 + n.proximity * 0.42;
          drawRoundRect(lx, ly, n.w, n.h, 8);
          ctx.fillStyle = isLight ? "rgba(255, 255, 255, 0.86)" : "rgba(26, 26, 26, 0.86)";
          ctx.fill();
          ctx.strokeStyle = n.proximity > 0.15 ? n.accent : (isLight ? "rgba(0,0,0,0.14)" : "rgba(255,255,255,0.12)");
          ctx.lineWidth = 1;
          ctx.stroke();

          // Tiny engine color badge + table title
          drawRoundRect(lx + 7, ly + 6, 18, 16, 4);
          ctx.fillStyle = n.accent;
          ctx.fill();
          ctx.fillStyle = "#FFFFFF";
          ctx.font = '700 9px "JetBrains Mono", monospace';
          ctx.fillText(n.badge, lx + 10.5, ly + 17);

          ctx.fillStyle = isLight ? "#141414" : "#F5F5F5";
          ctx.font = '600 10.5px "JetBrains Mono", monospace';
          ctx.fillText(n.title, lx + 30, ly + 17);

          // Divider
          ctx.strokeStyle = isLight ? "rgba(0,0,0,0.08)" : "rgba(255,255,255,0.08)";
          ctx.beginPath();
          ctx.moveTo(lx, ly + 26);
          ctx.lineTo(lx + n.w, ly + 26);
          ctx.stroke();

          // Column rows
          ctx.fillStyle = isLight ? "#666666" : "#8E8E8E";
          ctx.font = '500 9.5px "JetBrains Mono", monospace';
          n.cols.forEach((col, ci) => {
            ctx.fillText(col, lx + 9, ly + 40 + ci * 15);
          });
          ctx.restore();
        }
      }
    }

    function loop(now) {
      if (inView) drawFrame(now);
      else lastTime = now;
      if (!prefersReduced) window.requestAnimationFrame(loop);
    }

    canvas.addEventListener("pointermove", (ev) => {
      const rect = canvas.getBoundingClientRect();
      ptrX = ev.clientX - rect.left;
      ptrY = ev.clientY - rect.top;
    });
    canvas.addEventListener("pointerleave", () => { ptrX = -9999; ptrY = -9999; });
    canvas.addEventListener("click", (ev) => {
      const rect = canvas.getBoundingClientRect();
      ripples.push({
        x: ev.clientX - rect.left,
        y: ev.clientY - rect.top,
        r: 0,
        maxR: Math.max(width, height) * 0.65,
        color: "#22C55E",
        a: 0.8,
      });
      if (prefersReduced) drawFrame(performance.now());
    });

    if ("IntersectionObserver" in window) {
      const io = new IntersectionObserver((entries) => {
        inView = Boolean(entries[0] && entries[0].isIntersecting);
      }, { threshold: 0.02 });
      io.observe(canvas);
    }

    resize();
    window.addEventListener("resize", resize);
    drawFrame(performance.now());
    if (!prefersReduced) window.requestAnimationFrame(loop);
  }

  // ================= Kinetic Rotating Engine Pill in Hero Headline =================
  function initEngineCyclePill() {
    const btn = document.getElementById("hero-engine-cycle");
    const badgeEl = document.getElementById("hero-engine-badge");
    const nameEl = document.getElementById("hero-engine-name");
    if (!btn || !badgeEl || !nameEl) return;

    const engines = [
      { badge: "Pg", name: "PostgreSQL", solid: "#1E88E5", color: "#60A5FA", bg: "rgba(30, 136, 229, 0.14)", border: "rgba(59, 130, 246, 0.45)", dialect: "postgres" },
      { badge: "Kf", name: "Apache Kafka", solid: "#0EA5A4", color: "#2DD4BF", bg: "rgba(14, 165, 164, 0.14)", border: "rgba(45, 212, 191, 0.45)", dialect: "kafka" },
      { badge: "Rd", name: "Redis", solid: "#C62828", color: "#F87171", bg: "rgba(229, 72, 77, 0.14)", border: "rgba(248, 113, 113, 0.45)", dialect: "redis" },
      { badge: "My", name: "MySQL", solid: "#F57C00", color: "#FBBF24", bg: "rgba(245, 124, 0, 0.14)", border: "rgba(251, 191, 36, 0.45)", dialect: "postgres" },
      { badge: "Sq", name: "SQLite", solid: "#8E24AA", color: "#C084FC", bg: "rgba(142, 36, 170, 0.15)", border: "rgba(192, 132, 252, 0.45)", dialect: "postgres" },
    ];

    let idx = 0;
    function renderEngine(i, animate) {
      const e = engines[i];
      badgeEl.textContent = e.badge;
      nameEl.textContent = e.name;
      btn.style.setProperty("--cycle-solid", e.solid);
      btn.style.setProperty("--cycle-color", e.color);
      btn.style.setProperty("--cycle-bg", e.bg);
      btn.style.setProperty("--cycle-border", e.border);
      if (animate) {
        btn.classList.remove("anim-pop");
        void btn.offsetWidth;
        btn.classList.add("anim-pop");
      }
    }

    renderEngine(0, false);
    const prefersReduced = Boolean(window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches);
    let timer = prefersReduced ? null : setInterval(() => {
      idx = (idx + 1) % engines.length;
      renderEngine(idx, true);
    }, 3000);

    btn.addEventListener("click", () => {
      idx = (idx + 1) % engines.length;
      renderEngine(idx, true);
      if (engines[idx].dialect) setDialect(engines[idx].dialect);
      if (timer) {
        clearInterval(timer);
        timer = setInterval(() => {
          idx = (idx + 1) % engines.length;
          renderEngine(idx, true);
        }, 3800);
      }
    });
  }

  // ================= Bento Tile 1: Honest Multi-OS Database Client Comparison =================
  function initSpeedRace() {
    const raceEl = document.getElementById("bento-speed-race");
    if (!raceEl) return;
    const replayBtn = document.getElementById("replay-speed-race");
    const cmpBtns = Array.from(raceEl.querySelectorAll("[data-cmp]"));
    const osBtns = Array.from(raceEl.querySelectorAll("[data-cmp-os]"));

    const competitors = {
      dbeaver: {
        who: "DBeaver",
        title: "QryBase vs. DBeaver",
        subtitle: "Same 3 benchmarks across every client — native Rust vs. Eclipse JVM, plus free open-source E2EE sync.",
        licenseQb: "100% free · Apache-2.0 · unlimited tabs",
        licenseOther: "Apache-2.0 CE (Pro features paid)",
        syncQb: "Free E2EE sync · Cloud or self-host",
        syncOther: "Cloud sync requires paid Pro",
        boot: { diff: "~17× faster", tie: false, qbVal: "~160 ms", qbW: 6, otherVal: "~2,800 ms", otherW: 92 },
        ram: { diff: "~10× lighter", tie: false, qbVal: "~45 MB", qbW: 9, otherVal: "~480 MB", otherW: 90 },
        installers: {
          macos: { diff: "11× smaller", tie: false, qbVal: "10.6 MB", qbW: 8, otherVal: "120 MB", otherW: 90 },
          linux: { diff: "21× smaller", tie: false, qbVal: "5.8 MB", qbW: 5, otherVal: "124 MB", otherW: 92 },
          windows: { diff: "1.5× smaller", tie: false, qbVal: "74.6 MB", qbW: 58, otherVal: "111 MB", otherW: 86 },
        },
      },
      datagrip: {
        who: "DataGrip",
        title: "QryBase vs. DataGrip",
        subtitle: "Same 3 benchmarks across every client — lightweight native workbench vs. full JetBrains JVM IDE.",
        licenseQb: "100% free · Apache-2.0 · unlimited tabs",
        licenseOther: "Closed source · $99–$259/yr subscription",
        syncQb: "Free E2EE sync · Cloud or self-host",
        syncOther: "JetBrains Account only (no self-host)",
        boot: { diff: "~22× faster", tie: false, qbVal: "~160 ms", qbW: 5, otherVal: "~3,600 ms", otherW: 96 },
        ram: { diff: "~26× lighter", tie: false, qbVal: "~45 MB", qbW: 5, otherVal: "~1,200 MB", otherW: 96 },
        installers: {
          macos: { diff: "115× smaller", tie: false, qbVal: "10.6 MB", qbW: 4, otherVal: "1,224 MB", otherW: 96 },
          linux: { diff: "225× smaller", tie: false, qbVal: "5.8 MB", qbW: 4, otherVal: "1,308 MB", otherW: 96 },
          windows: { diff: "14× smaller", tie: false, qbVal: "74.6 MB", qbW: 7, otherVal: "1,023 MB", otherW: 96 },
        },
      },
      tableplus: {
        who: "TablePlus",
        title: "QryBase vs. TablePlus",
        subtitle: "Honest take: TablePlus matches (or slightly edges) our native speed & RAM. QryBase is free, open source, uncapped, with built-in E2EE sync.",
        licenseQb: "100% free · Apache-2.0 · unlimited tabs",
        licenseOther: "Closed source · $99/device (2-tab free cap)",
        syncQb: "Free E2EE sync · Cloud or self-host",
        syncOther: "No native cloud sync (manual export)",
        boot: { diff: "TablePlus ~10 ms faster · both native", tie: true, qbVal: "~160 ms", qbW: 32, otherVal: "~150 ms", otherW: 30 },
        ram: { diff: "TablePlus ~3 MB lighter · both native", tie: true, qbVal: "~45 MB", qbW: 30, otherVal: "~42 MB", otherW: 28 },
        installers: {
          macos: { diff: "15× smaller", tie: false, qbVal: "10.6 MB", qbW: 7, otherVal: "158 MB", otherW: 92 },
          linux: { diff: "14× smaller", tie: false, qbVal: "5.8 MB", qbW: 7, otherVal: "82 MB", otherW: 88 },
          windows: { diff: "1.6× smaller", tie: false, qbVal: "74.6 MB", qbW: 54, otherVal: "120 MB", otherW: 88 },
        },
      },
      tablepro: {
        who: "TablePro",
        title: "QryBase vs. TablePro",
        subtitle: "Honest take: fellow native Rust client with similar startup speed. QryBase ships permissive Apache-2.0, native Windows WinUI 3, and free E2EE sync.",
        licenseQb: "100% free · Apache-2.0 (mac + Lin + Win)",
        licenseOther: "AGPL-3.0 · paid Pro tier (no Windows)",
        syncQb: "Free E2EE sync · Cloud or self-host",
        syncOther: "iCloud (Apple) · Cloud sync in Pro/Team",
        boot: { diff: "~Tie · both native", tie: true, qbVal: "~160 ms", qbW: 32, otherVal: "~180 ms", otherW: 36 },
        ram: { diff: "~1.7× lighter", tie: false, qbVal: "~45 MB", qbW: 30, otherVal: "~75 MB", otherW: 50 },
        installers: {
          macos: { diff: "6.2× smaller", tie: false, qbVal: "10.6 MB", qbW: 14, otherVal: "66 MB", otherW: 86 },
          linux: { diff: "8.3× smaller", tie: false, qbVal: "5.8 MB", qbW: 11, otherVal: "48 MB", otherW: 86 },
          windows: { diff: "Windows shipped", tie: false, qbVal: "74.6 MB", qbW: 54, otherVal: "Not shipped", otherW: 0 },
        },
      },
    };

    let activeKey = "dbeaver";
    let activeOs = detectVisitorPlatform();
    if (!["macos", "linux", "windows"].includes(activeOs)) activeOs = "macos";

    function animateBars() {
      const bars = Array.from(raceEl.querySelectorAll(".race-fill"));
      bars.forEach((b) => {
        b.style.transition = "none";
        b.style.width = "0%";
      });
      void raceEl.offsetWidth;
      bars.forEach((b) => {
        b.style.transition = "";
        b.style.width = `${b.dataset.targetW || 0}%`;
      });
    }

    function applyMetric(idx, who, m) {
      const n = idx + 1;
      const diff = document.getElementById(`cmp-m${n}-diff`);
      const qbBar = document.getElementById(`cmp-m${n}-qb-bar`);
      const qbVal = document.getElementById(`cmp-m${n}-qb-val`);
      const otWho = document.getElementById(`cmp-m${n}-other-who`);
      const otBar = document.getElementById(`cmp-m${n}-other-bar`);
      const otVal = document.getElementById(`cmp-m${n}-other-val`);
      if (diff) {
        diff.textContent = m.diff;
        diff.classList.toggle("is-tie", Boolean(m.tie));
      }
      if (qbVal) qbVal.textContent = m.qbVal;
      if (otWho) otWho.textContent = who;
      if (otVal) otVal.textContent = m.otherVal;
      if (qbBar) qbBar.dataset.targetW = String(m.qbW);
      if (otBar) otBar.dataset.targetW = String(m.otherW);
    }

    function renderComparison(animate) {
      const c = competitors[activeKey] || competitors.dbeaver;
      cmpBtns.forEach((b) => b.classList.toggle("active", b.dataset.cmp === activeKey));
      osBtns.forEach((b) => b.classList.toggle("active", b.dataset.cmpOs === activeOs));

      const titleEl = document.getElementById("cmp-title");
      const subEl = document.getElementById("cmp-subtitle");
      const licQb = document.getElementById("cmp-why-license-qb");
      const licOt = document.getElementById("cmp-why-license-other");
      const syncQb = document.getElementById("cmp-why-sync-qb");
      const syncOt = document.getElementById("cmp-why-sync-other");
      const otTag1 = document.getElementById("cmp-why-other-1");
      const otTag2 = document.getElementById("cmp-why-other-2");

      if (titleEl) titleEl.textContent = c.title;
      if (subEl) subEl.textContent = c.subtitle;
      if (licQb) licQb.textContent = c.licenseQb;
      if (licOt) licOt.textContent = c.licenseOther;
      if (syncQb) syncQb.textContent = c.syncQb;
      if (syncOt) syncOt.textContent = c.syncOther;
      if (otTag1) otTag1.textContent = c.who;
      if (otTag2) otTag2.textContent = c.who;

      applyMetric(0, c.who, c.boot);
      applyMetric(1, c.who, c.ram);
      applyMetric(2, c.who, c.installers[activeOs] || c.installers.macos);

      if (animate) animateBars();
    }

    cmpBtns.forEach((b) => b.addEventListener("click", () => {
      activeKey = b.dataset.cmp || "dbeaver";
      renderComparison(true);
    }));
    osBtns.forEach((b) => b.addEventListener("click", () => {
      activeOs = b.dataset.cmpOs || "macos";
      renderComparison(true);
    }));
    if (replayBtn) replayBtn.addEventListener("click", animateBars);
    window.__qbReplayRace = () => renderComparison(true);

    renderComparison(false);

    if ("IntersectionObserver" in window) {
      const io = new IntersectionObserver((entries) => {
        if (entries[0] && entries[0].isIntersecting) {
          animateBars();
          io.disconnect();
        }
      }, { threshold: 0.25 });
      io.observe(raceEl);
    } else {
      animateBars();
    }
  }

  // ================= Bento Tile 2: Safe Mode Interception Sandbox =================
  function initSafeModeSim() {
    const box = document.getElementById("safe-sim-result");
    const titleEl = document.getElementById("safe-sim-title");
    const descEl = document.getElementById("safe-sim-desc");
    const btns = document.querySelectorAll("[data-sim-safe]");
    if (!box || !btns.length) return;

    const states = {
      guarded: {
        cls: "safe-sim-result",
        title: "BLOCKED · Destructive statement without WHERE",
        desc: "Production Guard requires Touch ID / password & staged preview before executing.",
      },
      alert: {
        cls: "safe-sim-result mode-alert",
        title: "CONFIRM · Review affected rows before running",
        desc: "Staging Alert pauses destructive SQL and prompts you with an explicit diff confirmation.",
      },
      off: {
        cls: "safe-sim-result mode-off",
        title: "LOCAL · Executes immediately without prompt",
        desc: "Safe Mode off for local scratch databases so fast iteration never gets slowed down.",
      },
    };

    btns.forEach((btn) => {
      btn.addEventListener("click", () => {
        const mode = btn.dataset.simSafe;
        const st = states[mode] || states.guarded;
        btns.forEach((b) => b.classList.toggle("active", b === btn));
        box.className = st.cls;
        if (titleEl) titleEl.textContent = st.title;
        if (descEl) descEl.textContent = st.desc;
      });
    });
  }

  // ================= Bento Tile 3: Live AI + EXPLAIN Verifier =================
  function initAiSim() {
    const codeEl = document.getElementById("ai-sim-code");
    const badgeEl = document.getElementById("ai-sim-explain");
    const chips = document.querySelectorAll("[data-ai-preset]");
    if (!codeEl || !chips.length) return;

    const presets = {
      revenue: {
        sql: "SELECT u.email, sum(o.total_cents) AS rev\nFROM users u JOIN orders o ON o.customer_id = u.id\nWHERE o.status = 'paid'\nGROUP BY u.email ORDER BY rev DESC LIMIT 10;",
        explain: "EXPLAIN ✓ Index Scan on orders_status_idx · 0.8 ms",
      },
      kafka: {
        sql: "CONSUME payments.settled\n  PARTITION 0\n  OFFSET LATEST\n  LIMIT 25;",
        explain: "Safe Mode ✓ READ_ONLY Kafka fetch · CRC32C ok",
      },
      redis: {
        sql: "SCAN 0 MATCH 'rate:api:*' COUNT 100\nZREVRANGE leaderboard:revenue 0 9 WITHSCORES",
        explain: "Safe Mode ✓ Non-blocking SCAN (no KEYS *) · 0.4 ms",
      },
    };

    function showPreset(key) {
      const p = presets[key] || presets.revenue;
      codeEl.innerHTML = highlightSqlHtml(p.sql);
      if (badgeEl) badgeEl.textContent = p.explain;
      chips.forEach((c) => c.classList.toggle("active", c.dataset.aiPreset === key));
    }

    chips.forEach((c) => c.addEventListener("click", () => showPreset(c.dataset.aiPreset)));
    showPreset("revenue");
  }

  // ================= Bento Tile 4: 1-Click Config Importer Visualizer =================
  function initImportSim() {
    const rawEl = document.getElementById("import-sim-raw");
    const badgeEl = document.getElementById("import-sim-badge");
    const titleEl = document.getElementById("import-sim-title");
    const hostEl = document.getElementById("import-sim-host");
    const authEl = document.getElementById("import-sim-auth");
    const tlsEl = document.getElementById("import-sim-tls");
    const tabs = document.querySelectorAll("[data-import-src]");
    if (!rawEl || !tabs.length) return;

    const sources = {
      redpanda: {
        raw: "kafka:\n  brokers:\n    - seed-1.cloud.redpanda.com:9092\n  tls:\n    enabled: true\n  sasl:\n    username: rp-prod\n    password: [REDACTED]\n    mechanism: SCRAM-SHA-256",
        badge: "Kf",
        color: "#0EA5A4",
        title: "Redpanda Prod",
        host: "seed-1.cloud.redpanda.com:9092",
        auth: "SCRAM-SHA-256 (rp-prod)",
        tls: "verify_full (TLS)",
      },
      lenses: {
        raw: '{\n  "name": "lenses-kafka",\n  "templateName": "Kafka",\n  "configuration": [\n    {"key": "kafkaBootstrapServers", "value": "kafka.staging:9094"},\n    {"key": "protocol", "value": "SASL_SSL"},\n    {"key": "saslMechanism", "value": "PLAIN"}\n  ]\n}',
        badge: "Kf",
        color: "#0EA5A4",
        title: "lenses-kafka",
        host: "kafka.staging:9094",
        auth: "PLAIN (lenses-bot)",
        tls: "verify_full (SASL_SSL)",
      },
      properties: {
        raw: "bootstrap.servers=pkc-01.confluent.cloud:9092\nsecurity.protocol=SASL_SSL\nsasl.mechanism=SCRAM-SHA-512\nsasl.username=cf-api-key",
        badge: "Kf",
        color: "#0EA5A4",
        title: "Confluent Cloud",
        host: "pkc-01.confluent.cloud:9092",
        auth: "SCRAM-SHA-512 (cf-api-key)",
        tls: "verify_full (SASL_SSL)",
      },
      tableplus: {
        raw: "<dict>\n  <key>ConnectionName</key><string>Billing Prod</string>\n  <key>Driver</key><string>PostgreSQL</string>\n  <key>ServerAddress</key><string>db.internal:5432</string>\n  <key>Enviroment</key><string>production</string>\n</dict>",
        badge: "Pg",
        color: "#1E88E5",
        title: "Billing Prod",
        host: "db.internal:5432",
        auth: "postgres (Keychain)",
        tls: "require (SSL)",
      },
    };

    function selectSrc(key) {
      const s = sources[key] || sources.redpanda;
      rawEl.textContent = s.raw;
      if (badgeEl) {
        badgeEl.textContent = s.badge;
        badgeEl.style.background = s.color;
      }
      if (titleEl) titleEl.textContent = s.title;
      if (hostEl) hostEl.textContent = s.host;
      if (authEl) authEl.textContent = s.auth;
      if (tlsEl) tlsEl.textContent = s.tls;
      tabs.forEach((t) => t.classList.toggle("active", t.dataset.importSrc === key));
    }

    tabs.forEach((t) => t.addEventListener("click", () => selectSrc(t.dataset.importSrc)));
    selectSrc("redpanda");
  }

  // ================= Interactive Engine Deck Filter =================
  function initEngineDeck() {
    const filterBtns = document.querySelectorAll("[data-deck-cat]");
    const tiles = document.querySelectorAll(".engine-tile[data-cat]");
    if (!filterBtns.length || !tiles.length) return;

    filterBtns.forEach((btn) => {
      btn.addEventListener("click", () => {
        const cat = btn.dataset.deckCat;
        filterBtns.forEach((b) => b.classList.toggle("active", b === btn));
        tiles.forEach((tile) => {
          tile.style.display = cat === "all" || tile.dataset.cat === cat ? "flex" : "none";
        });
      });
    });
  }

  // ================= Interactive Zero-Knowledge Suite qb1 E2EE Inspector =================
  function initE2eePipeline() {
    const codeEl = document.getElementById("e2ee-payload-code");
    const statusEl = document.getElementById("e2ee-payload-badge");
    const btns = document.querySelectorAll("[data-e2ee-view]");
    if (!codeEl || !btns.length) return;

    const payloads = {
      server: {
        badge: "SERVER SEES OPAQUE CIPHERTEXT ONLY",
        badgeCls: "badge mono",
        json: '{\n  "suite": "qb1",\n  "alg": "AES-256-GCM + HPKE-X25519 + Ed25519",\n  "ciphertext": "qb1.v1.9f8a3c41e09b72d8...88a1c04fe71b",\n  "plaintext_secrets_stored": false\n}',
      },
      local: {
        badge: "DECRYPTED IN MEMORY ON YOUR DEVICE",
        badgeCls: "badge badge-warn mono",
        json: '{\n  "name": "PixelHaven Prod",\n  "host": "db.pixelhaven.internal:5432",\n  "password": "•••••••••••••••• (OS Keychain only)",\n  "ssh_key": "ed25519_prod (never leaves device unencrypted)"\n}',
      },
    };

    function setView(view) {
      const p = payloads[view] || payloads.server;
      codeEl.textContent = p.json;
      if (statusEl) {
        statusEl.textContent = p.badge;
        statusEl.className = p.badgeCls;
      }
      btns.forEach((b) => b.classList.toggle("active", b.dataset.e2eeView === view));
    }

    btns.forEach((b) => b.addEventListener("click", () => setView(b.dataset.e2eeView)));
    window.__qbSetE2eeView = setView;
    setView("server");
  }

  // ================= Interactive OS-Aware Download Hub =================
  function initDownloadHub() {
    const tabs = document.querySelectorAll("[data-dl-tab]");
    const panes = document.querySelectorAll("[data-dl-pane]");
    if (!tabs.length || !panes.length) return;

    function selectOs(os) {
      tabs.forEach((t) => t.classList.toggle("active", t.dataset.dlTab === os));
      panes.forEach((p) => p.classList.toggle("active", p.dataset.dlPane === os));
    }

    tabs.forEach((t) => t.addEventListener("click", () => selectOs(t.dataset.dlTab)));
    const detected = detectVisitorPlatform();
    selectOs(detected);
  }

  // ================= Interactive Homepage Pricing Billing & Currency Toggle =================
  function initHomePricing() {
    const billBtns = document.querySelectorAll("[data-home-billing]");
    const currBtns = document.querySelectorAll("[data-home-currency]");
    const amounts = document.querySelectorAll("[data-home-usd-annual]");
    if (!billBtns.length || !amounts.length) return;

    let billing = "annual";
    let currency = "USD";

    function renderPrices() {
      billBtns.forEach((b) => b.classList.toggle("active", b.dataset.homeBilling === billing));
      currBtns.forEach((b) => b.classList.toggle("active", b.dataset.homeCurrency === currency));
      const key = `home${currency === "MVR" ? "Mvr" : "Usd"}${billing === "monthly" ? "Monthly" : "Annual"}`;
      amounts.forEach((el) => {
        const val = el.dataset[key];
        if (val) {
          el.textContent = val;
          el.classList.remove("price-pop");
          void el.offsetWidth;
          el.classList.add("price-pop");
        }
      });
      document.querySelectorAll("[data-home-period-annual]").forEach((el) => {
        el.textContent = billing === "monthly" ? el.dataset.homePeriodMonthly : el.dataset.homePeriodAnnual;
      });
    }

    billBtns.forEach((b) => b.addEventListener("click", () => { billing = b.dataset.homeBilling; renderPrices(); }));
    currBtns.forEach((b) => b.addEventListener("click", () => { currency = b.dataset.homeCurrency; renderPrices(); }));
    renderPrices();
  }

  // ================= Interactive Global ⌘K Command Palette =================
  function initCommandPalette() {
    const backdrop = document.getElementById("qb-cmdk-backdrop");
    const input = document.getElementById("qb-cmdk-input");
    const list = document.getElementById("qb-cmdk-list");
    if (!backdrop || !input || !list) return;

    const commands = [
      { title: "Switch Workbench to Apache Kafka", sub: "Try native Kafka binary protocol & console", kbd: "Kf", run: () => { setDialect("kafka"); document.getElementById("workbench")?.scrollIntoView({ behavior: "smooth" }); } },
      { title: "Switch Workbench to Redis / Valkey", sub: "Try native RESP3 console & key TTLs", kbd: "Rd", run: () => { setDialect("redis"); document.getElementById("workbench")?.scrollIntoView({ behavior: "smooth" }); } },
      { title: "Switch Workbench to PostgreSQL", sub: "Try SQL syntax highlighting & inline cell edits", kbd: "Pg", run: () => { setDialect("postgres"); document.getElementById("workbench")?.scrollIntoView({ behavior: "smooth" }); } },
      { title: "Test Production Safe Mode Guard", sub: "Open staged transaction diff & biometric guard", kbd: "⌘S", run: () => { document.getElementById("workbench")?.scrollIntoView({ behavior: "smooth" }); if (window.__qbOpenSafeCommit) window.__qbOpenSafeCommit(); } },
      { title: "Compare vs. DBeaver, DataGrip, TablePlus & TablePro", sub: "Interactive native speed, RAM & feature breakdown", kbd: "⚡", run: () => { document.getElementById("bento-speed-race")?.scrollIntoView({ behavior: "smooth", block: "center" }); if (window.__qbReplayRace) setTimeout(window.__qbReplayRace, 260); } },
      { title: "Inspect Zero-Knowledge Suite qb1 E2EE", sub: "Toggle Local Plaintext vs. Server Ciphertext", kbd: "🔒", run: () => { document.getElementById("e2ee")?.scrollIntoView({ behavior: "smooth", block: "center" }); if (window.__qbSetE2eeView) window.__qbSetE2eeView("server"); } },
      { title: "Download QryBase (macOS / Windows / Linux)", sub: "Jump to signed v0.2.2 downloads & checksums", kbd: "↓", run: () => { const el = document.getElementById("downloads"); if (el) el.scrollIntoView({ behavior: "smooth" }); else window.location.href = "index.html#downloads"; } },
      { title: "Toggle Dark / Light Theme", sub: "Pure-neutral charcoal or pure-neutral light mode", kbd: "◐", run: () => { const next = document.documentElement.getAttribute("data-theme") === "light" ? "dark" : "light"; applyTheme(next); } },
      { title: "Open Pricing & Swipe Plans", sub: "Free local app, Pro, Team, or Self-Hosted", kbd: "↗", run: () => { window.location.href = "pricing.html"; } },
      { title: "Open QryBase for AI Agents (MCP & llms.txt)", sub: "Safe read-only MCP server & CLI guide", kbd: "✦", run: () => { window.location.href = "agents.html"; } },
      { title: "Open Documentation", sub: "Install, shortcuts, Kafka import & self-hosting", kbd: "↗", run: () => { window.location.href = "docs.html"; } },
    ];

    let filtered = commands;
    let selected = 0;

    function render() {
      list.innerHTML = "";
      filtered.forEach((cmd, idx) => {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "cmdk-item" + (idx === selected ? " selected" : "");
        const left = document.createElement("div");
        const t = document.createElement("div");
        t.textContent = cmd.title;
        const s = document.createElement("div");
        s.className = "cmdk-item-sub";
        s.textContent = cmd.sub;
        left.appendChild(t);
        left.appendChild(s);
        const cap = document.createElement("span");
        cap.className = "kbd-cap";
        cap.textContent = cmd.kbd;
        btn.appendChild(left);
        btn.appendChild(cap);
        btn.addEventListener("click", () => { close(); cmd.run(); });
        list.appendChild(btn);
      });
    }

    function open() {
      backdrop.classList.add("open");
      input.value = "";
      filtered = commands;
      selected = 0;
      render();
      setTimeout(() => input.focus(), 20);
    }

    function close() {
      backdrop.classList.remove("open");
    }

    document.querySelectorAll("[data-open-cmdk]").forEach((el) => {
      el.addEventListener("click", open);
    });

    backdrop.addEventListener("click", (ev) => {
      if (ev.target === backdrop) close();
    });

    input.addEventListener("input", () => {
      const q = input.value.trim().toLowerCase();
      filtered = q
        ? commands.filter((c) => c.title.toLowerCase().includes(q) || c.sub.toLowerCase().includes(q))
        : commands;
      selected = 0;
      render();
    });

    input.addEventListener("keydown", (ev) => {
      if (ev.key === "ArrowDown") {
        ev.preventDefault();
        selected = Math.min(filtered.length - 1, selected + 1);
        render();
      } else if (ev.key === "ArrowUp") {
        ev.preventDefault();
        selected = Math.max(0, selected - 1);
        render();
      } else if (ev.key === "Enter" && filtered[selected]) {
        ev.preventDefault();
        const chosen = filtered[selected];
        close();
        chosen.run();
      } else if (ev.key === "Escape") {
        close();
      }
    });

    document.addEventListener("keydown", (ev) => {
      if ((ev.metaKey || ev.ctrlKey) && ev.key.toLowerCase() === "k") {
        ev.preventDefault();
        if (backdrop.classList.contains("open")) close();
        else open();
      }
    });
  }

  // ================= Interactive MCP Playground (agents.html) =================
  function initMcpPlayground() {
    const reqEl = document.getElementById("mcp-live-req");
    const resEl = document.getElementById("mcp-live-res");
    const btns = document.querySelectorAll("[data-mcp-tool]");
    if (!reqEl || !resEl || !btns.length) return;

    const examples = {
      list_tables: {
        req: '{\n  "jsonrpc": "2.0",\n  "id": 1,\n  "method": "tools/call",\n  "params": { "name": "list_tables", "arguments": {} }\n}',
        res: '{\n  "ok": true,\n  "safe_mode": "read_only",\n  "tables": [\n    { "name": "users", "rows": 14820 },\n    { "name": "orders", "rows": 92410 },\n    { "name": "invoices", "rows": 41200 }\n  ]\n}',
      },
      describe_table: {
        req: '{\n  "jsonrpc": "2.0",\n  "id": 2,\n  "method": "tools/call",\n  "params": { "name": "describe_table", "arguments": { "table": "orders" } }\n}',
        res: '{\n  "table": "orders",\n  "columns": [\n    { "name": "id", "type": "bigint", "pk": true },\n    { "name": "customer_id", "type": "uuid", "fk": "users.id" },\n    { "name": "total_cents", "type": "integer" },\n    { "name": "status", "type": "text" }\n  ]\n}',
      },
      read_query: {
        req: '{\n  "jsonrpc": "2.0",\n  "id": 3,\n  "method": "tools/call",\n  "params": {\n    "name": "read_query",\n    "arguments": { "sql": "SELECT status, count(*) FROM orders GROUP BY 1;" }\n  }\n}',
        res: '{\n  "ok": true,\n  "elapsed_ms": 1.1,\n  "rows": [\n    { "status": "paid", "count": 88920 },\n    { "status": "pending", "count": 3490 }\n  ]\n}',
      },
      blocked_drop: {
        req: '{\n  "jsonrpc": "2.0",\n  "id": 4,\n  "method": "tools/call",\n  "params": {\n    "name": "read_query",\n    "arguments": { "sql": "DROP TABLE users;" }\n  }\n}',
        res: '{\n  "error": {\n    "code": "QB_SAFE_MODE_BLOCKED",\n    "message": "Destructive DDL rejected by QryBase MCP Safe Mode (read-only enforced)."\n  }\n}',
      },
    };

    function showTool(key) {
      const ex = examples[key] || examples.list_tables;
      reqEl.textContent = ex.req;
      resEl.textContent = ex.res;
      btns.forEach((b) => b.classList.toggle("active", b.dataset.mcpTool === key));
    }

    btns.forEach((b) => b.addEventListener("click", () => showTool(b.dataset.mcpTool)));
    showTool("list_tables");
  }

  // ================= Live Docs Sidebar Filter (docs.html) =================
  function initDocsFilter() {
    const input = document.getElementById("docs-filter-input");
    const links = document.querySelectorAll("#docs-toc-links a");
    if (!input || !links.length) return;

    input.addEventListener("input", () => {
      const q = input.value.trim().toLowerCase();
      links.forEach((a) => {
        const text = (a.textContent || "").toLowerCase();
        a.style.display = !q || text.includes(q) ? "" : "none";
      });
    });
  }

  // ================= Pointer-Tracking Card & Bento Spotlight =================
  function initCardSpotlights() {
    document.querySelectorAll(".card, .pricing-card, .bento-tile").forEach((card) => {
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
      { threshold: 0.06, rootMargin: "0px 0px -24px 0px" }
    );
    items.forEach((el) => io.observe(el));
  }

  renderDemoWorkbench();
  loadReleaseDownloads();
  initSchemaPulseCanvas();
  initEngineCyclePill();
  initSpeedRace();
  initSafeModeSim();
  initAiSim();
  initImportSim();
  initEngineDeck();
  initE2eePipeline();
  initDownloadHub();
  initHomePricing();
  initCommandPalette();
  initMcpPlayground();
  initDocsFilter();
  initCardSpotlights();
  initScrollReveals();
})();
