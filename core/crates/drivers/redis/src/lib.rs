//! Clean-room async RESP2 Redis & Valkey Key-Value Tier-1 driver (`DataModel::KeyValue`).

use qb_core::{
    CellValue, ColumnMeta, ColumnType, ColumnarResultSet, DataModel, DriverCapabilities, ErrorCode,
    QbError, QbResult,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

/// Parsed RESP2 protocol value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RespValue {
    Simple(String),
    Error(String),
    Integer(i64),
    Bulk(Option<Vec<u8>>),
    Array(Vec<RespValue>),
}

/// Active Redis/Valkey TCP session.
#[derive(Debug)]
pub struct RedisDriver {
    reader: BufReader<TcpStream>,
}

impl RedisDriver {
    #[must_use]
    pub const fn capabilities() -> DriverCapabilities {
        DriverCapabilities {
            data_model: DataModel::KeyValue,
            supports_schemas: false,
            supports_transactions: false,
            supports_ddl_preview: false,
            supports_explain: false,
            supports_cancel: false,
        }
    }

    pub async fn connect_tcp(host: &str, port: u16, password: Option<&str>) -> QbResult<Self> {
        let stream = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            TcpStream::connect((host, port)),
        )
        .await
        .map_err(|_| QbError::new(ErrorCode::TransportFailed, "redis connect timed out"))?
        .map_err(|e| {
            QbError::new(
                ErrorCode::TransportFailed,
                format!("redis connect failed: {e}"),
            )
        })?;
        let mut drv = Self {
            reader: BufReader::new(stream),
        };
        if let Some(pw) = password {
            let res = drv.command(&["AUTH", pw]).await?;
            if let RespValue::Error(msg) = res {
                return Err(QbError::new(ErrorCode::AuthenticationFailed, msg));
            }
        }
        Ok(drv)
    }

    /// Encode and execute a single RESP2 command with a bounded 30s I/O timeout.
    pub async fn command(&mut self, args: &[&str]) -> QbResult<RespValue> {
        let frame = encode_resp_command(args);
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            self.reader
                .get_mut()
                .write_all(&frame)
                .await
                .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
            self.reader
                .get_mut()
                .flush()
                .await
                .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
            read_resp_value(&mut self.reader, 0).await
        })
        .await
        .map_err(|_| QbError::new(ErrorCode::TransportFailed, "redis command timed out"))?
    }

    /// Scan keys matching `pattern` into a native Key-Value `ColumnarResultSet` (`key`, `type`, `ttl`).
    /// Iterates Redis `SCAN` cursors until cursor returns `"0"` or `count` keys are collected.
    pub async fn scan_keys(&mut self, pattern: &str, count: usize) -> QbResult<ColumnarResultSet> {
        let target = count.max(1);
        let batch_hint = target.min(200).to_string();
        let mut cursor = "0".to_owned();
        let mut seen = std::collections::BTreeSet::new();

        let mut rs = ColumnarResultSet::new(vec![
            ColumnMeta {
                name: "key".to_owned(),
                type_name: "string".to_owned(),
                col_type: ColumnType::Text,
                is_primary_key: true,
                foreign_key_table: None,
            },
            ColumnMeta {
                name: "type".to_owned(),
                type_name: "string".to_owned(),
                col_type: ColumnType::Text,
                is_primary_key: false,
                foreign_key_table: None,
            },
            ColumnMeta {
                name: "ttl".to_owned(),
                type_name: "int64".to_owned(),
                col_type: ColumnType::Int64,
                is_primary_key: false,
                foreign_key_table: None,
            },
        ]);

        // Cap iterations so massive keyspaces stay responsive.
        for _ in 0..64 {
            let resp = self
                .command(&["SCAN", &cursor, "MATCH", pattern, "COUNT", &batch_hint])
                .await?;
            let RespValue::Array(parts) = resp else {
                break;
            };
            let next_cursor = match parts.first() {
                Some(RespValue::Bulk(Some(b))) => String::from_utf8_lossy(b).into_owned(),
                _ => "0".to_owned(),
            };
            if let Some(RespValue::Array(keys)) = parts.get(1) {
                for item in keys {
                    if rs.row_count >= target {
                        rs.truncated = true;
                        return Ok(rs);
                    }
                    if let RespValue::Bulk(Some(raw_key)) = item {
                        let key_str = String::from_utf8_lossy(raw_key).into_owned();
                        if !seen.insert(key_str.clone()) {
                            continue;
                        }
                        let kind = match self.command(&["TYPE", &key_str]).await? {
                            RespValue::Simple(t) => t,
                            _ => "unknown".to_owned(),
                        };
                        let ttl = match self.command(&["TTL", &key_str]).await? {
                            RespValue::Integer(t) => t,
                            _ => -1,
                        };
                        rs.push_row(vec![
                            CellValue::Text(key_str),
                            CellValue::Text(kind),
                            CellValue::Int64(ttl),
                        ]);
                    }
                }
            }
            if next_cursor == "0" || rs.row_count >= target {
                break;
            }
            cursor = next_cursor;
        }
        Ok(rs)
    }
}

/// Encode a RESP2 array of bulk strings cleanly.
#[must_use]
pub fn encode_resp_command(args: &[&str]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(args.len() * 16 + 16);
    buf.extend_from_slice(format!("*{}\r\n", args.len()).as_bytes());
    for arg in args {
        buf.extend_from_slice(format!("${}\r\n", arg.len()).as_bytes());
        buf.extend_from_slice(arg.as_bytes());
        buf.extend_from_slice(b"\r\n");
    }
    buf
}

const MAX_RESP_BULK_BYTES: usize = 64 * 1024 * 1024;
const MAX_RESP_ARRAY_ITEMS: usize = 1_000_000;
const MAX_RESP_DEPTH: usize = 16;

fn read_resp_value<'a>(
    reader: &'a mut BufReader<TcpStream>,
    depth: usize,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = QbResult<RespValue>> + Send + 'a>> {
    Box::pin(async move {
        if depth > MAX_RESP_DEPTH {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "RESP nesting depth limit exceeded",
            ));
        }
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        if n == 0 {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "redis connection closed unexpectedly",
            ));
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let prefix = trimmed
            .as_bytes()
            .first()
            .copied()
            .ok_or_else(|| QbError::new(ErrorCode::TransportFailed, "empty RESP frame"))?;
        let rest = trimmed.get(1..).unwrap_or("");
        match prefix {
            b'+' => Ok(RespValue::Simple(rest.to_owned())),
            b'-' => Ok(RespValue::Error(rest.to_owned())),
            b':' => {
                let v = rest.parse::<i64>().map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "invalid RESP integer")
                })?;
                Ok(RespValue::Integer(v))
            }
            b'$' => {
                let len = rest.parse::<isize>().map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "invalid RESP bulk length")
                })?;
                if len < 0 {
                    return Ok(RespValue::Bulk(None));
                }
                let byte_len = len as usize;
                if byte_len > MAX_RESP_BULK_BYTES {
                    return Err(QbError::new(
                        ErrorCode::TransportFailed,
                        "RESP bulk string exceeds 64 MiB limit",
                    ));
                }
                let mut buf = vec![0u8; byte_len];
                reader
                    .read_exact(&mut buf)
                    .await
                    .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
                let mut crlf = [0u8; 2];
                reader
                    .read_exact(&mut crlf)
                    .await
                    .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
                if crlf != *b"\r\n" {
                    return Err(QbError::new(
                        ErrorCode::TransportFailed,
                        "malformed RESP bulk string CRLF terminator",
                    ));
                }
                Ok(RespValue::Bulk(Some(buf)))
            }
            b'*' => {
                let count = rest.parse::<isize>().map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "invalid RESP array length")
                })?;
                if count <= 0 {
                    return Ok(RespValue::Array(Vec::new()));
                }
                let item_count = count as usize;
                if item_count > MAX_RESP_ARRAY_ITEMS {
                    return Err(QbError::new(
                        ErrorCode::TransportFailed,
                        "RESP array exceeds element limit",
                    ));
                }
                let mut items = Vec::with_capacity(item_count.min(4096));
                for _ in 0..item_count {
                    items.push(read_resp_value(reader, depth + 1).await?);
                }
                Ok(RespValue::Array(items))
            }
            _ => Err(QbError::new(
                ErrorCode::TransportFailed,
                "unsupported RESP frame prefix",
            )),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_resp2_command_frames() {
        let frame = encode_resp_command(&["SET", "session:1", "active"]);
        assert_eq!(
            frame,
            b"*3\r\n$3\r\nSET\r\n$9\r\nsession:1\r\n$6\r\nactive\r\n"
        );
    }
}
