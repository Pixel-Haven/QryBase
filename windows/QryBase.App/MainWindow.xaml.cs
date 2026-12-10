using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using QryBase.App.Interop;
using System.Text;
using System.Text.Json;

namespace QryBase.App;

public sealed partial class MainWindow : Window
{
    private ulong _sessionHandle;
    private readonly List<string> _allTables = new();
    private string _activeTable = "users";
    private int _nextRowSeq = 1;

    public MainWindow()
    {
        InitializeComponent();
        Closed += OnWindowClosed;

        _sessionHandle = QryBaseCoreInterop.qb_sqlite_open(":memory:");
        if (_sessionHandle != 0)
        {
            ExecuteAndFree(
                "CREATE TABLE users (id TEXT PRIMARY KEY, name TEXT NOT NULL, role TEXT NOT NULL, email TEXT NOT NULL, status TEXT NOT NULL);" +
                "CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id TEXT, status TEXT, total_cents INTEGER);" +
                "INSERT INTO users VALUES ('019ae6e1-d1af', 'Maya Lin', 'owner', 'maya@pixelhaven.dev', 'active');" +
                "INSERT INTO users VALUES ('019ae6e2-8b3c', 'Liam Vance', 'admin', 'liam@pixelhaven.dev', 'active');" +
                "INSERT INTO orders VALUES (1, '019ae6e1-d1af', 'paid', 184200);");
            RefreshSchemaAndSidebar();
            LoadActiveTableData();
        }
        else
        {
            FooterStatus.Text = $"Open failed: {QryBaseCoreInterop.LastError()}";
        }
    }

    private void OnWindowClosed(object sender, WindowEventArgs args)
    {
        if (_sessionHandle != 0)
        {
            QryBaseCoreInterop.qb_session_close(_sessionHandle);
            _sessionHandle = 0;
        }
    }

    private void RefreshSchemaAndSidebar()
    {
        if (_sessionHandle == 0) return;
        var json = QryBaseCoreInterop.IntrospectSchemaJson(_sessionHandle, "main");
        _allTables.Clear();
        using var doc = JsonDocument.Parse(json);
        if (doc.RootElement.TryGetProperty("tables", out var tables))
        {
            foreach (var tbl in tables.EnumerateArray())
            {
                if (tbl.TryGetProperty("name", out var n))
                {
                    _allTables.Add(n.GetString() ?? "");
                }
            }
        }
        ApplySidebarFilter(ItemSearchBox.Text ?? "");
        UpdateInspectorStats(doc.RootElement);
    }

    private void ApplySidebarFilter(string filter)
    {
        TablesList.Items.Clear();
        foreach (var tbl in _allTables)
        {
            if (string.IsNullOrWhiteSpace(filter) || tbl.Contains(filter, StringComparison.OrdinalIgnoreCase))
            {
                TablesList.Items.Add(tbl);
            }
        }
    }

    private void UpdateInspectorStats(JsonElement schemaRoot)
    {
        if (!schemaRoot.TryGetProperty("tables", out var tables)) return;
        foreach (var tbl in tables.EnumerateArray())
        {
            if (tbl.GetProperty("name").GetString() != _activeTable) continue;
            var colCount = tbl.TryGetProperty("columns", out var cols) ? cols.GetArrayLength() : 0;
            var estRows = tbl.TryGetProperty("estimated_rows", out var er) && er.ValueKind == JsonValueKind.Number ? er.GetUInt64() : 0;
            var sb = new StringBuilder();
            sb.AppendLine($"table: {_activeTable}");
            sb.AppendLine($"columns: {colCount}");
            sb.AppendLine($"estimated_rows: {estRows}");
            if (tbl.TryGetProperty("stats", out var st) && st.ValueKind == JsonValueKind.Object)
            {
                sb.AppendLine($"data_size: {st.GetProperty("data_size_bytes").GetUInt64()} B");
                sb.AppendLine($"index_size: {st.GetProperty("index_size_bytes").GetUInt64()} B");
                sb.AppendLine($"total_size: {st.GetProperty("total_size_bytes").GetUInt64()} B");
            }
            InspectorDetails.Text = sb.ToString();
            return;
        }
    }

    private void LoadActiveTableData()
    {
        if (_sessionHandle == 0 || string.IsNullOrWhiteSpace(_activeTable)) return;
        EnvironmentBanner.Text = $"LOCAL | SQLite : QryBase Windows : main : {_activeTable}";
        var browseJson = QryBaseCoreInterop.BuildBrowseSqlJson(
            _sessionHandle, "", _activeTable, "[]", "", "", false, 500, 0);
        using var bDoc = JsonDocument.Parse(browseJson);
        if (bDoc.RootElement.TryGetProperty("sql", out var sqlProp))
        {
            var sql = sqlProp.GetString() ?? "";
            RunAndRenderQuery(sql);
        }
    }

    private void ExecuteAndFree(string sql)
    {
        var raw = QryBaseCoreInterop.ExecuteQueryJson(_sessionHandle, sql, 500);
        using var doc = JsonDocument.Parse(raw);
        if (doc.RootElement.TryGetProperty("result_handle", out var rh) && rh.GetUInt64() != 0)
        {
            QryBaseCoreInterop.qb_cursor_free(rh.GetUInt64());
        }
    }

    private void RunAndRenderQuery(string sql)
    {
        var raw = QryBaseCoreInterop.ExecuteQueryJson(_sessionHandle, sql, 500);
        using var doc = JsonDocument.Parse(raw);
        if (doc.RootElement.TryGetProperty("error", out var err))
        {
            var msg = err.TryGetProperty("message", out var m) ? m.GetString() : "query failed";
            ResultPreview.Text = $"SQL Error: {msg}";
            FooterStatus.Text = "Query failed";
            return;
        }

        var resultHandle = doc.RootElement.GetProperty("result_handle").GetUInt64();
        var rowCount = doc.RootElement.GetProperty("row_count").GetInt32();
        var execMs = doc.RootElement.GetProperty("execution_time_ms").GetUInt64();
        try
        {
            if (rowCount > 0)
            {
                ResultPreview.Text = QryBaseCoreInterop.ExportResult(resultHandle, "markdown", _activeTable, "sqlite");
            }
            else if (doc.RootElement.TryGetProperty("affected_rows", out var aff) && aff.ValueKind == JsonValueKind.Number)
            {
                ResultPreview.Text = $"OK — {aff.GetUInt64()} row(s) affected.";
            }
            else
            {
                ResultPreview.Text = "(0 rows)";
            }
            FooterStatus.Text = $"{rowCount} rows · {execMs} ms · qrybase-core {QryBaseCoreInterop.CoreVersion()}";
        }
        finally
        {
            QryBaseCoreInterop.qb_cursor_free(resultHandle);
        }
    }

    private void UpdateStagedButtons(int pendingCount)
    {
        CommitButton.Content = $"Commit ({pendingCount})";
        CommitButton.IsEnabled = pendingCount > 0;
        DiscardButton.IsEnabled = pendingCount > 0;
    }

    private void OnNewSqlClick(object sender, RoutedEventArgs e)
    {
        SqlEditor.Focus(FocusState.Programmatic);
    }

    private void OnItemSearchChanged(object sender, TextChangedEventArgs e)
    {
        ApplySidebarFilter(ItemSearchBox.Text ?? "");
    }

    private void OnTableSelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (TablesList.SelectedItem is string tbl && !string.IsNullOrEmpty(tbl))
        {
            if (tbl != _activeTable && _sessionHandle != 0)
            {
                QryBaseCoreInterop.qb_session_discard_staged(_sessionHandle);
                UpdateStagedButtons(0);
            }
            _activeTable = tbl;
            LoadActiveTableData();
            var schemaJson = QryBaseCoreInterop.IntrospectSchemaJson(_sessionHandle, "main");
            using var doc = JsonDocument.Parse(schemaJson);
            UpdateInspectorStats(doc.RootElement);
        }
    }

    private void OnBeautifyClick(object sender, RoutedEventArgs e)
    {
        SqlEditor.Text = QryBaseCoreInterop.BeautifySql(SqlEditor.Text, "sqlite");
    }

    private void OnRunQueryClick(object sender, RoutedEventArgs e)
    {
        if (_sessionHandle == 0) return;
        var sql = SqlEditor.Text ?? "";
        var safeJson = QryBaseCoreInterop.EvaluateSafeModeJson(sql, "alert", "sqlite");
        using var sDoc = JsonDocument.Parse(safeJson);
        var safetyClass = sDoc.RootElement.GetProperty("safety_class").GetString() ?? "";
        if (safetyClass == "destructive" || safetyClass == "mutating_without_where")
        {
            var reason = sDoc.RootElement.GetProperty("reason").GetString() ?? "Unsafe statement without WHERE";
            ResultPreview.Text = $"Safe Mode blocked unsafe query: {reason}";
            FooterStatus.Text = "Blocked by Safe Mode";
            return;
        }
        RunAndRenderQuery(sql);
        if (safetyClass != "read_only")
        {
            RefreshSchemaAndSidebar();
        }
    }

    private void OnDataModeClick(object sender, RoutedEventArgs e) => LoadActiveTableData();

    private void OnStructureModeClick(object sender, RoutedEventArgs e)
    {
        if (_sessionHandle == 0) return;
        var json = QryBaseCoreInterop.IntrospectSchemaJson(_sessionHandle, "main");
        using var doc = JsonDocument.Parse(json);
        if (!doc.RootElement.TryGetProperty("tables", out var tables)) return;
        var sb = new StringBuilder();
        foreach (var tbl in tables.EnumerateArray())
        {
            if (tbl.GetProperty("name").GetString() != _activeTable) continue;
            foreach (var col in tbl.GetProperty("columns").EnumerateArray())
            {
                var name = col.GetProperty("name").GetString();
                var dtype = col.GetProperty("data_type").GetString();
                var nullable = col.GetProperty("nullable").GetBoolean() ? "NULL" : "NOT NULL";
                var pk = col.GetProperty("is_primary_key").GetBoolean() ? "PK" : "";
                sb.AppendLine($"{name,-20} {dtype,-14} {nullable,-10} {pk}");
            }
        }
        ResultPreview.Text = sb.ToString();
    }

    private void OnIndexModeClick(object sender, RoutedEventArgs e)
    {
        if (_sessionHandle == 0) return;
        var json = QryBaseCoreInterop.IntrospectSchemaJson(_sessionHandle, "main");
        using var doc = JsonDocument.Parse(json);
        if (!doc.RootElement.TryGetProperty("tables", out var tables)) return;
        var sb = new StringBuilder();
        foreach (var tbl in tables.EnumerateArray())
        {
            if (tbl.GetProperty("name").GetString() != _activeTable) continue;
            if (tbl.TryGetProperty("indexes", out var idxs) && idxs.GetArrayLength() > 0)
            {
                foreach (var idx in idxs.EnumerateArray())
                {
                    var name = idx.GetProperty("name").GetString();
                    var cols = string.Join(", ", idx.GetProperty("columns").EnumerateArray().Select(c => c.GetString()));
                    var uniq = idx.GetProperty("is_unique").GetBoolean() ? "UNIQUE" : "";
                    sb.AppendLine($"{name,-24} ({cols}) {uniq}");
                }
            }
        }
        ResultPreview.Text = sb.Length > 0 ? sb.ToString() : "(no explicit secondary indexes)";
    }

    private void OnStageInsertClick(object sender, RoutedEventArgs e)
    {
        if (_sessionHandle == 0) return;
        var seq = _nextRowSeq++;
        string rowJson;
        if (_activeTable == "users")
        {
            rowJson = $"{{\"id\":\"win-staged-{seq}\",\"name\":\"Win User {seq}\",\"role\":\"member\",\"email\":\"win{seq}@pixelhaven.dev\",\"status\":\"pending\"}}";
        }
        else
        {
            var dict = new Dictionary<string, string?>();
            var schemaJson = QryBaseCoreInterop.IntrospectSchemaJson(_sessionHandle, "main");
            using var sDoc = JsonDocument.Parse(schemaJson);
            if (sDoc.RootElement.TryGetProperty("tables", out var tables))
            {
                foreach (var tbl in tables.EnumerateArray())
                {
                    if (tbl.GetProperty("name").GetString() != _activeTable) continue;
                    foreach (var col in tbl.GetProperty("columns").EnumerateArray())
                    {
                        var colName = col.GetProperty("name").GetString() ?? "";
                        var dtype = (col.GetProperty("data_type").GetString() ?? "").ToUpperInvariant();
                        var nullable = col.GetProperty("nullable").GetBoolean();
                        var isPk = col.GetProperty("is_primary_key").GetBoolean();
                        if (string.IsNullOrEmpty(colName)) continue;
                        if (dtype.Contains("INT"))
                            dict[colName] = $"{100 + seq}";
                        else if (dtype.Contains("REAL") || dtype.Contains("FLOA") || dtype.Contains("DOUB"))
                            dict[colName] = $"{seq}.0";
                        else if (nullable && !isPk)
                            dict[colName] = null;
                        else
                            dict[colName] = $"{colName}-{seq}";
                    }
                    break;
                }
            }
            if (dict.Count == 0) dict["id"] = $"{100 + seq}";
            rowJson = JsonSerializer.Serialize(dict);
        }
        var snapJson = QryBaseCoreInterop.StageInsertJson(_sessionHandle, $"tmp-{seq}", rowJson);
        using var doc = JsonDocument.Parse(snapJson);
        var count = doc.RootElement.GetProperty("pending_count").GetInt32();
        UpdateStagedButtons(count);
        FooterStatus.Text = $"{count} staged change(s) — click Commit to apply";
    }

    private void OnDiscardClick(object sender, RoutedEventArgs e)
    {
        if (_sessionHandle == 0) return;
        QryBaseCoreInterop.qb_session_discard_staged(_sessionHandle);
        UpdateStagedButtons(0);
        FooterStatus.Text = "Discarded all staged changes";
    }

    private void OnCommitClick(object sender, RoutedEventArgs e)
    {
        if (_sessionHandle == 0) return;
        var resJson = QryBaseCoreInterop.CommitStagedJson(_sessionHandle, "", _activeTable);
        using var doc = JsonDocument.Parse(resJson);
        if (doc.RootElement.TryGetProperty("error", out var err))
        {
            FooterStatus.Text = $"Commit failed: {err.GetProperty("message").GetString()}";
            return;
        }
        UpdateStagedButtons(0);
        RefreshSchemaAndSidebar();
        LoadActiveTableData();
    }
}
