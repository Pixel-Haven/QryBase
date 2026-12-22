#ifndef QRYBASE_FFI_H
#define QRYBASE_FFI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

void qb_string_free(char *ptr);
char *qb_core_version(void);
char *qb_last_error(void);

char *qb_sql_highlight_tokens_json(const char *sql, const char *dialect);
char *qb_sql_split_statements_json(const char *sql, const char *dialect);
char *qb_sql_statement_at_cursor_json(const char *sql, size_t cursor_byte, const char *dialect);
char *qb_sql_beautify(const char *sql, const char *dialect);
char *qb_sql_evaluate_safe_mode_json(const char *sql, const char *level, const char *dialect);
char *qb_sql_evaluate_redis_safe_mode_json(const char *command, const char *level);
char *qb_sql_evaluate_kafka_safe_mode_json(const char *command, const char *level);
char *qb_sql_complete_json(const char *sql, size_t cursor_byte, const char *tables_json, const char *dialect);

uint64_t qb_sqlite_open(const char *path);
uint64_t qb_sqlite_open_read_only(const char *path);
uint64_t qb_postgres_open(const char *host, uint16_t port, const char *user, const char *password, const char *database);
uint64_t qb_postgres_open_tls(
    const char *host,
    uint16_t port,
    const char *user,
    const char *password,
    const char *database,
    const char *tls_mode,
    const char *ca_pem_path
);
uint64_t qb_mysql_open_tls(
    const char *host,
    uint16_t port,
    const char *user,
    const char *password,
    const char *database,
    const char *tls_mode,
    const char *ca_pem_path
);
uint64_t qb_redis_open(const char *host, uint16_t port, const char *password);
uint64_t qb_redis_open_tls(
    const char *host,
    uint16_t port,
    const char *username,
    const char *password,
    const char *tls_mode,
    const char *ca_pem_path
);
uint64_t qb_kafka_open_tls(
    const char *host,
    uint16_t port,
    const char *username,
    const char *password,
    const char *sasl_mechanism,
    const char *tls_mode,
    const char *ca_pem_path
);
void qb_session_close(uint64_t handle);

char *qb_session_list_databases_json(uint64_t handle);
char *qb_session_create_database_json(uint64_t handle, const char *name, const char *encoding, const char *collation);
char *qb_session_server_info_json(uint64_t handle);
char *qb_session_list_schemas_json(uint64_t handle);
char *qb_session_introspect_schema_json(uint64_t handle, const char *schema);
char *qb_session_execute_query_json(uint64_t handle, const char *sql, size_t max_rows);
char *qb_session_build_browse_sql_json(
    uint64_t handle,
    const char *schema,
    const char *table,
    const char *filters_json,
    const char *raw_where,
    const char *order_col,
    int order_desc,
    size_t limit,
    size_t offset
);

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
char *qb_session_stage_edit_pk_json(
    uint64_t handle,
    const char *schema,
    const char *table,
    const char *pk_json,
    const char *col,
    const char *old_val,
    int old_is_null,
    const char *new_val,
    int new_is_null
);
char *qb_session_stage_insert_json(uint64_t handle, const char *temp_id, const char *values_json);
char *qb_session_stage_insert_table_json(
    uint64_t handle,
    const char *schema,
    const char *table,
    const char *temp_id,
    const char *values_json
);
char *qb_session_stage_delete_json(
    uint64_t handle,
    const char *pk_col,
    const char *pk_val,
    const char *original_row_json
);
char *qb_session_stage_delete_pk_json(
    uint64_t handle,
    const char *schema,
    const char *table,
    const char *pk_json,
    const char *original_row_json
);
char *qb_session_undo_json(uint64_t handle);
char *qb_session_undo_table_json(uint64_t handle, const char *schema, const char *table);
char *qb_session_redo_json(uint64_t handle);
char *qb_session_redo_table_json(uint64_t handle, const char *schema, const char *table);
char *qb_session_staged_snapshot_json(uint64_t handle);
char *qb_session_staged_snapshot_table_json(uint64_t handle, const char *schema, const char *table);
char *qb_session_preview_sql_json(uint64_t handle, const char *schema, const char *table, const char *safe_mode);
char *qb_session_commit_staged_json(uint64_t handle, const char *schema, const char *table);
char *qb_session_commit_staged_checked_json(
    uint64_t handle,
    const char *schema,
    const char *table,
    const char *safe_mode,
    int confirmed,
    int biometric_verified
);
void qb_session_discard_staged(uint64_t handle);
void qb_session_discard_staged_table(uint64_t handle, const char *schema, const char *table);

char *qb_export_result(uint64_t result_handle, const char *format, const char *table, const char *dialect);
char *qb_import_tableplus_plist_json(const char *xml);
char *qb_import_connection_url_json(const char *url, const char *name);
char *qb_import_kafka_config_json(const char *raw_content, const char *format_hint, const char *default_name);
char *qb_compare_schemas_json(const char *source_json, const char *target_json, const char *dialect);

char *qb_ai_complete_json(const char *req_json);
char *qb_ai_oauth_start_json(const char *provider, const char *client_id, const char *client_secret);
char *qb_ai_oauth_wait_json(uint64_t flow_id, uint64_t timeout_secs);
void qb_ai_oauth_cancel(uint64_t flow_id);
char *qb_ai_oauth_refresh_json(
    const char *provider,
    const char *client_id,
    const char *client_secret,
    const char *refresh_token
);

char *qb_sync_generate_device_keys_json(void);
char *qb_sync_derive_scope_key_json(const char *origin, const char *scope, const char *passphrase);
char *qb_sync_register_device_json(const char *origin, const char *bearer, const char *body_json);
char *qb_sync_fetch_workspace_json(const char *origin, const char *bearer, const char *dsk_pkcs8_b64);
char *qb_sync_create_org_json(const char *origin, const char *bearer, const char *name, const char *slug);
char *qb_sync_create_team_json(
    const char *origin,
    const char *bearer,
    const char *name,
    const char *slug,
    const char *org_id
);
char *qb_sync_invite_member_json(
    const char *origin,
    const char *bearer,
    const char *kind,
    const char *target_id,
    const char *email,
    const char *role
);
char *qb_sync_respond_invitation_json(
    const char *origin,
    const char *bearer,
    const char *kind,
    const char *invitation_id,
    const char *action
);
char *qb_sync_push_connection_json(
    const char *origin,
    const char *bearer,
    const char *dsk_pkcs8_b64,
    const char *req_json
);
char *qb_sync_pull_scope_json(
    const char *origin,
    const char *bearer,
    const char *dsk_pkcs8_b64,
    const char *scope,
    const char *cursor,
    const char *scope_key_b64
);

char *qb_secret_set_json(const char *vault_dir, const char *namespace_name, const char *account, const char *value);
char *qb_secret_get_json(const char *vault_dir, const char *namespace_name, const char *account);
char *qb_secret_delete_json(const char *vault_dir, const char *namespace_name, const char *account);
char *qb_secret_list_accounts_json(const char *vault_dir, const char *namespace_name);

#ifdef __cplusplus
}
#endif

#endif /* QRYBASE_FFI_H */
