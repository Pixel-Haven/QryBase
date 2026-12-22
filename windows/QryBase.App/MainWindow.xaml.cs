using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using QryBase.App.Interop;
using System.Buffers;
using System.Net.Http;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using Windows.Security.Credentials;
using Windows.Security.Credentials.UI;

namespace QryBase.App;

public sealed partial class MainWindow : Window
{
    private sealed record SidebarItem(string Name, bool IsView)
    {
        public string DisplayLabel => IsView ? $"◇ {Name} (view)" : $"▸ {Name}";
    }

    private static readonly HashSet<string> IntegerTypeTokens = new(StringComparer.OrdinalIgnoreCase)
    {
        "INT", "INTEGER", "BIGINT", "SMALLINT", "TINYINT", "MEDIUMINT",
        "INT2", "INT4", "INT8", "SERIAL", "BIGSERIAL", "SMALLSERIAL"
    };

    private static readonly HashSet<string> FloatTypeTokens = new(StringComparer.OrdinalIgnoreCase)
    {
        "REAL", "FLOAT", "FLOAT4", "FLOAT8", "DOUBLE", "NUMERIC", "DECIMAL"
    };

    private readonly SemaphoreSlim _ffiGate = new(1, 1);
    private readonly SemaphoreSlim _dialogGate = new(1, 1);
    private readonly Queue<Uri> _pendingProtocolUris = new();
    private volatile bool _closed;
    private ulong _sessionHandle;
    private readonly List<SidebarItem> _allItems = new();
    private readonly List<SidebarItem> _visibleItems = new();
    private string _activeTable = "users";
    private bool _activeIsView;
    private int _pendingCount;
    private long _ledgerRevision;
    private int _nextRowSeq = 1;
    private bool _rebuildingSidebar;
    private bool _checkingUpdates;
    private string _syncOrigin = "https://api.qrybase.dev";
    private string _syncBearerToken = "";
    private string _cachedAccountEmail = "";
    private string _cachedVaultSummary = "";
    private string _activeVaultScope = "all";
    private string _activeVaultLabel = "Personal Vault";
    private readonly List<CloudOrgEntry> _cloudOrgs = new();
    private readonly List<CloudTeamEntry> _cloudTeams = new();
    private const string VaultResourceName = "dev.qrybase.cloudsync";
    private static readonly HttpClient UpdateHttp = new() { Timeout = TimeSpan.FromSeconds(8) };
    private const string ActiveSafeMode = "alert";

    private sealed record CloudOrgEntry(string Id, string Name, string Role, string SyncScope);
    private sealed record CloudTeamEntry(string Id, string Name, string SyncScope);
    private sealed record CloudUiCache(string Origin, string Email, string Summary, List<CloudOrgEntry>? Orgs = null, List<CloudTeamEntry>? Teams = null);

    public MainWindow()
    {
        LoadPersistedCloudSession();
        InitializeComponent();
        RefreshSidebarAccountFooter();
        if (!string.IsNullOrEmpty(_cachedAccountEmail))
        {
            FooterStatus.Text = $"Signed in as {_cachedAccountEmail}";
        }
        UpdateSqlLineGutter();
        Closed += OnWindowClosed;
        RootGrid.Loaded += OnRootGridLoaded;
        _ = InitializeSessionAsync();
        if (!string.IsNullOrWhiteSpace(_syncBearerToken))
        {
            _ = RefreshCloudWorkspaceBackgroundAsync();
        }
        if (Environment.GetEnvironmentVariable("QRYBASE_DISABLE_UPDATE_CHECK") != "1")
        {
            _ = CheckForUpdatesAsync();
        }
    }

    private static string CloudCachePath()
    {
        var dir = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "QryBase");
        Directory.CreateDirectory(dir);
        return Path.Combine(dir, "cloud_ui_cache.json");
    }

    private static string? LoadSecretVault(string ns, string account)
    {
        try
        {
            var raw = QryBaseCoreInterop.SecretGetJson("", ns, account);
            if (!TryParseJson(raw, out var doc) || doc is null) return null;
            using (doc)
            {
                if (doc.RootElement.TryGetProperty("found", out var f) && f.ValueKind == JsonValueKind.True
                    && doc.RootElement.TryGetProperty("value", out var v) && v.ValueKind == JsonValueKind.String)
                {
                    return v.GetString();
                }
            }
        }
        catch { }
        return null;
    }

    private static bool SaveSecretVault(string ns, string account, string value)
    {
        try
        {
            var raw = QryBaseCoreInterop.SecretSetJson("", ns, account, value);
            if (!TryParseJson(raw, out var doc) || doc is null) return false;
            using (doc)
            {
                return doc.RootElement.TryGetProperty("ok", out var ok) && ok.ValueKind == JsonValueKind.True;
            }
        }
        catch
        {
            return false;
        }
    }

    private static void DeleteSecretVault(string ns, string account)
    {
        try
        {
            _ = QryBaseCoreInterop.SecretDeleteJson("", ns, account);
        }
        catch { }
    }

    /// <summary>
    /// Eagerly migrates any legacy Windows Credential Manager (`PasswordVault`) entries for QryBase
    /// into QryBase's self-contained AES-256-GCM `secrets.qbvault` and purges them from `PasswordVault`.
    /// </summary>
    private static void MigrateAllLegacyWindowsVaultSecrets()
    {
        try
        {
            var legacyResources = new (string Resource, string Namespace, Func<string, string> MapAccount)[]
            {
                ("dev.qrybase.cloudsync", "cloudsync", acct => acct.Contains(':') ? acct : $"bearer:{acct}"),
                ("dev.qrybase.connections", "connections", acct => acct),
                ("dev.qrybase.ai", "ai", acct => acct),
            };
            var vault = new PasswordVault();
            foreach (var (resource, ns, mapAccount) in legacyResources)
            {
                IReadOnlyList<PasswordCredential> creds;
                try
                {
                    creds = vault.FindAllByResource(resource);
                }
                catch
                {
                    continue;
                }
                foreach (var cred in creds)
                {
                    try
                    {
                        cred.RetrievePassword();
                        var secret = cred.Password ?? "";
                        var mappedAcct = mapAccount(cred.UserName ?? "");
                        if (string.IsNullOrWhiteSpace(mappedAcct)) continue;
                        if (string.IsNullOrEmpty(secret))
                        {
                            try { vault.Remove(cred); } catch { }
                            continue;
                        }
                        if (SaveSecretVault(ns, mappedAcct, secret)
                            && string.Equals(LoadSecretVault(ns, mappedAcct), secret, StringComparison.Ordinal))
                        {
                            try { vault.Remove(cred); } catch { }
                        }
                    }
                    catch { }
                }
            }
        }
        catch
        {
            // PasswordVault unavailable (e.g. headless CI) — self-contained secrets.qbvault needs no OS store.
        }
    }

    private void LoadPersistedCloudSession()
    {
        MigrateAllLegacyWindowsVaultSecrets();
        try
        {
            var path = CloudCachePath();
            if (File.Exists(path))
            {
                var cache = JsonSerializer.Deserialize<CloudUiCache>(File.ReadAllText(path));
                if (cache is not null)
                {
                    if (!string.IsNullOrWhiteSpace(cache.Origin)) _syncOrigin = cache.Origin.Trim();
                    _cachedAccountEmail = cache.Email ?? "";
                    _cachedVaultSummary = cache.Summary ?? "";
                    if (cache.Orgs is not null)
                    {
                        _cloudOrgs.Clear();
                        _cloudOrgs.AddRange(cache.Orgs);
                    }
                    if (cache.Teams is not null)
                    {
                        _cloudTeams.Clear();
                        _cloudTeams.AddRange(cache.Teams);
                    }
                }
            }
            _syncBearerToken = LoadSecretVault("cloudsync", $"bearer:{_syncOrigin}") ?? "";
        }
        catch
        {
            // No persisted credential yet
        }
    }

    private void SavePersistedCloudSession(string origin, string token, string email, string summary)
    {
        _syncOrigin = origin;
        _syncBearerToken = token;
        _cachedAccountEmail = email;
        _cachedVaultSummary = summary;
        RefreshSidebarAccountFooter();
        try
        {
            var cache = new CloudUiCache(origin, email, summary, _cloudOrgs.ToList(), _cloudTeams.ToList());
            File.WriteAllText(CloudCachePath(), JsonSerializer.Serialize(cache));
            if (!string.IsNullOrEmpty(token))
            {
                _ = SaveSecretVault("cloudsync", $"bearer:{origin}", token);
            }
        }
        catch { }
    }

    private void ClearPersistedCloudSession()
    {
        DeleteSecretVault("cloudsync", $"bearer:{_syncOrigin}");
        try
        {
            var vault = new PasswordVault();
            try { vault.Remove(vault.Retrieve(VaultResourceName, _syncOrigin)); } catch { }
        }
        catch { }
        try
        {
            var path = CloudCachePath();
            if (File.Exists(path)) File.Delete(path);
        }
        catch { }
        _syncBearerToken = "";
        _cachedAccountEmail = "";
        _cachedVaultSummary = "";
        _cloudOrgs.Clear();
        _cloudTeams.Clear();
        _activeVaultScope = "all";
        _activeVaultLabel = "Personal Vault";
        RefreshSidebarAccountFooter();
    }

    private void ParseAndStoreOrgsTeams(JsonElement root)
    {
        _cloudOrgs.Clear();
        if (root.TryGetProperty("organizations", out var orgsEl) && orgsEl.ValueKind == JsonValueKind.Array)
        {
            foreach (var o in orgsEl.EnumerateArray())
            {
                var oid = o.TryGetProperty("organization_id", out var idEl) ? idEl.GetString() : null;
                var oname = o.TryGetProperty("name", out var nEl) ? nEl.GetString() : null;
                if (string.IsNullOrWhiteSpace(oid) || string.IsNullOrWhiteSpace(oname)) continue;
                var role = o.TryGetProperty("role", out var rEl) ? rEl.GetString() ?? "member" : "member";
                var scope = o.TryGetProperty("sync_scope", out var sEl) ? sEl.GetString() ?? $"org:{oid}" : $"org:{oid}";
                _cloudOrgs.Add(new CloudOrgEntry(oid, oname, role, scope));
            }
        }
        _cloudTeams.Clear();
        if (root.TryGetProperty("teams", out var teamsEl) && teamsEl.ValueKind == JsonValueKind.Array)
        {
            foreach (var t in teamsEl.EnumerateArray())
            {
                var tid = t.TryGetProperty("team_id", out var idEl) ? idEl.GetString() : null;
                var tname = t.TryGetProperty("name", out var nEl) ? nEl.GetString() : null;
                if (string.IsNullOrWhiteSpace(tid) || string.IsNullOrWhiteSpace(tname)) continue;
                _cloudTeams.Add(new CloudTeamEntry(tid, tname, $"team:{tid}"));
            }
        }
    }

    private async Task RefreshCloudWorkspaceBackgroundAsync()
    {
        if (string.IsNullOrWhiteSpace(_syncBearerToken)) return;
        var origin = _syncOrigin;
        var token = _syncBearerToken;
        try
        {
            var raw = await Task.Run(() => QryBaseCoreInterop.SyncFetchWorkspaceJson(origin, token, ""));
            if (!TryParseJson(raw, out var doc) || doc is null) return;
            using (doc)
            {
                if (TryExtractError(doc.RootElement) is not null) return;
                ParseAndStoreOrgsTeams(doc.RootElement);
                var email = doc.RootElement.TryGetProperty("me", out var me) && me.TryGetProperty("email", out var em)
                    ? (em.GetString() ?? _cachedAccountEmail)
                    : _cachedAccountEmail;
                var scopeCount = doc.RootElement.TryGetProperty("sync", out var syncEl)
                    && syncEl.ValueKind == JsonValueKind.Object
                    && syncEl.TryGetProperty("scopes", out var scEl)
                    && scEl.ValueKind == JsonValueKind.Array
                    ? scEl.GetArrayLength() : 0;
                var invCount = doc.RootElement.TryGetProperty("invitations", out var invs) && invs.ValueKind == JsonValueKind.Array
                    ? invs.GetArrayLength() : 0;
                var summaryText = $"Signed in as {email}\nScopes: {scopeCount} (Personal + Org + Team)\nOrganizations: {_cloudOrgs.Count} · Teams: {_cloudTeams.Count} · Pending Invites: {invCount}";
                SavePersistedCloudSession(origin, token, email, summaryText);
                if (!_closed && FooterStatus is not null)
                {
                    FooterStatus.Text = $"Signed in as {email} ({_cloudOrgs.Count} org, {_cloudTeams.Count} team)";
                }
            }
        }
        catch { }
    }

    private void OnSidebarVaultClick(object sender, RoutedEventArgs e)
    {
        var menu = new MenuFlyout();
        var items = new List<(string Scope, string Label)>
        {
            ("all", "All Vaults"),
            ("personal", "Personal Vault")
        };
        foreach (var org in _cloudOrgs)
        {
            items.Add((org.SyncScope, $"{org.Name} ({org.Role})"));
        }
        foreach (var team in _cloudTeams)
        {
            items.Add((team.SyncScope, $"Team: {team.Name}"));
        }
        foreach (var (scope, label) in items)
        {
            var mi = new MenuFlyoutItem
            {
                Text = string.Equals(_activeVaultScope, scope, StringComparison.Ordinal) ? $"✓ {label}" : label
            };
            mi.Click += (_, _) =>
            {
                _activeVaultScope = scope;
                _activeVaultLabel = label;
                RefreshSidebarAccountFooter();
            };
            menu.Items.Add(mi);
        }
        menu.Items.Add(new MenuFlyoutSeparator());
        if (!string.IsNullOrWhiteSpace(_syncBearerToken))
        {
            var refreshItem = new MenuFlyoutItem { Text = "Refresh Orgs & Teams" };
            refreshItem.Click += async (_, _) => await RefreshCloudWorkspaceBackgroundAsync();
            menu.Items.Add(refreshItem);
        }
        var manageItem = new MenuFlyoutItem { Text = string.IsNullOrWhiteSpace(_syncBearerToken) ? "Sign In for Org & Team Vaults…" : "Manage Orgs & Teams…" };
        manageItem.Click += OnOpenVaultsClick;
        menu.Items.Add(manageItem);
        menu.ShowAt(SidebarVaultButton);
    }

    private void RefreshSidebarAccountFooter()
    {
        if (SidebarUserTitle is null) return;
        var signedIn = !string.IsNullOrWhiteSpace(_cachedAccountEmail) || !string.IsNullOrWhiteSpace(_syncBearerToken);
        if (signedIn)
        {
            var email = string.IsNullOrWhiteSpace(_cachedAccountEmail) ? "Cloud Account" : _cachedAccountEmail.Trim();
            SidebarUserTitle.Text = email;
            var host = Uri.TryCreate(_syncOrigin, UriKind.Absolute, out var uri) ? uri.Host : _syncOrigin;
            SidebarUserSubtitle.Text = $"{_cloudOrgs.Count} org · {_cloudTeams.Count} team · {host}";
            SidebarUserAvatar.Text = email.Length >= 2 ? email[..2].ToUpperInvariant() : "QB";
            SidebarVaultLabel.Text = _activeVaultLabel;
            SidebarAuthActions.Visibility = Visibility.Collapsed;
        }
        else
        {
            SidebarUserTitle.Text = "Not signed in";
            SidebarUserSubtitle.Text = "E2EE Cloud Sync · Sign in";
            SidebarUserAvatar.Text = "QB";
            SidebarVaultLabel.Text = "Personal Vault";
            SidebarAuthActions.Visibility = Visibility.Visible;
        }
    }

    private async void OnSidebarSignUpClick(object sender, RoutedEventArgs e)
    {
        try
        {
            var portalOrigin = _syncOrigin.Contains("api.qrybase.dev", StringComparison.OrdinalIgnoreCase)
                ? "https://account.qrybase.dev"
                : _syncOrigin.TrimEnd('/');
            if (Uri.TryCreate(portalOrigin, UriKind.Absolute, out var uri))
            {
                await Windows.System.Launcher.LaunchUriAsync(uri);
                return;
            }
        }
        catch { }
        OnOpenVaultsClick(sender, e);
    }

    private async void OnRootGridLoaded(object sender, RoutedEventArgs e)
    {
        try
        {
            while (_pendingProtocolUris.Count > 0 && !_closed)
            {
                await PresentProtocolUriAsync(_pendingProtocolUris.Dequeue());
            }
        }
        catch (Exception ex)
        {
            if (!_closed) FooterStatus.Text = $"Deep link error: {ex.Message}";
        }
    }

    public async void HandleProtocolUri(Uri uri)
    {
        try
        {
            var scheme = uri.Scheme.ToLowerInvariant();
            if (scheme != "qrybase" && scheme != "dev.qrybase") return;
            if (RootGrid.XamlRoot is null)
            {
                _pendingProtocolUris.Enqueue(uri);
                return;
            }
            await PresentProtocolUriAsync(uri);
        }
        catch (Exception ex)
        {
            if (!_closed) FooterStatus.Text = $"Deep link error: {ex.Message}";
        }
    }

    private async Task PresentProtocolUriAsync(Uri uri)
    {
        FooterStatus.Text = $"Received deep link: {uri.AbsoluteUri}";
        await ShowNoticeDialogAsync(
            "QryBase Deep Link",
            $"Received link (never auto-executes SQL):\n\n{uri.AbsoluteUri}");
    }

    private async Task InitializeSessionAsync()
    {
        try
        {
            await _ffiGate.WaitAsync();
            try
            {
                if (_closed) return;
                // Capture thread-local LastError() on the same worker thread that called qb_sqlite_open.
                var (handle, openErr) = await Task.Run(() =>
                {
                    var h = QryBaseCoreInterop.qb_sqlite_open(":memory:");
                    return (h, h == 0 ? QryBaseCoreInterop.LastError() : "");
                });
                if (handle == 0)
                {
                    DispatcherQueue.TryEnqueue(() =>
                    {
                        if (!_closed) FooterStatus.Text = $"Open failed: {openErr}";
                    });
                    return;
                }
                if (_closed)
                {
                    QryBaseCoreInterop.qb_session_close(handle);
                    return;
                }
                _sessionHandle = handle;
                await Task.Run(() =>
                {
                    ExecuteAndFree(
                        handle,
                        "CREATE TABLE users (id TEXT PRIMARY KEY, name TEXT NOT NULL, role TEXT NOT NULL, email TEXT NOT NULL, status TEXT NOT NULL);" +
                        "CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id TEXT, status TEXT, total_cents INTEGER);" +
                        "CREATE VIEW active_users AS SELECT id, name, role, email FROM users WHERE status = 'active';" +
                        "INSERT INTO users VALUES ('019ae6e1-d1af', 'Maya Lin', 'owner', 'maya@pixelhaven.dev', 'active');" +
                        "INSERT INTO users VALUES ('019ae6e2-8b3c', 'Liam Vance', 'admin', 'liam@pixelhaven.dev', 'active');" +
                        "INSERT INTO orders VALUES (1, '019ae6e1-d1af', 'paid', 184200);");
                });
            }
            finally
            {
                _ffiGate.Release();
            }
            if (_closed) return;
            await RefreshSchemaAndSidebarAsync();
            await LoadActiveTableDataAsync();
        }
        catch (Exception ex)
        {
            if (!_closed) FooterStatus.Text = $"Initialization failed: {ex.Message}";
        }
    }

    private void OnWindowClosed(object sender, WindowEventArgs args)
    {
        // Never block the UI thread on _ffiGate or dispose _ffiGate while async tasks may still release it.
        _closed = true;
        _ = Task.Run(async () =>
        {
            await _ffiGate.WaitAsync().ConfigureAwait(false);
            try
            {
                var h = _sessionHandle;
                _sessionHandle = 0;
                if (h != 0)
                {
                    QryBaseCoreInterop.qb_session_close(h);
                }
            }
            finally
            {
                _ffiGate.Release();
            }
        });
    }

    // Native AOT-safe JSON serialization using Utf8JsonWriter (zero reflection!)
    private static string SerializeRowJson(Dictionary<string, string?> values)
    {
        var buffer = new ArrayBufferWriter<byte>();
        using (var writer = new Utf8JsonWriter(buffer))
        {
            writer.WriteStartObject();
            foreach (var (key, val) in values)
            {
                if (val is null)
                    writer.WriteNull(key);
                else
                    writer.WriteString(key, val);
            }
            writer.WriteEndObject();
        }
        return Encoding.UTF8.GetString(buffer.WrittenSpan);
    }

    private static bool MatchesTypeToken(string dataType, HashSet<string> tokens)
    {
        var sb = new StringBuilder();
        foreach (var ch in dataType)
        {
            if (char.IsLetterOrDigit(ch))
            {
                sb.Append(ch);
            }
            else if (sb.Length > 0)
            {
                if (tokens.Contains(sb.ToString())) return true;
                sb.Clear();
            }
        }
        return sb.Length > 0 && tokens.Contains(sb.ToString());
    }

    private static bool TryParseJson(string raw, out JsonDocument? doc)
    {
        doc = null;
        if (string.IsNullOrWhiteSpace(raw)) return false;
        try
        {
            doc = JsonDocument.Parse(raw);
            return true;
        }
        catch (JsonException)
        {
            return false;
        }
    }

    private static string TryGetString(JsonElement el, string prop, string fallback = "") =>
        el.ValueKind == JsonValueKind.Object && el.TryGetProperty(prop, out var p) && p.ValueKind == JsonValueKind.String
            ? p.GetString() ?? fallback
            : fallback;

    private static ulong TryGetUInt64(JsonElement el, string prop, ulong fallback = 0) =>
        el.ValueKind == JsonValueKind.Object && el.TryGetProperty(prop, out var p) &&
        p.ValueKind == JsonValueKind.Number && p.TryGetUInt64(out var v)
            ? v
            : fallback;

    private static int TryGetInt32(JsonElement el, string prop, int fallback = 0) =>
        el.ValueKind == JsonValueKind.Object && el.TryGetProperty(prop, out var p) &&
        p.ValueKind == JsonValueKind.Number && p.TryGetInt32(out var v)
            ? v
            : fallback;

    private static bool TryGetBool(JsonElement el, string prop, bool fallback = false) =>
        el.ValueKind == JsonValueKind.Object && el.TryGetProperty(prop, out var p) &&
        (p.ValueKind == JsonValueKind.True || p.ValueKind == JsonValueKind.False)
            ? p.GetBoolean()
            : fallback;

    private static string? TryExtractError(JsonElement root)
    {
        if (root.ValueKind != JsonValueKind.Object || !root.TryGetProperty("error", out var err))
            return null;
        return TryGetString(err, "message", "unknown error");
    }

    private async Task<bool> VerifyWindowsHelloAsync(string prompt)
    {
        try
        {
            var avail = await UserConsentVerifier.CheckAvailabilityAsync();
            if (avail != UserConsentVerifierAvailability.Available)
            {
                return false;
            }
            var hwnd = WinRT.Interop.WindowNative.GetWindowHandle(this);
            if (hwnd == IntPtr.Zero)
            {
                return false;
            }
            var res = await UserConsentVerifierInterop.RequestVerificationForWindowAsync(hwnd, prompt);
            return res == UserConsentVerificationResult.Verified;
        }
        catch
        {
            return false;
        }
    }

    private async Task<bool> ShowConfirmDialogAsync(string title, string body, string primaryText)
    {
        await _dialogGate.WaitAsync();
        try
        {
            if (_closed || RootGrid.XamlRoot is null) return false;
            var dialog = new ContentDialog
            {
                Title = title,
                Content = new ScrollViewer
                {
                    MaxHeight = 320,
                    Content = new TextBlock
                    {
                        Text = body,
                        TextWrapping = TextWrapping.Wrap,
                        FontFamily = new Microsoft.UI.Xaml.Media.FontFamily("Cascadia Mono, Consolas"),
                        FontSize = 12,
                    }
                },
                PrimaryButtonText = primaryText,
                CloseButtonText = "Cancel",
                DefaultButton = ContentDialogButton.Close,
                XamlRoot = RootGrid.XamlRoot
            };
            var result = await dialog.ShowAsync();
            return result == ContentDialogResult.Primary;
        }
        finally
        {
            _dialogGate.Release();
        }
    }

    private async Task ShowNoticeDialogAsync(string title, string body)
    {
        await _dialogGate.WaitAsync();
        try
        {
            if (_closed || RootGrid.XamlRoot is null) return;
            var dialog = new ContentDialog
            {
                Title = title,
                Content = new TextBlock { Text = body, TextWrapping = TextWrapping.Wrap },
                CloseButtonText = "Dismiss",
                XamlRoot = RootGrid.XamlRoot
            };
            await dialog.ShowAsync();
        }
        finally
        {
            _dialogGate.Release();
        }
    }

    private async Task RefreshSchemaAndSidebarAsync()
    {
        string json;
        await _ffiGate.WaitAsync();
        try
        {
            var handle = _sessionHandle;
            if (_closed || handle == 0) return;
            json = await Task.Run(() => QryBaseCoreInterop.IntrospectSchemaJson(handle, "main"));
        }
        finally
        {
            _ffiGate.Release();
        }
        if (_closed) return;

        _allItems.Clear();
        if (!TryParseJson(json, out var doc) || doc is null)
        {
            FooterStatus.Text = "Schema error: empty or invalid JSON from qrybase-core";
            return;
        }
        using (doc)
        {
            if (TryExtractError(doc.RootElement) is string errMsg)
            {
                FooterStatus.Text = $"Schema error: {errMsg}";
                return;
            }
            if (doc.RootElement.TryGetProperty("tables", out var tables) && tables.ValueKind == JsonValueKind.Array)
            {
                foreach (var tbl in tables.EnumerateArray())
                {
                    var name = TryGetString(tbl, "name");
                    if (!string.IsNullOrEmpty(name))
                        _allItems.Add(new SidebarItem(name, false));
                }
            }
            if (doc.RootElement.TryGetProperty("views", out var views) && views.ValueKind == JsonValueKind.Array)
            {
                foreach (var v in views.EnumerateArray())
                {
                    var name = TryGetString(v, "name");
                    if (!string.IsNullOrEmpty(name))
                        _allItems.Add(new SidebarItem(name, true));
                }
            }

            string? droppedTable = null;
            if (!string.IsNullOrEmpty(_activeTable))
            {
                var current = _allItems.FirstOrDefault(i => i.Name == _activeTable);
                if (current is null)
                {
                    droppedTable = _activeTable;
                    var first = _allItems.FirstOrDefault();
                    _activeTable = first?.Name ?? "";
                    _activeIsView = first?.IsView ?? false;
                }
                else if (current.IsView != _activeIsView)
                {
                    _activeIsView = current.IsView;
                    if (current.IsView)
                    {
                        droppedTable = _activeTable;
                    }
                }
            }

            if (droppedTable is not null)
            {
                await _ffiGate.WaitAsync();
                try
                {
                    var handle = _sessionHandle;
                    if (!_closed && handle != 0)
                    {
                        await Task.Run(() => QryBaseCoreInterop.DiscardStagedTable(handle, "", droppedTable));
                    }
                }
                finally
                {
                    _ffiGate.Release();
                }
                _ledgerRevision++;
            }

            // Sync staged badge count for the current active table from Rust ledger.
            var activeTblForSnap = _activeTable;
            int syncedPending = 0;
            if (!string.IsNullOrEmpty(activeTblForSnap) && !_activeIsView)
            {
                string snapJson = "";
                await _ffiGate.WaitAsync();
                try
                {
                    var handle = _sessionHandle;
                    if (!_closed && handle != 0)
                    {
                        snapJson = await Task.Run(() => QryBaseCoreInterop.StagedSnapshotTableJson(handle, "", activeTblForSnap));
                    }
                }
                finally
                {
                    _ffiGate.Release();
                }
                if (TryParseJson(snapJson, out var snapDoc) && snapDoc is not null)
                {
                    using (snapDoc)
                    {
                        syncedPending = TryGetInt32(snapDoc.RootElement, "pending_count");
                    }
                }
            }
            if (_closed) return;

            UpdateStagedButtons(syncedPending);
            EnvironmentBanner.Text = string.IsNullOrWhiteSpace(_activeTable)
                ? "LOCAL  |  SQLite : QryBase Windows : main : (none)"
                : $"LOCAL  |  SQLite : QryBase Windows : main : {_activeTable}";
            TableTabLabel.Text = string.IsNullOrWhiteSpace(_activeTable) ? "table" : _activeTable;
            InspectorTableVal.Text = string.IsNullOrWhiteSpace(_activeTable) ? "(none)" : _activeTable;
            var tableCount = _allItems.Count(i => !i.IsView);
            SidebarTableCount.Text = $"{tableCount} tables";
            AddRowButton.IsEnabled = !_activeIsView && !string.IsNullOrEmpty(_activeTable);
            ApplySidebarFilter(ItemSearchBox.Text ?? "");
            UpdateInspectorStats(doc.RootElement);
        }
    }

    private void ApplySidebarFilter(string filter)
    {
        _rebuildingSidebar = true;
        try
        {
            TablesList.Items.Clear();
            _visibleItems.Clear();
            int activeIdx = -1;
            foreach (var item in _allItems)
            {
                if (string.IsNullOrWhiteSpace(filter) || item.Name.Contains(filter, StringComparison.OrdinalIgnoreCase))
                {
                    if (item.Name == _activeTable) activeIdx = _visibleItems.Count;
                    _visibleItems.Add(item);
                    // Plain string items avoid WinRT IStringable reflection under Native AOT.
                    TablesList.Items.Add(item.DisplayLabel);
                }
            }
            TablesList.SelectedIndex = activeIdx;
        }
        finally
        {
            _rebuildingSidebar = false;
        }
    }

    private void UpdateInspectorStats(JsonElement schemaRoot)
    {
        if (schemaRoot.TryGetProperty("tables", out var tables) && tables.ValueKind == JsonValueKind.Array)
        {
            foreach (var tbl in tables.EnumerateArray())
            {
                if (TryGetString(tbl, "name") != _activeTable) continue;
                var colCount = tbl.TryGetProperty("columns", out var cols) && cols.ValueKind == JsonValueKind.Array
                    ? cols.GetArrayLength()
                    : 0;
                var estRows = TryGetUInt64(tbl, "estimated_rows");
                var sb = new StringBuilder();
                sb.AppendLine($"table: {_activeTable}");
                sb.AppendLine($"columns: {colCount}");
                sb.AppendLine($"estimated_rows: {estRows}");
                if (tbl.TryGetProperty("stats", out var st) && st.ValueKind == JsonValueKind.Object)
                {
                    sb.AppendLine($"data_size: {TryGetUInt64(st, "data_size_bytes")} B");
                    sb.AppendLine($"index_size: {TryGetUInt64(st, "index_size_bytes")} B");
                    sb.AppendLine($"total_size: {TryGetUInt64(st, "total_size_bytes")} B");
                }
                InspectorDetails.Text = sb.ToString();
                return;
            }
        }
        if (schemaRoot.TryGetProperty("views", out var views) && views.ValueKind == JsonValueKind.Array)
        {
            foreach (var v in views.EnumerateArray())
            {
                if (TryGetString(v, "name") != _activeTable) continue;
                var def = TryGetString(v, "definition", "(read-only view)");
                InspectorDetails.Text = $"view: {_activeTable}\n\n{def}";
                return;
            }
        }
        InspectorDetails.Text = "No object selected";
    }

    private async Task LoadActiveTableDataAsync(string? statusOverride = null)
    {
        if (string.IsNullOrWhiteSpace(_activeTable))
        {
            EnvironmentBanner.Text = "LOCAL  |  SQLite : QryBase Windows : main : (none)";
            TableTabLabel.Text = "table";
            InspectorTableVal.Text = "(none)";
            ResultPreview.Text = "(no table or view selected)";
            if (statusOverride is not null) FooterStatus.Text = statusOverride;
            return;
        }

        EnvironmentBanner.Text = $"LOCAL  |  SQLite : QryBase Windows : main : {_activeTable}";
        TableTabLabel.Text = _activeTable;
        InspectorTableVal.Text = _activeTable;
        AddRowButton.IsEnabled = !_activeIsView;

        string browseJson;
        await _ffiGate.WaitAsync();
        try
        {
            var handle = _sessionHandle;
            if (_closed || handle == 0) return;
            var tbl = _activeTable;
            browseJson = await Task.Run(() => QryBaseCoreInterop.BuildBrowseSqlJson(
                handle, "", tbl, "[]", "", "", false, 500, 0));
        }
        finally
        {
            _ffiGate.Release();
        }
        if (_closed) return;

        if (!TryParseJson(browseJson, out var bDoc) || bDoc is null)
        {
            ResultPreview.Text = "Browse error: invalid JSON from qrybase-core";
            FooterStatus.Text = statusOverride ?? "Browse failed";
            return;
        }
        using (bDoc)
        {
            if (TryExtractError(bDoc.RootElement) is string errMsg)
            {
                ResultPreview.Text = $"Browse error: {errMsg}";
                FooterStatus.Text = statusOverride ?? "Browse failed";
                return;
            }
            var sql = TryGetString(bDoc.RootElement, "sql");
            if (!string.IsNullOrEmpty(sql))
            {
                await RunAndRenderQueryAsync(sql, statusOverride);
            }
        }
    }

    private static void ExecuteAndFree(ulong handle, string sql)
    {
        var raw = QryBaseCoreInterop.ExecuteQueryJson(handle, sql, 500);
        if (!TryParseJson(raw, out var doc) || doc is null) return;
        using (doc)
        {
            var rh = TryGetUInt64(doc.RootElement, "result_handle");
            if (rh != 0)
            {
                QryBaseCoreInterop.qb_cursor_free(rh);
            }
        }
    }

    private async Task RunAndRenderQueryAsync(string sql, string? statusOverride = null)
    {
        (string preview, string status) output;
        await _ffiGate.WaitAsync();
        try
        {
            var handle = _sessionHandle;
            if (_closed || handle == 0) return;
            var activeTbl = _activeTable;
            output = await Task.Run(() =>
            {
                var raw = QryBaseCoreInterop.ExecuteQueryJson(handle, sql, 500);
                if (!TryParseJson(raw, out var doc) || doc is null)
                {
                    return ("SQL Error: empty or invalid JSON response from qrybase-core", "Query failed");
                }
                using (doc)
                {
                    if (TryExtractError(doc.RootElement) is string errMsg)
                    {
                        return ($"SQL Error: {errMsg}", "Query failed");
                    }

                    var resultHandle = TryGetUInt64(doc.RootElement, "result_handle");
                    var rowCount = TryGetInt32(doc.RootElement, "row_count");
                    var execMs = TryGetUInt64(doc.RootElement, "execution_time_ms");
                    try
                    {
                        string text;
                        if (rowCount > 0 && resultHandle != 0)
                        {
                            text = QryBaseCoreInterop.ExportResult(resultHandle, "markdown", activeTbl, "sqlite");
                        }
                        else if (doc.RootElement.TryGetProperty("affected_rows", out var aff) &&
                                 aff.ValueKind == JsonValueKind.Number &&
                                 aff.TryGetUInt64(out var affCount))
                        {
                            text = $"OK — {affCount} row(s) affected.";
                        }
                        else
                        {
                            text = "(0 rows)";
                        }
                        var st = $"{rowCount} rows · {execMs} ms · qrybase-core {QryBaseCoreInterop.CoreVersion()}";
                        return (text, st);
                    }
                    finally
                    {
                        if (resultHandle != 0)
                        {
                            QryBaseCoreInterop.qb_cursor_free(resultHandle);
                        }
                    }
                }
            });
        }
        finally
        {
            _ffiGate.Release();
        }
        if (_closed) return;

        ResultPreview.Text = output.preview;
        FooterStatus.Text = statusOverride ?? output.status;
    }

    private void UpdateStagedButtons(int pendingCount)
    {
        _pendingCount = pendingCount;
        CommitButton.Content = $"Commit ({pendingCount})";
        CommitButton.IsEnabled = pendingCount > 0;
        DiscardButton.IsEnabled = pendingCount > 0;
    }

    private static Brush? ThemeBrush(string key) =>
        Application.Current.Resources.TryGetValue(key, out var val) ? val as Brush : null;

    private void SetActiveCenterTab(bool sqlActive)
    {
        var panel = ThemeBrush("QbDarkPanelBrush");
        var border = ThemeBrush("QbDarkBorderBrush");
        var clear = ThemeBrush("QbTransparentBrush");
        var strong = ThemeBrush("QbDarkTextStrongBrush");
        var muted = ThemeBrush("QbDarkMutedBrush");

        SqlTabBorder.Background = sqlActive ? panel : clear;
        SqlTabBorder.BorderBrush = sqlActive ? border : clear;
        SqlTabUnderline.Visibility = sqlActive ? Visibility.Visible : Visibility.Collapsed;
        SqlTabLabel.Foreground = sqlActive ? strong : muted;

        TableTabBorder.Background = sqlActive ? clear : panel;
        TableTabBorder.BorderBrush = sqlActive ? clear : border;
        TableTabUnderline.Visibility = sqlActive ? Visibility.Collapsed : Visibility.Visible;
        TableTabLabel.Foreground = sqlActive ? muted : strong;

        SqlTopPane.Visibility = sqlActive ? Visibility.Visible : Visibility.Collapsed;
        SqlTopRow.Height = sqlActive ? new GridLength(2, GridUnitType.Star) : new GridLength(0, GridUnitType.Pixel);
    }

    private void SetActiveFooterMode(Button activeBtn)
    {
        var emerald = ThemeBrush("QbBrandEmeraldBrush");
        var primaryText = ThemeBrush("QbPrimaryTextBrush");
        var clear = ThemeBrush("QbTransparentBrush");
        var muted = ThemeBrush("QbDarkMutedBrush");

        foreach (var btn in new[] { DataModeButton, StructureModeButton, IndexModeButton })
        {
            var isAct = ReferenceEquals(btn, activeBtn);
            btn.Background = isAct ? emerald : clear;
            btn.Foreground = isAct ? primaryText : muted;
        }
    }

    private void UpdateSqlLineGutter()
    {
        var txt = SqlEditor.Text ?? "";
        int lines = 1;
        foreach (var ch in txt)
        {
            if (ch == '\n' || ch == '\r') lines++;
        }
        if (txt.Contains("\r\n", StringComparison.Ordinal))
        {
            lines = txt.Split("\r\n").Length;
        }
        var sb = new StringBuilder();
        for (int i = 1; i <= Math.Max(1, lines); i++)
        {
            if (i > 1) sb.Append('\n');
            sb.Append(i);
        }
        SqlLineGutter.Text = sb.ToString();
    }

    private void OnSqlEditorTextChanged(object sender, TextChangedEventArgs e) => UpdateSqlLineGutter();

    private void OnSqlTabClick(object sender, RoutedEventArgs e)
    {
        SetActiveCenterTab(true);
        SqlEditor.Focus(FocusState.Programmatic);
    }

    private void OnTableTabClick(object sender, RoutedEventArgs e)
    {
        SetActiveCenterTab(false);
    }

    private void OnToggleSidebarClick(object sender, RoutedEventArgs e)
    {
        var show = SidebarPane.Visibility != Visibility.Visible;
        SidebarPane.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
        SidebarColumn.Width = show ? new GridLength(220) : new GridLength(0);
    }

    private void OnToggleInspectorClick(object sender, RoutedEventArgs e)
    {
        var show = InspectorPane.Visibility != Visibility.Visible;
        InspectorPane.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
        InspectorColumn.Width = show ? new GridLength(215) : new GridLength(0);
    }

    private void OnToggleAiBarClick(object sender, RoutedEventArgs e)
    {
        AiHintBar.Visibility = AiHintBar.Visibility == Visibility.Visible ? Visibility.Collapsed : Visibility.Visible;
    }

    private void OnNewSqlClick(object sender, RoutedEventArgs e)
    {
        SetActiveCenterTab(true);
        SqlEditor.Focus(FocusState.Programmatic);
    }

    private void OnItemSearchChanged(object sender, TextChangedEventArgs e)
    {
        ApplySidebarFilter(ItemSearchBox.Text ?? "");
    }

    private async void OnTableSelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        try
        {
            if (_rebuildingSidebar || _closed) return;
            var selIdx = TablesList.SelectedIndex;
            if (selIdx < 0 || selIdx >= _visibleItems.Count) return;
            var item = _visibleItems[selIdx];
            if (item.Name == _activeTable) return;

            if (_pendingCount > 0)
            {
                var prevTable = _activeTable;
                var confirmed = await ShowConfirmDialogAsync(
                    "Discard Staged Changes?",
                    $"You have {_pendingCount} uncommitted change(s) staged on `{prevTable}`.\nDiscard them and switch to `{item.Name}`?",
                    "Discard & Switch");
                if (_closed) return;
                if (!confirmed)
                {
                    _rebuildingSidebar = true;
                    try
                    {
                        TablesList.SelectedIndex = _visibleItems.FindIndex(i => i.Name == prevTable);
                    }
                    finally
                    {
                        _rebuildingSidebar = false;
                    }
                    return;
                }
                await _ffiGate.WaitAsync();
                try
                {
                    if (!_closed && _sessionHandle != 0)
                    {
                        var handle = _sessionHandle;
                        await Task.Run(() => QryBaseCoreInterop.DiscardStagedTable(handle, "", prevTable));
                    }
                }
                finally
                {
                    _ffiGate.Release();
                }
                _ledgerRevision++;
                if (prevTable == _activeTable)
                {
                    UpdateStagedButtons(0);
                }
            }

            if (_closed) return;
            _activeTable = item.Name;
            _activeIsView = item.IsView;
            AddRowButton.IsEnabled = !_activeIsView;
            await LoadActiveTableDataAsync();
            await RefreshSchemaAndSidebarAsync();
        }
        catch (Exception ex)
        {
            if (!_closed) FooterStatus.Text = $"Switch table failed: {ex.Message}";
        }
    }

    private void OnBeautifyClick(object sender, RoutedEventArgs e)
    {
        SqlEditor.Text = QryBaseCoreInterop.BeautifySql(SqlEditor.Text ?? "", "sqlite");
    }

    private async void OnRunQueryClick(object sender, RoutedEventArgs e)
    {
        try
        {
            var sql = SqlEditor.Text ?? "";
            var safeJson = await Task.Run(() => QryBaseCoreInterop.EvaluateSafeModeJson(sql, ActiveSafeMode, "sqlite"));
            if (_closed) return;
            if (!TryParseJson(safeJson, out var sDoc) || sDoc is null)
            {
                FooterStatus.Text = "Safe Mode evaluation failed (blocked for safety)";
                return;
            }
            string safetyClass;
            string action;
            string reason;
            using (sDoc)
            {
                safetyClass = TryGetString(sDoc.RootElement, "safety_class");
                action = TryGetString(sDoc.RootElement, "action", "confirm");
                reason = TryGetString(sDoc.RootElement, "reason", "Safe Mode confirmation required");
            }

            if (action == "require_biometric")
            {
                var verified = await VerifyWindowsHelloAsync($"Authorize QryBase Guarded Safe Mode SQL execution: {reason}");
                if (_closed) return;
                if (!verified)
                {
                    FooterStatus.Text = "Blocked: Windows Hello / biometric verification required by Guarded Safe Mode";
                    return;
                }
            }
            else if (action != "allow")
            {
                var preview = sql.Length > 400 ? sql[..400] + "…" : sql;
                var confirmed = await ShowConfirmDialogAsync(
                    "Safe Mode Confirmation Required",
                    $"{reason}\n\nSQL:\n{preview}",
                    "Execute Anyway");
                if (_closed) return;
                if (!confirmed)
                {
                    FooterStatus.Text = "Cancelled by Safe Mode";
                    return;
                }
            }

            await RunAndRenderQueryAsync(sql);
            if (safetyClass != "read_only")
            {
                await RefreshSchemaAndSidebarAsync();
            }
        }
        catch (Exception ex)
        {
            if (!_closed) FooterStatus.Text = $"Query execution failed: {ex.Message}";
        }
    }

    private async void OnDataModeClick(object sender, RoutedEventArgs e)
    {
        SetActiveFooterMode(DataModeButton);
        try
        {
            await LoadActiveTableDataAsync();
        }
        catch (Exception ex)
        {
            if (!_closed) FooterStatus.Text = $"Load data failed: {ex.Message}";
        }
    }

    private async void OnStructureModeClick(object sender, RoutedEventArgs e)
    {
        SetActiveFooterMode(StructureModeButton);
        try
        {
            string json;
            await _ffiGate.WaitAsync();
            try
            {
                var handle = _sessionHandle;
                if (_closed || handle == 0) return;
                json = await Task.Run(() => QryBaseCoreInterop.IntrospectSchemaJson(handle, "main"));
            }
            finally
            {
                _ffiGate.Release();
            }
            if (_closed) return;

            if (!TryParseJson(json, out var doc) || doc is null)
            {
                ResultPreview.Text = "(schema inspection failed)";
                return;
            }
            using (doc)
            {
                if (_activeIsView)
                {
                    if (doc.RootElement.TryGetProperty("views", out var views) && views.ValueKind == JsonValueKind.Array)
                    {
                        foreach (var v in views.EnumerateArray())
                        {
                            if (TryGetString(v, "name") == _activeTable)
                            {
                                ResultPreview.Text = TryGetString(v, "definition", "(view definition unavailable)");
                                return;
                            }
                        }
                    }
                    ResultPreview.Text = "(view definition unavailable)";
                    return;
                }

                if (!doc.RootElement.TryGetProperty("tables", out var tables) || tables.ValueKind != JsonValueKind.Array) return;
                var sb = new StringBuilder();
                foreach (var tbl in tables.EnumerateArray())
                {
                    if (TryGetString(tbl, "name") != _activeTable) continue;
                    if (tbl.TryGetProperty("columns", out var cols) && cols.ValueKind == JsonValueKind.Array)
                    {
                        foreach (var col in cols.EnumerateArray())
                        {
                            var name = TryGetString(col, "name");
                            var dtype = TryGetString(col, "data_type");
                            var nullable = TryGetBool(col, "nullable") ? "NULL" : "NOT NULL";
                            var pk = TryGetBool(col, "is_primary_key") ? "PK" : "";
                            sb.AppendLine($"{name,-20} {dtype,-14} {nullable,-10} {pk}");
                        }
                    }
                }
                ResultPreview.Text = sb.ToString();
            }
        }
        catch (Exception ex)
        {
            if (!_closed) FooterStatus.Text = $"Structure view failed: {ex.Message}";
        }
    }

    private async void OnIndexModeClick(object sender, RoutedEventArgs e)
    {
        SetActiveFooterMode(IndexModeButton);
        try
        {
            if (_activeIsView)
            {
                ResultPreview.Text = "(views do not have table indexes)";
                return;
            }
            string json;
            await _ffiGate.WaitAsync();
            try
            {
                var handle = _sessionHandle;
                if (_closed || handle == 0) return;
                json = await Task.Run(() => QryBaseCoreInterop.IntrospectSchemaJson(handle, "main"));
            }
            finally
            {
                _ffiGate.Release();
            }
            if (_closed) return;

            if (!TryParseJson(json, out var doc) || doc is null)
            {
                ResultPreview.Text = "(index inspection failed)";
                return;
            }
            using (doc)
            {
                if (!doc.RootElement.TryGetProperty("tables", out var tables) || tables.ValueKind != JsonValueKind.Array) return;
                var sb = new StringBuilder();
                foreach (var tbl in tables.EnumerateArray())
                {
                    if (TryGetString(tbl, "name") != _activeTable) continue;
                    if (tbl.TryGetProperty("indexes", out var idxs) && idxs.ValueKind == JsonValueKind.Array && idxs.GetArrayLength() > 0)
                    {
                        foreach (var idx in idxs.EnumerateArray())
                        {
                            var name = TryGetString(idx, "name");
                            var colList = idx.TryGetProperty("columns", out var ic) && ic.ValueKind == JsonValueKind.Array
                                ? string.Join(", ", ic.EnumerateArray().Select(c => c.GetString() ?? ""))
                                : "";
                            var uniq = TryGetBool(idx, "is_unique") ? "UNIQUE" : "";
                            sb.AppendLine($"{name,-24} ({colList}) {uniq}");
                        }
                    }
                }
                ResultPreview.Text = sb.Length > 0 ? sb.ToString() : "(no explicit secondary indexes)";
            }
        }
        catch (Exception ex)
        {
            if (!_closed) FooterStatus.Text = $"Index view failed: {ex.Message}";
        }
    }

    private async void OnStageInsertClick(object sender, RoutedEventArgs e)
    {
        try
        {
            if (_activeIsView || string.IsNullOrWhiteSpace(_activeTable))
            {
                FooterStatus.Text = "Cannot insert rows into a read-only view";
                return;
            }
            var seq = _nextRowSeq++;
            var tblName = _activeTable;

            string snapJson;
            await _ffiGate.WaitAsync();
            try
            {
                var handle = _sessionHandle;
                if (_closed || handle == 0) return;
                snapJson = await Task.Run(() =>
                {
                    var dict = new Dictionary<string, string?>();
                    var schemaJson = QryBaseCoreInterop.IntrospectSchemaJson(handle, "main");
                    if (TryParseJson(schemaJson, out var sDoc) && sDoc is not null)
                    {
                        using (sDoc)
                        {
                            if (sDoc.RootElement.TryGetProperty("tables", out var tables) && tables.ValueKind == JsonValueKind.Array)
                            {
                                foreach (var tbl in tables.EnumerateArray())
                                {
                                    if (TryGetString(tbl, "name") != tblName) continue;
                                    if (tbl.TryGetProperty("columns", out var cols) && cols.ValueKind == JsonValueKind.Array)
                                    {
                                        foreach (var col in cols.EnumerateArray())
                                        {
                                            var colName = TryGetString(col, "name");
                                            if (string.IsNullOrEmpty(colName)) continue;
                                            var extra = TryGetString(col, "extra");
                                            if (extra.StartsWith("GENERATED", StringComparison.OrdinalIgnoreCase)) continue;
                                            var dtype = TryGetString(col, "data_type");
                                            var nullable = TryGetBool(col, "nullable");
                                            var isPk = TryGetBool(col, "is_primary_key");

                                            if (nullable && !isPk)
                                                dict[colName] = null;
                                            else if (MatchesTypeToken(dtype, IntegerTypeTokens))
                                                dict[colName] = $"{100 + seq}";
                                            else if (MatchesTypeToken(dtype, FloatTypeTokens))
                                                dict[colName] = $"{seq}.0";
                                            else if (colName.Equals("email", StringComparison.OrdinalIgnoreCase))
                                                dict[colName] = $"win{seq}@pixelhaven.dev";
                                            else if (isPk)
                                                dict[colName] = $"win-staged-{seq}";
                                            else
                                                dict[colName] = $"{colName}-{seq}";
                                        }
                                    }
                                    break;
                                }
                            }
                        }
                    }
                    if (dict.Count == 0) dict["id"] = $"{100 + seq}";
                    var rowJson = SerializeRowJson(dict);
                    return QryBaseCoreInterop.StageInsertTableJson(handle, "", tblName, $"tmp-{seq}", rowJson);
                });
            }
            finally
            {
                _ffiGate.Release();
            }
            if (_closed) return;

            if (!TryParseJson(snapJson, out var doc) || doc is null)
            {
                FooterStatus.Text = "Stage failed: invalid JSON from qrybase-core";
                return;
            }
            using (doc)
            {
                if (TryExtractError(doc.RootElement) is string errMsg)
                {
                    FooterStatus.Text = $"Stage failed: {errMsg}";
                    return;
                }
                _ledgerRevision++;
                var count = TryGetInt32(doc.RootElement, "pending_count");
                if (tblName == _activeTable)
                {
                    UpdateStagedButtons(count);
                    FooterStatus.Text = $"{count} staged change(s) — click Commit or Ctrl+S to apply";
                }
            }
        }
        catch (Exception ex)
        {
            if (!_closed) FooterStatus.Text = $"Stage failed: {ex.Message}";
        }
    }

    private async void OnDiscardClick(object sender, RoutedEventArgs e)
    {
        try
        {
            var tblName = _activeTable;
            await _ffiGate.WaitAsync();
            try
            {
                var handle = _sessionHandle;
                if (_closed || handle == 0) return;
                await Task.Run(() => QryBaseCoreInterop.DiscardStagedTable(handle, "", tblName));
            }
            finally
            {
                _ffiGate.Release();
            }
            if (_closed) return;
            _ledgerRevision++;
            if (tblName == _activeTable)
            {
                UpdateStagedButtons(0);
            }
            FooterStatus.Text = "Discarded all staged changes";
        }
        catch (Exception ex)
        {
            if (!_closed) FooterStatus.Text = $"Discard failed: {ex.Message}";
        }
    }

    private async void OnCommitClick(object sender, RoutedEventArgs e)
    {
        try
        {
            if (string.IsNullOrWhiteSpace(_activeTable) || _activeIsView) return;
            var tblName = _activeTable;
            var capturedRev = _ledgerRevision;

            string previewJson;
            await _ffiGate.WaitAsync();
            try
            {
                var handle = _sessionHandle;
                if (_closed || handle == 0) return;
                previewJson = await Task.Run(() =>
                    QryBaseCoreInterop.PreviewSqlJson(handle, "", tblName, ActiveSafeMode));
            }
            finally
            {
                _ffiGate.Release();
            }
            if (_closed) return;

            if (!TryParseJson(previewJson, out var pDoc) || pDoc is null)
            {
                FooterStatus.Text = "Preview failed: invalid JSON from qrybase-core";
                return;
            }
            var action = "confirm";
            var reason = "Confirm staged changes before committing.";
            var stmts = new List<string>();
            using (pDoc)
            {
                if (TryExtractError(pDoc.RootElement) is string pErr)
                {
                    FooterStatus.Text = $"Preview failed: {pErr}";
                    return;
                }
                if (pDoc.RootElement.TryGetProperty("strictest_safe_mode", out var sm))
                {
                    action = TryGetString(sm, "action", "confirm");
                    reason = TryGetString(sm, "reason", reason);
                }
                if (pDoc.RootElement.TryGetProperty("statements", out var sArr) && sArr.ValueKind == JsonValueKind.Array)
                {
                    foreach (var s in sArr.EnumerateArray())
                    {
                        if (s.ValueKind == JsonValueKind.String && s.GetString() is string line) stmts.Add(line);
                    }
                }
            }
            if (stmts.Count == 0)
            {
                FooterStatus.Text = "No staged changes to commit";
                return;
            }

            var confirmed = true;
            var biometricVerified = false;
            if (action == "require_biometric")
            {
                biometricVerified = await VerifyWindowsHelloAsync($"Authorize QryBase Guarded Safe Mode commit: {reason}");
                if (_closed) return;
                if (!biometricVerified)
                {
                    FooterStatus.Text = "Commit blocked: Windows Hello / biometric verification required";
                    return;
                }
            }
            else if (action != "allow")
            {
                var sqlPreview = string.Join("\n", stmts);
                if (sqlPreview.Length > 600) sqlPreview = sqlPreview[..600] + "…";
                confirmed = await ShowConfirmDialogAsync(
                    "Confirm Staged Commit",
                    $"{reason}\n\nSQL ({stmts.Count} statement(s)):\n{sqlPreview}",
                    "Commit Changes");
                if (_closed) return;
                if (!confirmed)
                {
                    FooterStatus.Text = "Commit cancelled";
                    return;
                }
            }

            if (_ledgerRevision != capturedRev || _activeTable != tblName)
            {
                FooterStatus.Text = "Staged changes changed before confirmation; review and retry";
                return;
            }

            string resJson;
            await _ffiGate.WaitAsync();
            try
            {
                var handle = _sessionHandle;
                if (_closed || handle == 0) return;
                resJson = await Task.Run(() =>
                    QryBaseCoreInterop.CommitStagedCheckedJson(handle, "", tblName, ActiveSafeMode, confirmed, biometricVerified));
            }
            finally
            {
                _ffiGate.Release();
            }
            if (_closed) return;

            if (!TryParseJson(resJson, out var doc) || doc is null)
            {
                FooterStatus.Text = "Commit failed: invalid JSON from qrybase-core";
                return;
            }
            ulong affected;
            using (doc)
            {
                if (TryExtractError(doc.RootElement) is string cErr)
                {
                    FooterStatus.Text = $"Commit failed: {cErr}";
                    return;
                }
                affected = TryGetUInt64(doc.RootElement, "affected_rows");
            }
            _ledgerRevision++;
            if (tblName == _activeTable)
            {
                UpdateStagedButtons(0);
            }
            await RefreshSchemaAndSidebarAsync();
            await LoadActiveTableDataAsync($"Committed cleanly ({affected} row(s) affected)");
        }
        catch (Exception ex)
        {
            if (!_closed) FooterStatus.Text = $"Commit failed: {ex.Message}";
        }
    }

    private async void OnOpenVaultsClick(object sender, RoutedEventArgs e)
    {
        if (_closed || RootGrid.XamlRoot is null) return;
        await _dialogGate.WaitAsync();
        try
        {
            if (_closed || RootGrid.XamlRoot is null) return;

            var signedIn = !string.IsNullOrWhiteSpace(_cachedAccountEmail) || !string.IsNullOrWhiteSpace(_syncBearerToken);
            var originBox = new TextBox
            {
                PlaceholderText = "https://qrybase.company.internal",
                Text = _syncOrigin
            };
            var tokenBox = new PasswordBox
            {
                PlaceholderText = "Paste access token",
                Password = _syncBearerToken
            };
            var wsNameBox = new TextBox
            {
                Header = "Organization or Team Name",
                PlaceholderText = "e.g. PixelHaven Engineering"
            };
            var wsSlugBox = new TextBox
            {
                Header = "Slug",
                PlaceholderText = "e.g. pixelhaven-eng"
            };
            var statusBlock = new TextBlock
            {
                Text = !string.IsNullOrEmpty(_cachedVaultSummary)
                    ? _cachedVaultSummary
                    : "End-to-end encrypted · Built by Pixel Haven",
                TextWrapping = TextWrapping.Wrap,
                FontSize = 11.5
            };

            var btnRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            var loadBtn = new Button { Content = signedIn ? "Sync Vaults" : "Connect Token" };
            var orgBtn = new Button { Content = "Create Org" };
            var teamBtn = new Button { Content = "Create Team" };
            var signOutBtn = new Button { Content = "Sign Out", Visibility = string.IsNullOrEmpty(_syncBearerToken) ? Visibility.Collapsed : Visibility.Visible };
            btnRow.Children.Add(loadBtn);
            btnRow.Children.Add(orgBtn);
            btnRow.Children.Add(teamBtn);
            btnRow.Children.Add(signOutBtn);

            signOutBtn.Click += (_, _) =>
            {
                ClearPersistedCloudSession();
                tokenBox.Password = "";
                loadBtn.Content = "Connect Token";
                signOutBtn.Visibility = Visibility.Collapsed;
                statusBlock.Text = "Signed out.";
                FooterStatus.Text = "Signed out of cloud sync";
            };

            loadBtn.Click += async (_, _) =>
            {
                var orig = originBox.Text.Trim();
                var tok = tokenBox.Password.Trim();
                _syncOrigin = string.IsNullOrEmpty(orig) ? "https://api.qrybase.dev" : orig;
                _syncBearerToken = tok;
                statusBlock.Text = "Loading Personal, Organization & Team sync scopes…";
                try
                {
                    var raw = await Task.Run(() => QryBaseCoreInterop.SyncFetchWorkspaceJson(_syncOrigin, _syncBearerToken, ""));
                    if (!TryParseJson(raw, out var doc) || doc is null)
                    {
                        statusBlock.Text = "Invalid JSON response from qrybase-core.";
                        return;
                    }
                    using (doc)
                    {
                        if (TryExtractError(doc.RootElement) is string err)
                        {
                            statusBlock.Text = $"Sync error: {err}";
                            return;
                        }
                        ParseAndStoreOrgsTeams(doc.RootElement);
                        var email = doc.RootElement.TryGetProperty("me", out var me) && me.TryGetProperty("email", out var em)
                            ? (em.GetString() ?? "signed-in")
                            : "signed-in";
                        var orgCount = doc.RootElement.TryGetProperty("organizations", out var orgs) && orgs.ValueKind == JsonValueKind.Array
                            ? orgs.GetArrayLength() : 0;
                        var teamCount = doc.RootElement.TryGetProperty("teams", out var teams) && teams.ValueKind == JsonValueKind.Array
                            ? teams.GetArrayLength() : 0;
                        var invCount = doc.RootElement.TryGetProperty("invitations", out var invs) && invs.ValueKind == JsonValueKind.Array
                            ? invs.GetArrayLength() : 0;
                        var scopeCount = doc.RootElement.TryGetProperty("sync", out var syncEl)
                            && syncEl.ValueKind == JsonValueKind.Object
                            && syncEl.TryGetProperty("scopes", out var scEl)
                            && scEl.ValueKind == JsonValueKind.Array
                            ? scEl.GetArrayLength() : 0;
                        var summaryText = $"Signed in as {email}\nScopes: {scopeCount} (Personal + Org + Team)\nOrganizations: {orgCount} · Teams: {teamCount} · Pending Invites: {invCount}";
                        statusBlock.Text = summaryText;
                        SavePersistedCloudSession(_syncOrigin, _syncBearerToken, email, summaryText);
                        loadBtn.Content = "Refresh Vaults";
                        signOutBtn.Visibility = Visibility.Visible;
                        FooterStatus.Text = $"Signed in as {email} ({orgCount} org, {teamCount} team)";
                    }
                }
                catch (Exception ex)
                {
                    statusBlock.Text = $"Failed: {ex.Message}";
                }
            };

            orgBtn.Click += async (_, _) =>
            {
                _syncOrigin = string.IsNullOrWhiteSpace(originBox.Text) ? "https://api.qrybase.dev" : originBox.Text.Trim();
                _syncBearerToken = tokenBox.Password.Trim();
                var name = wsNameBox.Text.Trim();
                var slug = wsSlugBox.Text.Trim().ToLowerInvariant();
                statusBlock.Text = "Creating Organization…";
                var raw = await Task.Run(() => QryBaseCoreInterop.SyncCreateOrgJson(_syncOrigin, _syncBearerToken, name, slug));
                if (TryParseJson(raw, out var doc) && doc is not null)
                {
                    using (doc)
                    {
                        if (TryExtractError(doc.RootElement) is string err)
                        {
                            statusBlock.Text = $"Create Org failed: {err}";
                        }
                        else
                        {
                            var sc = doc.RootElement.TryGetProperty("sync_scope", out var s) ? s.GetString() : "";
                            statusBlock.Text = $"Created Organization '{name}' ({sc})";
                        }
                    }
                }
            };

            teamBtn.Click += async (_, _) =>
            {
                _syncOrigin = string.IsNullOrWhiteSpace(originBox.Text) ? "https://api.qrybase.dev" : originBox.Text.Trim();
                _syncBearerToken = tokenBox.Password.Trim();
                var name = wsNameBox.Text.Trim();
                var slug = wsSlugBox.Text.Trim().ToLowerInvariant();
                statusBlock.Text = "Creating Team…";
                var raw = await Task.Run(() => QryBaseCoreInterop.SyncCreateTeamJson(_syncOrigin, _syncBearerToken, name, slug, ""));
                if (TryParseJson(raw, out var doc) && doc is not null)
                {
                    using (doc)
                    {
                        if (TryExtractError(doc.RootElement) is string err)
                        {
                            statusBlock.Text = $"Create Team failed: {err}";
                        }
                        else
                        {
                            var tid = doc.RootElement.TryGetProperty("team_id", out var t) ? t.GetString() : "";
                            statusBlock.Text = $"Created Team '{name}' (team:{tid})";
                        }
                    }
                }
            };

            var stack = new StackPanel { Spacing = 10, MinWidth = 400 };
            if (!signedIn)
            {
                stack.Children.Add(new TextBlock
                {
                    Text = "Sync encrypted database connections, saved queries, and team vaults across all your devices.",
                    TextWrapping = TextWrapping.Wrap,
                    FontSize = 12.5
                });

                var googleBtn = new Button
                {
                    Content = "Continue with Google",
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    Height = 38,
                    Background = new SolidColorBrush(Windows.UI.Color.FromArgb(255, 0xF5, 0xF5, 0xF5)),
                    Foreground = new SolidColorBrush(Windows.UI.Color.FromArgb(255, 0x11, 0x11, 0x11)),
                    FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
                    CornerRadius = new CornerRadius(8)
                };
                googleBtn.Click += async (_, _) =>
                {
                    var url = $"{_syncOrigin.TrimEnd('/')}/oauth/authorize?response_type=code&client_id=qrybase-windows&redirect_uri=dev.qrybase%3A%2Foauth%2Fcallback&scope=openid+email+offline_access+app&provider=google";
                    if (Uri.TryCreate(url, UriKind.Absolute, out var uri))
                        await Windows.System.Launcher.LaunchUriAsync(uri);
                };

                var emailBtn = new Button
                {
                    Content = "Continue with Email or Passkey  →",
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    Height = 38,
                    CornerRadius = new CornerRadius(8)
                };
                emailBtn.Click += async (_, _) =>
                {
                    var portal = _syncOrigin.Contains("api.qrybase.dev", StringComparison.OrdinalIgnoreCase)
                        ? "https://account.qrybase.dev"
                        : _syncOrigin.TrimEnd('/');
                    if (Uri.TryCreate(portal, UriKind.Absolute, out var uri))
                        await Windows.System.Launcher.LaunchUriAsync(uri);
                };

                var signUpLink = new HyperlinkButton
                {
                    Content = "New to QryBase? Create a free account",
                    NavigateUri = new Uri("https://account.qrybase.dev/?mode=register"),
                    HorizontalAlignment = HorizontalAlignment.Center,
                    FontSize = 12
                };

                stack.Children.Add(googleBtn);
                stack.Children.Add(emailBtn);
                stack.Children.Add(signUpLink);
            }

            var selfHostExpander = new Expander
            {
                Header = "Self-hosted server",
                HorizontalAlignment = HorizontalAlignment.Stretch,
                Content = originBox
            };

            var advancedStack = new StackPanel { Spacing = 8 };
            advancedStack.Children.Add(tokenBox);
            advancedStack.Children.Add(wsNameBox);
            advancedStack.Children.Add(wsSlugBox);
            advancedStack.Children.Add(btnRow);

            if (signedIn)
            {
                stack.Children.Add(statusBlock);
                stack.Children.Add(advancedStack);
                stack.Children.Add(selfHostExpander);
            }
            else
            {
                var tokenExpander = new Expander
                {
                    Header = "Sign in with an API token instead",
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    Content = advancedStack
                };
                stack.Children.Add(selfHostExpander);
                stack.Children.Add(tokenExpander);
                stack.Children.Add(statusBlock);
            }

            var dialog = new ContentDialog
            {
                Title = signedIn ? "QryBase Account & Vaults" : "Sign in to QryBase",
                Content = stack,
                CloseButtonText = "Done",
                XamlRoot = RootGrid.XamlRoot
            };
            await dialog.ShowAsync();
        }
        finally
        {
            _dialogGate.Release();
        }
    }

    private async void OnCheckUpdatesClick(object sender, RoutedEventArgs e)
    {
        await CheckForUpdatesAsync();
    }

    private async Task CheckForUpdatesAsync()
    {
        if (_checkingUpdates || _closed) return;
        _checkingUpdates = true;
        UpdateProgressRing.Visibility = Visibility.Visible;
        UpdateProgressRing.IsActive = true;
        UpdateCheckButton.IsEnabled = false;
        UpdateCheckButton.Content = "Checking for updates…";
        FooterStatus.Text = "Checking for updates…";

        try
        {
            var origin = (Environment.GetEnvironmentVariable("QRYBASE_CLOUD_ORIGIN") ?? "https://api.qrybase.dev").Trim().TrimEnd('/');
            var asmVer = typeof(MainWindow).Assembly.GetName().Version;
            var appVersion = asmVer is not null ? $"{asmVer.Major}.{asmVer.Minor}.{Math.Max(0, asmVer.Build)}" : "0.1.0";
            var arch = RuntimeInformation.ProcessArchitecture == Architecture.Arm64 ? "arm64" : "x86_64";
            var url = $"{origin}/v2/updates/latest?platform=windows&arch={arch}&current_version={appVersion}&current_build=17";
            var json = await UpdateHttp.GetStringAsync(url);
            if (_closed) return;
            using var doc = JsonDocument.Parse(json);
            var available = doc.RootElement.TryGetProperty("update_available", out var prop) && prop.ValueKind == JsonValueKind.True;
            var latest = doc.RootElement.TryGetProperty("latest_version", out var ver) ? ver.GetString() : "latest";
            if (available)
            {
                UpdateCheckButton.Content = $"Update v{latest} ready";
                FooterStatus.Text = $"QryBase v{latest} available — download at qrybase.dev";
            }
            else
            {
                UpdateCheckButton.Content = "Check Updates";
                FooterStatus.Text = $"Up to date (v{appVersion})";
            }
        }
        catch (Exception ex)
        {
            if (!_closed)
            {
                UpdateCheckButton.Content = "Check Updates";
                FooterStatus.Text = $"Update check failed: {ex.Message}";
            }
        }
        finally
        {
            _checkingUpdates = false;
            if (!_closed)
            {
                UpdateProgressRing.IsActive = false;
                UpdateProgressRing.Visibility = Visibility.Collapsed;
                UpdateCheckButton.IsEnabled = true;
            }
        }
    }
}
