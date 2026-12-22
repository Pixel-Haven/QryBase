using System.Runtime.InteropServices;

namespace QryBase.App.Interop;

/// <summary>
/// Native AOT-compatible P/Invoke bridge into Rust `qb_ffi.dll` (`core/crates/qb-ffi/include/qrybase_ffi.h`).
/// Zero duplicated database driver, SQL, or crypto logic exists in the Windows UI shell.
/// </summary>
public static partial class QryBaseCoreInterop
{
    private const string LibName = "qb_ffi";

    [LibraryImport(LibName)]
    private static partial void qb_string_free(nint ptr);

    [LibraryImport(LibName)]
    private static partial nint qb_core_version();

    [LibraryImport(LibName)]
    private static partial nint qb_last_error();

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sql_highlight_tokens_json(string sql, string dialect);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sql_split_statements_json(string sql, string dialect);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sql_statement_at_cursor_json(string sql, nuint cursorByte, string dialect);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sql_beautify(string sql, string dialect);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sql_evaluate_safe_mode_json(string sql, string level, string dialect);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sql_evaluate_redis_safe_mode_json(string command, string level);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sql_evaluate_kafka_safe_mode_json(string command, string level);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sql_complete_json(string sql, nuint cursorByte, string tablesJson, string dialect);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial ulong qb_sqlite_open(string path);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial ulong qb_sqlite_open_read_only(string path);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial ulong qb_postgres_open(string host, ushort port, string user, string password, string database);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial ulong qb_postgres_open_tls(
        string host,
        ushort port,
        string user,
        string password,
        string database,
        string tlsMode,
        string caPemPath);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial ulong qb_redis_open(string host, ushort port, string password);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial ulong qb_redis_open_tls(
        string host,
        ushort port,
        string username,
        string password,
        string tlsMode,
        string caPemPath);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial ulong qb_kafka_open_tls(
        string host,
        ushort port,
        string username,
        string password,
        string saslMechanism,
        string tlsMode,
        string caPemPath);

    [LibraryImport(LibName)]
    public static partial void qb_session_close(ulong handle);

    [LibraryImport(LibName)]
    private static partial nint qb_session_list_databases_json(ulong handle);

    [LibraryImport(LibName)]
    private static partial nint qb_session_list_schemas_json(ulong handle);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_introspect_schema_json(ulong handle, string schema);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_execute_query_json(ulong handle, string sql, nuint maxRows);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_build_browse_sql_json(
        ulong handle,
        string schema,
        string table,
        string filtersJson,
        string rawWhere,
        string orderCol,
        int orderDesc,
        nuint limit,
        nuint offset);

    [LibraryImport(LibName)]
    private static partial nint qb_cursor_fetch_viewport_json(ulong resultHandle, nuint rowStart, nuint rowCount);

    [LibraryImport(LibName)]
    public static partial void qb_cursor_free(ulong resultHandle);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_stage_edit_json(
        ulong handle, string pkCol, string pkVal, string col, string oldVal, string newVal);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_stage_edit_pk_json(
        ulong handle,
        string schema,
        string table,
        string pkJson,
        string col,
        string oldVal,
        int oldIsNull,
        string newVal,
        int newIsNull);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_stage_insert_json(ulong handle, string tempId, string valuesJson);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_stage_insert_table_json(
        ulong handle, string schema, string table, string tempId, string valuesJson);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_stage_delete_json(
        ulong handle, string pkCol, string pkVal, string originalRowJson);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_stage_delete_pk_json(
        ulong handle, string schema, string table, string pkJson, string originalRowJson);

    [LibraryImport(LibName)]
    private static partial nint qb_session_undo_json(ulong handle);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_undo_table_json(ulong handle, string schema, string table);

    [LibraryImport(LibName)]
    private static partial nint qb_session_redo_json(ulong handle);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_redo_table_json(ulong handle, string schema, string table);

    [LibraryImport(LibName)]
    private static partial nint qb_session_staged_snapshot_json(ulong handle);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_staged_snapshot_table_json(ulong handle, string schema, string table);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_preview_sql_json(ulong handle, string schema, string table, string safeMode);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_commit_staged_json(ulong handle, string schema, string table);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_commit_staged_checked_json(
        ulong handle,
        string schema,
        string table,
        string safeMode,
        int confirmed,
        int biometricVerified);

    [LibraryImport(LibName)]
    public static partial void qb_session_discard_staged(ulong handle);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial void qb_session_discard_staged_table(ulong handle, string schema, string table);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_export_result(ulong resultHandle, string format, string table, string dialect);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_import_tableplus_plist_json(string xml);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_import_connection_url_json(string url, string name);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_import_kafka_config_json(string rawContent, string formatHint, string defaultName);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_compare_schemas_json(string sourceJson, string targetJson, string dialect);

    [LibraryImport(LibName)]
    private static partial nint qb_sync_generate_device_keys_json();

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sync_derive_scope_key_json(string origin, string scope, string passphrase);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sync_register_device_json(string origin, string bearer, string bodyJson);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sync_fetch_workspace_json(string origin, string bearer, string dskPkcs8B64);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sync_create_org_json(string origin, string bearer, string name, string slug);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sync_create_team_json(string origin, string bearer, string name, string slug, string orgId);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sync_invite_member_json(
        string origin, string bearer, string kind, string targetId, string email, string role);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sync_respond_invitation_json(
        string origin, string bearer, string kind, string invitationId, string action);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sync_push_connection_json(
        string origin, string bearer, string dskPkcs8B64, string reqJson);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sync_pull_scope_json(
        string origin, string bearer, string dskPkcs8B64, string scope, string cursor, string scopeKeyB64);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_secret_set_json(string vaultDir, string ns, string account, string value);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_secret_get_json(string vaultDir, string ns, string account);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_secret_delete_json(string vaultDir, string ns, string account);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_secret_list_accounts_json(string vaultDir, string ns);

    private static string TakeUtf8(nint ptr)
    {
        if (ptr == 0) return string.Empty;
        try
        {
            return Marshal.PtrToStringUTF8(ptr) ?? string.Empty;
        }
        finally
        {
            qb_string_free(ptr);
        }
    }

    public static string CoreVersion() => TakeUtf8(qb_core_version());
    public static string LastError() => TakeUtf8(qb_last_error());
    public static string HighlightTokensJson(string sql, string dialect = "postgres") =>
        TakeUtf8(qb_sql_highlight_tokens_json(sql, dialect));
    public static string SplitStatementsJson(string sql, string dialect = "postgres") =>
        TakeUtf8(qb_sql_split_statements_json(sql, dialect));
    public static string StatementAtCursorJson(string sql, nuint cursorByte, string dialect = "postgres") =>
        TakeUtf8(qb_sql_statement_at_cursor_json(sql, cursorByte, dialect));
    public static string BeautifySql(string sql, string dialect = "postgres") => TakeUtf8(qb_sql_beautify(sql, dialect));
    public static string EvaluateSafeModeJson(string sql, string level, string dialect = "postgres") =>
        TakeUtf8(qb_sql_evaluate_safe_mode_json(sql, level, dialect));
    public static string EvaluateRedisSafeModeJson(string command, string level) =>
        TakeUtf8(qb_sql_evaluate_redis_safe_mode_json(command, level));
    public static string EvaluateKafkaSafeModeJson(string command, string level) =>
        TakeUtf8(qb_sql_evaluate_kafka_safe_mode_json(command, level));
    public static string CompleteSqlJson(string sql, nuint cursorByte, string tablesJson, string dialect = "postgres") =>
        TakeUtf8(qb_sql_complete_json(sql, cursorByte, tablesJson, dialect));
    public static string ListDatabasesJson(ulong handle) => TakeUtf8(qb_session_list_databases_json(handle));
    public static string ListSchemasJson(ulong handle) => TakeUtf8(qb_session_list_schemas_json(handle));
    public static string IntrospectSchemaJson(ulong handle, string schema = "public") =>
        TakeUtf8(qb_session_introspect_schema_json(handle, schema));
    public static string ExecuteQueryJson(ulong handle, string sql, nuint maxRows = 500) =>
        TakeUtf8(qb_session_execute_query_json(handle, sql, maxRows));
    public static string BuildBrowseSqlJson(
        ulong handle, string schema, string table, string filtersJson, string rawWhere,
        string orderCol, bool orderDesc, nuint limit, nuint offset) =>
        TakeUtf8(qb_session_build_browse_sql_json(
            handle, schema, table, filtersJson, rawWhere, orderCol, orderDesc ? 1 : 0, limit, offset));
    public static string FetchViewportJson(ulong resultHandle, nuint rowStart, nuint rowCount) =>
        TakeUtf8(qb_cursor_fetch_viewport_json(resultHandle, rowStart, rowCount));
    public static string StageEditJson(ulong handle, string pkCol, string pkVal, string col, string oldVal, string newVal) =>
        TakeUtf8(qb_session_stage_edit_json(handle, pkCol, pkVal, col, oldVal, newVal));
    public static string StageEditPkJson(
        ulong handle, string schema, string table, string pkJson, string col,
        string oldVal, bool oldIsNull, string newVal, bool newIsNull) =>
        TakeUtf8(qb_session_stage_edit_pk_json(
            handle, schema, table, pkJson, col, oldVal, oldIsNull ? 1 : 0, newVal, newIsNull ? 1 : 0));
    public static string StageInsertJson(ulong handle, string tempId, string valuesJson) =>
        TakeUtf8(qb_session_stage_insert_json(handle, tempId, valuesJson));
    public static string StageInsertTableJson(ulong handle, string schema, string table, string tempId, string valuesJson) =>
        TakeUtf8(qb_session_stage_insert_table_json(handle, schema, table, tempId, valuesJson));
    public static string StageDeleteJson(ulong handle, string pkCol, string pkVal, string originalRowJson) =>
        TakeUtf8(qb_session_stage_delete_json(handle, pkCol, pkVal, originalRowJson));
    public static string StageDeletePkJson(ulong handle, string schema, string table, string pkJson, string originalRowJson) =>
        TakeUtf8(qb_session_stage_delete_pk_json(handle, schema, table, pkJson, originalRowJson));
    public static string UndoJson(ulong handle) => TakeUtf8(qb_session_undo_json(handle));
    public static string UndoTableJson(ulong handle, string schema, string table) =>
        TakeUtf8(qb_session_undo_table_json(handle, schema, table));
    public static string RedoJson(ulong handle) => TakeUtf8(qb_session_redo_json(handle));
    public static string RedoTableJson(ulong handle, string schema, string table) =>
        TakeUtf8(qb_session_redo_table_json(handle, schema, table));
    public static string StagedSnapshotJson(ulong handle) => TakeUtf8(qb_session_staged_snapshot_json(handle));
    public static string StagedSnapshotTableJson(ulong handle, string schema, string table) =>
        TakeUtf8(qb_session_staged_snapshot_table_json(handle, schema, table));
    public static string PreviewSqlJson(ulong handle, string schema, string table, string safeMode) =>
        TakeUtf8(qb_session_preview_sql_json(handle, schema, table, safeMode));
    public static string CommitStagedJson(ulong handle, string schema, string table) =>
        TakeUtf8(qb_session_commit_staged_json(handle, schema, table));
    public static string CommitStagedCheckedJson(
        ulong handle, string schema, string table, string safeMode, bool confirmed, bool biometricVerified) =>
        TakeUtf8(qb_session_commit_staged_checked_json(
            handle, schema, table, safeMode, confirmed ? 1 : 0, biometricVerified ? 1 : 0));
    public static void DiscardStagedTable(ulong handle, string schema, string table) =>
        qb_session_discard_staged_table(handle, schema, table);
    public static string ExportResult(ulong resultHandle, string format, string table, string dialect) =>
        TakeUtf8(qb_export_result(resultHandle, format, table, dialect));
    public static string ImportTablePlusPlistJson(string xml) => TakeUtf8(qb_import_tableplus_plist_json(xml));
    public static string ImportConnectionUrlJson(string url, string name = "") =>
        TakeUtf8(qb_import_connection_url_json(url, name));
    public static string ImportKafkaConfigJson(string rawContent, string formatHint = "auto", string defaultName = "") =>
        TakeUtf8(qb_import_kafka_config_json(rawContent, formatHint, defaultName));
    public static string CompareSchemasJson(string sourceJson, string targetJson, string dialect = "postgres") =>
        TakeUtf8(qb_compare_schemas_json(sourceJson, targetJson, dialect));

    public static string SyncGenerateDeviceKeysJson() =>
        TakeUtf8(qb_sync_generate_device_keys_json());
    public static string SyncDeriveScopeKeyJson(string origin, string scope, string passphrase) =>
        TakeUtf8(qb_sync_derive_scope_key_json(origin, scope, passphrase));
    public static string SyncRegisterDeviceJson(string origin, string bearer, string bodyJson) =>
        TakeUtf8(qb_sync_register_device_json(origin, bearer, bodyJson));
    public static string SyncFetchWorkspaceJson(string origin, string bearer, string dskPkcs8B64 = "") =>
        TakeUtf8(qb_sync_fetch_workspace_json(origin, bearer, dskPkcs8B64));
    public static string SyncCreateOrgJson(string origin, string bearer, string name, string slug) =>
        TakeUtf8(qb_sync_create_org_json(origin, bearer, name, slug));
    public static string SyncCreateTeamJson(string origin, string bearer, string name, string slug, string orgId = "") =>
        TakeUtf8(qb_sync_create_team_json(origin, bearer, name, slug, orgId));
    public static string SyncInviteMemberJson(string origin, string bearer, string kind, string targetId, string email, string role) =>
        TakeUtf8(qb_sync_invite_member_json(origin, bearer, kind, targetId, email, role));
    public static string SyncRespondInvitationJson(string origin, string bearer, string kind, string invitationId, string action) =>
        TakeUtf8(qb_sync_respond_invitation_json(origin, bearer, kind, invitationId, action));
    public static string SyncPushConnectionJson(string origin, string bearer, string dskPkcs8B64, string reqJson) =>
        TakeUtf8(qb_sync_push_connection_json(origin, bearer, dskPkcs8B64, reqJson));
    public static string SyncPullScopeJson(string origin, string bearer, string dskPkcs8B64, string scope, string cursor = "", string scopeKeyB64 = "") =>
        TakeUtf8(qb_sync_pull_scope_json(origin, bearer, dskPkcs8B64, scope, cursor, scopeKeyB64));

    public static string SecretSetJson(string vaultDir, string ns, string account, string value) =>
        TakeUtf8(qb_secret_set_json(vaultDir, ns, account, value));
    public static string SecretGetJson(string vaultDir, string ns, string account) =>
        TakeUtf8(qb_secret_get_json(vaultDir, ns, account));
    public static string SecretDeleteJson(string vaultDir, string ns, string account) =>
        TakeUtf8(qb_secret_delete_json(vaultDir, ns, account));
    public static string SecretListAccountsJson(string vaultDir, string ns) =>
        TakeUtf8(qb_secret_list_accounts_json(vaultDir, ns));
}
