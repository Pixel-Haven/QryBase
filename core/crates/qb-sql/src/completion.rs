use crate::lexer::{SqlDialect, SqlTokenKind, tokenize};
use qb_core::TableInfo;
use serde::{Deserialize, Serialize};

/// Autocomplete suggestion category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionKind {
    Keyword,
    Table,
    Column,
    Function,
}

/// Ranked schema-aware autocomplete item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionItem {
    pub label: String,
    pub detail: Option<String>,
    pub kind: CompletionKind,
    pub score: i32,
}

const COMMON_KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "JOIN",
    "LEFT JOIN",
    "INNER JOIN",
    "GROUP BY",
    "ORDER BY",
    "HAVING",
    "LIMIT",
    "OFFSET",
    "INSERT INTO",
    "UPDATE",
    "DELETE FROM",
    "RETURNING",
    "DISTINCT",
];

/// Compute schema-aware fuzzy SQL completions at `cursor_byte`.
#[must_use]
pub fn complete_sql(
    src: &str,
    cursor_byte: usize,
    tables: &[TableInfo],
    dialect: SqlDialect,
) -> Vec<CompletionItem> {
    // Snap `cursor_byte` safely to a UTF-8 char boundary instead of falling back to full `src`.
    let mut safe_end = cursor_byte.min(src.len());
    while safe_end > 0 && !src.is_char_boundary(safe_end) {
        safe_end -= 1;
    }
    let prefix_src = src.get(..safe_end).unwrap_or("");
    let tokens = tokenize(prefix_src, dialect);

    // Do not fire spurious autocomplete popups while typing inside comments or string literals.
    if let Some(last_raw) = tokens.last()
        && matches!(
            last_raw.kind,
            SqlTokenKind::Comment | SqlTokenKind::StringLiteral
        )
    {
        return Vec::new();
    }

    // Scope table alias extraction to the current SQL statement so aliases from other statements
    // in a multi-statement editor script do not leak across statements.
    let current_stmt = crate::splitter::statement_at_cursor(src, safe_end, dialect);
    let alias_src = current_stmt.as_ref().map_or(src, |s| s.text.as_str());
    let aliases = extract_table_aliases(alias_src, dialect);

    // Determine the partial word being typed and the preceding non-whitespace token.
    let mut partial = "";
    let mut prev_non_ws = "";
    let mut dot_qualifier: Option<&str> = None;

    let non_ws: Vec<_> = tokens
        .iter()
        .filter(|t| !matches!(t.kind, SqlTokenKind::Whitespace | SqlTokenKind::Comment))
        .collect();

    let trailing_ws = tokens
        .last()
        .is_some_and(|t| t.kind == SqlTokenKind::Whitespace);

    if !trailing_ws {
        if let Some(last) = non_ws.last() {
            if last.slice(prefix_src) == "." {
                if non_ws.len() >= 2 {
                    dot_qualifier = Some(non_ws[non_ws.len() - 2].slice(prefix_src));
                }
            } else if matches!(
                last.kind,
                SqlTokenKind::Punctuation | SqlTokenKind::Operator
            ) {
                // Immediately after `,`, `(`, `=`, `+`, etc. with no trailing space:
                // treat `partial` as empty so completions still trigger cleanly.
                prev_non_ws = last.slice(prefix_src);
            } else {
                partial = last.slice(prefix_src);
                if non_ws.len() >= 3 && non_ws[non_ws.len() - 2].slice(prefix_src) == "." {
                    dot_qualifier = Some(non_ws[non_ws.len() - 3].slice(prefix_src));
                } else if non_ws.len() >= 2 {
                    prev_non_ws = non_ws[non_ws.len() - 2].slice(prefix_src);
                }
            }
        }
    } else if let Some(last) = non_ws.last() {
        prev_non_ws = last.slice(prefix_src);
    }

    let mut items = Vec::new();

    if let Some(qual) = dot_qualifier {
        let clean_qual = qual.trim_matches(['"', '`', '[', ']']);
        let qual_lc = clean_qual.to_ascii_lowercase();
        let resolved_table = aliases.get(&qual_lc).map(String::as_str);
        // Check if qualifier matches a schema name (`SELECT * FROM public.`).
        let schema_tables: Vec<&TableInfo> = tables
            .iter()
            .filter(|t| !t.schema.is_empty() && t.schema.eq_ignore_ascii_case(clean_qual))
            .collect();
        if resolved_table.is_none()
            && !tables
                .iter()
                .any(|t| t.name.eq_ignore_ascii_case(clean_qual))
            && !schema_tables.is_empty()
        {
            for table in schema_tables {
                if let Some(score) = fuzzy_score(&table.name, partial) {
                    items.push(CompletionItem {
                        label: table.name.clone(),
                        detail: Some(format!("{}.{}", table.schema, table.name)),
                        kind: CompletionKind::Table,
                        score: score + 300,
                    });
                }
            }
        } else {
            let has_exact_match = tables.iter().any(|t| {
                resolved_table.is_some_and(|rt| t.name.eq_ignore_ascii_case(rt))
                    || t.name.eq_ignore_ascii_case(clean_qual)
            });
            for table in tables {
                let matches_exact = resolved_table
                    .is_some_and(|t| table.name.eq_ignore_ascii_case(t))
                    || table.name.eq_ignore_ascii_case(clean_qual);
                let matches_prefix =
                    !has_exact_match && table.name.to_ascii_lowercase().starts_with(&qual_lc);
                if matches_exact || matches_prefix {
                    for col in &table.columns {
                        if let Some(score) = fuzzy_score(&col.name, partial) {
                            items.push(CompletionItem {
                                label: col.name.clone(),
                                detail: Some(format!("{} ({})", col.data_type, table.name)),
                                kind: CompletionKind::Column,
                                score: score + 200,
                            });
                        }
                    }
                }
            }
        }
    } else {
        let prev_upper = prev_non_ws.to_ascii_uppercase();
        let expects_table = matches!(prev_upper.as_str(), "FROM" | "JOIN" | "INTO" | "UPDATE");

        for table in tables {
            if let Some(score) = fuzzy_score(&table.name, partial) {
                items.push(CompletionItem {
                    label: table.name.clone(),
                    detail: Some(format!("{}.{}", table.schema, table.name)),
                    kind: CompletionKind::Table,
                    score: score + if expects_table { 300 } else { 80 },
                });
            }
            if !expects_table {
                for col in &table.columns {
                    if let Some(score) = fuzzy_score(&col.name, partial) {
                        items.push(CompletionItem {
                            label: col.name.clone(),
                            detail: Some(format!("{} · {}", table.name, col.data_type)),
                            kind: CompletionKind::Column,
                            score: score + 100,
                        });
                    }
                }
            }
        }

        for &kw in COMMON_KEYWORDS {
            if let Some(score) = fuzzy_score(kw, partial) {
                items.push(CompletionItem {
                    label: kw.to_owned(),
                    detail: Some("SQL keyword".to_owned()),
                    kind: CompletionKind::Keyword,
                    score: score + 40,
                });
            }
        }
    }

    items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
    items.truncate(25);
    items
}

fn extract_table_aliases(
    src: &str,
    dialect: SqlDialect,
) -> std::collections::HashMap<String, String> {
    let tokens = tokenize(src, dialect);
    let non_ws: Vec<_> = tokens
        .iter()
        .filter(|t| !matches!(t.kind, SqlTokenKind::Whitespace | SqlTokenKind::Comment))
        .collect();
    let mut map = std::collections::HashMap::new();
    let mut i = 0;
    while i + 2 < non_ws.len() {
        let kw = non_ws[i].slice(src);
        if kw.eq_ignore_ascii_case("FROM")
            || kw.eq_ignore_ascii_case("JOIN")
            || kw.eq_ignore_ascii_case("UPDATE")
        {
            let mut tbl_idx = i + 1;
            // Handle 2-part (`public.users u`) and 3-part (`db.public.users u`) table names.
            while tbl_idx + 2 < non_ws.len() && non_ws[tbl_idx + 1].slice(src) == "." {
                tbl_idx += 2;
            }
            if tbl_idx + 1 >= non_ws.len() {
                i += 1;
                continue;
            }
            let tbl = non_ws[tbl_idx]
                .slice(src)
                .trim_matches(['"', '`', '[', ']']);
            let next_tok = non_ws[tbl_idx + 1];
            if next_tok.kind == SqlTokenKind::Keyword
                && next_tok.slice(src).eq_ignore_ascii_case("AS")
            {
                if tbl_idx + 2 < non_ws.len()
                    && non_ws[tbl_idx + 2].kind == SqlTokenKind::Identifier
                {
                    let alias = non_ws[tbl_idx + 2]
                        .slice(src)
                        .trim_matches(['"', '`', '[', ']']);
                    map.insert(alias.to_ascii_lowercase(), tbl.to_owned());
                }
            } else if next_tok.kind == SqlTokenKind::Identifier {
                let alias = next_tok.slice(src).trim_matches(['"', '`', '[', ']']);
                map.insert(alias.to_ascii_lowercase(), tbl.to_owned());
            }
        }
        i += 1;
    }
    map
}

fn fuzzy_score(candidate: &str, query: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(10);
    }
    let cand_lc = candidate.to_ascii_lowercase();
    let q_lc = query.to_ascii_lowercase();
    if cand_lc == q_lc {
        return Some(100);
    }
    if cand_lc.starts_with(&q_lc) {
        return Some(80);
    }
    if cand_lc.contains(&q_lc) {
        return Some(50);
    }
    // Subsequence match.
    let mut qi = q_lc.chars().peekable();
    for ch in cand_lc.chars() {
        if qi.peek() == Some(&ch) {
            qi.next();
        }
    }
    if qi.peek().is_none() { Some(25) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qb_core::ColumnInfo;

    #[test]
    fn suggests_tables_after_from_and_columns_after_dot() {
        let tables = vec![TableInfo {
            schema: "public".to_owned(),
            name: "orders".to_owned(),
            estimated_rows: Some(100),
            columns: vec![
                ColumnInfo {
                    name: "id".to_owned(),
                    data_type: "bigint".to_owned(),
                    nullable: false,
                    default_expr: None,
                    is_primary_key: true,
                    extra: None,
                    comment: None,
                },
                ColumnInfo {
                    name: "total_cents".to_owned(),
                    data_type: "integer".to_owned(),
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

        let after_from = complete_sql("SELECT * FROM ord", 17, &tables, SqlDialect::Postgres);
        assert_eq!(after_from.first().unwrap().label, "orders");
        assert_eq!(after_from.first().unwrap().kind, CompletionKind::Table);

        let after_dot = complete_sql("SELECT orders.tot", 17, &tables, SqlDialect::Postgres);
        assert_eq!(after_dot.first().unwrap().label, "total_cents");
        assert_eq!(after_dot.first().unwrap().kind, CompletionKind::Column);

        // Schema-qualified alias (`FROM public.orders o`) must resolve cleanly without unrelated prefix matches.
        let mut multi = tables.clone();
        multi.push(TableInfo {
            schema: "public".to_owned(),
            name: "other_logs".to_owned(),
            estimated_rows: None,
            columns: vec![ColumnInfo {
                name: "other_col".to_owned(),
                data_type: "text".to_owned(),
                nullable: true,
                default_expr: None,
                is_primary_key: false,
                extra: None,
                comment: None,
            }],
            indexes: vec![],
            foreign_keys: vec![],
            stats: None,
        });
        let alias_q = "SELECT o. FROM public.orders o";
        let alias_hits = complete_sql(alias_q, 9, &multi, SqlDialect::Postgres);
        assert!(alias_hits.iter().any(|c| c.label == "total_cents"));
        assert!(!alias_hits.iter().any(|c| c.label == "other_col"));
    }
}
