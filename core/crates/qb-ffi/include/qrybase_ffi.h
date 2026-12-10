#ifndef QRYBASE_FFI_H
#define QRYBASE_FFI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

void qb_string_free(char *ptr);
char *qb_core_version(void);

char *qb_sql_highlight_tokens_json(const char *sql, const char *dialect);
char *qb_sql_split_statements_json(const char *sql, const char *dialect);
char *qb_sql_beautify(const char *sql, const char *dialect);
char *qb_sql_evaluate_safe_mode_json(const char *sql, const char *level, const char *dialect);
char *qb_sql_complete_json(const char *sql, size_t cursor_byte, const char *tables_json, const char *dialect);

uint64_t qb_sqlite_open(const char *path);
uint64_t qb_postgres_open(const char *host, uint16_t port, const char *user, const char *password, const char *database);
void qb_session_close(uint64_t handle);

char *qb_session_list_databases_json(uint64_t handle);
char *qb_session_introspect_schema_json(uint64_t handle, const char *schema);
char *qb_session_execute_query_json(uint64_t handle, const char *sql, size_t max_rows);

char *qb_cursor_fetch_viewport_json(uint64_t result_handle, size_t row_start, size_t row_count);
void qb_cursor_free(uint64_t result_handle);

char *qb_session_stage_edit_json(
    uint64_t handle,
    const char *pk_col,
    const char *pk_val,
    const char *col,
    const char *old_val,
    const char *new_val
);
char *qb_session_preview_sql_json(uint64_t handle, const char *schema, const char *table, const char *safe_mode);
char *qb_session_commit_staged_json(uint64_t handle, const char *schema, const char *table);
void qb_session_discard_staged(uint64_t handle);

char *qb_export_result(uint64_t result_handle, const char *format, const char *table, const char *dialect);
char *qb_import_tableplus_plist_json(const char *xml);
char *qb_compare_schemas_json(const char *source_json, const char *target_json, const char *dialect);

#ifdef __cplusplus
}
#endif

#endif /* QRYBASE_FFI_H */
