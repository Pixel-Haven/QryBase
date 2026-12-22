//! Atomic safe local storage (`0600` + `fsync` + `rename`) and SQLite WAL workbench database:
//! - Connections & Settings
//! - FTS5 Query History (`Items | Queries | History`)
//! - Saved Queries in Folders
//! - Data Rewind transactional row-mutation journal (`PRD.md` §5.2 `data_rewind`)
//! - Query Insights execution telemetry & P50/P95 regression tracking (`query_insights`)
//! - Local sync scope cursors

use qb_core::{ConnectionConfig, ErrorCode, QbError, QbResult};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use uuid::Uuid;

pub mod secrets;
pub use secrets::{
    default_secret_vault_dir, delete_local_secret, list_local_secret_accounts, load_local_secret,
    save_local_secret, secret_master_key_path, secret_vault_path,
};

fn create_private_dir_all(dir: &Path) -> QbResult<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir).map_err(|e| {
        QbError::new(
            ErrorCode::StorageFailed,
            format!("create private directory: {e}"),
        )
    })
}

/// Atomically write bytes to `path` with mode `0600` (on Unix), `sync_all`, parent dir fsync, and rename.
pub fn atomic_write_0600(path: &Path, data: &[u8]) -> QbResult<()> {
    let parent_raw = path.parent().unwrap_or_else(|| Path::new("."));
    let parent = if parent_raw.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent_raw
    };
    if parent != Path::new(".") {
        create_private_dir_all(parent)?;
    }

    let tmp_name = format!(".{}.tmp.{}", Uuid::new_v4().simple(), std::process::id());
    let tmp_path = parent.join(tmp_name);

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    let mut file = opts
        .open(&tmp_path)
        .map_err(|e| QbError::new(ErrorCode::StorageFailed, format!("open temp file: {e}")))?;
    let write_res = file.write_all(data).and_then(|()| file.sync_all());
    // Always close the file handle before attempting remove_file (required on Windows).
    drop(file);
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(QbError::new(
            ErrorCode::StorageFailed,
            format!("write/fsync temp file: {e}"),
        ));
    }

    fs::rename(&tmp_path, path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        QbError::new(
            ErrorCode::StorageFailed,
            format!("atomic rename failed: {e}"),
        )
    })?;
    #[cfg(unix)]
    {
        if let Ok(dir) = fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

/// Persisted query history entry indexed by SQLite FTS5.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryHistoryEntry {
    pub id: String,
    pub connection_id: String,
    pub database_name: String,
    pub sql_text: String,
    pub duration_ms: i64,
    pub row_count: i64,
    pub succeeded: bool,
    pub executed_at: i64,
}

/// Saved SQL query stored in a folder (`Queries` tab).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedQuery {
    pub id: String,
    pub folder: String,
    pub title: String,
    pub sql_text: String,
    pub connection_id: Option<String>,
    pub updated_at: i64,
}

/// Transactional row mutation journal entry (`data_rewind`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindEntry {
    pub id: String,
    pub connection_id: String,
    pub database_name: String,
    pub table_name: String,
    pub primary_key_json: String,
    pub operation: String, // "update" | "delete" | "insert"
    pub before_json: Option<String>,
    pub after_json: Option<String>,
    pub rollback_sql: String,
    pub committed_at: i64,
}

/// Aggregated query latency telemetry (`query_insights`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryInsightSummary {
    pub fingerprint: String,
    pub sample_sql: String,
    pub run_count: usize,
    pub avg_ms: f64,
    pub p50_ms: i64,
    pub p95_ms: i64,
    pub max_ms: i64,
}

/// Local SQLite WAL workbench metadata store.
pub struct LocalStore {
    conn: Connection,
}

impl std::fmt::Debug for LocalStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LocalStore(SQLite WAL)")
    }
}

impl LocalStore {
    /// Open or create a persistent SQLite WAL database at `path` with mode `0600` enforced BEFORE
    /// SQLite writes any data (eliminating the `0644` TOCTOU permission race).
    pub fn open(path: &Path) -> QbResult<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            create_private_dir_all(parent)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            if let Ok(meta) = fs::symlink_metadata(path)
                && meta.file_type().is_symlink()
            {
                return Err(QbError::new(
                    ErrorCode::StorageFailed,
                    "refusing to open symlinked local store file",
                ));
            }
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)
            {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let meta = fs::symlink_metadata(path).map_err(|me| {
                        QbError::new(
                            ErrorCode::StorageFailed,
                            format!("stat existing store file: {me}"),
                        )
                    })?;
                    if meta.file_type().is_symlink() {
                        return Err(QbError::new(
                            ErrorCode::StorageFailed,
                            "refusing to open symlinked local store file",
                        ));
                    }
                    let existing = OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(path)
                        .map_err(|oe| {
                            QbError::new(
                                ErrorCode::StorageFailed,
                                format!("open existing store file: {oe}"),
                            )
                        })?;
                    existing
                        .set_permissions(fs::Permissions::from_mode(0o600))
                        .map_err(|pe| {
                            QbError::new(
                                ErrorCode::StorageFailed,
                                format!("chmod 0600 store file: {pe}"),
                            )
                        })?;
                }
                Err(e) => {
                    return Err(QbError::new(
                        ErrorCode::StorageFailed,
                        format!("pre-create 0600 store file: {e}"),
                    ));
                }
            }
        }
        let conn = Connection::open(path).map_err(|e| {
            QbError::new(ErrorCode::StorageFailed, format!("open sqlite store: {e}"))
        })?;
        let store = Self { conn };
        store.init_schema()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for suffix in ["-wal", "-shm"] {
                let mut sidecar = path.as_os_str().to_os_string();
                sidecar.push(suffix);
                let sidecar_path = Path::new(&sidecar);
                if let Ok(meta) = fs::symlink_metadata(sidecar_path)
                    && !meta.file_type().is_symlink()
                    && let Ok(f) = OpenOptions::new().read(true).open(sidecar_path)
                {
                    let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
                }
            }
        }
        Ok(store)
    }

    /// Open an isolated in-memory SQLite database for tests.
    pub fn open_in_memory() -> QbResult<Self> {
        let conn = Connection::open_in_memory().map_err(|e| {
            QbError::new(ErrorCode::StorageFailed, format!("open memory store: {e}"))
        })?;
        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&self) -> QbResult<()> {
        // Set `busy_timeout` FIRST so `journal_mode = WAL` waits instead of failing `SQLITE_BUSY`.
        self.conn
            .execute_batch(
                "
                PRAGMA busy_timeout = 5000;
                PRAGMA journal_mode = WAL;
                PRAGMA synchronous = NORMAL;
                PRAGMA foreign_keys = ON;
                ",
            )
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, format!("init pragmas: {e}")))?;

        let user_version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| {
                QbError::new(
                    ErrorCode::StorageFailed,
                    format!("read schema user_version: {e}"),
                )
            })?;
        if user_version > 2 {
            return Err(QbError::new(
                ErrorCode::StorageFailed,
                format!(
                    "local store schema user_version {user_version} is newer than supported version 2"
                ),
            ));
        }
        if user_version == 2 {
            return Ok(());
        }

        self.conn
            .execute_batch(
                "
                CREATE TABLE IF NOT EXISTS connections (
                    id TEXT PRIMARY KEY,
                    config_json TEXT NOT NULL,
                    updated_at INTEGER NOT NULL
                );

                CREATE TABLE IF NOT EXISTS query_history (
                    id TEXT PRIMARY KEY,
                    connection_id TEXT NOT NULL,
                    database_name TEXT NOT NULL,
                    sql_text TEXT NOT NULL,
                    duration_ms INTEGER NOT NULL,
                    row_count INTEGER NOT NULL,
                    succeeded INTEGER NOT NULL,
                    executed_at INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_query_history_executed_at
                    ON query_history (executed_at DESC);

                CREATE VIRTUAL TABLE IF NOT EXISTS query_history_fts USING fts5(
                    id UNINDEXED,
                    sql_text,
                    database_name
                );

                CREATE TABLE IF NOT EXISTS saved_queries (
                    id TEXT PRIMARY KEY,
                    folder TEXT NOT NULL,
                    title TEXT NOT NULL,
                    sql_text TEXT NOT NULL,
                    connection_id TEXT,
                    updated_at INTEGER NOT NULL
                );

                CREATE TABLE IF NOT EXISTS rewind_entries (
                    id TEXT PRIMARY KEY,
                    connection_id TEXT NOT NULL,
                    database_name TEXT NOT NULL,
                    table_name TEXT NOT NULL,
                    primary_key_json TEXT NOT NULL,
                    operation TEXT NOT NULL,
                    before_json TEXT,
                    after_json TEXT,
                    rollback_sql TEXT NOT NULL,
                    committed_at INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_rewind_entries_conn_time
                    ON rewind_entries (connection_id, committed_at DESC);

                CREATE TABLE IF NOT EXISTS query_telemetry (
                    id TEXT PRIMARY KEY,
                    connection_id TEXT NOT NULL,
                    fingerprint TEXT NOT NULL,
                    sample_sql TEXT NOT NULL,
                    duration_ms INTEGER NOT NULL,
                    executed_at INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_query_telemetry_conn
                    ON query_telemetry (connection_id);

                CREATE TABLE IF NOT EXISTS sync_cursors_v2 (
                    origin TEXT NOT NULL,
                    account_id TEXT NOT NULL,
                    scope TEXT NOT NULL,
                    epoch INTEGER NOT NULL,
                    cursor TEXT NOT NULL,
                    updated_at INTEGER NOT NULL,
                    PRIMARY KEY (origin, account_id, scope)
                );
                PRAGMA user_version = 2;
                ",
            )
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, format!("init schema: {e}")))
    }

    pub fn upsert_connection(&self, cfg: &ConnectionConfig, now_unix: i64) -> QbResult<()> {
        let json = serde_json::to_string(cfg).map_err(|e| {
            QbError::new(ErrorCode::StorageFailed, format!("encode connection: {e}"))
        })?;
        self.conn
            .execute(
                "INSERT INTO connections (id, config_json, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET config_json = excluded.config_json, updated_at = excluded.updated_at",
                params![cfg.id, json, now_unix],
            )
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, format!("save connection: {e}")))?;
        Ok(())
    }

    pub fn list_connections(&self) -> QbResult<Vec<ConnectionConfig>> {
        let mut stmt = self
            .conn
            .prepare("SELECT config_json FROM connections ORDER BY updated_at DESC")
            .map_err(|e| {
                QbError::new(
                    ErrorCode::StorageFailed,
                    format!("prepare connections: {e}"),
                )
            })?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| {
            QbError::new(ErrorCode::StorageFailed, format!("query connections: {e}"))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row.map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
            let cfg: ConnectionConfig = serde_json::from_str(&raw).map_err(|e| {
                QbError::new(ErrorCode::StorageFailed, format!("decode connection: {e}"))
            })?;
            out.push(cfg);
        }
        Ok(out)
    }

    pub fn delete_connection(&self, id: &str) -> QbResult<()> {
        let map_err = |e: rusqlite::Error| QbError::new(ErrorCode::StorageFailed, e.to_string());
        let tx = self.conn.unchecked_transaction().map_err(map_err)?;
        tx.execute("DELETE FROM connections WHERE id = ?1", params![id])
            .map_err(map_err)?;
        tx.execute(
            "DELETE FROM query_history_fts WHERE id IN (SELECT id FROM query_history WHERE connection_id = ?1)",
            params![id],
        )
        .map_err(map_err)?;
        tx.execute(
            "DELETE FROM query_history WHERE connection_id = ?1",
            params![id],
        )
        .map_err(map_err)?;
        tx.execute(
            "DELETE FROM saved_queries WHERE connection_id = ?1",
            params![id],
        )
        .map_err(map_err)?;
        tx.execute(
            "DELETE FROM rewind_entries WHERE connection_id = ?1",
            params![id],
        )
        .map_err(map_err)?;
        tx.execute(
            "DELETE FROM query_telemetry WHERE connection_id = ?1",
            params![id],
        )
        .map_err(map_err)?;
        tx.commit().map_err(map_err)?;
        Ok(())
    }

    pub fn record_history(&self, entry: &QueryHistoryEntry) -> QbResult<()> {
        let map_err = |e: rusqlite::Error| QbError::new(ErrorCode::StorageFailed, e.to_string());
        let tx = self.conn.unchecked_transaction().map_err(map_err)?;
        tx.execute(
            "INSERT INTO query_history (id, connection_id, database_name, sql_text, duration_ms, row_count, succeeded, executed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                entry.id,
                entry.connection_id,
                entry.database_name,
                entry.sql_text,
                entry.duration_ms,
                entry.row_count,
                i32::from(entry.succeeded),
                entry.executed_at
            ],
        )
        .map_err(map_err)?;
        tx.execute(
            "INSERT INTO query_history_fts (id, sql_text, database_name) VALUES (?1, ?2, ?3)",
            params![entry.id, entry.sql_text, entry.database_name],
        )
        .map_err(map_err)?;

        // Record normalized latency telemetry ONLY for successful queries so syntax errors don't
        // skew P50/P95 insights.
        if entry.succeeded {
            let fp = normalize_sql_fingerprint(&entry.sql_text);
            tx.execute(
                "INSERT INTO query_telemetry (id, connection_id, fingerprint, sample_sql, duration_ms, executed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    Uuid::new_v4().to_string(),
                    entry.connection_id,
                    fp,
                    entry.sql_text,
                    entry.duration_ms,
                    entry.executed_at
                ],
            )
            .map_err(map_err)?;
        }

        // `tx` rolls back automatically on drop if commit fails, never leaving a wedged transaction.
        tx.commit().map_err(map_err)?;
        Ok(())
    }

    /// Full-text search across Query History using SQLite FTS5.
    pub fn search_history(&self, query: &str, limit: usize) -> QbResult<Vec<QueryHistoryEntry>> {
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut out = Vec::new();
        let trimmed = query.trim();
        if trimmed.is_empty() {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, connection_id, database_name, sql_text, duration_ms, row_count, succeeded, executed_at
                     FROM query_history ORDER BY executed_at DESC LIMIT ?1",
                )
                .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
            let rows = stmt
                .query_map(params![limit_i64], map_history_row)
                .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?);
            }
        } else {
            let fts_query = sanitize_fts5_query(trimmed);
            if fts_query.is_empty() {
                return Ok(out);
            }
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT h.id, h.connection_id, h.database_name, h.sql_text, h.duration_ms, h.row_count, h.succeeded, h.executed_at
                     FROM query_history h
                     JOIN query_history_fts f ON f.id = h.id
                     WHERE query_history_fts MATCH ?1
                     ORDER BY h.executed_at DESC
                     LIMIT ?2",
                )
                .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
            let rows = stmt
                .query_map(params![fts_query, limit_i64], map_history_row)
                .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?);
            }
        }
        Ok(out)
    }

    pub fn upsert_saved_query(&self, q: &SavedQuery) -> QbResult<()> {
        self.conn
            .execute(
                "INSERT INTO saved_queries (id, folder, title, sql_text, connection_id, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET folder=excluded.folder, title=excluded.title, sql_text=excluded.sql_text, connection_id=excluded.connection_id, updated_at=excluded.updated_at",
                params![q.id, q.folder, q.title, q.sql_text, q.connection_id, q.updated_at],
            )
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        Ok(())
    }

    pub fn list_saved_queries(&self) -> QbResult<Vec<SavedQuery>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, folder, title, sql_text, connection_id, updated_at FROM saved_queries ORDER BY folder, title")
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SavedQuery {
                    id: r.get(0)?,
                    folder: r.get(1)?,
                    title: r.get(2)?,
                    sql_text: r.get(3)?,
                    connection_id: r.get(4)?,
                    updated_at: r.get(5)?,
                })
            })
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?);
        }
        Ok(out)
    }

    pub fn record_rewind(&self, entry: &RewindEntry) -> QbResult<()> {
        self.conn
            .execute(
                "INSERT INTO rewind_entries (id, connection_id, database_name, table_name, primary_key_json, operation, before_json, after_json, rollback_sql, committed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    entry.id,
                    entry.connection_id,
                    entry.database_name,
                    entry.table_name,
                    entry.primary_key_json,
                    entry.operation,
                    entry.before_json,
                    entry.after_json,
                    entry.rollback_sql,
                    entry.committed_at
                ],
            )
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        Ok(())
    }

    pub fn list_rewind_entries(
        &self,
        connection_id: &str,
        limit: usize,
    ) -> QbResult<Vec<RewindEntry>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, connection_id, database_name, table_name, primary_key_json, operation, before_json, after_json, rollback_sql, committed_at
                 FROM rewind_entries WHERE connection_id = ?1 ORDER BY committed_at DESC LIMIT ?2",
            )
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt
            .query_map(params![connection_id, limit_i64], |r| {
                Ok(RewindEntry {
                    id: r.get(0)?,
                    connection_id: r.get(1)?,
                    database_name: r.get(2)?,
                    table_name: r.get(3)?,
                    primary_key_json: r.get(4)?,
                    operation: r.get(5)?,
                    before_json: r.get(6)?,
                    after_json: r.get(7)?,
                    rollback_sql: r.get(8)?,
                    committed_at: r.get(9)?,
                })
            })
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?);
        }
        Ok(out)
    }

    /// Compute P50/P95/max latency insights grouped by normalized query fingerprint (`query_insights`).
    pub fn query_insights(&self, connection_id: &str) -> QbResult<Vec<QueryInsightSummary>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT fingerprint, sample_sql, duration_ms FROM query_telemetry WHERE connection_id = ?1",
            )
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        let rows = stmt
            .query_map(params![connection_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;

        let mut grouped: std::collections::BTreeMap<String, (String, Vec<i64>)> =
            std::collections::BTreeMap::new();
        for row in rows {
            let (fp, sample, dur) =
                row.map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
            grouped
                .entry(fp)
                .and_modify(|(_, v)| v.push(dur))
                .or_insert_with(|| (sample, vec![dur]));
        }

        let mut summaries = Vec::with_capacity(grouped.len());
        for (fingerprint, (sample_sql, mut durs)) in grouped {
            durs.sort_unstable();
            let run_count = durs.len();
            let sum: i128 = durs.iter().map(|&d| i128::from(d)).sum();
            let avg_ms = sum as f64 / (run_count.max(1) as f64);
            let p50_ms = durs[run_count / 2];
            let p95_idx = ((run_count as f64) * 0.95).floor() as usize;
            let p95_ms = durs[p95_idx.min(run_count - 1)];
            let max_ms = *durs.last().unwrap_or(&0);
            summaries.push(QueryInsightSummary {
                fingerprint,
                sample_sql,
                run_count,
                avg_ms,
                p50_ms,
                p95_ms,
                max_ms,
            });
        }
        summaries.sort_by_key(|a| std::cmp::Reverse(a.p95_ms));
        Ok(summaries)
    }

    pub fn save_sync_cursor(
        &self,
        origin: &str,
        account_id: &str,
        scope: &str,
        epoch: i64,
        cursor: &str,
        now_unix: i64,
    ) -> QbResult<()> {
        if epoch < 1
            || origin.trim().is_empty()
            || account_id.trim().is_empty()
            || scope.trim().is_empty()
            || cursor.trim().is_empty()
        {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "save_sync_cursor requires epoch >= 1 and non-empty origin, account_id, scope, cursor",
            ));
        }
        let affected = self
            .conn
            .execute(
                "INSERT INTO sync_cursors_v2 (origin, account_id, scope, epoch, cursor, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(origin, account_id, scope)
                 DO UPDATE SET epoch=excluded.epoch, cursor=excluded.cursor, updated_at=excluded.updated_at
                 WHERE excluded.epoch >= sync_cursors_v2.epoch",
                params![origin, account_id, scope, epoch, cursor, now_unix],
            )
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        if affected == 0 {
            return Err(QbError::new(
                ErrorCode::Conflict,
                "refused to downgrade sync cursor to a lower epoch",
            ));
        }
        Ok(())
    }

    pub fn get_sync_cursor(
        &self,
        origin: &str,
        account_id: &str,
        scope: &str,
    ) -> QbResult<Option<(i64, String)>> {
        self.conn
            .query_row(
                "SELECT epoch, cursor FROM sync_cursors_v2
                 WHERE origin = ?1 AND account_id = ?2 AND scope = ?3",
                params![origin, account_id, scope],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))
    }

    pub fn delete_sync_cursor(&self, origin: &str, account_id: &str, scope: &str) -> QbResult<()> {
        self.conn
            .execute(
                "DELETE FROM sync_cursors_v2 WHERE origin = ?1 AND account_id = ?2 AND scope = ?3",
                params![origin, account_id, scope],
            )
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        Ok(())
    }

    pub fn clear_account_sync_cursors(&self, origin: &str, account_id: &str) -> QbResult<()> {
        self.conn
            .execute(
                "DELETE FROM sync_cursors_v2 WHERE origin = ?1 AND account_id = ?2",
                params![origin, account_id],
            )
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        Ok(())
    }
}

fn map_history_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<QueryHistoryEntry> {
    Ok(QueryHistoryEntry {
        id: r.get(0)?,
        connection_id: r.get(1)?,
        database_name: r.get(2)?,
        sql_text: r.get(3)?,
        duration_ms: r.get(4)?,
        row_count: r.get(5)?,
        succeeded: r.get::<_, i32>(6)? != 0,
        executed_at: r.get(7)?,
    })
}

/// Normalize SQL into a parameterized query fingerprint (`'...'` and numbers replaced by `?`)
/// so queries with different literal values group cleanly without duplicating PII in telemetry.
fn normalize_sql_fingerprint(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;
    let mut prev_ws = true;

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
            i += 1;
        } else if b == b'\'' {
            // Parameterize single-quoted SQL string literal as `?`.
            i += 1;
            while i < len {
                if bytes[i] == b'\'' {
                    i += 1;
                    if i < len && bytes[i] == b'\'' {
                        i += 1;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            out.push('?');
            prev_ws = false;
        } else if b.is_ascii_digit()
            && (out.is_empty()
                || !out
                    .as_bytes()
                    .last()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_'))
        {
            while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            out.push('?');
            prev_ws = false;
        } else if let Some(ch) = sql.get(i..).and_then(|s| s.chars().next()) {
            out.push(ch.to_ascii_lowercase());
            prev_ws = false;
            i += ch.len_utf8();
        } else {
            i += 1;
        }
    }
    out.trim_end().to_owned()
}

/// Quote whitespace-separated terms for SQLite FTS5 MATCH so punctuation (`@`, `-`, `*`, `:`, `"`)
/// is treated as literal search text and NUL bytes cannot cause FTS5 errors.
fn sanitize_fts5_query(raw: &str) -> String {
    raw.replace('\0', "")
        .split_whitespace()
        .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use qb_core::{AiPrivacyPolicy, EngineKind, EnvironmentKind, SafeModeLevel, TlsMode};

    #[test]
    fn atomic_write_and_sqlite_fts5_rewind_insights() {
        let dir = tempfile::tempdir().unwrap();
        let secret_file = dir.path().join("settings.json");
        atomic_write_0600(&secret_file, br#"{"theme":"pure-neutral-dark"}"#).unwrap();
        assert_eq!(
            fs::read_to_string(&secret_file).unwrap(),
            r#"{"theme":"pure-neutral-dark"}"#
        );

        let store = LocalStore::open_in_memory().unwrap();
        store
            .upsert_connection(
                &ConnectionConfig {
                    id: "conn-1".to_owned(),
                    name: "PixelHaven Prod".to_owned(),
                    engine: EngineKind::Postgres,
                    environment: EnvironmentKind::Production,
                    host: "10.0.4.12".to_owned(),
                    port: 5432,
                    database: Some("billing".to_owned()),
                    username: Some("postgres".to_owned()),
                    file_path: None,
                    tls_mode: TlsMode::VerifyFull,
                    tls_ca_path: None,
                    ssh: None,
                    safe_mode: SafeModeLevel::Guarded,
                    ai_policy: AiPrivacyPolicy::Ask,
                    folder: Some("PRODUCTION".to_owned()),
                    tags: vec!["prod".to_owned()],
                    favorite: true,
                    secret_envelope_id: None,
                    read_only: false,
                },
                1_700_000_000,
            )
            .unwrap();
        assert_eq!(store.list_connections().unwrap().len(), 1);

        for (idx, dur) in [12i64, 18, 95].iter().enumerate() {
            store
                .record_history(&QueryHistoryEntry {
                    id: format!("h-{idx}"),
                    connection_id: "conn-1".to_owned(),
                    database_name: "billing".to_owned(),
                    sql_text: "SELECT email, revenue FROM invoices WHERE status = 'paid';"
                        .to_owned(),
                    duration_ms: *dur,
                    row_count: 42,
                    succeeded: true,
                    executed_at: 1_700_000_000 + idx as i64,
                })
                .unwrap();
        }

        let hits = store.search_history("invoices", 10).unwrap();
        assert_eq!(hits.len(), 3);

        // Special FTS5 characters (@, -, *, quotes) must never fail with FTS5 syntax errors.
        store
            .record_history(&QueryHistoryEntry {
                id: "h-special".to_owned(),
                connection_id: "conn-1".to_owned(),
                database_name: "billing".to_owned(),
                sql_text: "SELECT * FROM users WHERE email = 'maya@pixelhaven.dev' AND id = '019ae6e1-d1af';"
                    .to_owned(),
                duration_ms: 5,
                row_count: 1,
                succeeded: true,
                executed_at: 1_700_000_100,
            })
            .unwrap();
        assert_eq!(
            store
                .search_history("maya@pixelhaven.dev", 10)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(store.search_history("019ae6e1-d1af", 10).unwrap().len(), 1);
        assert_eq!(
            store
                .search_history("SELECT * \"users\"", 10)
                .unwrap()
                .len(),
            1
        );

        let insights = store.query_insights("conn-1").unwrap();
        assert_eq!(insights.len(), 2);
        let inv = insights
            .iter()
            .find(|i| i.sample_sql.contains("invoices"))
            .unwrap();
        assert_eq!(inv.run_count, 3);
        assert_eq!(inv.p95_ms, 95);
    }
}
