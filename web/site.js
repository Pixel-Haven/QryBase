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
    if (mode === "light") {
      document.documentElement.setAttribute("data-theme", "light");
      if (themeBtn) themeBtn.textContent = "Dark Mode";
    } else {
      document.documentElement.removeAttribute("data-theme");
      if (themeBtn) themeBtn.textContent = "Light Mode";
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
    banner.className = `wb-banner ${meta.bannerClass} mono`;
    banner.textContent = `${meta.label} | Pg : TLSv1.3 : ${meta.conn} : billing : ${currentTable}`;
    if (safePill) {
      safePill.className = meta.safeBadgeClass;
      safePill.textContent = meta.safeText;
    }
    if (tabTableBtn) tabTableBtn.textContent = `${currentTable} ×`;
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

  // Wire interactive SQL tab buttons (Beautify & Run Current)
  const demoSqlEditor = document.getElementById("demo-sql-editor");
  const demoBeautifyBtn = document.getElementById("demo-beautify");
  const demoRunBtn = document.getElementById("demo-run-sql");
  const demoSqlStatus = document.getElementById("demo-sql-status");
  const prettyDemoSql = [
    "SELECT",
    "  u.email,",
    "  count(o.id) AS orders,",
    "  sum(o.total_cents) AS revenue",
    "FROM users u",
    "JOIN orders o ON o.customer_id = u.id",
    "WHERE o.status = 'paid'",
    "GROUP BY u.email",
    "ORDER BY revenue DESC;",
  ].join("\n");
  const compactDemoSql =
    "SELECT u.email, count(o.id) AS orders, sum(o.total_cents) AS revenue\n" +
    "FROM users u\n" +
    "JOIN orders o ON o.customer_id = u.id\n" +
    "WHERE o.status = 'paid'\n" +
    "GROUP BY u.email\n" +
    "ORDER BY revenue DESC;";
  let demoSqlPretty = false;
  let demoRunCount = 1;

  if (demoBeautifyBtn && demoSqlEditor) {
    demoBeautifyBtn.addEventListener("click", () => {
      demoSqlPretty = !demoSqlPretty;
      demoSqlEditor.textContent = demoSqlPretty ? prettyDemoSql : compactDemoSql;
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

  renderDemoWorkbench();
})();
