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

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sql_beautify(string sql, string dialect);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_sql_evaluate_safe_mode_json(string sql, string level, string dialect);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial ulong qb_sqlite_open(string path);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    public static partial ulong qb_postgres_open(string host, ushort port, string user, string password, string database);

    [LibraryImport(LibName)]
    public static partial void qb_session_close(ulong handle);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_introspect_schema_json(ulong handle, string schema);

    [LibraryImport(LibName, StringMarshalling = StringMarshalling.Utf8)]
    private static partial nint qb_session_execute_query_json(ulong handle, string sql, nuint maxRows);

    [LibraryImport(LibName)]
    private static partial nint qb_cursor_fetch_viewport_json(ulong resultHandle, nuint rowStart, nuint rowCount);

    [LibraryImport(LibName)]
    public static partial void qb_cursor_free(ulong resultHandle);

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
    public static string BeautifySql(string sql, string dialect = "postgres") => TakeUtf8(qb_sql_beautify(sql, dialect));
    public static string EvaluateSafeModeJson(string sql, string level, string dialect = "postgres") =>
        TakeUtf8(qb_sql_evaluate_safe_mode_json(sql, level, dialect));
    public static string IntrospectSchemaJson(ulong handle, string schema = "public") =>
        TakeUtf8(qb_session_introspect_schema_json(handle, schema));
    public static string ExecuteQueryJson(ulong handle, string sql, nuint maxRows = 500) =>
        TakeUtf8(qb_session_execute_query_json(handle, sql, maxRows));
    public static string FetchViewportJson(ulong resultHandle, nuint rowStart, nuint rowCount) =>
        TakeUtf8(qb_cursor_fetch_viewport_json(resultHandle, rowStart, rowCount));
}
