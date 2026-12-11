//! Staged Primary-Key Diff Ledger, SQL Preview (`👁`), Safe Mode Commit Gate,
//! Filter Bar SQL Builder, and `ByteLimitSink` (`ARCHITECTURE.md` §4).

use qb_core::{
    CellValue, ColumnarResultSet, ErrorCode, QbError, QbResult, SafeModeLevel, StagedCellState,
};
use qb_sql::{
    SafeModeAction, SafeModeAssessment, SqlDialect, SqlTokenKind, StatementSafetyClass,
    evaluate_safe_mode, is_closed_block_comment, is_closed_quoted_identifier,
    is_closed_string_literal, quote_identifier, quote_literal, split_statements, tokenize,
};
use qb_storage::RewindEntry;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Stable, lossless primary-key identifier for a table row (`[(col_name, canonical_typed_key)]`),
/// ensuring staged edits survive sort/filter/page changes and never collide on >16-byte binaries
/// or `NULL` vs `"NULL"` strings.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PrimaryKeyRef(pub Vec<(String, String)>);

fn canonical_cell_key(val: &CellValue) -> String {
    match val {
        CellValue::Null => "null:".to_owned(),
        CellValue::Int64(v) => format!("i64:{v}"),
        CellValue::Float64(v) => format!("f64:{:016x}", v.to_bits()),
        CellValue::Decimal(s) => format!("dec:{s}"),
        CellValue::Text(s) => format!("txt:{s}"),
        CellValue::Bool(b) => format!("bool:{b}"),
        CellValue::Timestamp(s) => format!("ts:{s}"),
        CellValue::Json(s) => format!("json:{s}"),
        CellValue::Binary(bytes) => {
            let mut hex = String::with_capacity(4 + bytes.len() * 2);
            hex.push_str("bin:");
            for &b in bytes {
                use core::fmt::Write;
                let _ = write!(&mut hex, "{b:02x}");
            }
            hex
        }
    }
}

/// Exact equality over [`CellValue`] using bitwise equality for `Float64` so `NaN == NaN`
/// behaves deterministically during `stage_edit`, `undo`, and `redo`.
fn cell_eq(a: &CellValue, b: &CellValue) -> bool {
    match (a, b) {
        (CellValue::Float64(x), CellValue::Float64(y)) => x.to_bits() == y.to_bits(),
        _ => a == b,
    }
}

impl PrimaryKeyRef {
    #[must_use]
    pub fn single(col: impl Into<String>, val: &CellValue) -> Self {
        Self(vec![(col.into(), canonical_cell_key(val))])
    }

    #[must_use]
    pub fn from_pairs(pairs: &[(String, CellValue)]) -> Self {
        Self(
            pairs
                .iter()
                .map(|(col, val)| (col.clone(), canonical_cell_key(val)))
                .collect(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct StagedCellEdit {
    old_value: CellValue,
    new_value: CellValue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum LedgerAction {
    EditCell {
        pk: PrimaryKeyRef,
        pk_values: Vec<(String, CellValue)>,
        column: String,
        base_value: CellValue,
        prev_value: CellValue,
        new_value: CellValue,
    },
    DeleteRow {
        pk: PrimaryKeyRef,
        pk_values: Vec<(String, CellValue)>,
        original_row: BTreeMap<String, CellValue>,
    },
    InsertRow {
        temp_id: String,
        prev_values: Option<BTreeMap<String, CellValue>>,
        values: BTreeMap<String, CellValue>,
    },
}

/// Generated commit plan shown in the SQL Preview (`👁`) sheet and passed to drivers on `⌘S`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedCommitPlan {
    pub statements: Vec<String>,
    pub rewind_entries: Vec<RewindEntry>,
    pub strictest_safe_mode: SafeModeAssessment,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedEditEntry {
    pub pk_key: String,
    pub column: String,
    pub new_value: String,
    #[serde(default)]
    pub is_null: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedInsertEntry {
    pub temp_id: String,
    pub values: BTreeMap<String, String>,
}

/// Complete snapshot of current staged ledger state for native grid overlays after edit/undo/redo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedLedgerSnapshot {
    pub pending_count: usize,
    pub can_undo: bool,
    pub can_redo: bool,
    pub edits: Vec<StagedEditEntry>,
    pub deleted_pks: Vec<String>,
    pub inserted_rows: Vec<StagedInsertEntry>,
}

type PkColumns = Vec<(String, CellValue)>;
type RowValues = BTreeMap<String, CellValue>;

/// Target table & policy context for generating a [`StagedCommitPlan`].
#[derive(Debug, Clone, Copy)]
pub struct CommitTarget<'a> {
    pub connection_id: &'a str,
    pub database_name: &'a str,
    pub schema: Option<&'a str>,
    pub table: &'a str,
    pub dialect: SqlDialect,
    pub safe_mode: SafeModeLevel,
}

/// Non-auto-committing staged change ledger for a single table grid (`AGENTS.md` §6).
#[derive(Debug, Default, Clone)]
pub struct PendingChangeLedger {
    modified: BTreeMap<PrimaryKeyRef, (PkColumns, BTreeMap<String, StagedCellEdit>)>,
    deleted: BTreeMap<PrimaryKeyRef, (PkColumns, RowValues)>,
    inserted: BTreeMap<String, RowValues>,
    undo_stack: Vec<LedgerAction>,
    redo_stack: Vec<LedgerAction>,
}

impl PendingChangeLedger {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stage an inline cell edit (rendered amber in the data grid; never auto-committed).
    /// Preserves the original committed `base_value` across repeated edits to the same cell
    /// so `undo()` steps cleanly through edit history and Data Rewind rollback SQL stays exact.
    pub fn stage_edit(
        &mut self,
        pk: PrimaryKeyRef,
        pk_values: Vec<(String, CellValue)>,
        column: impl Into<String>,
        old_value: CellValue,
        new_value: CellValue,
    ) {
        if pk_values.is_empty() || self.deleted.contains_key(&pk) {
            return;
        }
        let col = column.into();
        let entry = self
            .modified
            .entry(pk.clone())
            .or_insert_with(|| (pk_values.clone(), BTreeMap::new()));
        let (base_value, prev_value) = match entry.1.get(&col) {
            Some(existing) => (existing.old_value.clone(), existing.new_value.clone()),
            None => (old_value.clone(), old_value),
        };
        if cell_eq(&prev_value, &new_value) {
            if entry.1.is_empty() {
                self.modified.remove(&pk);
            }
            return;
        }
        if cell_eq(&base_value, &new_value) {
            entry.1.remove(&col);
            if entry.1.is_empty() {
                self.modified.remove(&pk);
            }
        } else {
            entry.1.insert(
                col.clone(),
                StagedCellEdit {
                    old_value: base_value.clone(),
                    new_value: new_value.clone(),
                },
            );
        }
        self.undo_stack.push(LedgerAction::EditCell {
            pk,
            pk_values,
            column: col,
            base_value,
            prev_value,
            new_value,
        });
        self.redo_stack.clear();
    }

    /// Stage a row deletion (rendered crimson in the data grid).
    /// Idempotent when the same primary key is already staged for deletion.
    pub fn stage_delete(
        &mut self,
        pk: PrimaryKeyRef,
        pk_values: Vec<(String, CellValue)>,
        original_row: BTreeMap<String, CellValue>,
    ) {
        if pk_values.is_empty() || self.deleted.contains_key(&pk) {
            return;
        }
        self.deleted
            .insert(pk.clone(), (pk_values.clone(), original_row.clone()));
        self.undo_stack.push(LedgerAction::DeleteRow {
            pk,
            pk_values,
            original_row,
        });
        self.redo_stack.clear();
    }

    /// Stage a newly inserted row (`+ Row`, rendered emerald in the data grid).
    pub fn stage_insert(
        &mut self,
        temp_id: impl Into<String>,
        values: BTreeMap<String, CellValue>,
    ) {
        let id = temp_id.into();
        let prev_values = self.inserted.insert(id.clone(), values.clone());
        self.undo_stack.push(LedgerAction::InsertRow {
            temp_id: id,
            prev_values,
            values,
        });
        self.redo_stack.clear();
    }

    /// Undo the most recent staged grid change (`⌥⌘Z`).
    pub fn undo(&mut self) -> bool {
        let Some(action) = self.undo_stack.pop() else {
            return false;
        };
        match &action {
            LedgerAction::EditCell {
                pk,
                pk_values,
                column,
                base_value,
                prev_value,
                ..
            } => {
                if cell_eq(prev_value, base_value) {
                    if let Some((_, cols)) = self.modified.get_mut(pk) {
                        cols.remove(column);
                        if cols.is_empty() {
                            self.modified.remove(pk);
                        }
                    }
                } else {
                    let entry = self
                        .modified
                        .entry(pk.clone())
                        .or_insert_with(|| (pk_values.clone(), BTreeMap::new()));
                    entry.1.insert(
                        column.clone(),
                        StagedCellEdit {
                            old_value: base_value.clone(),
                            new_value: prev_value.clone(),
                        },
                    );
                }
            }
            LedgerAction::DeleteRow { pk, .. } => {
                self.deleted.remove(pk);
            }
            LedgerAction::InsertRow {
                temp_id,
                prev_values,
                ..
            } => {
                if let Some(prev) = prev_values {
                    self.inserted.insert(temp_id.clone(), prev.clone());
                } else {
                    self.inserted.remove(temp_id);
                }
            }
        }
        self.redo_stack.push(action);
        true
    }

    /// Redo the last undone staged grid change (`⇧⌥⌘Z`).
    pub fn redo(&mut self) -> bool {
        let Some(action) = self.redo_stack.pop() else {
            return false;
        };
        match &action {
            LedgerAction::EditCell {
                pk,
                pk_values,
                column,
                base_value,
                new_value,
                ..
            } => {
                if cell_eq(new_value, base_value) {
                    if let Some((_, cols)) = self.modified.get_mut(pk) {
                        cols.remove(column);
                        if cols.is_empty() {
                            self.modified.remove(pk);
                        }
                    }
                } else {
                    let entry = self
                        .modified
                        .entry(pk.clone())
                        .or_insert_with(|| (pk_values.clone(), BTreeMap::new()));
                    entry.1.insert(
                        column.clone(),
                        StagedCellEdit {
                            old_value: base_value.clone(),
                            new_value: new_value.clone(),
                        },
                    );
                }
            }
            LedgerAction::DeleteRow {
                pk,
                pk_values,
                original_row,
            } => {
                self.deleted
                    .insert(pk.clone(), (pk_values.clone(), original_row.clone()));
            }
            LedgerAction::InsertRow {
                temp_id, values, ..
            } => {
                self.inserted.insert(temp_id.clone(), values.clone());
            }
        }
        self.undo_stack.push(action);
        true
    }

    /// Discard all uncommitted changes (`⇧⌘⌫`).
    pub fn discard_all(&mut self) {
        self.modified.clear();
        self.deleted.clear();
        self.inserted.clear();
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Total count of pending row/cell mutations shown in the toolbar commit badge & footer.
    /// Edits on rows also staged for deletion are excluded to match `build_commit_plan()`.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        let edits: usize = self
            .modified
            .iter()
            .filter(|(pk, _)| !self.deleted.contains_key(*pk))
            .map(|(_, (_, m))| m.len())
            .sum();
        edits + self.deleted.len() + self.inserted.len()
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Return a serializable snapshot of all staged edits, inserts, and deletes for UI sync.
    #[must_use]
    pub fn staged_snapshot(&self) -> StagedLedgerSnapshot {
        let pct_encode = |raw: &str| -> String {
            let mut out = String::with_capacity(raw.len());
            for ch in raw.chars() {
                match ch {
                    '%' => out.push_str("%25"),
                    '=' => out.push_str("%3D"),
                    '&' => out.push_str("%26"),
                    _ => out.push(ch),
                }
            }
            out
        };
        let format_ui_pk = |pk_vals: &[(String, CellValue)]| -> String {
            pk_vals
                .iter()
                .map(|(k, v)| {
                    if v.is_null() {
                        format!("{}=N:", pct_encode(k))
                    } else {
                        format!("{}=V:{}", pct_encode(k), pct_encode(&v.display_text()))
                    }
                })
                .collect::<Vec<_>>()
                .join("&")
        };
        let edits = self
            .modified
            .iter()
            .filter(|(pk, _)| !self.deleted.contains_key(*pk))
            .flat_map(|(_, (pk_vals, cols))| {
                let key_str = format_ui_pk(pk_vals);
                cols.iter().map(move |(col, e)| StagedEditEntry {
                    pk_key: key_str.clone(),
                    column: col.clone(),
                    new_value: e.new_value.display_text(),
                    is_null: e.new_value.is_null(),
                })
            })
            .collect();
        let deleted_pks = self
            .deleted
            .values()
            .map(|(pk_vals, _)| format_ui_pk(pk_vals))
            .collect();
        let inserted_rows = self
            .inserted
            .iter()
            .map(|(id, vals)| StagedInsertEntry {
                temp_id: id.clone(),
                values: vals
                    .iter()
                    .map(|(k, v)| (k.clone(), v.display_text()))
                    .collect(),
            })
            .collect();
        StagedLedgerSnapshot {
            pending_count: self.pending_count(),
            can_undo: self.can_undo(),
            can_redo: self.can_redo(),
            edits,
            deleted_pks,
            inserted_rows,
        }
    }

    /// Return the visual diff state of a cell (`Clean`, `Modified`, `Deleted`, `Inserted`).
    #[must_use]
    pub fn cell_state(&self, pk: &PrimaryKeyRef, column: &str) -> StagedCellState {
        if self.deleted.contains_key(pk) {
            return StagedCellState::Deleted;
        }
        if let Some((_, cols)) = self.modified.get(pk)
            && cols.contains_key(column)
        {
            return StagedCellState::Modified;
        }
        StagedCellState::Clean
    }

    /// Generate deterministic dialect-escaped SQL Preview statements, Safe Mode assessment,
    /// and Data Rewind rollback entries ready for atomic commit (`⌘S`).
    #[must_use]
    pub fn build_commit_plan(&self, target: CommitTarget<'_>, now_unix: i64) -> StagedCommitPlan {
        let CommitTarget {
            connection_id,
            database_name,
            schema,
            table,
            dialect,
            safe_mode,
        } = target;
        let qualified_table = match schema {
            Some(s) if !s.is_empty() && dialect != SqlDialect::Sqlite => {
                format!(
                    "{}.{}",
                    quote_identifier(s, dialect),
                    quote_identifier(table, dialect)
                )
            }
            _ => quote_identifier(table, dialect),
        };

        let mut statements = Vec::new();
        let mut rewind_entries = Vec::new();

        // 1. UPDATE statements for modified rows not also marked deleted.
        for (pk, (pk_vals, edits)) in &self.modified {
            if self.deleted.contains_key(pk) || edits.is_empty() || pk_vals.is_empty() {
                continue;
            }
            let set_clauses: Vec<String> = edits
                .iter()
                .map(|(col, edit)| {
                    format!(
                        "{} = {}",
                        quote_identifier(col, dialect),
                        quote_literal(&edit.new_value, dialect)
                    )
                })
                .collect();
            let rollback_clauses: Vec<String> = edits
                .iter()
                .map(|(col, edit)| {
                    format!(
                        "{} = {}",
                        quote_identifier(col, dialect),
                        quote_literal(&edit.old_value, dialect)
                    )
                })
                .collect();
            let where_clause = format_pk_where(pk_vals, dialect);
            // If any PK column itself was edited, rollback WHERE must match the new PK value!
            let rollback_pk_vals: Vec<(String, CellValue)> = pk_vals
                .iter()
                .map(|(col, val)| {
                    let next_val = edits
                        .get(col)
                        .map_or_else(|| val.clone(), |e| e.new_value.clone());
                    (col.clone(), next_val)
                })
                .collect();
            let rollback_where = format_pk_where(&rollback_pk_vals, dialect);

            statements.push(format!(
                "UPDATE {qualified_table} SET {} WHERE {where_clause};",
                set_clauses.join(", ")
            ));
            let rollback_sql = format!(
                "UPDATE {qualified_table} SET {} WHERE {rollback_where};",
                rollback_clauses.join(", ")
            );
            rewind_entries.push(RewindEntry {
                id: Uuid::now_v7().to_string(),
                connection_id: connection_id.to_owned(),
                database_name: database_name.to_owned(),
                table_name: table.to_owned(),
                primary_key_json: serde_json::to_string(pk).unwrap_or_default(),
                operation: "update".to_owned(),
                before_json: serde_json::to_string(
                    &edits
                        .iter()
                        .map(|(k, e)| (k, &e.old_value))
                        .collect::<BTreeMap<_, _>>(),
                )
                .ok(),
                after_json: serde_json::to_string(
                    &edits
                        .iter()
                        .map(|(k, e)| (k, &e.new_value))
                        .collect::<BTreeMap<_, _>>(),
                )
                .ok(),
                rollback_sql,
                committed_at: now_unix,
            });
        }

        // 2. INSERT statements for new rows (supports `DEFAULT VALUES`, or MySQL `() VALUES ()`).
        for (temp_id, values) in &self.inserted {
            if values.is_empty() {
                if dialect == SqlDialect::Mysql {
                    statements.push(format!("INSERT INTO {qualified_table} () VALUES ();"));
                } else {
                    statements.push(format!("INSERT INTO {qualified_table} DEFAULT VALUES;"));
                }
                rewind_entries.push(RewindEntry {
                    id: Uuid::now_v7().to_string(),
                    connection_id: connection_id.to_owned(),
                    database_name: database_name.to_owned(),
                    table_name: table.to_owned(),
                    primary_key_json: serde_json::to_string(temp_id).unwrap_or_default(),
                    operation: "insert".to_owned(),
                    before_json: None,
                    after_json: Some("{}".to_owned()),
                    rollback_sql: String::new(),
                    committed_at: now_unix,
                });
                continue;
            }
            let cols: Vec<String> = values
                .keys()
                .map(|c| quote_identifier(c, dialect))
                .collect();
            let vals: Vec<String> = values.values().map(|v| quote_literal(v, dialect)).collect();
            statements.push(format!(
                "INSERT INTO {qualified_table} ({}) VALUES ({});",
                cols.join(", "),
                vals.join(", ")
            ));
            let rollback_where = format_pk_where(
                &values
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect::<Vec<_>>(),
                dialect,
            );
            rewind_entries.push(RewindEntry {
                id: Uuid::now_v7().to_string(),
                connection_id: connection_id.to_owned(),
                database_name: database_name.to_owned(),
                table_name: table.to_owned(),
                primary_key_json: serde_json::to_string(temp_id).unwrap_or_default(),
                operation: "insert".to_owned(),
                before_json: None,
                after_json: serde_json::to_string(values).ok(),
                rollback_sql: format!("DELETE FROM {qualified_table} WHERE {rollback_where};"),
                committed_at: now_unix,
            });
        }

        // 3. DELETE statements for deleted rows (with full INSERT rollback for Data Rewind!).
        for (pk, (pk_vals, orig)) in &self.deleted {
            if pk_vals.is_empty() {
                continue;
            }
            let where_clause = format_pk_where(pk_vals, dialect);
            statements.push(format!(
                "DELETE FROM {qualified_table} WHERE {where_clause};"
            ));

            let cols: Vec<String> = orig.keys().map(|c| quote_identifier(c, dialect)).collect();
            let vals: Vec<String> = orig.values().map(|v| quote_literal(v, dialect)).collect();
            let rollback_sql = if !cols.is_empty() {
                format!(
                    "INSERT INTO {qualified_table} ({}) VALUES ({});",
                    cols.join(", "),
                    vals.join(", ")
                )
            } else {
                String::new()
            };
            rewind_entries.push(RewindEntry {
                id: Uuid::now_v7().to_string(),
                connection_id: connection_id.to_owned(),
                database_name: database_name.to_owned(),
                table_name: table.to_owned(),
                primary_key_json: serde_json::to_string(pk).unwrap_or_default(),
                operation: "delete".to_owned(),
                before_json: serde_json::to_string(orig).ok(),
                after_json: None,
                rollback_sql,
                committed_at: now_unix,
            });
        }

        let mut strictest = evaluate_safe_mode("SELECT 1", safe_mode, dialect);
        for sql in &statements {
            let candidate = evaluate_safe_mode(sql, safe_mode, dialect);
            if (
                action_rank(candidate.action),
                safety_class_rank(candidate.safety_class),
            ) > (
                action_rank(strictest.action),
                safety_class_rank(strictest.safety_class),
            ) {
                strictest = candidate;
            }
        }

        StagedCommitPlan {
            statements,
            rewind_entries,
            strictest_safe_mode: strictest,
        }
    }
}

fn action_rank(a: SafeModeAction) -> u8 {
    match a {
        SafeModeAction::Allow => 0,
        SafeModeAction::Confirm => 1,
        SafeModeAction::RequireBiometric => 2,
    }
}

fn safety_class_rank(c: StatementSafetyClass) -> u8 {
    match c {
        StatementSafetyClass::ReadOnly => 0,
        StatementSafetyClass::MutatingWithWhere => 1,
        StatementSafetyClass::Ddl => 2,
        StatementSafetyClass::MutatingWithoutWhere => 3,
        StatementSafetyClass::Destructive => 4,
    }
}

fn format_pk_where(pk_vals: &[(String, CellValue)], dialect: SqlDialect) -> String {
    pk_vals
        .iter()
        .map(|(col, val)| {
            let q = quote_identifier(col, dialect);
            let lit = quote_literal(val, dialect);
            if val.is_null() || lit == "NULL" {
                format!("{q} IS NULL")
            } else {
                format!("{q} = {lit}")
            }
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// Filter bar operator matching TablePlus horizontal filter chips (`DESIGN_SYSTEM.md` §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterOp {
    Eq,
    NotEq,
    Gt,
    Gte,
    Lt,
    Lte,
    Contains,
    IsNull,
    IsNotNull,
}

/// Single filter chip rule in the data grid filter bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterRule {
    pub column: String,
    pub op: FilterOp,
    pub value: String,
    pub join_or: bool,
}

/// Parameters for building a paginated table browse query from the Filter Bar UI.
#[derive(Debug, Clone)]
pub struct TableBrowseQuery<'a> {
    pub schema: Option<&'a str>,
    pub table: &'a str,
    pub filters: &'a [FilterRule],
    pub raw_where: Option<&'a str>,
    pub order_by: Option<(&'a str, bool)>,
    pub limit: usize,
    pub offset: usize,
    pub dialect: SqlDialect,
}

/// Validate a raw WHERE predicate so stacked statements, unbalanced parentheses,
/// MySQL executable comments, unclosed literals/comments, or mutating clauses cannot escape
/// the `WHERE (...)` wrapper of a browse query.
pub fn validate_raw_where_predicate(raw: &str, dialect: SqlDialect) -> QbResult<()> {
    let mut paren_depth: i64 = 0;
    for tok in tokenize(raw, dialect) {
        let slice = tok.slice(raw);
        match tok.kind {
            SqlTokenKind::Punctuation if slice == ";" => {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "raw WHERE filter must be a single predicate without ';'",
                ));
            }
            SqlTokenKind::Punctuation if slice == "(" => {
                paren_depth += 1;
            }
            SqlTokenKind::Punctuation if slice == ")" => {
                paren_depth -= 1;
                if paren_depth < 0 {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "raw WHERE filter has unbalanced closing parenthesis",
                    ));
                }
            }
            SqlTokenKind::Comment => {
                if slice.starts_with("/*") && !is_closed_block_comment(slice, dialect) {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "raw WHERE filter contains an unclosed block comment",
                    ));
                }
                if dialect == SqlDialect::Mysql
                    && (slice.starts_with("/*!")
                        || slice.starts_with("/*M!")
                        || slice.starts_with("/*m!"))
                {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "raw WHERE filter must not contain executable version comments",
                    ));
                }
            }
            SqlTokenKind::StringLiteral => {
                if !is_closed_string_literal(slice, dialect) {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "raw WHERE filter contains an unclosed string literal",
                    ));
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
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "raw WHERE filter contains an unclosed quoted identifier",
                ));
            }
            _ => {}
        }
    }
    if paren_depth != 0 {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "raw WHERE filter has unbalanced parentheses",
        ));
    }

    let wrapped = format!("SELECT 1 WHERE (\n{raw}\n)");
    let stmts = split_statements(&wrapped, dialect);
    if stmts.len() != 1 {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "raw WHERE filter must produce a single SQL statement",
        ));
    }
    let assessment = evaluate_safe_mode(&wrapped, SafeModeLevel::Guarded, dialect);
    if assessment.safety_class != StatementSafetyClass::ReadOnly {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "raw WHERE filter must be strictly read-only",
        ));
    }
    Ok(())
}

/// Build a validated paginated table browsing query from Filter Bar chips + sort order,
/// rejecting stacked `;` statements in `raw_where`.
pub fn try_build_table_browse_query(params: &TableBrowseQuery<'_>) -> QbResult<String> {
    if let Some(raw) = params.raw_where.filter(|w| !w.trim().is_empty()) {
        validate_raw_where_predicate(raw, params.dialect)?;
    }
    Ok(build_table_browse_query(params))
}

/// Build a safe paginated table browsing query from Filter Bar chips + sort order.
/// Wraps `raw_where` in `(\n...\n)` so trailing `--` comments cannot swallow `ORDER BY`/`LIMIT`,
/// and truncates at any unquoted `;` token as defense in depth.
#[must_use]
pub fn build_table_browse_query(params: &TableBrowseQuery<'_>) -> String {
    let TableBrowseQuery {
        schema,
        table,
        filters,
        raw_where,
        order_by,
        limit,
        offset,
        dialect,
    } = *params;
    let qualified = match schema {
        Some(s) if !s.is_empty() && dialect != SqlDialect::Sqlite => {
            format!(
                "{}.{}",
                quote_identifier(s, dialect),
                quote_identifier(table, dialect)
            )
        }
        _ => quote_identifier(table, dialect),
    };

    let mut sql = if dialect == SqlDialect::Mssql && limit == 0 {
        format!("SELECT TOP 0 * FROM {qualified}")
    } else {
        format!("SELECT * FROM {qualified}")
    };

    if let Some(raw) = raw_where.filter(|w| !w.trim().is_empty()) {
        // Fail closed if caller bypassed `try_build_table_browse_query` with an unsafe predicate.
        if validate_raw_where_predicate(raw, dialect).is_ok() {
            sql.push_str(" WHERE (\n");
            sql.push_str(raw.trim());
            sql.push_str("\n)");
        } else {
            sql.push_str(" WHERE 1 = 0");
        }
    } else if !filters.is_empty() {
        sql.push_str(" WHERE ");
        for (idx, rule) in filters.iter().enumerate() {
            if idx > 0 {
                sql.push_str(if rule.join_or { " OR " } else { " AND " });
            }
            let col = quote_identifier(&rule.column, dialect);
            let lit = quote_literal(&CellValue::Text(rule.value.clone()), dialect);
            let expr = match rule.op {
                FilterOp::Eq => format!("{col} = {lit}"),
                FilterOp::NotEq => format!("{col} <> {lit}"),
                FilterOp::Gt => format!("{col} > {lit}"),
                FilterOp::Gte => format!("{col} >= {lit}"),
                FilterOp::Lt => format!("{col} < {lit}"),
                FilterOp::Lte => format!("{col} <= {lit}"),
                FilterOp::Contains => {
                    let mut escaped = rule
                        .value
                        .replace('\\', "\\\\")
                        .replace('%', "\\%")
                        .replace('_', "\\_");
                    if dialect == SqlDialect::Mssql {
                        escaped = escaped.replace('[', "\\[");
                    }
                    let pat = quote_literal(&CellValue::Text(format!("%{escaped}%")), dialect);
                    let esc_lit = quote_literal(&CellValue::Text("\\".to_owned()), dialect);
                    if dialect == SqlDialect::Postgres {
                        format!("{col}::text ILIKE {pat} ESCAPE {esc_lit}")
                    } else if dialect == SqlDialect::Clickhouse {
                        format!("{col} LIKE {pat}")
                    } else {
                        format!("{col} LIKE {pat} ESCAPE {esc_lit}")
                    }
                }
                FilterOp::IsNull => format!("{col} IS NULL"),
                FilterOp::IsNotNull => format!("{col} IS NOT NULL"),
            };
            sql.push_str(&expr);
        }
    }

    if let Some((col, desc)) = order_by {
        sql.push_str(" ORDER BY ");
        sql.push_str(&quote_identifier(col, dialect));
        sql.push_str(if desc { " DESC" } else { " ASC" });
    } else if dialect == SqlDialect::Mssql && limit > 0 {
        sql.push_str(" ORDER BY (SELECT NULL)");
    }

    if dialect == SqlDialect::Mssql {
        if limit > 0 {
            sql.push_str(&format!(
                " OFFSET {offset} ROWS FETCH NEXT {limit} ROWS ONLY"
            ));
        }
    } else {
        sql.push_str(&format!(" LIMIT {limit} OFFSET {offset}"));
    }
    sql
}

/// Memory-bounded streaming result sink protecting against OOM on huge accidental queries ($O(1)$ per row).
#[derive(Debug)]
pub struct ByteLimitSink {
    result: ColumnarResultSet,
    max_bytes: usize,
    current_bytes: usize,
    hidden_columns: BTreeSet<String>,
}

impl ByteLimitSink {
    #[must_use]
    pub fn new(result: ColumnarResultSet, max_bytes: usize) -> Self {
        let current_bytes = result.approx_bytes();
        Self {
            result,
            max_bytes,
            current_bytes,
            hidden_columns: BTreeSet::new(),
        }
    }

    pub fn push_row(&mut self, row: Vec<CellValue>) -> bool {
        let cell_bytes = row
            .iter()
            .fold(0usize, |acc, c| acc.saturating_add(c.approx_bytes()));
        // Account for every column lane (including NULLs padded for short rows) and at least 1 byte/row.
        let lane_overhead = self.result.lanes.len().max(row.len()).max(1);
        let row_bytes = cell_bytes.saturating_add(lane_overhead);
        if self.current_bytes.saturating_add(row_bytes) > self.max_bytes {
            self.result.truncated = true;
            return false;
        }
        self.current_bytes = self.current_bytes.saturating_add(row_bytes);
        self.result.push_row(row);
        true
    }

    pub fn set_column_hidden(&mut self, col: &str, hidden: bool) {
        if hidden {
            self.hidden_columns.insert(col.to_owned());
        } else {
            self.hidden_columns.remove(col);
        }
    }

    #[must_use]
    pub fn finish(self) -> ColumnarResultSet {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staged_ledger_undo_redo_sql_preview_and_safe_mode() {
        let mut ledger = PendingChangeLedger::new();
        let pk = PrimaryKeyRef::single("id", &CellValue::Int64(42));
        let pk_vals = vec![("id".to_owned(), CellValue::Int64(42))];

        ledger.stage_edit(
            pk.clone(),
            pk_vals.clone(),
            "role",
            CellValue::Text("member".to_owned()),
            CellValue::Text("admin".to_owned()),
        );
        assert_eq!(ledger.pending_count(), 1);
        assert_eq!(ledger.cell_state(&pk, "role"), StagedCellState::Modified);

        let plan = ledger.build_commit_plan(
            CommitTarget {
                connection_id: "conn-1",
                database_name: "billing",
                schema: Some("public"),
                table: "users",
                dialect: SqlDialect::Postgres,
                safe_mode: SafeModeLevel::Guarded,
            },
            1_700_000_000,
        );
        assert_eq!(
            plan.statements,
            vec![r#"UPDATE "public"."users" SET "role" = 'admin' WHERE "id" = 42;"#]
        );
        assert_eq!(
            plan.rewind_entries[0].rollback_sql,
            r#"UPDATE "public"."users" SET "role" = 'member' WHERE "id" = 42;"#
        );
        assert_eq!(
            plan.strictest_safe_mode.action,
            SafeModeAction::RequireBiometric
        );

        assert!(ledger.undo());
        assert_eq!(ledger.pending_count(), 0);
        assert!(ledger.redo());
        assert_eq!(ledger.pending_count(), 1);

        // Repeated edits on the same cell (member -> admin -> owner) must step back cleanly
        // and preserve the original committed 'member' value in Data Rewind rollback SQL.
        ledger.stage_edit(
            pk.clone(),
            pk_vals.clone(),
            "role",
            CellValue::Text("admin".to_owned()),
            CellValue::Text("owner".to_owned()),
        );
        let plan2 = ledger.build_commit_plan(
            CommitTarget {
                connection_id: "conn-1",
                database_name: "billing",
                schema: Some("public"),
                table: "users",
                dialect: SqlDialect::Postgres,
                safe_mode: SafeModeLevel::Alert,
            },
            1_700_000_001,
        );
        assert_eq!(
            plan2.statements,
            vec![r#"UPDATE "public"."users" SET "role" = 'owner' WHERE "id" = 42;"#]
        );
        assert_eq!(
            plan2.rewind_entries[0].rollback_sql,
            r#"UPDATE "public"."users" SET "role" = 'member' WHERE "id" = 42;"#
        );

        assert!(ledger.undo());
        assert_eq!(ledger.pending_count(), 1);
        let snap = ledger.staged_snapshot();
        assert_eq!(snap.edits[0].new_value, "admin");
        assert!(ledger.undo());
        assert_eq!(ledger.pending_count(), 0);
    }

    #[test]
    fn builds_filter_bar_query_safely() {
        let filters = [FilterRule {
            column: "email".to_owned(),
            op: FilterOp::Contains,
            value: "pixelhaven".to_owned(),
            join_or: false,
        }];
        let sql = build_table_browse_query(&TableBrowseQuery {
            schema: Some("public"),
            table: "users",
            filters: &filters,
            raw_where: None,
            order_by: Some(("id", false)),
            limit: 100,
            offset: 0,
            dialect: SqlDialect::Postgres,
        });
        assert_eq!(
            sql,
            r#"SELECT * FROM "public"."users" WHERE "email"::text ILIKE '%pixelhaven%' ESCAPE '\' ORDER BY "id" ASC LIMIT 100 OFFSET 0"#
        );

        let wildcard_filters = [FilterRule {
            column: "code".to_owned(),
            op: FilterOp::Contains,
            value: r"50%_off\x".to_owned(),
            join_or: false,
        }];
        let pg_wild = build_table_browse_query(&TableBrowseQuery {
            schema: None,
            table: "coupons",
            filters: &wildcard_filters,
            raw_where: None,
            order_by: None,
            limit: 50,
            offset: 0,
            dialect: SqlDialect::Postgres,
        });
        assert_eq!(
            pg_wild,
            r#"SELECT * FROM "coupons" WHERE "code"::text ILIKE '%50\%\_off\\x%' ESCAPE '\' LIMIT 50 OFFSET 0"#
        );

        let mysql_wild = build_table_browse_query(&TableBrowseQuery {
            schema: None,
            table: "coupons",
            filters: &wildcard_filters,
            raw_where: None,
            order_by: None,
            limit: 50,
            offset: 0,
            dialect: SqlDialect::Mysql,
        });
        assert_eq!(
            mysql_wild,
            r"SELECT * FROM `coupons` WHERE `code` LIKE '%50\\%\\_off\\\\x%' ESCAPE '\\' LIMIT 50 OFFSET 0"
        );
    }

    #[test]
    fn deleted_row_suppresses_superseded_edits_and_is_idempotent() {
        let mut ledger = PendingChangeLedger::new();
        let pk = PrimaryKeyRef::single("id", &CellValue::Int64(7));
        let pk_vals = vec![("id".to_owned(), CellValue::Int64(7))];
        ledger.stage_edit(
            pk.clone(),
            pk_vals.clone(),
            "role",
            CellValue::Text("viewer".to_owned()),
            CellValue::Text("admin".to_owned()),
        );
        assert_eq!(ledger.pending_count(), 1);

        let mut orig = BTreeMap::new();
        orig.insert("id".to_owned(), CellValue::Int64(7));
        orig.insert("role".to_owned(), CellValue::Text("viewer".to_owned()));
        ledger.stage_delete(pk.clone(), pk_vals.clone(), orig.clone());
        // Calling stage_delete twice must not corrupt undo_stack.
        ledger.stage_delete(pk, pk_vals, orig);

        assert_eq!(ledger.pending_count(), 1);
        let snap = ledger.staged_snapshot();
        assert!(snap.edits.is_empty());
        assert_eq!(snap.deleted_pks.len(), 1);

        // Single undo restores the prior staged edit cleanly.
        assert!(ledger.undo());
        assert_eq!(ledger.pending_count(), 1);
        assert_eq!(ledger.staged_snapshot().edits.len(), 1);
        assert!(ledger.staged_snapshot().deleted_pks.is_empty());
    }

    #[test]
    fn pk_edit_rewind_sql_matches_new_pk_and_mssql_pagination_syntax() {
        let mut ledger = PendingChangeLedger::new();
        let pk = PrimaryKeyRef::single("id", &CellValue::Text("old-id".to_owned()));
        ledger.stage_edit(
            pk,
            vec![("id".to_owned(), CellValue::Text("old-id".to_owned()))],
            "id",
            CellValue::Text("old-id".to_owned()),
            CellValue::Text("new-id".to_owned()),
        );
        let plan = ledger.build_commit_plan(
            CommitTarget {
                connection_id: "c1",
                database_name: "db",
                schema: Some("public"),
                table: "users",
                dialect: SqlDialect::Postgres,
                safe_mode: SafeModeLevel::Alert,
            },
            1_700_000_000,
        );
        assert_eq!(
            plan.statements,
            vec![r#"UPDATE "public"."users" SET "id" = 'new-id' WHERE "id" = 'old-id';"#]
        );
        assert_eq!(
            plan.rewind_entries[0].rollback_sql,
            r#"UPDATE "public"."users" SET "id" = 'old-id' WHERE "id" = 'new-id';"#
        );

        let mssql = build_table_browse_query(&TableBrowseQuery {
            schema: Some("dbo"),
            table: "users",
            filters: &[],
            raw_where: None,
            order_by: None,
            limit: 50,
            offset: 100,
            dialect: SqlDialect::Mssql,
        });
        assert_eq!(
            mssql,
            "SELECT * FROM [dbo].[users] ORDER BY (SELECT NULL) OFFSET 100 ROWS FETCH NEXT 50 ROWS ONLY"
        );
    }
}
