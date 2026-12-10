(() => {
  const originEl = document.getElementById("api-origin");
  const tokenEl = document.getElementById("share-token");
  const pwEl = document.getElementById("share-password");
  const statusEl = document.getElementById("status-line");
  const viewEl = document.getElementById("snapshot-view");
  const titleEl = document.getElementById("share-title");
  const sqlEl = document.getElementById("share-sql");
  const tableEl = document.getElementById("result-table");
  const deepLinkEl = document.getElementById("deep-link-btn");
  const downloadBtn = document.getElementById("download-csv-btn");
  const reportBtn = document.getElementById("report-btn");

  let lastSnapshot = null;

  // Support /s/<token> or ?token=<token>&origin=<origin>
  const params = new URLSearchParams(window.location.search);
  const pathMatch = window.location.pathname.match(/\/s\/([0-9A-Za-z]{43})/);
  const initialToken = pathMatch ? pathMatch[1] : (params.get("token") || "");
  if (params.get("origin")) originEl.value = params.get("origin");
  if (initialToken) tokenEl.value = initialToken;

  async function loadSnapshot() {
    const origin = originEl.value.trim().replace(/\/+$/, "");
    const token = tokenEl.value.trim();
    if (!token) {
      statusEl.textContent = "Please provide a 43-character share token.";
      return;
    }
    deepLinkEl.href = `qrybase://share?token=${encodeURIComponent(token)}`;
    statusEl.textContent = "Fetching snapshot...";

    const headers = {};
    if (pwEl.value) headers["X-Share-Password"] = pwEl.value;

    try {
      const resp = await fetch(`${origin}/v2/shared/${encodeURIComponent(token)}`, { headers });
      const data = await resp.json();
      if (!resp.ok) {
        viewEl.style.display = "none";
        statusEl.textContent = `${resp.status} ${data.code || "error"}: ${data.detail || resp.statusText}`;
        return;
      }
      lastSnapshot = data;
      renderSnapshot(data);
      statusEl.textContent = `Loaded ${data.snapshot.rows.length} rows (${data.snapshot.columns.length} columns).`;
    } catch (err) {
      statusEl.textContent = `Network error: ${err.message}`;
    }
  }

  function renderSnapshot(data) {
    viewEl.style.display = "block";
    titleEl.textContent = data.title;
    sqlEl.textContent = data.sql_text;
    downloadBtn.style.display = data.allow_download ? "inline-flex" : "none";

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
      th.textContent = col.masked ? `${col.name} [masked]` : col.name;
      htr.appendChild(th);
    }
    thead.appendChild(htr);

    data.snapshot.rows.forEach((row, idx) => {
      const tr = document.createElement("tr");
      const numTd = document.createElement("td");
      numTd.className = "null";
      numTd.textContent = String(idx + 1);
      tr.appendChild(numTd);
      for (const cell of row) {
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
    if (!lastSnapshot) return;
    const esc = (v) => {
      const s = v === null || v === undefined ? "" : String(v);
      return /[",\n\r]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
    };
    const lines = [lastSnapshot.snapshot.columns.map((c) => esc(c.name)).join(",")];
    for (const r of lastSnapshot.snapshot.rows) {
      lines.push(r.map(esc).join(","));
    }
    const blob = new Blob([lines.join("\n") + "\n"], { type: "text/csv;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "qrybase-share.csv";
    a.click();
    URL.revokeObjectURL(url);
  });

  reportBtn.addEventListener("click", async () => {
    const origin = originEl.value.trim().replace(/\/+$/, "");
    const token = tokenEl.value.trim();
    if (!token) return;
    const resp = await fetch(`${origin}/v2/shared/${encodeURIComponent(token)}/report`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ reason: "leaked_secret", details: "Reported via QryBase Share Viewer" }),
    });
    statusEl.textContent = resp.ok ? "Report submitted for review." : `Report failed (${resp.status}).`;
  });

  document.getElementById("load-btn").addEventListener("click", loadSnapshot);
  if (initialToken) loadSnapshot();
})();
