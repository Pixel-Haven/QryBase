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

#[derive(Debug)]
struct VerifyCaVerifier {
    inner: Arc<rustls::client::WebPkiServerVerifier>,
}

impl rustls::client::danger::ServerCertVerifier for VerifyCaVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: rustls_pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        match self.inner.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        ) {
            Ok(v) => Ok(v),
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::NotValidForName
                | rustls::CertificateError::NotValidForNameContext { .. },
            )) => Ok(rustls::client::danger::ServerCertVerified::assertion()),
            Err(e) => Err(e),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

#[derive(Debug)]
struct RequireEncryptionOnlyVerifier {
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl rustls::client::danger::ServerCertVerifier for RequireEncryptionOnlyVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls_pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn build_redis_tls_config(
    ca_path: Option<&Path>,
    tls_mode: TlsMode,
) -> QbResult<Arc<rustls::ClientConfig>> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| QbError::new(ErrorCode::TlsVerificationFailed, format!("tls config: {e}")))?;

    if matches!(tls_mode, TlsMode::Prefer | TlsMode::Require) && ca_path.is_none() {
        let cfg = builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(RequireEncryptionOnlyVerifier { provider }))
            .with_no_client_auth();
        return Ok(Arc::new(cfg));
    }

    let mut roots = rustls::RootCertStore::empty();
    if let Some(path) = ca_path {
        // Custom CA pinning: do NOT also trust OS root CAs when an explicit CA bundle is supplied.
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
    } else {
        let native = rustls_native_certs::load_native_certs();
        for cert in native.certs {
            let _ = roots.add(cert);
        }
    }
    let verify_hostname = tls_mode == TlsMode::VerifyFull;
    let cfg = if verify_hostname {
        builder.with_root_certificates(roots).with_no_client_auth()
    } else {
        let inner =
            rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider)
                .build()
                .map_err(|e| {
                    QbError::new(
                        ErrorCode::TlsVerificationFailed,
                        format!("tls verify-ca verifier: {e}"),
                    )
                })?;
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(VerifyCaVerifier { inner }))
            .with_no_client_auth()
    };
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
            TlsMode::Disable => RedisStream::Plain(tcp),
            TlsMode::Prefer => {
                // Attempt TLS first so credentials are never leaked in cleartext to TLS-enabled
                // endpoints. NEVER downgrade on certificate verification errors, TLS alerts,
                // handshake timeouts, or when a custom CA is pinned; only fall back to plaintext
                // if the peer immediately rejects TLS as a non-TLS endpoint.
                let tls_cfg = build_redis_tls_config(tls_ca_path, TlsMode::Prefer)?;
                let server_name = ServerName::try_from(host.to_owned()).map_err(|e| {
                    QbError::new(
                        ErrorCode::TlsVerificationFailed,
                        format!("invalid Redis TLS host: {e}"),
                    )
                })?;
                let connector = tokio_rustls::TlsConnector::from(tls_cfg);
                match tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    connector.connect(server_name, tcp),
                )
                .await
                {
                    Ok(Ok(tls_stream)) => RedisStream::Tls(Box::new(tls_stream)),
                    Ok(Err(io_err)) if tls_ca_path.is_none() && is_non_tls_peer_error(&io_err) => {
                        let plain_tcp = tokio::time::timeout(
                            std::time::Duration::from_secs(10),
                            TcpStream::connect((host, port)),
                        )
                        .await
                        .map_err(|_| {
                            QbError::new(ErrorCode::TransportFailed, "redis connect timed out")
                        })?
                        .map_err(|e| {
                            QbError::new(
                                ErrorCode::TransportFailed,
                                format!("redis connect failed: {e}"),
                            )
                        })?;
                        RedisStream::Plain(plain_tcp)
                    }
                    Ok(Err(io_err)) => {
                        return Err(QbError::new(
                            ErrorCode::TlsVerificationFailed,
                            format!(
                                "redis TLS handshake failed (refusing plaintext downgrade): {io_err}"
                            ),
                        ));
                    }
                    Err(_) => {
                        return Err(QbError::new(
                            ErrorCode::TlsVerificationFailed,
                            "redis TLS handshake timed out (set tls_mode=disable for plaintext Redis)",
                        ));
                    }
                }
            }
            TlsMode::Require | TlsMode::VerifyCa | TlsMode::VerifyFull => {
                let tls_cfg = build_redis_tls_config(tls_ca_path, tls_mode)?;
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
            let mut budget = RespBudget::new();
            read_resp_value(&mut self.reader, 0, &mut budget).await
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
                    let code = if msg.starts_with("NOAUTH") {
                        ErrorCode::AuthenticationFailed
                    } else if msg.starts_with("NOPERM") {
                        ErrorCode::PermissionDenied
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

/// Returns `true` only when a TLS handshake failure indicates the peer does not speak TLS at all
/// (plaintext Redis returning `-ERR` / closing TCP), never for certificate or protocol-security errors.
fn is_non_tls_peer_error(err: &io::Error) -> bool {
    use io::ErrorKind;
    if matches!(
        err.kind(),
        ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset | ErrorKind::BrokenPipe
    ) {
        return true;
    }
    if let Some(rustls_err) = err
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
    {
        return matches!(
            rustls_err,
            rustls::Error::InvalidMessage(rustls::InvalidMessage::InvalidContentType)
        );
    }
    false
}

/// Cumulative resource budget across an entire RESP response tree (prevents nested array / bulk amplification).
struct RespBudget {
    remaining_bytes: usize,
    remaining_items: usize,
}

impl RespBudget {
    const fn new() -> Self {
        Self {
            remaining_bytes: MAX_RESP_BULK_BYTES,
            remaining_items: MAX_RESP_ARRAY_ITEMS,
        }
    }

    fn charge_bytes(&mut self, n: usize) -> QbResult<()> {
        if n > self.remaining_bytes {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "RESP response exceeds cumulative 64 MiB memory budget",
            ));
        }
        self.remaining_bytes -= n;
        Ok(())
    }

    fn charge_items(&mut self, n: usize) -> QbResult<()> {
        if n > self.remaining_items {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "RESP response exceeds cumulative element budget",
            ));
        }
        self.remaining_items -= n;
        Ok(())
    }
}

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
    budget: &mut RespBudget,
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
    budget.charge_bytes(byte_len)?;
    // Grow incrementally in bounded chunks so an 11-byte `$67108864\r\n` header cannot pre-allocate 64 MiB.
    let mut buf = Vec::with_capacity(byte_len.min(64 * 1024));
    let mut remaining = byte_len;
    let mut chunk = [0u8; 16 * 1024];
    while remaining > 0 {
        let to_read = remaining.min(chunk.len());
        let n = reader
            .read(&mut chunk[..to_read])
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        if n == 0 {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "redis connection closed mid-bulk payload",
            ));
        }
        buf.extend_from_slice(&chunk[..n]);
        remaining -= n;
    }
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

enum RespWireFrame {
    Value(RespValue),
    Push,
}

async fn read_resp_value(
    reader: &mut BufReader<RedisStream>,
    depth: usize,
    budget: &mut RespBudget,
) -> QbResult<RespValue> {
    // Discard out-of-band RESP3 push frames (`>`) arriving before the command reply so the stream
    // never desynchronizes (capped so a malicious peer cannot spin forever).
    for _ in 0..256 {
        match read_resp_wire_frame(reader, depth, budget).await? {
            RespWireFrame::Value(v) => return Ok(v),
            RespWireFrame::Push => continue,
        }
    }
    Err(QbError::new(
        ErrorCode::TransportFailed,
        "too many consecutive RESP3 push frames before reply",
    ))
}

fn read_resp_wire_frame<'a>(
    reader: &'a mut BufReader<RedisStream>,
    depth: usize,
    budget: &'a mut RespBudget,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = QbResult<RespWireFrame>> + Send + 'a>> {
    Box::pin(async move {
        if depth > MAX_RESP_DEPTH {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "RESP nesting depth limit exceeded",
            ));
        }
        budget.charge_items(1)?;
        let line = read_bounded_crlf_line(reader).await?;
        budget.charge_bytes(line.len())?;
        let prefix = line
            .first()
            .copied()
            .ok_or_else(|| QbError::new(ErrorCode::TransportFailed, "empty RESP frame"))?;
        let rest_bytes = line.get(1..).unwrap_or(&[]);
        let rest_lossy = String::from_utf8_lossy(rest_bytes);
        match prefix {
            b'+' => Ok(RespWireFrame::Value(RespValue::Simple(
                rest_lossy.into_owned(),
            ))),
            b'-' => Ok(RespWireFrame::Value(RespValue::Error(
                rest_lossy.into_owned(),
            ))),
            b':' => {
                let v = rest_lossy.parse::<i64>().map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "invalid RESP integer")
                })?;
                Ok(RespWireFrame::Value(RespValue::Integer(v)))
            }
            b'$' => Ok(RespWireFrame::Value(RespValue::Bulk(
                read_bulk_payload(reader, &rest_lossy, budget).await?,
            ))),
            b'*' | b'~' => {
                let count = rest_lossy.parse::<isize>().map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "invalid RESP array length")
                })?;
                if count == -1 {
                    return Ok(RespWireFrame::Value(RespValue::NullArray));
                }
                if count < -1 {
                    return Err(QbError::new(
                        ErrorCode::TransportFailed,
                        "invalid negative RESP array length",
                    ));
                }
                let item_count = count as usize;
                if item_count > budget.remaining_items {
                    return Err(QbError::new(
                        ErrorCode::TransportFailed,
                        "RESP array exceeds element limit",
                    ));
                }
                let mut items = Vec::with_capacity(item_count.min(4096));
                for _ in 0..item_count {
                    items.push(read_resp_value(reader, depth + 1, budget).await?);
                }
                Ok(RespWireFrame::Value(RespValue::Array(items)))
            }
            // RESP3 out-of-band push frame (`>`): consume elements and signal caller to continue reading
            b'>' => {
                let count = rest_lossy.parse::<usize>().map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "invalid RESP3 push length")
                })?;
                if count > budget.remaining_items {
                    return Err(QbError::new(
                        ErrorCode::TransportFailed,
                        "RESP3 push exceeds element limit",
                    ));
                }
                for _ in 0..count {
                    let _ = read_resp_value(reader, depth + 1, budget).await?;
                }
                Ok(RespWireFrame::Push)
            }
            // RESP3 attribute frame (`|`): consume metadata pairs, then read the actual reply frame
            b'|' => {
                let pairs = rest_lossy.parse::<usize>().map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "invalid RESP3 attribute length")
                })?;
                if pairs.saturating_mul(2) > budget.remaining_items {
                    return Err(QbError::new(
                        ErrorCode::TransportFailed,
                        "RESP3 attribute exceeds element limit",
                    ));
                }
                for _ in 0..pairs {
                    let _ = read_resp_value(reader, depth + 1, budget).await?;
                    let _ = read_resp_value(reader, depth + 1, budget).await?;
                }
                read_resp_wire_frame(reader, depth + 1, budget).await
            }
            // RESP3 scalar & map frames
            b'_' => Ok(RespWireFrame::Value(RespValue::Bulk(None))),
            b'#' => match rest_lossy.as_ref() {
                "t" => Ok(RespWireFrame::Value(RespValue::Bool(true))),
                "f" => Ok(RespWireFrame::Value(RespValue::Bool(false))),
                _ => Err(QbError::new(
                    ErrorCode::TransportFailed,
                    "invalid RESP3 boolean",
                )),
            },
            b',' | b'(' => Ok(RespWireFrame::Value(RespValue::Double(
                rest_lossy.into_owned(),
            ))),
            b'!' => {
                let payload = read_bulk_payload(reader, &rest_lossy, budget)
                    .await?
                    .unwrap_or_default();
                Ok(RespWireFrame::Value(RespValue::Error(
                    String::from_utf8_lossy(&payload).into_owned(),
                )))
            }
            b'=' => {
                let payload = read_bulk_payload(reader, &rest_lossy, budget).await?;
                Ok(RespWireFrame::Value(RespValue::Bulk(payload)))
            }
            b'%' => {
                let pairs = rest_lossy.parse::<usize>().map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "invalid RESP3 map length")
                })?;
                if pairs.saturating_mul(2) > budget.remaining_items {
                    return Err(QbError::new(
                        ErrorCode::TransportFailed,
                        "RESP3 map exceeds element limit",
                    ));
                }
                let mut items = Vec::with_capacity((pairs * 2).min(4096));
                for _ in 0..pairs {
                    items.push(read_resp_value(reader, depth + 1, budget).await?);
                    items.push(read_resp_value(reader, depth + 1, budget).await?);
                }
                Ok(RespWireFrame::Value(RespValue::Array(items)))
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
