//! Clean-room dialect-aware SQL tooling for QryBase (`qb-sql`).

pub mod completion;
pub mod formatter;
pub mod identifier;
pub mod lexer;
pub mod safe_mode;
pub mod splitter;

pub use completion::{CompletionItem, CompletionKind, complete_sql};
pub use formatter::beautify_sql;
pub use identifier::{quote_identifier, quote_literal};
pub use lexer::{
    SqlDialect, SqlToken, SqlTokenKind, is_closed_block_comment, is_closed_quoted_identifier,
    is_closed_string_literal, tokenize, tokenize_json_dsl, tokenize_kafka, tokenize_redis,
};
pub use safe_mode::{
    SafeModeAction, SafeModeAssessment, StatementSafetyClass, evaluate_kafka_safe_mode,
    evaluate_redis_safe_mode, evaluate_safe_mode,
};
pub use splitter::{StatementSpan, split_statements, statement_at_cursor};
