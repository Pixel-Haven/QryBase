//! Schema and data diff engine generating reviewable SQL migration scripts (`compare_sync`).

use qb_core::{ColumnInfo, ForeignKeyInfo, TableInfo};
use qb_sql::{
    SqlDialect, SqlTokenKind, is_closed_block_comment, is_closed_quoted_identifier,
    is_closed_string_literal, quote_identifier, tokenize,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Schema difference item between a source (desired) and target (existing) schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SchemaDiffItem {
    CreateTable {
        table: String,
    },
    DropTable {
        table: String,
    },
    AddColumn {
        table: String,
        column: ColumnInfo,
    },
    DropColumn {
        table: String,
        column: String,
    },
    AlterColumnType {
        table: String,
        column: String,
        from_type: String,
        to_type: String,
    },
    AlterColumnNullability {
        table: String,
        column: String,
        nullable: bool,
    },
    AlterColumnDefault {
        table: String,
        column: String,
        default_expr: Option<String>,
    },
    CreateIndex {
        table: String,
        index: String,
    },
    DropIndex {
        table: String,
        index: String,
    },
}

/// Complete comparison plan with reviewable executable SQL migration statements and advisory warnings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaDiffPlan {
    pub items: Vec<SchemaDiffItem>,
    pub migration_sql: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

fn table_key(t: &TableInfo) -> (String, String) {
    (t.schema.clone(), t.name.clone())
}

fn qualify_table(schema: &str, name: &str, dialect: SqlDialect) -> String {
    if !schema.is_empty() && dialect != SqlDialect::Sqlite {
        format!(
            "{}.{}",
            quote_identifier(schema, dialect),
            quote_identifier(name, dialect)
        )
    } else {
        quote_identifier(name, dialect)
    }
}

fn display_table(schema: &str, name: &str, dialect: SqlDialect) -> String {
    if !schema.is_empty() && dialect != SqlDialect::Sqlite && schema != "public" {
        format!("{schema}.{name}")
    } else {
        name.to_owned()
    }
}

/// Strip ASCII control characters, comments, unclosed literals, top-level commas, unbalanced
/// parentheses, and stacked statements from SQL type/default fragments while preserving quoted
/// literals (such as `';'`, `N'active'`, `E'\n'`, `$$x$$`) and parenthesized lists (`numeric(10, 2)`).
fn sanitize_ddl_fragment(raw: &str, dialect: SqlDialect) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut out = String::with_capacity(cleaned.len());
    let mut last_end = 0usize;
    let mut need_space = false;
    let mut paren_depth = 0usize;
    let mut prev_was_dot = false;

    for tok in tokenize(&cleaned, dialect) {
        let slice = tok.slice(&cleaned);
        match tok.kind {
            SqlTokenKind::Punctuation if slice == ";" => break,
            SqlTokenKind::Punctuation if slice == "(" => {
                paren_depth += 1;
            }
            SqlTokenKind::Punctuation if slice == ")" => {
                if paren_depth == 0 {
                    break;
                }
                paren_depth -= 1;
            }
            SqlTokenKind::Punctuation if slice == "," && paren_depth == 0 => {
                // Reject semicolon-free multi-action DDL injection (e.g. `'guest', DROP COLUMN ...`).
                break;
            }
            SqlTokenKind::Comment => {
                // Reject block comments (including MySQL executable `/*!` / `/*M!`) and line comments.
                if slice.starts_with("/*") && !is_closed_block_comment(slice, dialect) {
                    break;
                }
                need_space = !out.is_empty();
                last_end = tok.byte_end;
                continue;
            }
            SqlTokenKind::StringLiteral => {
                if !is_closed_string_literal(slice, dialect) {
                    break;
                }
            }
            SqlTokenKind::Identifier
                if (slice.starts_with('"')
                    || slice.starts_with('`')
                    || slice.starts_with('[')
                    || (matches!(dialect, SqlDialect::Postgres | SqlDialect::Duckdb)
                        && (slice.starts_with("U&\"") || slice.starts_with("u&\""))))
                    && !is_closed_quoted_identifier(slice, dialect) =>
            {
                break;
            }
            SqlTokenKind::Keyword | SqlTokenKind::Identifier
                if dialect == SqlDialect::Mssql
                    && paren_depth == 0
                    && !prev_was_dot
                    && !slice.starts_with(['"', '['])
                    && matches!(
                        slice.to_ascii_uppercase().as_str(),
                        "DROP"
                            | "TRUNCATE"
                            | "SHUTDOWN"
                            | "KILL"
                            | "RECONFIGURE"
                            | "SETUSER"
                            | "OPEN"
                            | "CLOSE"
                            | "DEALLOCATE"
                            | "FETCH"
                            | "ADD"
                            | "COPY"
                            | "RENAME"
                            | "DELETE"
                            | "UPDATE"
                            | "INSERT"
                            | "MERGE"
                            | "WRITETEXT"
                            | "UPDATETEXT"
                            | "USE"
                            | "SET"
                            | "ALTER"
                            | "CREATE"
                            | "GRANT"
                            | "REVOKE"
                            | "DENY"
                            | "DISABLE"
                            | "ENABLE"
                            | "EXEC"
                            | "EXECUTE"
                            | "DBCC"
                            | "BULK"
                            | "BACKUP"
                            | "RESTORE"
                            | "SELECT"
                            | "DECLARE"
                            | "WAITFOR"
                            | "OPENROWSET"
                            | "OPENQUERY"
                            | "OPENDATASOURCE"
                            | "OPENXML"
                            | "RECEIVE"
                            | "SEND"
                            | "REVERT"
                            | "CHECKPOINT"
                            | "READTEXT"
                            | "IF"
                            | "WHILE"
                            | "RETURN"
                            | "GOTO"
                            | "PRINT"
                            | "RAISERROR"
                            | "THROW"
                            | "SAVE"
                            | "BREAK"
                            | "CONTINUE"
                            | "MOVE"
                            | "GO"
                            | "WITH"
                            | "BEGIN"
                            | "COMMIT"
                            | "ROLLBACK"
                    ) =>
            {
                // Reject semicolon-free T-SQL stacked statement injection inside type/default fragments.
                break;
            }
            SqlTokenKind::Whitespace => {
                if !out.is_empty() {
                    need_space = true;
                }
                last_end = tok.byte_end;
                continue;
            }
            _ => {}
        }
        if need_space || (tok.byte_start > last_end && !out.is_empty()) {
            out.push(' ');
        }
        out.push_str(slice);
        prev_was_dot = tok.kind == SqlTokenKind::Punctuation && slice == ".";
        need_space = false;
        last_end = tok.byte_end;
    }
    if paren_depth != 0 {
        return String::new();
    }
    out.trim().to_owned()
}

fn sanitize_on_delete_action(raw: &str) -> Option<&'static str> {
    let normalized = raw
        .split_whitespace()
        .map(str::to_ascii_uppercase)
        .collect::<Vec<_>>()
        .join(" ");
    match normalized.as_str() {
        "NO ACTION" => Some("NO ACTION"),
        "RESTRICT" => Some("RESTRICT"),
        "CASCADE" => Some("CASCADE"),
        "SET NULL" => Some("SET NULL"),
        "SET DEFAULT" => Some("SET DEFAULT"),
        _ => None,
    }
}

type TableKey = (String, String);
type CycleEdge = (TableKey, TableKey);

struct GroupedFk {
    name: String,
    ref_schema: String,
    ref_table: String,
    columns: Vec<String>,
    ref_columns: Vec<String>,
    on_delete: Option<&'static str>,
}

fn group_foreign_keys(tbl: &TableInfo) -> Vec<GroupedFk> {
    let mut order: Vec<(String, String, String, usize)> = Vec::new();
    let mut grouped: BTreeMap<(String, String, String, usize), GroupedFk> = BTreeMap::new();
    for (idx, fk) in tbl.foreign_keys.iter().enumerate() {
        if fk.column.is_empty() || fk.ref_table.is_empty() || fk.ref_column.is_empty() {
            continue;
        }
        let ref_schema = if fk.ref_schema.is_empty() {
            tbl.schema.clone()
        } else {
            fk.ref_schema.clone()
        };
        let unnamed_disambiguator = if fk.name.is_empty() { idx + 1 } else { 0 };
        let key = (
            fk.name.clone(),
            ref_schema.clone(),
            fk.ref_table.clone(),
            unnamed_disambiguator,
        );
        let entry = grouped.entry(key.clone()).or_insert_with(|| {
            order.push(key);
            GroupedFk {
                name: fk.name.clone(),
                ref_schema,
                ref_table: fk.ref_table.clone(),
                columns: Vec::new(),
                ref_columns: Vec::new(),
                on_delete: fk.on_delete.as_deref().and_then(sanitize_on_delete_action),
            }
        });
        entry.columns.push(fk.column.clone());
        entry.ref_columns.push(fk.ref_column.clone());
        if entry.on_delete.is_none() {
            entry.on_delete = fk.on_delete.as_deref().and_then(sanitize_on_delete_action);
        }
    }
    order
        .into_iter()
        .filter_map(|k| grouped.remove(&k))
        .collect()
}

fn format_fk_clause(fk: &GroupedFk, dialect: SqlDialect) -> String {
    let ref_tbl = qualify_table(&fk.ref_schema, &fk.ref_table, dialect);
    let cols: Vec<String> = fk
        .columns
        .iter()
        .map(|c| quote_identifier(c, dialect))
        .collect();
    let ref_cols: Vec<String> = fk
        .ref_columns
        .iter()
        .map(|c| quote_identifier(c, dialect))
        .collect();
    let mut fk_sql = String::new();
    if !fk.name.is_empty() {
        fk_sql.push_str(&format!(
            "CONSTRAINT {} ",
            quote_identifier(&fk.name, dialect)
        ));
    }
    fk_sql.push_str(&format!(
        "FOREIGN KEY ({}) REFERENCES {ref_tbl} ({})",
        cols.join(", "),
        ref_cols.join(", ")
    ));
    if let Some(on_del) = fk.on_delete {
        fk_sql.push_str(&format!(" ON DELETE {on_del}"));
    }
    fk_sql
}

/// Topologically order tables by foreign-key dependencies (parents before children),
/// returning any `(child_key, parent_key)` back-edges that participate in mutual FK cycles.
fn topo_order_tables<'a>(tables: &[&'a TableInfo]) -> (Vec<&'a TableInfo>, BTreeSet<CycleEdge>) {
    let by_key: BTreeMap<TableKey, &'a TableInfo> =
        tables.iter().map(|t| (table_key(t), *t)).collect();
    let mut visited = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    let mut cycle_edges = BTreeSet::new();
    let mut ordered = Vec::with_capacity(tables.len());

    fn dfs<'a>(
        key: &TableKey,
        by_key: &BTreeMap<TableKey, &'a TableInfo>,
        visited: &mut BTreeSet<TableKey>,
        visiting: &mut BTreeSet<TableKey>,
        cycle_edges: &mut BTreeSet<CycleEdge>,
        ordered: &mut Vec<&'a TableInfo>,
    ) {
        if visited.contains(key) || visiting.contains(key) {
            return;
        }
        visiting.insert(key.clone());
        if let Some(tbl) = by_key.get(key) {
            for fk in &tbl.foreign_keys {
                let ref_schema = if fk.ref_schema.is_empty() {
                    tbl.schema.clone()
                } else {
                    fk.ref_schema.clone()
                };
                let parent_key = (ref_schema, fk.ref_table.clone());
                if &parent_key != key && by_key.contains_key(&parent_key) {
                    if visiting.contains(&parent_key) {
                        cycle_edges.insert((key.clone(), parent_key));
                    } else {
                        dfs(&parent_key, by_key, visited, visiting, cycle_edges, ordered);
                    }
                }
            }
            ordered.push(*tbl);
        }
        visiting.remove(key);
        visited.insert(key.clone());
    }

    for key in by_key.keys() {
        dfs(
            key,
            &by_key,
            &mut visited,
            &mut visiting,
            &mut cycle_edges,
            &mut ordered,
        );
    }
    (ordered, cycle_edges)
}

fn drop_index_sql(schema: &str, table: &str, idx_name: &str, dialect: SqlDialect) -> String {
    let q_idx = quote_identifier(idx_name, dialect);
    match dialect {
        SqlDialect::Mysql | SqlDialect::Mssql => {
            let q_tbl = qualify_table(schema, table, dialect);
            format!("DROP INDEX {q_idx} ON {q_tbl};")
        }
        SqlDialect::Postgres | SqlDialect::Duckdb => {
            format!("DROP INDEX {};", qualify_table(schema, idx_name, dialect))
        }
        SqlDialect::Clickhouse => {
            let q_tbl = qualify_table(schema, table, dialect);
            format!("ALTER TABLE {q_tbl} DROP INDEX {q_idx};")
        }
        _ => format!("DROP INDEX {q_idx};"),
    }
}

fn fk_names_for_edge(tbl: &TableInfo, parent_key: &TableKey) -> Vec<ForeignKeyInfo> {
    tbl.foreign_keys
        .iter()
        .filter(|fk| {
            let rs = if fk.ref_schema.is_empty() {
                tbl.schema.as_str()
            } else {
                fk.ref_schema.as_str()
            };
            rs == parent_key.0 && fk.ref_table == parent_key.1
        })
        .cloned()
        .collect()
}

/// Compare `source` (desired) tables against `target` (existing) tables and emit SQL statements
/// ordered cleanly for foreign-key dependencies.
#[must_use]
pub fn diff_schemas(
    source: &[TableInfo],
    target: &[TableInfo],
    dialect: SqlDialect,
) -> SchemaDiffPlan {
    let src_map: BTreeMap<(String, String), &TableInfo> =
        source.iter().map(|t| (table_key(t), t)).collect();
    let dst_map: BTreeMap<(String, String), &TableInfo> =
        target.iter().map(|t| (table_key(t), t)).collect();

    let mut items = Vec::new();
    let mut migration_sql = Vec::new();
    let mut warnings = Vec::new();

    // 1. CREATE missing tables in parent-first FK topological order (deferring mutual FK cycles).
    let missing_tables: Vec<&TableInfo> = src_map
        .iter()
        .filter(|(k, _)| !dst_map.contains_key(*k))
        .map(|(_, t)| *t)
        .collect();
    let (ordered_missing, create_cycle_edges) = topo_order_tables(&missing_tables);
    let mut deferred_fks: Vec<(String, String, GroupedFk)> = Vec::new();
    for src_tbl in ordered_missing {
        let q_tbl = qualify_table(&src_tbl.schema, &src_tbl.name, dialect);
        let disp = display_table(&src_tbl.schema, &src_tbl.name, dialect);
        let src_key = table_key(src_tbl);
        items.push(SchemaDiffItem::CreateTable {
            table: disp.clone(),
        });
        if src_tbl.columns.is_empty() {
            warnings.push(format!(
                "Skipped CREATE TABLE {disp}: table has zero columns"
            ));
            continue;
        }
        let pk_cols: Vec<String> = src_tbl
            .columns
            .iter()
            .filter(|c| c.is_primary_key)
            .map(|c| quote_identifier(&c.name, dialect))
            .collect();
        let inline_pk = pk_cols.len() == 1;
        let mut defs: Vec<String> = src_tbl
            .columns
            .iter()
            .map(|c| format_column_def(c, dialect, inline_pk))
            .collect();
        if pk_cols.len() > 1 {
            defs.push(format!("PRIMARY KEY ({})", pk_cols.join(", ")));
        }
        for fk in group_foreign_keys(src_tbl) {
            let parent_key = (fk.ref_schema.clone(), fk.ref_table.clone());
            if create_cycle_edges.contains(&(src_key.clone(), parent_key)) {
                deferred_fks.push((q_tbl.clone(), disp.clone(), fk));
            } else {
                defs.push(format_fk_clause(&fk, dialect));
            }
        }
        migration_sql.push(format!(
            "CREATE TABLE {q_tbl} (\n  {}\n);",
            defs.join(",\n  ")
        ));
        for idx in &src_tbl.indexes {
            if idx.is_primary || idx.columns.is_empty() {
                continue;
            }
            let uniq = if idx.is_unique { "UNIQUE " } else { "" };
            let cols: Vec<String> = idx
                .columns
                .iter()
                .map(|c| quote_identifier(c, dialect))
                .collect();
            migration_sql.push(format!(
                "CREATE {uniq}INDEX {} ON {q_tbl} ({});",
                quote_identifier(&idx.name, dialect),
                cols.join(", ")
            ));
        }
    }
    for (q_tbl, disp, fk) in deferred_fks {
        if dialect == SqlDialect::Sqlite {
            warnings.push(format!(
                "SQLite cannot defer cyclic foreign key on {disp} -> {} via ALTER TABLE ADD FOREIGN KEY",
                fk.ref_table
            ));
        } else {
            let clause = format_fk_clause(&fk, dialect);
            migration_sql.push(format!("ALTER TABLE {q_tbl} ADD {clause};"));
        }
    }

    // 2. ALTER existing tables (columns, nullability, defaults, indexes).
    for (key, src_tbl) in &src_map {
        let Some(dst_tbl) = dst_map.get(key) else {
            continue;
        };
        let q_tbl = qualify_table(&src_tbl.schema, &src_tbl.name, dialect);
        let disp = display_table(&src_tbl.schema, &src_tbl.name, dialect);
        let dst_cols: BTreeMap<&str, &ColumnInfo> = dst_tbl
            .columns
            .iter()
            .map(|c| (c.name.as_str(), c))
            .collect();
        let src_cols: BTreeMap<&str, &ColumnInfo> = src_tbl
            .columns
            .iter()
            .map(|c| (c.name.as_str(), c))
            .collect();

        for col in &src_tbl.columns {
            match dst_cols.get(col.name.as_str()) {
                None => {
                    items.push(SchemaDiffItem::AddColumn {
                        table: disp.clone(),
                        column: col.clone(),
                    });
                    // Never emit inline `PRIMARY KEY` on `ADD COLUMN` (invalid in SQLite / existing PK tables).
                    let col_def = format_column_def(col, dialect, false);
                    if dialect == SqlDialect::Sqlite
                        && !col.nullable
                        && col
                            .default_expr
                            .as_deref()
                            .is_none_or(|d| d.trim().is_empty())
                    {
                        warnings.push(format!(
                            "SQLite ADD COLUMN {disp}.{} is NOT NULL without DEFAULT; supply a DEFAULT value",
                            col.name
                        ));
                    }
                    migration_sql.push(match dialect {
                        SqlDialect::Mssql => format!("ALTER TABLE {q_tbl} ADD {col_def};"),
                        _ => format!("ALTER TABLE {q_tbl} ADD COLUMN {col_def};"),
                    });
                }
                Some(existing) => {
                    let q_col = quote_identifier(&col.name, dialect);
                    let target_ty = sanitize_ddl_fragment(&col.data_type, dialect);
                    let type_changed = !existing.data_type.eq_ignore_ascii_case(&col.data_type);
                    let null_changed = existing.nullable != col.nullable;
                    let default_changed = existing.default_expr != col.default_expr;

                    if type_changed {
                        items.push(SchemaDiffItem::AlterColumnType {
                            table: disp.clone(),
                            column: col.name.clone(),
                            from_type: existing.data_type.clone(),
                            to_type: col.data_type.clone(),
                        });
                    }
                    if null_changed {
                        items.push(SchemaDiffItem::AlterColumnNullability {
                            table: disp.clone(),
                            column: col.name.clone(),
                            nullable: col.nullable,
                        });
                    }
                    if default_changed {
                        items.push(SchemaDiffItem::AlterColumnDefault {
                            table: disp.clone(),
                            column: col.name.clone(),
                            default_expr: col.default_expr.clone(),
                        });
                    }

                    match dialect {
                        SqlDialect::Mysql => {
                            if type_changed || null_changed || default_changed {
                                let null_clause = if col.nullable { " NULL" } else { " NOT NULL" };
                                let mut def = format!(
                                    "ALTER TABLE {q_tbl} MODIFY COLUMN {q_col} {target_ty}{null_clause}"
                                );
                                if let Some(d) = &col.default_expr {
                                    let clean_d = sanitize_ddl_fragment(d, dialect);
                                    if !clean_d.is_empty() {
                                        def.push_str(" DEFAULT ");
                                        def.push_str(&clean_d);
                                    }
                                }
                                if let Some(extra) = &col.extra {
                                    let clean_e = sanitize_ddl_fragment(extra, dialect);
                                    if !clean_e.is_empty() {
                                        def.push(' ');
                                        def.push_str(&clean_e);
                                    }
                                }
                                def.push(';');
                                migration_sql.push(def);
                            }
                        }
                        SqlDialect::Mssql => {
                            if type_changed || null_changed {
                                let null_clause = if col.nullable { " NULL" } else { " NOT NULL" };
                                migration_sql.push(format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} {target_ty}{null_clause};"
                                ));
                            }
                            if default_changed {
                                warnings.push(format!(
                                    "MSSQL requires dropping/adding a named DEFAULT constraint to change default on {disp}.{}",
                                    col.name
                                ));
                            }
                        }
                        SqlDialect::Clickhouse => {
                            if type_changed || null_changed || default_changed {
                                let clean_new_default = col
                                    .default_expr
                                    .as_deref()
                                    .map(|d| sanitize_ddl_fragment(d, dialect))
                                    .filter(|d| !d.is_empty());
                                // ClickHouse validates existing defaults against new types during MODIFY COLUMN:
                                // remove an old default BEFORE changing the column's type.
                                if default_changed
                                    && clean_new_default.is_none()
                                    && existing.default_expr.is_some()
                                {
                                    migration_sql.push(format!(
                                        "ALTER TABLE {q_tbl} MODIFY COLUMN {q_col} REMOVE DEFAULT;"
                                    ));
                                }
                                if type_changed || null_changed || clean_new_default.is_some() {
                                    let mut def = format!(
                                        "ALTER TABLE {q_tbl} MODIFY COLUMN {q_col} {target_ty}"
                                    );
                                    if let Some(ref d) = clean_new_default {
                                        def.push_str(" DEFAULT ");
                                        def.push_str(d);
                                    }
                                    def.push(';');
                                    migration_sql.push(def);
                                }
                            }
                        }
                        SqlDialect::Sqlite => {
                            if type_changed {
                                warnings.push(format!(
                                    "SQLite requires table rebuild to alter {disp}.{} from {} to {}",
                                    col.name,
                                    sanitize_ddl_fragment(&existing.data_type, dialect),
                                    target_ty
                                ));
                            }
                            if null_changed {
                                warnings.push(format!(
                                    "SQLite requires table rebuild to change nullability of {disp}.{}",
                                    col.name
                                ));
                            }
                            if default_changed {
                                warnings.push(format!(
                                    "SQLite requires table rebuild to change default of {disp}.{}",
                                    col.name
                                ));
                            }
                        }
                        _ => {
                            let clean_new_default = col
                                .default_expr
                                .as_deref()
                                .map(|d| sanitize_ddl_fragment(d, dialect))
                                .filter(|d| !d.is_empty());
                            // PostgreSQL does not cast existing column defaults with `USING` (even when
                            // the textual default expression is unchanged, e.g. text `'{}'` -> jsonb `'{}'`).
                            // Drop any existing default BEFORE `ALTER COLUMN ... TYPE ...`, then re-apply after.
                            let dropped_default_first =
                                type_changed && existing.default_expr.is_some();
                            if dropped_default_first {
                                migration_sql.push(format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} DROP DEFAULT;"
                                ));
                            }
                            if type_changed {
                                migration_sql.push(format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} TYPE {target_ty} USING {q_col}::{target_ty};"
                                ));
                            }
                            if null_changed {
                                let op = if col.nullable {
                                    "DROP NOT NULL"
                                } else {
                                    "SET NOT NULL"
                                };
                                migration_sql.push(format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} {op};"
                                ));
                            }
                            if default_changed || dropped_default_first {
                                if let Some(ref d) = clean_new_default {
                                    migration_sql.push(format!(
                                        "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} SET DEFAULT {d};"
                                    ));
                                } else if !dropped_default_first {
                                    migration_sql.push(format!(
                                        "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} DROP DEFAULT;"
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }

        // Diff non-primary indexes: drop removed or modified indexes BEFORE dropping columns.
        let dst_idxs: BTreeMap<&str, _> = dst_tbl
            .indexes
            .iter()
            .filter(|i| !i.is_primary)
            .map(|i| (i.name.as_str(), i))
            .collect();
        let src_idxs: BTreeMap<&str, _> = src_tbl
            .indexes
            .iter()
            .filter(|i| !i.is_primary)
            .map(|i| (i.name.as_str(), i))
            .collect();

        for (idx_name, existing_idx) in &dst_idxs {
            let needs_drop = match src_idxs.get(idx_name) {
                None => true,
                Some(desired_idx) => {
                    existing_idx.columns != desired_idx.columns
                        || existing_idx.is_unique != desired_idx.is_unique
                }
            };
            if needs_drop {
                items.push(SchemaDiffItem::DropIndex {
                    table: disp.clone(),
                    index: (*idx_name).to_owned(),
                });
                migration_sql.push(drop_index_sql(
                    &src_tbl.schema,
                    &src_tbl.name,
                    idx_name,
                    dialect,
                ));
            }
        }

        for col in &dst_tbl.columns {
            if !src_cols.contains_key(col.name.as_str()) {
                items.push(SchemaDiffItem::DropColumn {
                    table: disp.clone(),
                    column: col.name.clone(),
                });
                let q_col = quote_identifier(&col.name, dialect);
                migration_sql.push(format!("ALTER TABLE {q_tbl} DROP COLUMN {q_col};"));
            }
        }

        for (idx_name, desired_idx) in &src_idxs {
            if desired_idx.columns.is_empty() {
                continue;
            }
            let needs_create = match dst_idxs.get(idx_name) {
                None => true,
                Some(existing_idx) => {
                    existing_idx.columns != desired_idx.columns
                        || existing_idx.is_unique != desired_idx.is_unique
                }
            };
            if needs_create {
                items.push(SchemaDiffItem::CreateIndex {
                    table: disp.clone(),
                    index: (*idx_name).to_owned(),
                });
                let uniq = if desired_idx.is_unique { "UNIQUE " } else { "" };
                let cols: Vec<String> = desired_idx
                    .columns
                    .iter()
                    .map(|c| quote_identifier(c, dialect))
                    .collect();
                migration_sql.push(format!(
                    "CREATE {uniq}INDEX {} ON {q_tbl} ({});",
                    quote_identifier(idx_name, dialect),
                    cols.join(", ")
                ));
            }
        }
    }

    // 3. DROP extra tables in child-first reverse topological order (breaking mutual FK cycles first).
    let extra_tables: Vec<&TableInfo> = dst_map
        .iter()
        .filter(|(k, _)| !src_map.contains_key(*k))
        .map(|(_, t)| *t)
        .collect();
    let (ordered_extra, drop_cycle_edges) = topo_order_tables(&extra_tables);
    let mut dropped_constraints: BTreeSet<(TableKey, String)> = BTreeSet::new();
    for (child_key, parent_key) in &drop_cycle_edges {
        if let Some(child_tbl) = dst_map.get(child_key) {
            let q_child = qualify_table(&child_tbl.schema, &child_tbl.name, dialect);
            let disp_child = display_table(&child_tbl.schema, &child_tbl.name, dialect);
            for fk in fk_names_for_edge(child_tbl, parent_key) {
                if dialect == SqlDialect::Sqlite || fk.name.is_empty() {
                    warnings.push(format!(
                        "Mutual FK cycle involving {disp_child} -> {}; drop or disable foreign keys before DROP TABLE",
                        fk.ref_table
                    ));
                } else if dropped_constraints.insert((child_key.clone(), fk.name.clone())) {
                    let q_fk = quote_identifier(&fk.name, dialect);
                    migration_sql.push(match dialect {
                        SqlDialect::Mysql => {
                            format!("ALTER TABLE {q_child} DROP FOREIGN KEY {q_fk};")
                        }
                        _ => format!("ALTER TABLE {q_child} DROP CONSTRAINT {q_fk};"),
                    });
                }
            }
        }
    }
    for dst_tbl in ordered_extra.into_iter().rev() {
        let q_tbl = qualify_table(&dst_tbl.schema, &dst_tbl.name, dialect);
        let disp = display_table(&dst_tbl.schema, &dst_tbl.name, dialect);
        items.push(SchemaDiffItem::DropTable { table: disp });
        migration_sql.push(format!("DROP TABLE {q_tbl};"));
    }

    SchemaDiffPlan {
        items,
        migration_sql,
        warnings,
    }
}

fn format_column_def(col: &ColumnInfo, dialect: SqlDialect, inline_pk: bool) -> String {
    let ty = sanitize_ddl_fragment(&col.data_type, dialect);
    let mut s = format!("{} {ty}", quote_identifier(&col.name, dialect));
    if !col.nullable {
        s.push_str(" NOT NULL");
    }
    if let Some(def) = &col.default_expr {
        let clean_def = sanitize_ddl_fragment(def, dialect);
        if !clean_def.is_empty() {
            s.push_str(" DEFAULT ");
            s.push_str(&clean_def);
        }
    }
    if dialect == SqlDialect::Mysql
        && let Some(extra) = &col.extra
    {
        let clean_e = sanitize_ddl_fragment(extra, dialect);
        if !clean_e.is_empty() {
            s.push(' ');
            s.push_str(&clean_e);
        }
    }
    if inline_pk && col.is_primary_key {
        s.push_str(" PRIMARY KEY");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_add_column_and_alter_type_migration() {
        let target = vec![TableInfo {
            schema: "public".to_owned(),
            name: "users".to_owned(),
            estimated_rows: None,
            columns: vec![ColumnInfo {
                name: "id".to_owned(),
                data_type: "bigint".to_owned(),
                nullable: false,
                default_expr: None,
                is_primary_key: true,
                extra: None,
                comment: None,
            }],
            indexes: vec![],
            foreign_keys: vec![],
            stats: None,
        }];
        let source = vec![TableInfo {
            schema: "public".to_owned(),
            name: "users".to_owned(),
            estimated_rows: None,
            columns: vec![
                ColumnInfo {
                    name: "id".to_owned(),
                    data_type: "uuid".to_owned(),
                    nullable: false,
                    default_expr: None,
                    is_primary_key: true,
                    extra: None,
                    comment: None,
                },
                ColumnInfo {
                    name: "email".to_owned(),
                    data_type: "text".to_owned(),
                    nullable: false,
                    default_expr: None,
                    is_primary_key: false,
                    extra: None,
                    comment: None,
                },
            ],
            indexes: vec![],
            foreign_keys: vec![],
            stats: None,
        }];

        let plan = diff_schemas(&source, &target, SqlDialect::Postgres);
        assert_eq!(plan.items.len(), 2);
        assert!(
            plan.migration_sql
                .iter()
                .any(|s| s.contains("ADD COLUMN \"email\" text NOT NULL"))
        );
        assert!(
            plan.migration_sql
                .iter()
                .any(|s| s.contains("ALTER COLUMN \"id\" TYPE uuid"))
        );
    }

    #[test]
    fn emits_table_level_composite_pk_and_dialect_alter_column_sql() {
        let composite_source = vec![TableInfo {
            schema: "public".to_owned(),
            name: "memberships".to_owned(),
            estimated_rows: None,
            columns: vec![
                ColumnInfo {
                    name: "team_id".to_owned(),
                    data_type: "uuid".to_owned(),
                    nullable: false,
                    default_expr: None,
                    is_primary_key: true,
                    extra: None,
                    comment: None,
                },
                ColumnInfo {
                    name: "account_id".to_owned(),
                    data_type: "uuid".to_owned(),
                    nullable: false,
                    default_expr: None,
                    is_primary_key: true,
                    extra: None,
                    comment: None,
                },
            ],
            indexes: vec![],
            foreign_keys: vec![],
            stats: None,
        }];
        let plan = diff_schemas(&composite_source, &[], SqlDialect::Postgres);
        let create_sql = &plan.migration_sql[0];
        assert!(create_sql.contains("PRIMARY KEY (\"team_id\", \"account_id\")"));
        assert_eq!(create_sql.matches("PRIMARY KEY").count(), 1);

        let dst_mssql = vec![TableInfo {
            schema: "dbo".to_owned(),
            name: "users".to_owned(),
            estimated_rows: None,
            columns: vec![ColumnInfo {
                name: "score".to_owned(),
                data_type: "int".to_owned(),
                nullable: true,
                default_expr: None,
                is_primary_key: false,
                extra: None,
                comment: None,
            }],
            indexes: vec![],
            foreign_keys: vec![],
            stats: None,
        }];
        let src_mssql = vec![TableInfo {
            schema: "dbo".to_owned(),
            name: "users".to_owned(),
            estimated_rows: None,
            columns: vec![ColumnInfo {
                name: "score".to_owned(),
                data_type: "bigint".to_owned(),
                nullable: true,
                default_expr: None,
                is_primary_key: false,
                extra: None,
                comment: None,
            }],
            indexes: vec![],
            foreign_keys: vec![],
            stats: None,
        }];
        let mssql_plan = diff_schemas(&src_mssql, &dst_mssql, SqlDialect::Mssql);
        assert_eq!(
            mssql_plan.migration_sql,
            vec!["ALTER TABLE [dbo].[users] ALTER COLUMN [score] bigint NULL;"]
        );
        let sqlite_plan = diff_schemas(&src_mssql, &dst_mssql, SqlDialect::Sqlite);
        assert!(sqlite_plan.migration_sql.is_empty());
        assert!(
            sqlite_plan
                .warnings
                .iter()
                .any(|w| w.contains("SQLite requires table rebuild"))
        );

        // MSSQL ADD column omits `COLUMN`, and MySQL MODIFY preserves NOT NULL + DEFAULT.
        let src_not_null = vec![TableInfo {
            schema: "dbo".to_owned(),
            name: "users".to_owned(),
            estimated_rows: None,
            columns: vec![
                ColumnInfo {
                    name: "score".to_owned(),
                    data_type: "bigint".to_owned(),
                    nullable: false,
                    default_expr: Some("0".to_owned()),
                    is_primary_key: false,
                    extra: None,
                    comment: None,
                },
                ColumnInfo {
                    name: "tier".to_owned(),
                    data_type: "varchar(32)".to_owned(),
                    nullable: false,
                    default_expr: None,
                    is_primary_key: false,
                    extra: None,
                    comment: None,
                },
            ],
            indexes: vec![],
            foreign_keys: vec![],
            stats: None,
        }];
        let mssql_add = diff_schemas(&src_not_null, &dst_mssql, SqlDialect::Mssql);
        assert!(
            mssql_add
                .migration_sql
                .contains(&"ALTER TABLE [dbo].[users] ADD [tier] varchar(32) NOT NULL;".to_owned()),
            "got {:?}",
            mssql_add.migration_sql
        );
        assert!(
            mssql_add.migration_sql.contains(
                &"ALTER TABLE [dbo].[users] ALTER COLUMN [score] bigint NOT NULL;".to_owned()
            ),
            "got {:?}",
            mssql_add.migration_sql
        );
        let mysql_mod = diff_schemas(&src_not_null, &dst_mssql, SqlDialect::Mysql);
        assert!(
            mysql_mod.migration_sql.contains(
                &"ALTER TABLE `dbo`.`users` MODIFY COLUMN `score` bigint NOT NULL DEFAULT 0;"
                    .to_owned()
            ),
            "got {:?}",
            mysql_mod.migration_sql
        );
    }
}
