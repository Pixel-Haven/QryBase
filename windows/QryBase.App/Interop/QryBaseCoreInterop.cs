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
    private static partial nint qb_sql_beautify(string sql, string dialect);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sql_evaluate_safe_mode_json(string sql, string level, string dialect);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial ulong qb_sqlite_open(string path);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial ulong qb_postgres_open(string host, ushort port, string user, string password, string database);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial ulong qb_redis_open(string host, ushort port, string password);

    [LibraryImport(LibName)]
    public static partial void qb_session_close(ulong handle);

    [LibraryImport(LibName)]
    private static partial nint qb_session_list_databases_json(ulong handle);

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
    private static partial nint qb_session_stage_insert_json(ulong handle, string tempId, string valuesJson);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_stage_delete_json(
        ulong handle, string pkCol, string pkVal, string originalRowJson);

    [LibraryImport(LibName)]
    private static partial nint qb_session_undo_json(ulong handle);

    [LibraryImport(LibName)]
    private static partial nint qb_session_redo_json(ulong handle);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_preview_sql_json(ulong handle, string schema, string table, string safeMode);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_commit_staged_json(ulong handle, string schema, string table);

    [LibraryImport(LibName)]
    public static partial void qb_session_discard_staged(ulong handle);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_export_result(ulong resultHandle, string format, string table, string dialect);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_import_tableplus_plist_json(string xml);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_import_connection_url_json(string url, string name);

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
    public static string BeautifySql(string sql, string dialect = "postgres") => TakeUtf8(qb_sql_beautify(sql, dialect));
    public static string EvaluateSafeModeJson(string sql, string level, string dialect = "postgres") =>
        TakeUtf8(qb_sql_evaluate_safe_mode_json(sql, level, dialect));
    public static string ListDatabasesJson(ulong handle) => TakeUtf8(qb_session_list_databases_json(handle));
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
    public static string StageInsertJson(ulong handle, string tempId, string valuesJson) =>
        TakeUtf8(qb_session_stage_insert_json(handle, tempId, valuesJson));
    public static string StageDeleteJson(ulong handle, string pkCol, string pkVal, string originalRowJson) =>
        TakeUtf8(qb_session_stage_delete_json(handle, pkCol, pkVal, originalRowJson));
    public static string UndoJson(ulong handle) => TakeUtf8(qb_session_undo_json(handle));
    public static string RedoJson(ulong handle) => TakeUtf8(qb_session_redo_json(handle));
    public static string PreviewSqlJson(ulong handle, string schema, string table, string safeMode) =>
        TakeUtf8(qb_session_preview_sql_json(handle, schema, table, safeMode));
    public static string CommitStagedJson(ulong handle, string schema, string table) =>
        TakeUtf8(qb_session_commit_staged_json(handle, schema, table));
    public static string ExportResult(ulong resultHandle, string format, string table, string dialect) =>
        TakeUtf8(qb_export_result(resultHandle, format, table, dialect));
    public static string ImportTablePlusPlistJson(string xml) => TakeUtf8(qb_import_tableplus_plist_json(xml));
    public static string ImportConnectionUrlJson(string url, string name = "") =>
        TakeUtf8(qb_import_connection_url_json(url, name));
}
