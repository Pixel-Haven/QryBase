//! Kafka console command parser supporting native Kafka commands (`TOPICS`, `CONSUME`,
//! `PRODUCE`, `DESCRIBE`, `OFFSETS`, `GROUPS`, `BROKERS`, `CREATE TOPIC`, `DELETE TOPIC`)
//! and SQL-like topic browse (`SELECT * FROM <topic> [LIMIT n]`).

use qb_core::{ErrorCode, QbError, QbResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OffsetSpec {
    /// Start near the tail (`max(earliest, latest - limit)`), ideal for inspecting recent events.
    Recent,
    Earliest,
    Latest,
    Exact(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KafkaCommand {
    ListTopics,
    ListBrokers,
    DescribeTopic {
        topic: String,
    },
    TopicOffsets {
        topic: String,
    },
    Consume {
        topic: String,
        partition: Option<i32>,
        offset: OffsetSpec,
        limit: usize,
    },
    Produce {
        topic: String,
        partition: i32,
        key: Option<String>,
        value: String,
        headers: Vec<(String, String)>,
    },
    ListGroups,
    DescribeGroup {
        group_id: String,
    },
    CreateTopic {
        topic: String,
        partitions: i32,
        replication_factor: i16,
    },
    DeleteTopic {
        topic: String,
    },
}

/// Tokenize a Kafka command string respecting single/double-quoted literals with escapes.
#[must_use]
pub fn split_kafka_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();
    let mut in_token = false;

    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == '\\' {
                    if let Some(next) = chars.next() {
                        match next {
                            'n' => cur.push('\n'),
                            'r' => cur.push('\r'),
                            't' => cur.push('\t'),
                            other => cur.push(other),
                        }
                    }
                } else if ch == q {
                    quote = None;
                } else {
                    cur.push(ch);
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                    in_token = true;
                } else if ch == '-' && chars.peek() == Some(&'-') {
                    // Skip `--` line comment
                    for c in chars.by_ref() {
                        if c == '\n' {
                            break;
                        }
                    }
                    if in_token {
                        args.push(std::mem::take(&mut cur));
                        in_token = false;
                    }
                } else if ch == '#' && !in_token {
                    for c in chars.by_ref() {
                        if c == '\n' {
                            break;
                        }
                    }
                } else if ch.is_whitespace() || ch == ';' {
                    if in_token {
                        args.push(std::mem::take(&mut cur));
                        in_token = false;
                    }
                } else {
                    cur.push(ch);
                    in_token = true;
                }
            }
        }
    }
    if in_token {
        args.push(cur);
    }
    args
}

fn strip_quotes(raw: &str) -> String {
    let t = raw.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"'))
            || (t.starts_with('\'') && t.ends_with('\''))
            || (t.starts_with('`') && t.ends_with('`')))
    {
        t[1..t.len() - 1].to_owned()
    } else {
        t.to_owned()
    }
}

/// Parse a user-entered Kafka command (or SQL-style `SELECT * FROM <topic> [LIMIT n]`).
pub fn parse_kafka_command(raw: &str, default_limit: usize) -> QbResult<KafkaCommand> {
    let tokens = split_kafka_args(raw);
    if tokens.is_empty() {
        return Ok(KafkaCommand::ListTopics);
    }
    let cmd = tokens[0].to_ascii_uppercase();
    let second = tokens.get(1).map(|s| s.to_ascii_uppercase());

    match cmd.as_str() {
        "TOPICS" => Ok(KafkaCommand::ListTopics),
        "BROKERS" | "CLUSTER" | "INFO" => Ok(KafkaCommand::ListBrokers),
        "GROUPS" => Ok(KafkaCommand::ListGroups),
        "LIST" | "SHOW" => match second.as_deref() {
            None | Some("TOPICS") => Ok(KafkaCommand::ListTopics),
            Some("BROKERS" | "CLUSTER") => Ok(KafkaCommand::ListBrokers),
            Some("GROUPS" | "CONSUMERS") => Ok(KafkaCommand::ListGroups),
            Some(other) => Err(QbError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "unknown Kafka {cmd} target '{other}' (expected TOPICS, BROKERS, or GROUPS)"
                ),
            )),
        },
        "DESCRIBE" | "DESC" => {
            if second.as_deref() == Some("GROUP") {
                let group_id = tokens
                    .get(2)
                    .map(|s| strip_quotes(s))
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        QbError::new(
                            ErrorCode::InvalidArgument,
                            "DESCRIBE GROUP requires a group id",
                        )
                    })?;
                return Ok(KafkaCommand::DescribeGroup { group_id });
            }
            let idx = if second.as_deref() == Some("TOPIC") {
                2
            } else {
                1
            };
            let topic = tokens
                .get(idx)
                .map(|s| strip_quotes(s))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    QbError::new(ErrorCode::InvalidArgument, "DESCRIBE requires a topic name")
                })?;
            Ok(KafkaCommand::DescribeTopic { topic })
        }
        "OFFSETS" => {
            let idx = if second.as_deref() == Some("TOPIC") {
                2
            } else {
                1
            };
            let topic = tokens
                .get(idx)
                .map(|s| strip_quotes(s))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    QbError::new(ErrorCode::InvalidArgument, "OFFSETS requires a topic name")
                })?;
            Ok(KafkaCommand::TopicOffsets { topic })
        }
        "CONSUME" | "FETCH" | "PEEK" => {
            let topic = tokens
                .get(1)
                .map(|s| strip_quotes(s))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    QbError::new(
                        ErrorCode::InvalidArgument,
                        "CONSUME requires a topic name (e.g. CONSUME orders LIMIT 50)",
                    )
                })?;
            let mut partition: Option<i32> = None;
            let mut offset = OffsetSpec::Recent;
            let mut limit = default_limit.max(1);
            let mut i = 2usize;
            while i < tokens.len() {
                let kw = tokens[i].to_ascii_uppercase();
                match kw.as_str() {
                    "PARTITION" | "PART" => {
                        let v = tokens.get(i + 1).ok_or_else(|| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                "PARTITION requires an integer",
                            )
                        })?;
                        partition = Some(v.parse::<i32>().map_err(|_| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                format!("invalid partition '{v}'"),
                            )
                        })?);
                        i += 2;
                    }
                    "OFFSET" | "FROM" => {
                        let v = tokens.get(i + 1).ok_or_else(|| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                "OFFSET requires earliest, latest, recent, or an integer offset",
                            )
                        })?;
                        offset = match v.to_ascii_lowercase().as_str() {
                            "earliest" | "beginning" | "start" => OffsetSpec::Earliest,
                            "latest" | "end" => OffsetSpec::Latest,
                            "recent" | "tail" => OffsetSpec::Recent,
                            other => {
                                let n = other.parse::<i64>().map_err(|_| {
                                    QbError::new(
                                        ErrorCode::InvalidArgument,
                                        format!("invalid Kafka offset '{other}'"),
                                    )
                                })?;
                                OffsetSpec::Exact(n.max(0))
                            }
                        };
                        i += 2;
                    }
                    "LIMIT" => {
                        let v = tokens.get(i + 1).ok_or_else(|| {
                            QbError::new(ErrorCode::InvalidArgument, "LIMIT requires an integer")
                        })?;
                        limit = v
                            .parse::<usize>()
                            .map_err(|_| {
                                QbError::new(
                                    ErrorCode::InvalidArgument,
                                    format!("invalid LIMIT '{v}'"),
                                )
                            })?
                            .clamp(1, 5000);
                        i += 2;
                    }
                    other => {
                        return Err(QbError::new(
                            ErrorCode::InvalidArgument,
                            format!("unexpected CONSUME clause '{other}'"),
                        ));
                    }
                }
            }
            Ok(KafkaCommand::Consume {
                topic,
                partition,
                offset,
                limit,
            })
        }
        "SELECT" => {
            // Support SQL-like `SELECT * FROM <topic> [WHERE partition = N] [LIMIT M]`
            // so sidebar topic click & table browse work identically to SQL engines.
            let from_pos = tokens
                .iter()
                .position(|t| t.eq_ignore_ascii_case("FROM"))
                .ok_or_else(|| {
                    QbError::new(
                        ErrorCode::InvalidArgument,
                        "Kafka SELECT requires FROM <topic>",
                    )
                })?;
            let raw_target = tokens.get(from_pos + 1).ok_or_else(|| {
                QbError::new(ErrorCode::InvalidArgument, "missing topic name after FROM")
            })?;
            // Strip optional schema prefix like `"kafka"."orders"` -> `orders`
            let topic = if let Some((_, tbl)) = raw_target.rsplit_once('.') {
                strip_quotes(tbl)
            } else {
                strip_quotes(raw_target)
            };
            let mut partition: Option<i32> = None;
            let mut offset = OffsetSpec::Recent;
            let mut limit = default_limit.max(1);
            let mut i = from_pos + 2;
            while i < tokens.len() {
                if tokens[i].eq_ignore_ascii_case("LIMIT")
                    && let Some(v) = tokens.get(i + 1)
                    && let Ok(n) = v.parse::<usize>()
                {
                    limit = n.clamp(1, 5000);
                    i += 2;
                    continue;
                }
                if tokens[i].eq_ignore_ascii_case("partition")
                    && tokens.get(i + 1).map(String::as_str) == Some("=")
                    && let Some(v) = tokens.get(i + 2)
                    && let Ok(p) = v.parse::<i32>()
                {
                    partition = Some(p);
                    i += 3;
                    continue;
                }
                if tokens[i].eq_ignore_ascii_case("offset")
                    && matches!(
                        tokens.get(i + 1).map(String::as_str),
                        Some("=" | ">=" | ">")
                    )
                    && let Some(v) = tokens.get(i + 2)
                    && let Ok(o) = v.parse::<i64>()
                {
                    offset = OffsetSpec::Exact(o.max(0));
                    i += 3;
                    continue;
                }
                i += 1;
            }
            Ok(KafkaCommand::Consume {
                topic,
                partition,
                offset,
                limit,
            })
        }
        "PRODUCE" | "PUBLISH" => {
            let topic = tokens
                .get(1)
                .map(|s| strip_quotes(s))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    QbError::new(
                        ErrorCode::InvalidArgument,
                        "PRODUCE requires a topic name (e.g. PRODUCE orders KEY 'k1' VALUE '{\"ok\":true}')",
                    )
                })?;
            let mut partition = 0i32;
            let mut key: Option<String> = None;
            let mut value: Option<String> = None;
            let mut headers: Vec<(String, String)> = Vec::new();
            let mut i = 2usize;
            while i < tokens.len() {
                let kw = tokens[i].to_ascii_uppercase();
                match kw.as_str() {
                    "PARTITION" | "PART" => {
                        let v = tokens.get(i + 1).ok_or_else(|| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                "PARTITION requires an integer",
                            )
                        })?;
                        partition = v.parse::<i32>().map_err(|_| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                format!("invalid partition '{v}'"),
                            )
                        })?;
                        i += 2;
                    }
                    "KEY" => {
                        let v = tokens.get(i + 1).ok_or_else(|| {
                            QbError::new(ErrorCode::InvalidArgument, "KEY requires a value")
                        })?;
                        key = Some(v.clone());
                        i += 2;
                    }
                    "VALUE" | "PAYLOAD" | "MSG" => {
                        let v = tokens.get(i + 1).ok_or_else(|| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                "VALUE requires a payload string",
                            )
                        })?;
                        value = Some(v.clone());
                        i += 2;
                    }
                    "HEADER" => {
                        let hk = tokens.get(i + 1).ok_or_else(|| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                "HEADER requires key and value",
                            )
                        })?;
                        let hv = tokens.get(i + 2).ok_or_else(|| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                "HEADER requires key and value",
                            )
                        })?;
                        headers.push((hk.clone(), hv.clone()));
                        i += 3;
                    }
                    _ => {
                        // Shorthand: `PRODUCE topic '{"hello":"world"}'`
                        if value.is_none() && i == tokens.len() - 1 {
                            value = Some(tokens[i].clone());
                            i += 1;
                        } else {
                            return Err(QbError::new(
                                ErrorCode::InvalidArgument,
                                format!("unexpected PRODUCE token '{}'", tokens[i]),
                            ));
                        }
                    }
                }
            }
            let payload = value.ok_or_else(|| {
                QbError::new(
                    ErrorCode::InvalidArgument,
                    "PRODUCE requires VALUE '<payload>'",
                )
            })?;
            Ok(KafkaCommand::Produce {
                topic,
                partition,
                key,
                value: payload,
                headers,
            })
        }
        "CREATE" => {
            if second.as_deref() != Some("TOPIC") {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "expected CREATE TOPIC <name> [PARTITIONS <n>] [REPLICATION <n>]",
                ));
            }
            let topic = tokens
                .get(2)
                .map(|s| strip_quotes(s))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    QbError::new(
                        ErrorCode::InvalidArgument,
                        "CREATE TOPIC requires a topic name",
                    )
                })?;
            let mut partitions = 1i32;
            let mut replication_factor = 1i16;
            let mut i = 3usize;
            while i < tokens.len() {
                let kw = tokens[i].to_ascii_uppercase();
                match kw.as_str() {
                    "PARTITIONS" => {
                        let v = tokens.get(i + 1).ok_or_else(|| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                "PARTITIONS requires a positive integer",
                            )
                        })?;
                        partitions = v.parse::<i32>().map_err(|_| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                format!("invalid PARTITIONS '{v}'"),
                            )
                        })?;
                        if partitions <= 0 {
                            return Err(QbError::new(
                                ErrorCode::InvalidArgument,
                                "PARTITIONS must be >= 1",
                            ));
                        }
                        i += 2;
                    }
                    "REPLICATION" | "REPLICAS" => {
                        let v = tokens.get(i + 1).ok_or_else(|| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                "REPLICATION requires a positive integer",
                            )
                        })?;
                        replication_factor = v.parse::<i16>().map_err(|_| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                format!("invalid REPLICATION '{v}'"),
                            )
                        })?;
                        if replication_factor <= 0 {
                            return Err(QbError::new(
                                ErrorCode::InvalidArgument,
                                "REPLICATION must be >= 1",
                            ));
                        }
                        i += 2;
                    }
                    other => {
                        return Err(QbError::new(
                            ErrorCode::InvalidArgument,
                            format!("unexpected CREATE TOPIC clause '{other}'"),
                        ));
                    }
                }
            }
            Ok(KafkaCommand::CreateTopic {
                topic,
                partitions,
                replication_factor,
            })
        }
        "DELETE" | "DROP" => {
            if second.as_deref() != Some("TOPIC") {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    format!("expected {cmd} TOPIC <name>"),
                ));
            }
            let topic = tokens
                .get(2)
                .map(|s| strip_quotes(s))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    QbError::new(
                        ErrorCode::InvalidArgument,
                        format!("{cmd} TOPIC requires a topic name"),
                    )
                })?;
            Ok(KafkaCommand::DeleteTopic { topic })
        }
        other => Err(QbError::new(
            ErrorCode::InvalidArgument,
            format!(
                "unknown Kafka command '{other}' (supported: TOPICS, BROKERS, DESCRIBE, OFFSETS, CONSUME, PRODUCE, GROUPS, CREATE TOPIC, DELETE TOPIC)"
            ),
        )),
    }
}
