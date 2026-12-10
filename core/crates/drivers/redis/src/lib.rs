//! Clean-room async RESP2/RESP3 Redis & Valkey Key-Value Tier-1 driver (`DataModel::KeyValue`).

use qb_core::{
    CellValue, ColumnMeta, ColumnType, ColumnarResultSet, DataModel, DriverCapabilities, ErrorCode,
    QbError, QbResult, TlsMode,
};
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, ServerName};
use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{
    AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf,
};
use tokio::net::TcpStream;

/// Parsed RESP2/RESP3 protocol value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RespValue {
    Simple(String),
    Error(String),
    Integer(i64),
    Bulk(Option<Vec<u8>>),
    Array(Vec<RespValue>),
    NullArray,
    Bool(bool),
    Double(String),
}

enum RedisStream {
    Plain(TcpStream),
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
}

impl std::fmt::Debug for RedisStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plain(_) => f.write_str("RedisStream::Plain"),
            Self::Tls(_) => f.write_str("RedisStream::Tls"),
        }
    }
}

impl AsyncRead for RedisStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match &mut *self {
            Self::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for RedisStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match &mut *self {
            Self::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut *self {
            Self::Plain(s) => Pin::new(s).poll_flush(cx),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut *self {
            Self::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

/// Active Redis/Valkey TCP or TLS session.
#[derive(Debug)]
pub struct RedisDriver {
    reader: BufReader<RedisStream>,
    /// Set whenever a command times out or fails mid-frame so stale bytes are never read as a
    /// subsequent command's reply.
    poisoned: bool,
}

fn build_redis_tls_config(ca_path: Option<&Path>) -> QbResult<Arc<rustls::ClientConfig>> {
    let mut roots = rustls::RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    for cert in native.certs {
        let _ = roots.add(cert);
    }
    if let Some(path) = ca_path {
        let pem = std::fs::read(path).map_err(|e| {
            QbError::new(
                ErrorCode::TlsVerificationFailed,
                format!("read TLS CA file: {e}"),
            )
        })?;
        let mut added = 0usize;
        for cert in CertificateDer::pem_slice_iter(&pem) {
            let der = cert.map_err(|e| {
                QbError::new(
                    ErrorCode::TlsVerificationFailed,
                    format!("parse TLS CA PEM: {e}"),
                )
            })?;
            roots.add(der).map_err(|e| {
                QbError::new(
                    ErrorCode::TlsVerificationFailed,
                    format!("add TLS CA cert: {e}"),
                )
            })?;
            added += 1;
        }
        if added == 0 {
            return Err(QbError::new(
                ErrorCode::TlsVerificationFailed,
                "TLS CA PEM file contains no certificates",
            ));
        }
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| QbError::new(ErrorCode::TlsVerificationFailed, format!("tls config: {e}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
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
        Self::connect_tcp_with_options(host, port, None, password, TlsMode::Disable, None).await
    }

    /// Connect to Redis/Valkey with optional ACL username, password, TLS mode, and custom CA PEM.
    pub async fn connect_tcp_with_options(
        host: &str,
        port: u16,
        username: Option<&str>,
        password: Option<&str>,
        tls_mode: TlsMode,
        tls_ca_path: Option<&Path>,
    ) -> QbResult<Self> {
        let tcp = tokio::time::timeout(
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

        let stream = match tls_mode {
            TlsMode::Disable | TlsMode::Prefer => RedisStream::Plain(tcp),
            TlsMode::Require | TlsMode::VerifyCa | TlsMode::VerifyFull => {
                let tls_cfg = build_redis_tls_config(tls_ca_path)?;
                let server_name = ServerName::try_from(host.to_owned()).map_err(|e| {
                    QbError::new(
                        ErrorCode::TlsVerificationFailed,
                        format!("invalid Redis TLS host: {e}"),
                    )
                })?;
                let connector = tokio_rustls::TlsConnector::from(tls_cfg);
                let tls_stream = tokio::time::timeout(
                    std::time::Duration::from_secs(10),
                    connector.connect(server_name, tcp),
                )
                .await
                .map_err(|_| {
                    QbError::new(
                        ErrorCode::TlsVerificationFailed,
                        "redis TLS handshake timed out",
                    )
                })?
                .map_err(|e| {
                    QbError::new(
                        ErrorCode::TlsVerificationFailed,
                        format!("redis TLS handshake failed: {e}"),
                    )
                })?;
                RedisStream::Tls(Box::new(tls_stream))
            }
        };

        let mut drv = Self {
            reader: BufReader::new(stream),
            poisoned: false,
        };
        if let Some(pw) = password {
            let res = match username.map(str::trim).filter(|u| !u.is_empty()) {
                Some(user) => drv.command(&["AUTH", user, pw]).await?,
                None => drv.command(&["AUTH", pw]).await?,
            };
            if let RespValue::Error(msg) = res {
                return Err(QbError::new(ErrorCode::AuthenticationFailed, msg));
            }
        }
        Ok(drv)
    }

    /// Encode and execute a single UTF-8 RESP command with a bounded 30s I/O timeout.
    pub async fn command(&mut self, args: &[&str]) -> QbResult<RespValue> {
        let byte_args: Vec<&[u8]> = args.iter().map(|s| s.as_bytes()).collect();
        self.command_bytes(&byte_args).await
    }

    /// Encode and execute a binary-safe RESP command with a bounded 30s I/O timeout.
    pub async fn command_bytes(&mut self, args: &[&[u8]]) -> QbResult<RespValue> {
        if self.poisoned {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "redis connection desynchronized after timeout or protocol error; reconnect required",
            ));
        }
        let frame = encode_resp_command_bytes(args);
        // Mark poisoned before I/O so if timeout/cancellation drops the future mid-frame,
        // no subsequent command can read half-consumed reply bytes.
        self.poisoned = true;
        let result = tokio::time::timeout(std::time::Duration::from_secs(30), async {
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
        .map_err(|_| QbError::new(ErrorCode::TransportFailed, "redis command timed out"))?;

        if result.is_ok() {
            self.poisoned = false;
        }
        result
    }

    /// Scan keys matching `pattern` into a native Key-Value `ColumnarResultSet` (`key`, `type`, `ttl`).
    /// Binary-safe: passes raw key bytes to `TYPE`/`TTL` and deduplicates by exact byte key.
    pub async fn scan_keys(&mut self, pattern: &str, count: usize) -> QbResult<ColumnarResultSet> {
        let target = count.max(1);
        let batch_hint = target.min(200).to_string();
        let mut cursor = "0".to_owned();
        let mut seen: BTreeSet<Vec<u8>> = BTreeSet::new();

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
        for iter_idx in 0..64 {
            let resp = self
                .command(&["SCAN", &cursor, "MATCH", pattern, "COUNT", &batch_hint])
                .await?;
            let parts = match resp {
                RespValue::Array(p) => p,
                RespValue::Error(msg) => {
                    let code = if msg.starts_with("NOAUTH") || msg.starts_with("NOPERM") {
                        ErrorCode::AuthenticationFailed
                    } else {
                        ErrorCode::InvalidArgument
                    };
                    return Err(QbError::new(code, format!("redis SCAN failed: {msg}")));
                }
                _ => {
                    return Err(QbError::new(
                        ErrorCode::TransportFailed,
                        "unexpected non-array reply to Redis SCAN",
                    ));
                }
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
                        if !seen.insert(raw_key.clone()) {
                            continue;
                        }
                        let kind = match self.command_bytes(&[b"TYPE", raw_key.as_slice()]).await? {
                            RespValue::Simple(t) => t,
                            RespValue::Error(e) => format!("ERR: {e}"),
                            _ => "unknown".to_owned(),
                        };
                        let ttl = match self.command_bytes(&[b"TTL", raw_key.as_slice()]).await? {
                            RespValue::Integer(t) => t,
                            _ => -1,
                        };
                        let key_cell = match std::str::from_utf8(raw_key) {
                            Ok(s) => CellValue::Text(s.to_owned()),
                            Err(_) => CellValue::Binary(raw_key.clone()),
                        };
                        rs.push_row(vec![key_cell, CellValue::Text(kind), CellValue::Int64(ttl)]);
                    }
                }
            }
            if next_cursor == "0" {
                break;
            }
            if rs.row_count >= target || iter_idx == 63 {
                rs.truncated = true;
                break;
            }
            cursor = next_cursor;
        }
        Ok(rs)
    }
}

/// Encode a RESP2 array of UTF-8 bulk strings cleanly.
#[must_use]
pub fn encode_resp_command(args: &[&str]) -> Vec<u8> {
    let byte_args: Vec<&[u8]> = args.iter().map(|s| s.as_bytes()).collect();
    encode_resp_command_bytes(&byte_args)
}

/// Encode a binary-safe RESP2 array of bulk strings cleanly.
#[must_use]
pub fn encode_resp_command_bytes(args: &[&[u8]]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(args.len() * 16 + 16);
    buf.extend_from_slice(format!("*{}\r\n", args.len()).as_bytes());
    for arg in args {
        buf.extend_from_slice(format!("${}\r\n", arg.len()).as_bytes());
        buf.extend_from_slice(arg);
        buf.extend_from_slice(b"\r\n");
    }
    buf
}

const MAX_RESP_LINE_BYTES: usize = 64 * 1024;
const MAX_RESP_BULK_BYTES: usize = 64 * 1024 * 1024;
const MAX_RESP_ARRAY_ITEMS: usize = 1_000_000;
const MAX_RESP_DEPTH: usize = 16;

/// Read a single CRLF-terminated RESP header line with a hard `MAX_RESP_LINE_BYTES` bound
/// (preventing OOM DoS on streams without `\n` and enforcing exact `\r\n`).
async fn read_bounded_crlf_line<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
) -> QbResult<Vec<u8>> {
    let mut line = Vec::with_capacity(64);
    loop {
        let buf = reader
            .fill_buf()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        if buf.is_empty() {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "redis connection closed unexpectedly",
            ));
        }
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if line.len() + take > MAX_RESP_LINE_BYTES {
                return Err(QbError::new(
                    ErrorCode::TransportFailed,
                    "RESP header line exceeds 64 KiB limit",
                ));
            }
            line.extend_from_slice(&buf[..take]);
            reader.consume(take);
            break;
        }
        let avail = buf.len();
        if line.len() + avail > MAX_RESP_LINE_BYTES {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "RESP header line exceeds 64 KiB limit",
            ));
        }
        line.extend_from_slice(buf);
        reader.consume(avail);
    }
    if line.len() < 2 || line[line.len() - 2] != b'\r' || line[line.len() - 1] != b'\n' {
        return Err(QbError::new(
            ErrorCode::TransportFailed,
            "malformed RESP header line missing CRLF terminator",
        ));
    }
    line.truncate(line.len() - 2);
    Ok(line)
}

async fn read_bulk_payload<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    rest: &str,
) -> QbResult<Option<Vec<u8>>> {
    let len = rest
        .parse::<isize>()
        .map_err(|_| QbError::new(ErrorCode::TransportFailed, "invalid RESP bulk length"))?;
    if len == -1 {
        return Ok(None);
    }
    if len < -1 {
        return Err(QbError::new(
            ErrorCode::TransportFailed,
            "invalid negative RESP bulk length",
        ));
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
    Ok(Some(buf))
}

fn read_resp_value<'a>(
    reader: &'a mut BufReader<RedisStream>,
    depth: usize,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = QbResult<RespValue>> + Send + 'a>> {
    Box::pin(async move {
        if depth > MAX_RESP_DEPTH {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "RESP nesting depth limit exceeded",
            ));
        }
        let line = read_bounded_crlf_line(reader).await?;
        let prefix = line
            .first()
            .copied()
            .ok_or_else(|| QbError::new(ErrorCode::TransportFailed, "empty RESP frame"))?;
        let rest_bytes = line.get(1..).unwrap_or(&[]);
        let rest_lossy = String::from_utf8_lossy(rest_bytes);
        match prefix {
            b'+' => Ok(RespValue::Simple(rest_lossy.into_owned())),
            b'-' => Ok(RespValue::Error(rest_lossy.into_owned())),
            b':' => {
                let v = rest_lossy.parse::<i64>().map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "invalid RESP integer")
                })?;
                Ok(RespValue::Integer(v))
            }
            b'$' => Ok(RespValue::Bulk(
                read_bulk_payload(reader, &rest_lossy).await?,
            )),
            b'*' | b'~' | b'>' => {
                let count = rest_lossy.parse::<isize>().map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "invalid RESP array length")
                })?;
                if count == -1 {
                    return Ok(RespValue::NullArray);
                }
                if count < -1 {
                    return Err(QbError::new(
                        ErrorCode::TransportFailed,
                        "invalid negative RESP array length",
                    ));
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
            // RESP3 frames
            b'_' => Ok(RespValue::Bulk(None)),
            b'#' => match rest_lossy.as_ref() {
                "t" => Ok(RespValue::Bool(true)),
                "f" => Ok(RespValue::Bool(false)),
                _ => Err(QbError::new(
                    ErrorCode::TransportFailed,
                    "invalid RESP3 boolean",
                )),
            },
            b',' | b'(' => Ok(RespValue::Double(rest_lossy.into_owned())),
            b'!' => {
                let payload = read_bulk_payload(reader, &rest_lossy)
                    .await?
                    .unwrap_or_default();
                Ok(RespValue::Error(
                    String::from_utf8_lossy(&payload).into_owned(),
                ))
            }
            b'=' => {
                let payload = read_bulk_payload(reader, &rest_lossy).await?;
                Ok(RespValue::Bulk(payload))
            }
            b'%' => {
                let pairs = rest_lossy.parse::<usize>().map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "invalid RESP3 map length")
                })?;
                if pairs.saturating_mul(2) > MAX_RESP_ARRAY_ITEMS {
                    return Err(QbError::new(
                        ErrorCode::TransportFailed,
                        "RESP3 map exceeds element limit",
                    ));
                }
                let mut items = Vec::with_capacity((pairs * 2).min(4096));
                for _ in 0..pairs {
                    items.push(read_resp_value(reader, depth + 1).await?);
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
