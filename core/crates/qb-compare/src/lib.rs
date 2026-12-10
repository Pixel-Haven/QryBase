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
}

/// Complete comparison plan with reviewable SQL migration statements.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaDiffPlan {
    pub items: Vec<SchemaDiffItem>,
    pub migration_sql: Vec<String>,
}

/// Compare `source` (desired) tables against `target` (existing) tables and emit SQL statements.
#[must_use]
pub fn diff_schemas(
    source: &[TableInfo],
    target: &[TableInfo],
    dialect: SqlDialect,
) -> SchemaDiffPlan {
    let src_map: BTreeMap<&str, &TableInfo> = source.iter().map(|t| (t.name.as_str(), t)).collect();
    let dst_map: BTreeMap<&str, &TableInfo> = target.iter().map(|t| (t.name.as_str(), t)).collect();

    let mut items = Vec::new();
    let mut migration_sql = Vec::new();

    for (name, src_tbl) in &src_map {
        let q_tbl = quote_identifier(name, dialect);
        match dst_map.get(name) {
            None => {
                items.push(SchemaDiffItem::CreateTable {
                    table: (*name).to_owned(),
                });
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
                migration_sql.push(format!(
                    "CREATE TABLE {q_tbl} (\n  {}\n);",
                    defs.join(",\n  ")
                ));
            }
            Some(dst_tbl) => {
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
                                table: (*name).to_owned(),
                                column: col.clone(),
                            });
                            migration_sql.push(match dialect {
                                SqlDialect::Mssql => format!(
                                    "ALTER TABLE {q_tbl} ADD {};",
                                    format_column_def(col, dialect, true)
                                ),
                                _ => format!(
                                    "ALTER TABLE {q_tbl} ADD COLUMN {};",
                                    format_column_def(col, dialect, true)
                                ),
                            });
                        }
                        Some(existing)
                            if !existing.data_type.eq_ignore_ascii_case(&col.data_type) =>
                        {
                            items.push(SchemaDiffItem::AlterColumnType {
                                table: (*name).to_owned(),
                                column: col.name.clone(),
                                from_type: existing.data_type.clone(),
                                to_type: col.data_type.clone(),
                            });
                            let q_col = quote_identifier(&col.name, dialect);
                            let null_clause = if col.nullable { "" } else { " NOT NULL" };
                            migration_sql.push(match dialect {
                                SqlDialect::Mysql => {
                                    let mut def = format!(
                                        "ALTER TABLE {q_tbl} MODIFY COLUMN {q_col} {}{null_clause}",
                                        col.data_type
                                    );
                                    if let Some(d) = &col.default_expr {
                                        def.push_str(" DEFAULT ");
                                        def.push_str(d);
                                    }
                                    def.push(';');
                                    def
                                }
                                SqlDialect::Mssql => {
                                    format!(
                                        "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} {}{null_clause};",
                                        col.data_type
                                    )
                                }
                                SqlDialect::Sqlite => {
                                    format!(
                                        "-- SQLite requires table rebuild to alter {q_tbl}.{q_col} from {} to {}",
                                        existing.data_type, col.data_type
                                    )
                                }
                                _ => format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} TYPE {};",
                                    col.data_type
                                ),
                            });
                        }
                        _ => {}
                    }
                }

                for col in &dst_tbl.columns {
                    if !src_cols.contains_key(col.name.as_str()) {
                        items.push(SchemaDiffItem::DropColumn {
                            table: (*name).to_owned(),
                            column: col.name.clone(),
                        });
                        let q_col = quote_identifier(&col.name, dialect);
                        migration_sql.push(format!("ALTER TABLE {q_tbl} DROP COLUMN {q_col};"));
                    }
                }
            }
        }
    }

    for name in dst_map.keys() {
        if !src_map.contains_key(name) {
            items.push(SchemaDiffItem::DropTable {
                table: (*name).to_owned(),
            });
            let q_tbl = quote_identifier(name, dialect);
            migration_sql.push(format!("DROP TABLE {q_tbl};"));
        }
    }

    SchemaDiffPlan {
        items,
        migration_sql,
    }
}

fn format_column_def(col: &ColumnInfo, dialect: SqlDialect, inline_pk: bool) -> String {
    let mut s = format!("{} {}", quote_identifier(&col.name, dialect), col.data_type);
    if !col.nullable {
        s.push_str(" NOT NULL");
    }
    if let Some(def) = &col.default_expr {
        s.push_str(" DEFAULT ");
        s.push_str(def);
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
            vec!["ALTER TABLE [users] ALTER COLUMN [score] bigint;"]
        );
        let sqlite_plan = diff_schemas(&src_mssql, &dst_mssql, SqlDialect::Sqlite);
        assert!(sqlite_plan.migration_sql[0].starts_with("-- SQLite requires table rebuild"));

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
                .contains(&"ALTER TABLE [users] ADD [tier] varchar(32) NOT NULL;".to_owned())
        );
        assert!(
            mssql_add
                .migration_sql
                .contains(&"ALTER TABLE [users] ALTER COLUMN [score] bigint NOT NULL;".to_owned())
        );
        let mysql_mod = diff_schemas(&src_not_null, &dst_mssql, SqlDialect::Mysql);
        assert!(mysql_mod.migration_sql.contains(
            &"ALTER TABLE `users` MODIFY COLUMN `score` bigint NOT NULL DEFAULT 0;".to_owned()
        ));
    }
}
