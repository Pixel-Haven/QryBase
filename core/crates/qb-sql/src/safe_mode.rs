use crate::lexer::{SqlDialect, SqlTokenKind, tokenize};
use qb_core::SafeModeLevel;
use serde::{Deserialize, Serialize};

/// Risk category assigned to a SQL statement before execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatementSafetyClass {
    ReadOnly,
    MutatingWithWhere,
    MutatingWithoutWhere,
    Ddl,
    Destructive,
}

/// Gate action returned by Safe Mode evaluation (`PRD.md` §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafeModeAction {
    Allow,
    Confirm,
    RequireBiometric,
}

/// Complete Safe Mode assessment presented to the native confirmation sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafeModeAssessment {
    pub safety_class: StatementSafetyClass,
    pub action: SafeModeAction,
    pub reason: String,
}

/// Classify a SQL statement and evaluate it against [`SafeModeLevel`].
#[must_use]
pub fn evaluate_safe_mode(
    sql: &str,
    level: SafeModeLevel,
    dialect: SqlDialect,
) -> SafeModeAssessment {
    let tokens = tokenize(sql, dialect);
    let words: Vec<String> = tokens
        .iter()
        .filter(|t| !matches!(t.kind, SqlTokenKind::Whitespace | SqlTokenKind::Comment))
        .map(|t| t.slice(sql).to_ascii_uppercase())
        .collect();

    let first = words.first().map(String::as_str).unwrap_or("");
    let has_where = words.iter().any(|w| w == "WHERE");

    let (safety_class, reason) = match first {
        "" | "SELECT" | "SHOW" | "EXPLAIN" | "DESCRIBE" | "DESC" | "PRAGMA" | "VALUES" => {
            (StatementSafetyClass::ReadOnly, "Read-only query".to_owned())
        }
        "WITH" => classify_cte(&words),
        "INSERT" => (
            StatementSafetyClass::MutatingWithWhere,
            "INSERT statement modifies table data".to_owned(),
        ),
        "UPDATE" => {
            if has_where {
                (
                    StatementSafetyClass::MutatingWithWhere,
                    "UPDATE statement modifies matching rows".to_owned(),
                )
            } else {
                (
                    StatementSafetyClass::MutatingWithoutWhere,
                    "UPDATE statement has NO WHERE clause and will modify every row".to_owned(),
                )
            }
        }
        "DELETE" => {
            if has_where {
                (
                    StatementSafetyClass::MutatingWithWhere,
                    "DELETE statement removes matching rows".to_owned(),
                )
            } else {
                (
                    StatementSafetyClass::Destructive,
                    "DELETE statement has NO WHERE clause and will delete every row".to_owned(),
                )
            }
        }
        "DROP" | "TRUNCATE" => (
            StatementSafetyClass::Destructive,
            format!("{first} permanently destroys data or schema objects"),
        ),
        "ALTER" | "CREATE" | "GRANT" | "REVOKE" | "RENAME" => (
            StatementSafetyClass::Ddl,
            format!("{first} modifies database schema or permissions"),
        ),
        _ => (
            StatementSafetyClass::MutatingWithWhere,
            format!("Statement {first} may modify database state"),
        ),
    };

    let action = match (level, safety_class) {
        (SafeModeLevel::Off, _) | (_, StatementSafetyClass::ReadOnly) => SafeModeAction::Allow,
        (SafeModeLevel::Alert, _) => SafeModeAction::Confirm,
        (SafeModeLevel::Guarded, _) => SafeModeAction::RequireBiometric,
    };

    SafeModeAssessment {
        safety_class,
        action,
        reason,
    }
}

fn classify_cte(words: &[String]) -> (StatementSafetyClass, String) {
    let has_where = words.iter().any(|w| w == "WHERE");
    for w in words {
        match w.as_str() {
            "DELETE" => {
                return if has_where {
                    (
                        StatementSafetyClass::MutatingWithWhere,
                        "CTE executes DELETE".to_owned(),
                    )
                } else {
                    (
                        StatementSafetyClass::Destructive,
                        "CTE executes DELETE without WHERE".to_owned(),
                    )
                };
            }
            "UPDATE" => {
                return if has_where {
                    (
                        StatementSafetyClass::MutatingWithWhere,
                        "CTE executes UPDATE".to_owned(),
                    )
                } else {
                    (
                        StatementSafetyClass::MutatingWithoutWhere,
                        "CTE executes UPDATE without WHERE".to_owned(),
                    )
                };
            }
            "INSERT" => {
                return (
                    StatementSafetyClass::MutatingWithWhere,
                    "CTE executes INSERT".to_owned(),
                );
            }
            _ => {}
        }
    }
    (
        StatementSafetyClass::ReadOnly,
        "Read-only CTE query".to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_mode_detects_missing_where_and_guarded_biometrics() {
        let del = evaluate_safe_mode(
            "DELETE FROM users;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(del.safety_class, StatementSafetyClass::Destructive);
        assert_eq!(del.action, SafeModeAction::RequireBiometric);

        let sel = evaluate_safe_mode(
            "SELECT * FROM users;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(sel.safety_class, StatementSafetyClass::ReadOnly);
        assert_eq!(sel.action, SafeModeAction::Allow);

        let upd = evaluate_safe_mode(
            "UPDATE users SET status = 'inactive' WHERE id = 1;",
            SafeModeLevel::Alert,
            SqlDialect::Postgres,
        );
        assert_eq!(upd.safety_class, StatementSafetyClass::MutatingWithWhere);
        assert_eq!(upd.action, SafeModeAction::Confirm);
    }
}
