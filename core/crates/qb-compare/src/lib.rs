//! Schema and data diff engine generating reviewable SQL migration scripts (`compare_sync`).

use qb_core::{ColumnInfo, TableInfo};
use qb_sql::{SqlDialect, quote_identifier};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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

/// Strip ASCII control characters and newlines from SQL type/default fragments so untrusted
/// source metadata can never break out of comments or inject stacked statements.
fn sanitize_ddl_fragment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    cleaned.split(';').next().unwrap_or("").trim().to_owned()
}

/// Topologically order tables by foreign-key dependencies (parents before children).
fn topo_order_tables<'a>(tables: &[&'a TableInfo]) -> Vec<&'a TableInfo> {
    let by_key: BTreeMap<(String, String), &'a TableInfo> =
        tables.iter().map(|t| (table_key(t), *t)).collect();
    let mut visited = std::collections::BTreeSet::new();
    let mut visiting = std::collections::BTreeSet::new();
    let mut ordered = Vec::with_capacity(tables.len());

    fn dfs<'a>(
        key: &(String, String),
        by_key: &BTreeMap<(String, String), &'a TableInfo>,
        visited: &mut std::collections::BTreeSet<(String, String)>,
        visiting: &mut std::collections::BTreeSet<(String, String)>,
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
                    dfs(&parent_key, by_key, visited, visiting, ordered);
                }
            }
            ordered.push(*tbl);
        }
        visiting.remove(key);
        visited.insert(key.clone());
    }

    for key in by_key.keys() {
        dfs(key, &by_key, &mut visited, &mut visiting, &mut ordered);
    }
    ordered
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

    // 1. CREATE missing tables in parent-first FK topological order.
    let missing_tables: Vec<&TableInfo> = src_map
        .iter()
        .filter(|(k, _)| !dst_map.contains_key(*k))
        .map(|(_, t)| *t)
        .collect();
    for src_tbl in topo_order_tables(&missing_tables) {
        let q_tbl = qualify_table(&src_tbl.schema, &src_tbl.name, dialect);
        let disp = display_table(&src_tbl.schema, &src_tbl.name, dialect);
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
        for fk in &src_tbl.foreign_keys {
            if !fk.column.is_empty() && !fk.ref_table.is_empty() && !fk.ref_column.is_empty() {
                let ref_tbl = qualify_table(&fk.ref_schema, &fk.ref_table, dialect);
                let mut fk_sql = format!(
                    "FOREIGN KEY ({}) REFERENCES {ref_tbl} ({})",
                    quote_identifier(&fk.column, dialect),
                    quote_identifier(&fk.ref_column, dialect)
                );
                if let Some(on_del) = &fk.on_delete {
                    let clean = sanitize_ddl_fragment(on_del);
                    if !clean.is_empty() {
                        fk_sql.push_str(&format!(" ON DELETE {clean}"));
                    }
                }
                defs.push(fk_sql);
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
                    let target_ty = sanitize_ddl_fragment(&col.data_type);
                    let null_clause = if col.nullable { "" } else { " NOT NULL" };

                    if !existing.data_type.eq_ignore_ascii_case(&col.data_type) {
                        items.push(SchemaDiffItem::AlterColumnType {
                            table: disp.clone(),
                            column: col.name.clone(),
                            from_type: existing.data_type.clone(),
                            to_type: col.data_type.clone(),
                        });
                        match dialect {
                            SqlDialect::Mysql => {
                                let mut def = format!(
                                    "ALTER TABLE {q_tbl} MODIFY COLUMN {q_col} {target_ty}{null_clause}"
                                );
                                if let Some(d) = &col.default_expr {
                                    let clean_d = sanitize_ddl_fragment(d);
                                    if !clean_d.is_empty() {
                                        def.push_str(" DEFAULT ");
                                        def.push_str(&clean_d);
                                    }
                                }
                                if let Some(extra) = &col.extra {
                                    let clean_e = sanitize_ddl_fragment(extra);
                                    if !clean_e.is_empty() {
                                        def.push(' ');
                                        def.push_str(&clean_e);
                                    }
                                }
                                def.push(';');
                                migration_sql.push(def);
                            }
                            SqlDialect::Mssql => {
                                migration_sql.push(format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} {target_ty}{null_clause};"
                                ));
                            }
                            SqlDialect::Sqlite => {
                                warnings.push(format!(
                                    "SQLite requires table rebuild to alter {disp}.{} from {} to {}",
                                    col.name,
                                    sanitize_ddl_fragment(&existing.data_type),
                                    target_ty
                                ));
                            }
                            _ => {
                                migration_sql.push(format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} TYPE {target_ty} USING {q_col}::{target_ty};"
                                ));
                            }
                        }
                    }

                    if existing.nullable != col.nullable {
                        items.push(SchemaDiffItem::AlterColumnNullability {
                            table: disp.clone(),
                            column: col.name.clone(),
                            nullable: col.nullable,
                        });
                        if matches!(dialect, SqlDialect::Postgres | SqlDialect::Duckdb) {
                            let op = if col.nullable {
                                "DROP NOT NULL"
                            } else {
                                "SET NOT NULL"
                            };
                            migration_sql
                                .push(format!("ALTER TABLE {q_tbl} ALTER COLUMN {q_col} {op};"));
                        } else if dialect == SqlDialect::Sqlite {
                            warnings.push(format!(
                                "SQLite requires table rebuild to change nullability of {disp}.{}",
                                col.name
                            ));
                        }
                    }

                    if existing.default_expr != col.default_expr {
                        items.push(SchemaDiffItem::AlterColumnDefault {
                            table: disp.clone(),
                            column: col.name.clone(),
                            default_expr: col.default_expr.clone(),
                        });
                        if matches!(dialect, SqlDialect::Postgres | SqlDialect::Duckdb) {
                            match col.default_expr.as_deref().map(sanitize_ddl_fragment) {
                                Some(ref d) if !d.is_empty() => migration_sql.push(format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} SET DEFAULT {d};"
                                )),
                                _ => migration_sql.push(format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} DROP DEFAULT;"
                                )),
                            }
                        }
                    }
                }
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

        // Diff non-primary indexes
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
        for (idx_name, idx) in &src_idxs {
            if !dst_idxs.contains_key(idx_name) && !idx.columns.is_empty() {
                items.push(SchemaDiffItem::CreateIndex {
                    table: disp.clone(),
                    index: (*idx_name).to_owned(),
                });
                let uniq = if idx.is_unique { "UNIQUE " } else { "" };
                let cols: Vec<String> = idx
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
        for idx_name in dst_idxs.keys() {
            if !src_idxs.contains_key(idx_name) {
                items.push(SchemaDiffItem::DropIndex {
                    table: disp.clone(),
                    index: (*idx_name).to_owned(),
                });
                let q_idx = quote_identifier(idx_name, dialect);
                migration_sql.push(match dialect {
                    SqlDialect::Mysql => format!("DROP INDEX {q_idx} ON {q_tbl};"),
                    _ => format!("DROP INDEX {q_idx};"),
                });
            }
        }
    }

    // 3. DROP extra tables in child-first reverse topological order so FK constraints hold.
    let extra_tables: Vec<&TableInfo> = dst_map
        .iter()
        .filter(|(k, _)| !src_map.contains_key(*k))
        .map(|(_, t)| *t)
        .collect();
    for dst_tbl in topo_order_tables(&extra_tables).into_iter().rev() {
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
    let ty = sanitize_ddl_fragment(&col.data_type);
    let mut s = format!("{} {ty}", quote_identifier(&col.name, dialect));
    if !col.nullable {
        s.push_str(" NOT NULL");
    }
    if let Some(def) = &col.default_expr {
        let clean_def = sanitize_ddl_fragment(def);
        if !clean_def.is_empty() {
            s.push_str(" DEFAULT ");
            s.push_str(&clean_def);
        }
    }
    if dialect == SqlDialect::Mysql
        && let Some(extra) = &col.extra
    {
        let clean_e = sanitize_ddl_fragment(extra);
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
            vec!["ALTER TABLE [dbo].[users] ALTER COLUMN [score] bigint;"]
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
