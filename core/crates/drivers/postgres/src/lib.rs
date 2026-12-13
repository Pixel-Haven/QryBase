//! Built-in clean-room PostgreSQL Tier-1 driver (`tokio-postgres`).
//!
//! Introspects databases, schemas, tables, inline expandable columns + PKs,
//! indexes, foreign keys, and exact `data_size` / `index_size` / `total_size`
//! table stats displayed in the right-hand `Details` inspector.

use futures_util::TryStreamExt;
use qb_core::{
    CellValue, ColumnInfo, ColumnMeta, ColumnType, ColumnarResultSet, DataModel, DatabaseInfo,
    DriverCapabilities, ErrorCode, ForeignKeyInfo, FunctionInfo, IndexInfo, QbError, QbResult,
    SchemaInfo, TableInfo, TableStats, TlsMode, ViewInfo,
};
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, ServerName};
use std::collections::BTreeMap;
use std::error::Error;
use std::future::Future;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Instant;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_postgres::config::SslMode;
use tokio_postgres::tls::{ChannelBinding, MakeTlsConnect, TlsConnect, TlsStream};
use tokio_postgres::types::{FromSql, ToSql, Type};
use tokio_postgres::{CancelToken, Client, NoTls};

/// Clean-room `rustls` (`aws-lc-rs`) TLS adapter for `tokio-postgres`.
#[derive(Clone)]
struct RustlsMakeTlsConnect {
    config: Arc<rustls::ClientConfig>,
}

struct RustlsTlsConnect {
    server_name: ServerName<'static>,
    config: Arc<rustls::ClientConfig>,
}

struct RustlsPgStream<S>(tokio_rustls::client::TlsStream<S>);

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for RustlsPgStream<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for RustlsPgStream<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

/// Compute RFC 5929 §4.1 `tls-server-end-point` channel binding hash for a DER-encoded X.509 leaf cert.
/// Uses SHA-384/SHA-512 when the cert's signature algorithm uses SHA-384/SHA-512, and SHA-256 otherwise.
fn compute_tls_server_end_point(cert_der: &[u8]) -> Vec<u8> {
    let alg = select_rfc5929_hash_alg(cert_der);
    aws_lc_rs::digest::digest(alg, cert_der).as_ref().to_vec()
}

fn read_der_tlv(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let tag = *data.first()?;
    let b1 = *data.get(1)?;
    let (len, hdr_len) = if b1 & 0x80 == 0 {
        (usize::from(b1), 2usize)
    } else {
        let count = usize::from(b1 & 0x7F);
        if count == 0 || count > 4 || data.len() < 2 + count {
            return None;
        }
        let mut l = 0usize;
        for &b in &data[2..2 + count] {
            l = (l << 8) | usize::from(b);
        }
        (l, 2 + count)
    };
    let end = hdr_len.checked_add(len)?;
    if end > data.len() {
        return None;
    }
    Some((tag, &data[hdr_len..end], &data[end..]))
}

fn select_rfc5929_hash_alg(cert_der: &[u8]) -> &'static aws_lc_rs::digest::Algorithm {
    // Certificate ::= SEQUENCE { tbsCertificate, signatureAlgorithm, signatureValue }
    let Some((0x30, cert_body, _)) = read_der_tlv(cert_der) else {
        return &aws_lc_rs::digest::SHA256;
    };
    let Some((_, _, after_tbs)) = read_der_tlv(cert_body) else {
        return &aws_lc_rs::digest::SHA256;
    };
    let Some((0x30, sig_alg_body, _)) = read_der_tlv(after_tbs) else {
        return &aws_lc_rs::digest::SHA256;
    };
    let Some((0x06, oid, params)) = read_der_tlv(sig_alg_body) else {
        return &aws_lc_rs::digest::SHA256;
    };
    // RSA-SHA384 (1.2.840.113549.1.1.12), ECDSA-SHA384 (1.2.840.10045.4.3.3)
    const RSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0c];
    const ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
    // RSA-SHA512 (1.2.840.113549.1.1.13), ECDSA-SHA512 (1.2.840.10045.4.3.4)
    const RSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0d];
    const ECDSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x04];
    // RSASSA-PSS (1.2.840.113549.1.1.10) with digest OID inside params
    const RSASSA_PSS: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0a];
    const HASH_SHA384: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02];
    const HASH_SHA512: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03];

    if oid == RSA_SHA384 || oid == ECDSA_SHA384 {
        &aws_lc_rs::digest::SHA384
    } else if oid == RSA_SHA512 || oid == ECDSA_SHA512 {
        &aws_lc_rs::digest::SHA512
    } else if oid == RSASSA_PSS {
        // RFC 4055: RSASSA-PSS-params ::= SEQUENCE { [0] hashAlgorithm DEFAULT sha1, ... }
        // Inspect ONLY explicit [0] hashAlgorithm (tag 0xA0) so MGF1 OIDs never confuse the hash.
        if let Some((0x30, pss_body, _)) = read_der_tlv(params)
            && let Some((0xA0, hash_alg_ctx, _)) = read_der_tlv(pss_body)
            && let Some((0x30, hash_alg_seq, _)) = read_der_tlv(hash_alg_ctx)
            && let Some((0x06, hash_oid, _)) = read_der_tlv(hash_alg_seq)
        {
            if hash_oid == HASH_SHA512 {
                return &aws_lc_rs::digest::SHA512;
            }
            if hash_oid == HASH_SHA384 {
                return &aws_lc_rs::digest::SHA384;
            }
        }
        &aws_lc_rs::digest::SHA256
    } else {
        &aws_lc_rs::digest::SHA256
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> TlsStream for RustlsPgStream<S> {
    fn channel_binding(&self) -> ChannelBinding {
        let (_, conn) = self.0.get_ref();
        match conn.peer_certificates().and_then(|certs| certs.first()) {
            Some(leaf) => {
                ChannelBinding::tls_server_end_point(compute_tls_server_end_point(leaf.as_ref()))
            }
            None => ChannelBinding::none(),
        }
    }
}

impl<S> TlsConnect<S> for RustlsTlsConnect
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    type Stream = RustlsPgStream<S>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Stream, Self::Error>> + Send>>;

    fn connect(self, stream: S) -> Self::Future {
        let connector = tokio_rustls::TlsConnector::from(self.config);
        Box::pin(async move {
            let tls_stream = connector.connect(self.server_name, stream).await?;
            Ok(RustlsPgStream(tls_stream))
        })
    }
}

impl<S> MakeTlsConnect<S> for RustlsMakeTlsConnect
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    type Stream = RustlsPgStream<S>;
    type TlsConnect = RustlsTlsConnect;
    type Error = io::Error;

    fn make_tls_connect(&mut self, domain: &str) -> Result<Self::TlsConnect, Self::Error> {
        let server_name = ServerName::try_from(domain.to_owned()).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid TLS host: {e}"),
            )
        })?;
        Ok(RustlsTlsConnect {
            server_name,
            config: Arc::clone(&self.config),
        })
    }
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
        // Matches PostgreSQL libpq `sslmode=require` / `sslmode=prefer`: encrypt the transport
        // (and verify TLS handshake signatures below) without requiring a public WebPKI root CA,
        // enabling managed cloud endpoints such as AWS Lightsail / RDS out of the box.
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

fn build_rustls_client_config(
    ca_path: Option<&Path>,
    tls_mode: TlsMode,
) -> QbResult<Arc<rustls::ClientConfig>> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| QbError::new(ErrorCode::TlsVerificationFailed, format!("tls config: {e}")))?;

    // Per PostgreSQL libpq semantics, `prefer` and `require` without a pinned custom CA encrypt
    // the connection without rejecting private/managed CAs (e.g. AWS RDS/Lightsail). When a custom
    // CA bundle is supplied, or in `verify-ca` / `verify-full`, full certificate-chain validation runs.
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

fn classify_pg_error(e: &tokio_postgres::Error, context: &str, tls_required: bool) -> QbError {
    if let Some(db) = e.as_db_error() {
        let code_str = db.code().code();
        let code = if code_str.starts_with("28") {
            ErrorCode::AuthenticationFailed
        } else if code_str == "42501" {
            ErrorCode::PermissionDenied
        } else if code_str.starts_with("08") || matches!(code_str, "57P01" | "57P02" | "57P03") {
            ErrorCode::TransportFailed
        } else if matches!(code_str, "23505" | "40001" | "40P01") {
            ErrorCode::Conflict
        } else if code_str == "53300" {
            ErrorCode::RateLimited
        } else if code_str.starts_with("XX") {
            ErrorCode::Internal
        } else {
            ErrorCode::InvalidArgument
        };
        return QbError::new(code, format!("{context}: {db}"));
    }
    let detail = match e.source() {
        Some(src) => format!("{e}: {src}"),
        None => e.to_string(),
    };
    let lower = detail.to_ascii_lowercase();
    if lower.contains("authentication error") || lower.contains("password authentication") {
        return QbError::new(
            ErrorCode::AuthenticationFailed,
            format!("{context}: {detail}"),
        );
    }
    if lower.contains("error performing tls handshake")
        || lower.contains("certificate")
        || (tls_required
            && (lower.contains("tls") || lower.contains("ssl") || lower.contains("handshake")))
    {
        return QbError::new(
            ErrorCode::TlsVerificationFailed,
            format!("{context}: {detail}"),
        );
    }
    if e.is_closed() {
        return QbError::new(ErrorCode::TransportFailed, format!("{context}: {detail}"));
    }
    QbError::new(ErrorCode::TransportFailed, format!("{context}: {detail}"))
}

fn try_get_col<'a, T: FromSql<'a>>(row: &'a tokio_postgres::Row, idx: usize) -> QbResult<T> {
    row.try_get(idx).map_err(|e| {
        QbError::new(
            ErrorCode::Internal,
            format!("postgres column #{idx} decode error: {e}"),
        )
    })
}

/// TLS-aware PostgreSQL query cancellation handle matching the active session's [`TlsMode`].
#[derive(Clone)]
pub struct PgCancelHandle {
    token: CancelToken,
    tls: Option<RustlsMakeTlsConnect>,
}

impl std::fmt::Debug for PgCancelHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PgCancelHandle")
            .field("uses_tls", &self.tls.is_some())
            .finish()
    }
}

impl PgCancelHandle {
    /// Send a PostgreSQL CancelRequest over the same TLS/plaintext transport policy as the session.
    pub async fn cancel(&self) -> QbResult<()> {
        match &self.tls {
            Some(tls) => self
                .token
                .cancel_query(tls.clone())
                .await
                .map_err(|e| classify_pg_error(&e, "postgres TLS query cancel failed", true)),
            None => self
                .token
                .cancel_query(NoTls)
                .await
                .map_err(|e| classify_pg_error(&e, "postgres query cancel failed", false)),
        }
    }
}

/// Active PostgreSQL database session.
pub struct PostgresDriver {
    client: Client,
    server_version: String,
    database: String,
    cancel_tls: Option<RustlsMakeTlsConnect>,
}

impl std::fmt::Debug for PostgresDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PostgresDriver")
            .field("database", &self.database)
            .field("server_version", &self.server_version)
            .finish()
    }
}

impl PostgresDriver {
    /// Connect to a PostgreSQL server via TCP (`TlsMode::Prefer` default: negotiates TLS when
    /// supported and falls back to plaintext for local development servers).
    pub async fn connect_tcp(
        host: &str,
        port: u16,
        user: &str,
        password: Option<&str>,
        database: &str,
    ) -> QbResult<Self> {
        Self::connect_tcp_with_tls(host, port, user, password, database, TlsMode::Prefer, None)
            .await
    }

    /// Connect to a PostgreSQL server honoring explicit [`TlsMode`] and optional custom CA PEM.
    pub async fn connect_tcp_with_tls(
        host: &str,
        port: u16,
        user: &str,
        password: Option<&str>,
        database: &str,
        tls_mode: TlsMode,
        tls_ca_path: Option<&Path>,
    ) -> QbResult<Self> {
        let mut cfg = tokio_postgres::Config::new();
        cfg.host(host)
            .port(port)
            .user(user)
            .dbname(database)
            .connect_timeout(std::time::Duration::from_secs(10));
        if let Some(pw) = password {
            cfg.password(pw);
        }

        let (client, cancel_tls) = match tls_mode {
            TlsMode::Disable => {
                cfg.ssl_mode(SslMode::Disable);
                let (client, connection) = cfg
                    .connect(NoTls)
                    .await
                    .map_err(|e| classify_pg_error(&e, "postgres connect failed", false))?;
                tokio::spawn(async move {
                    let _ = connection.await;
                });
                (client, None)
            }
            TlsMode::Prefer => {
                cfg.ssl_mode(SslMode::Prefer);
                let tls_cfg = build_rustls_client_config(tls_ca_path, TlsMode::Prefer)?;
                let tls = RustlsMakeTlsConnect { config: tls_cfg };
                let (client, connection) = cfg
                    .connect(tls.clone())
                    .await
                    .map_err(|e| classify_pg_error(&e, "postgres connect failed", false))?;
                tokio::spawn(async move {
                    let _ = connection.await;
                });
                (client, Some(tls))
            }
            TlsMode::Require | TlsMode::VerifyCa | TlsMode::VerifyFull => {
                cfg.ssl_mode(SslMode::Require);
                let tls_cfg = build_rustls_client_config(tls_ca_path, tls_mode)?;
                let tls = RustlsMakeTlsConnect { config: tls_cfg };
                let (client, connection) = cfg
                    .connect(tls.clone())
                    .await
                    .map_err(|e| classify_pg_error(&e, "postgres TLS connect failed", true))?;
                tokio::spawn(async move {
                    let _ = connection.await;
                });
                (client, Some(tls))
            }
        };

        let version_row = client
            .query_one("SHOW server_version", &[])
            .await
            .map_err(|e| classify_pg_error(&e, "SHOW server_version failed", false))?;
        let server_version: String = try_get_col(&version_row, 0)?;

        Ok(Self {
            client,
            server_version,
            database: database.to_owned(),
            cancel_tls,
        })
    }

    /// Return a TLS-aware PostgreSQL query cancellation handle (honoring `capabilities().supports_cancel`
    /// and the connection's `TlsMode` + custom CA).
    #[must_use]
    pub fn cancel_handle(&self) -> PgCancelHandle {
        PgCancelHandle {
            token: self.client.cancel_token(),
            tls: self.cancel_tls.clone(),
        }
    }

    /// Return the raw PostgreSQL query cancellation token (prefer [`Self::cancel_handle`] for TLS sessions).
    #[must_use]
    pub fn cancel_token(&self) -> CancelToken {
        self.client.cancel_token()
    }

    #[must_use]
    pub const fn capabilities() -> DriverCapabilities {
        DriverCapabilities {
            data_model: DataModel::Sql,
            supports_schemas: true,
            supports_transactions: true,
            supports_ddl_preview: true,
            supports_explain: true,
            supports_cancel: true,
        }
    }

    #[must_use]
    pub fn server_version(&self) -> &str {
        &self.server_version
    }

    #[must_use]
    pub fn tls_active(&self) -> bool {
        self.cancel_tls.is_some()
    }

    /// Create a new PostgreSQL database with optional encoding and collation.
    pub async fn create_database(
        &self,
        name: &str,
        encoding: Option<&str>,
        collation: Option<&str>,
    ) -> QbResult<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.len() > 63 {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "Database name must be between 1 and 63 characters",
            ));
        }
        if trimmed.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "Database name contains illegal control characters",
            ));
        }
        let quoted = format!("\"{}\"", trimmed.replace('"', "\"\""));
        let mut clauses: Vec<String> = Vec::new();
        if let Some(enc) = encoding
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"))
        {
            if !enc
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    format!("Invalid encoding: {enc}"),
                ));
            }
            clauses.push(format!("ENCODING '{enc}'"));
        }
        if let Some(col) = collation
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"))
        {
            if !col
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
            {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    format!("Invalid collation: {col}"),
                ));
            }
            clauses.push(format!("LC_COLLATE '{col}'"));
            clauses.push(format!("LC_CTYPE '{col}'"));
            clauses.push("TEMPLATE template0".to_owned());
        }
        let sql = if clauses.is_empty() {
            format!("CREATE DATABASE {quoted}")
        } else {
            format!("CREATE DATABASE {quoted} WITH {}", clauses.join(" "))
        };
        self.client
            .batch_execute(&sql)
            .await
            .map_err(|e| classify_pg_error(&e, "CREATE DATABASE failed", false))
    }

    /// List accessible PostgreSQL databases for the `⌘K` switcher (fast catalog-only query — avoids
    /// slow per-database `pg_database_size` disk scans over remote RDS connections).
    pub async fn list_databases(&self) -> QbResult<Vec<DatabaseInfo>> {
        let rows = self
            .client
            .query(
                "SELECT datname
                 FROM pg_database
                 WHERE datistemplate = false
                 ORDER BY datname ASC",
                &[],
            )
            .await
            .map_err(|e| classify_pg_error(&e, "postgres metadata query failed", false))?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let name: String = try_get_col(&row, 0)?;
            out.push(DatabaseInfo {
                is_default: name == self.database,
                name,
                size_bytes: None,
            });
        }
        Ok(out)
    }

    /// List accessible non-system PostgreSQL schemas (e.g. `public`, `analytics`, `app`).
    pub async fn list_schemas(&self) -> QbResult<Vec<String>> {
        let rows = self
            .client
            .query(
                "SELECT nspname
                 FROM pg_namespace
                 WHERE nspname NOT LIKE 'pg_%'
                   AND nspname <> 'information_schema'
                 ORDER BY CASE WHEN nspname = 'public' THEN 0 ELSE 1 END, nspname ASC",
                &[],
            )
            .await
            .map_err(|e| classify_pg_error(&e, "list_schemas failed", false))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let name: String = try_get_col(&row, 0)?;
            out.push(name);
        }
        Ok(out)
    }

    /// Introspect tables, inline columns, primary keys, indexes, foreign keys, views, and functions
    /// using fast `pg_catalog` queries pipelined concurrently over a single RTT (no slow per-table
    /// `pg_relation_size` filesystem scans or correlated `information_schema` subqueries).
    pub async fn introspect_schema(&self, schema_name: &str) -> QbResult<SchemaInfo> {
        let tables_fut = async {
            self.client
                .query(
                    "SELECT c.relname,
                            GREATEST(c.reltuples::bigint, 0)::bigint,
                            GREATEST(c.relpages::bigint, 0)::bigint * 8192,
                            obj_description(c.oid, 'pg_class')
                     FROM pg_class c
                     JOIN pg_namespace n ON n.oid = c.relnamespace
                     WHERE n.nspname = $1 AND c.relkind IN ('r', 'p')
                     ORDER BY c.relname ASC",
                    &[&schema_name],
                )
                .await
                .map_err(|e| classify_pg_error(&e, "postgres metadata query failed", false))
        };

        let cols_fut = async {
            self.client
                .query(
                    "SELECT c.relname,
                            a.attname,
                            t.typname,
                            (NOT a.attnotnull) AS is_nullable,
                            pg_get_expr(ad.adbin, ad.adrelid) AS column_default,
                            COALESCE(pk.is_pk, false) AS is_pk
                     FROM pg_attribute a
                     JOIN pg_class c ON c.oid = a.attrelid
                     JOIN pg_namespace n ON n.oid = c.relnamespace
                     JOIN pg_type t ON t.oid = a.atttypid
                     LEFT JOIN pg_attrdef ad ON ad.adrelid = a.attrelid AND ad.adnum = a.attnum
                     LEFT JOIN (
                         SELECT ix.indrelid, unnest(ix.indkey) AS attnum, true AS is_pk
                         FROM pg_index ix
                         WHERE ix.indisprimary
                     ) pk ON pk.indrelid = a.attrelid AND pk.attnum = a.attnum
                     WHERE n.nspname = $1
                       AND c.relkind IN ('r', 'p')
                       AND a.attnum > 0
                       AND NOT a.attisdropped
                     ORDER BY c.relname ASC, a.attnum ASC",
                    &[&schema_name],
                )
                .await
                .map_err(|e| classify_pg_error(&e, "postgres column introspection failed", false))
        };

        let fks_fut = async {
            self.client
                .query(
                    "SELECT src_tbl.relname,
                            con.conname,
                            src_att.attname,
                            ref_ns.nspname,
                            ref_tbl.relname,
                            ref_att.attname,
                            CASE con.confdeltype
                                WHEN 'a' THEN 'NO ACTION'
                                WHEN 'r' THEN 'RESTRICT'
                                WHEN 'c' THEN 'CASCADE'
                                WHEN 'n' THEN 'SET NULL'
                                WHEN 'd' THEN 'SET DEFAULT'
                                ELSE NULL
                            END,
                            CASE con.confupdtype
                                WHEN 'a' THEN 'NO ACTION'
                                WHEN 'r' THEN 'RESTRICT'
                                WHEN 'c' THEN 'CASCADE'
                                WHEN 'n' THEN 'SET NULL'
                                WHEN 'd' THEN 'SET DEFAULT'
                                ELSE NULL
                            END
                     FROM pg_constraint con
                     JOIN pg_class src_tbl ON src_tbl.oid = con.conrelid
                     JOIN pg_namespace src_ns ON src_ns.oid = src_tbl.relnamespace
                     JOIN pg_class ref_tbl ON ref_tbl.oid = con.confrelid
                     JOIN pg_namespace ref_ns ON ref_ns.oid = ref_tbl.relnamespace
                     JOIN LATERAL unnest(con.conkey, con.confkey) WITH ORDINALITY AS cols(src_attnum, ref_attnum, ord) ON TRUE
                     JOIN pg_attribute src_att ON src_att.attrelid = src_tbl.oid AND src_att.attnum = cols.src_attnum
                     JOIN pg_attribute ref_att ON ref_att.attrelid = ref_tbl.oid AND ref_att.attnum = cols.ref_attnum
                     WHERE con.contype = 'f' AND src_ns.nspname = $1
                     ORDER BY src_tbl.relname ASC, con.conname ASC, cols.ord ASC",
                    &[&schema_name],
                )
                .await
                .map_err(|e| classify_pg_error(&e, "postgres foreign keys query failed", false))
        };

        let idxs_fut = async {
            self.client
                .query(
                    "SELECT t.relname,
                            i.relname,
                            ix.indisunique,
                            ix.indisprimary,
                            am.amname,
                            ARRAY(
                                SELECT COALESCE(a.attname, pg_get_indexdef(ix.indexrelid, k.ord::int, true))
                                FROM unnest(ix.indkey) WITH ORDINALITY AS k(attnum, ord)
                                LEFT JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = k.attnum AND k.attnum > 0
                                ORDER BY k.ord
                            )
                     FROM pg_index ix
                     JOIN pg_class t ON t.oid = ix.indrelid
                     JOIN pg_class i ON i.oid = ix.indexrelid
                     JOIN pg_am am ON am.oid = i.relam
                     JOIN pg_namespace n ON n.oid = t.relnamespace
                     WHERE n.nspname = $1",
                    &[&schema_name],
                )
                .await
                .map_err(|e| classify_pg_error(&e, "introspect indexes failed", false))
        };

        let views_fut = async {
            self.client
                .query(
                    "SELECT c.relname, pg_get_viewdef(c.oid, true)
                     FROM pg_class c
                     JOIN pg_namespace n ON n.oid = c.relnamespace
                     WHERE n.nspname = $1 AND c.relkind IN ('v', 'm')
                     ORDER BY c.relname ASC",
                    &[&schema_name],
                )
                .await
                .map_err(|e| classify_pg_error(&e, "introspect views failed", false))
        };

        let fns_fut = async {
            self.client
                .query(
                    "SELECT p.proname,
                            COALESCE(pg_get_function_identity_arguments(p.oid), ''),
                            COALESCE(pg_get_function_result(p.oid), 'void')
                     FROM pg_proc p
                     JOIN pg_namespace n ON n.oid = p.pronamespace
                     WHERE n.nspname = $1 AND p.prokind IN ('f', 'p', 'w')
                     ORDER BY p.proname ASC",
                    &[&schema_name],
                )
                .await
                .map_err(|e| classify_pg_error(&e, "introspect functions failed", false))
        };

        let (table_rows, col_rows, fk_rows, idx_rows, view_rows, fn_rows) =
            tokio::try_join!(tables_fut, cols_fut, fks_fut, idxs_fut, views_fut, fns_fut)?;

        let mut cols_by_table: BTreeMap<String, Vec<ColumnInfo>> = BTreeMap::new();
        for row in col_rows {
            let tbl: String = try_get_col(&row, 0)?;
            cols_by_table.entry(tbl).or_default().push(ColumnInfo {
                name: try_get_col(&row, 1)?,
                data_type: try_get_col(&row, 2)?,
                nullable: try_get_col(&row, 3)?,
                default_expr: try_get_col(&row, 4)?,
                is_primary_key: try_get_col(&row, 5)?,
                extra: None,
                comment: None,
            });
        }

        let mut fks_by_table: BTreeMap<String, Vec<ForeignKeyInfo>> = BTreeMap::new();
        for row in fk_rows {
            let tbl: String = try_get_col(&row, 0)?;
            fks_by_table.entry(tbl).or_default().push(ForeignKeyInfo {
                name: try_get_col(&row, 1)?,
                column: try_get_col(&row, 2)?,
                ref_schema: try_get_col(&row, 3)?,
                ref_table: try_get_col(&row, 4)?,
                ref_column: try_get_col(&row, 5)?,
                on_delete: try_get_col(&row, 6)?,
                on_update: try_get_col(&row, 7)?,
            });
        }

        let mut idxs_by_table: BTreeMap<String, Vec<IndexInfo>> = BTreeMap::new();
        for row in idx_rows {
            let tbl: String = try_get_col(&row, 0)?;
            idxs_by_table.entry(tbl).or_default().push(IndexInfo {
                name: try_get_col(&row, 1)?,
                is_unique: try_get_col(&row, 2)?,
                is_primary: try_get_col(&row, 3)?,
                index_type: try_get_col(&row, 4)?,
                columns: try_get_col(&row, 5)?,
            });
        }

        let mut tables = Vec::with_capacity(table_rows.len());
        for row in table_rows {
            let name: String = try_get_col(&row, 0)?;
            let est: i64 = try_get_col(&row, 1)?;
            let approx_sz: i64 = try_get_col(&row, 2)?;
            let comment: Option<String> = try_get_col(&row, 3)?;
            let bytes = u64::try_from(approx_sz).unwrap_or(0);
            tables.push(TableInfo {
                schema: schema_name.to_owned(),
                columns: cols_by_table.remove(&name).unwrap_or_default(),
                indexes: idxs_by_table.remove(&name).unwrap_or_default(),
                foreign_keys: fks_by_table.remove(&name).unwrap_or_default(),
                estimated_rows: u64::try_from(est).ok(),
                stats: Some(TableStats {
                    data_size_bytes: bytes,
                    index_size_bytes: 0,
                    total_size_bytes: bytes,
                    comment,
                }),
                name,
            });
        }

        let mut views = Vec::with_capacity(view_rows.len());
        for r in view_rows {
            views.push(ViewInfo {
                schema: schema_name.to_owned(),
                name: try_get_col(&r, 0)?,
                definition: try_get_col(&r, 1)?,
            });
        }

        let mut functions = Vec::with_capacity(fn_rows.len());
        for r in fn_rows {
            functions.push(FunctionInfo {
                schema: schema_name.to_owned(),
                name: try_get_col(&r, 0)?,
                arguments: try_get_col(&r, 1)?,
                return_type: try_get_col(&r, 2)?,
            });
        }

        Ok(SchemaInfo {
            name: schema_name.to_owned(),
            tables,
            views,
            functions,
        })
    }

    /// Execute a SQL query and stream rows into typed columnar lanes without buffering the entire
    /// result set past `max_rows`.
    pub async fn execute_query(
        &self,
        sql: &str,
        max_rows: Option<usize>,
    ) -> QbResult<ColumnarResultSet> {
        let start = Instant::now();
        let stmt = self
            .client
            .prepare(sql)
            .await
            .map_err(|e| classify_pg_error(&e, "postgres prepare failed", false))?;

        if stmt.columns().is_empty() {
            let affected = self
                .client
                .execute(&stmt, &[])
                .await
                .map_err(|e| classify_pg_error(&e, "postgres execute failed", false))?;
            let mut rs = ColumnarResultSet::new(Vec::new());
            rs.affected_rows = Some(affected);
            rs.execution_time_ms = start.elapsed().as_millis() as u64;
            return Ok(rs);
        }

        let columns: Vec<ColumnMeta> = stmt
            .columns()
            .iter()
            .map(|c| ColumnMeta {
                name: c.name().to_owned(),
                type_name: c.type_().name().to_owned(),
                col_type: map_pg_type(c.type_()),
                is_primary_key: false,
                foreign_key_table: None,
            })
            .collect();

        let row_stream = self
            .client
            .query_raw(&stmt, std::iter::empty::<&(dyn ToSql + Sync)>())
            .await
            .map_err(|e| classify_pg_error(&e, "postgres query failed", false))?;
        futures_util::pin_mut!(row_stream);

        let mut rs = ColumnarResultSet::new(columns);
        while let Some(row) = row_stream
            .try_next()
            .await
            .map_err(|e| classify_pg_error(&e, "postgres row stream failed", false))?
        {
            if let Some(limit) = max_rows
                && rs.row_count >= limit
            {
                rs.truncated = true;
                break;
            }
            let mut cells = Vec::with_capacity(stmt.columns().len());
            for (idx, col) in stmt.columns().iter().enumerate() {
                cells.push(extract_pg_cell(&row, idx, col.type_())?);
            }
            rs.push_row(cells);
        }

        rs.execution_time_ms = start.elapsed().as_millis() as u64;
        Ok(rs)
    }

    /// Execute staged commit statements inside a single atomic PostgreSQL transaction.
    pub async fn execute_transaction(&mut self, statements: &[String]) -> QbResult<u64> {
        let tx = self
            .client
            .transaction()
            .await
            .map_err(|e| classify_pg_error(&e, "postgres begin transaction failed", false))?;
        let mut total = 0u64;
        for (idx, sql) in statements.iter().enumerate() {
            let n = tx.execute(sql, &[]).await.map_err(|e| {
                classify_pg_error(&e, &format!("statement #{} failed", idx + 1), false)
            })?;
            total += n;
        }
        tx.commit()
            .await
            .map_err(|e| classify_pg_error(&e, "postgres commit failed", false))?;
        Ok(total)
    }
}

fn map_pg_type(ty: &Type) -> ColumnType {
    if let tokio_postgres::types::Kind::Domain(inner) = ty.kind() {
        return map_pg_type(inner);
    }
    match *ty {
        Type::INT2 | Type::INT4 | Type::INT8 | Type::OID => ColumnType::Int64,
        Type::FLOAT4 | Type::FLOAT8 => ColumnType::Float64,
        Type::BOOL => ColumnType::Bool,
        Type::BYTEA => ColumnType::Binary,
        Type::JSON | Type::JSONB => ColumnType::Json,
        Type::TIMESTAMP | Type::TIMESTAMPTZ | Type::DATE | Type::TIME | Type::TIMETZ => {
            ColumnType::Timestamp
        }
        Type::NUMERIC => ColumnType::Decimal,
        _ => ColumnType::Text,
    }
}

/// Universal PostgreSQL binary/text `FromSql` decoder that accepts ANY column type
/// (including `TIMESTAMP`, `TIMESTAMPTZ`, `DATE`, `TIME`, exact `NUMERIC`, `OID`,
/// arrays, custom `ENUM`s, `INET`, `JSONB`, `UUID`, and `BYTEA`) without silently turning
/// unsupported OIDs into `NULL`.
struct UniversalPgCell(CellValue);

impl<'a> FromSql<'a> for UniversalPgCell {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn Error + Sync + Send>> {
        if let tokio_postgres::types::Kind::Domain(inner) = ty.kind() {
            return Self::from_sql(inner, raw);
        }
        let val = match *ty {
            Type::BOOL => CellValue::Bool(<bool as FromSql>::from_sql(ty, raw)?),
            Type::INT2 => CellValue::Int64(i64::from(<i16 as FromSql>::from_sql(ty, raw)?)),
            Type::INT4 => CellValue::Int64(i64::from(<i32 as FromSql>::from_sql(ty, raw)?)),
            Type::INT8 => CellValue::Int64(<i64 as FromSql>::from_sql(ty, raw)?),
            Type::OID => CellValue::Int64(i64::from(<u32 as FromSql>::from_sql(ty, raw)?)),
            Type::FLOAT4 => CellValue::Float64(f64::from(<f32 as FromSql>::from_sql(ty, raw)?)),
            Type::FLOAT8 => CellValue::Float64(<f64 as FromSql>::from_sql(ty, raw)?),
            Type::UUID => CellValue::Text(<uuid::Uuid as FromSql>::from_sql(ty, raw)?.to_string()),
            Type::JSON => {
                let s = std::str::from_utf8(raw)?;
                CellValue::Json(s.to_owned())
            }
            Type::JSONB => {
                if raw.first().copied() != Some(1) {
                    return Err("unsupported PostgreSQL JSONB wire version".into());
                }
                let s = std::str::from_utf8(&raw[1..])?;
                CellValue::Json(s.to_owned())
            }
            Type::BYTEA => CellValue::Binary(raw.to_vec()),
            Type::TIMESTAMP | Type::TIMESTAMPTZ => {
                let micros = read_i64_be(raw)?;
                CellValue::Timestamp(format_pg_timestamp(micros, *ty == Type::TIMESTAMPTZ))
            }
            Type::DATE => {
                let days = read_i32_be(raw)?;
                CellValue::Timestamp(format_pg_date(days))
            }
            Type::TIME => {
                let micros = read_i64_be(raw)?;
                CellValue::Timestamp(format_pg_time(micros))
            }
            Type::TIMETZ => CellValue::Timestamp(decode_pg_timetz(raw)?),
            Type::INTERVAL => CellValue::Text(decode_pg_interval(raw)?),
            Type::MONEY => CellValue::Text(decode_pg_money(raw)?),
            Type::MACADDR => CellValue::Text(decode_pg_macaddr(raw, 6)?),
            Type::MACADDR8 => CellValue::Text(decode_pg_macaddr(raw, 8)?),
            Type::NUMERIC => CellValue::Decimal(decode_pg_numeric(raw)?),
            Type::INET | Type::CIDR => CellValue::Text(decode_pg_inet(raw)?),
            Type::BIT | Type::VARBIT => CellValue::Text(decode_pg_bit(raw)?),
            Type::PG_LSN => {
                let bytes: [u8; 8] = raw
                    .try_into()
                    .map_err(|_| "invalid PostgreSQL PG_LSN payload length")?;
                let v = u64::from_be_bytes(bytes);
                CellValue::Text(format!("{:X}/{:X}", v >> 32, v & 0xFFFF_FFFF))
            }
            Type::TID => {
                if raw.len() != 6 {
                    return Err("invalid PostgreSQL TID payload length".into());
                }
                let blk = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]);
                let off = u16::from_be_bytes([raw[4], raw[5]]);
                CellValue::Text(format!("({blk},{off})"))
            }
            Type::XID | Type::CID => {
                let bytes: [u8; 4] = raw
                    .try_into()
                    .map_err(|_| "invalid PostgreSQL XID/CID payload length")?;
                CellValue::Int64(i64::from(u32::from_be_bytes(bytes)))
            }
            _ if matches!(ty.kind(), tokio_postgres::types::Kind::Array(_)) => {
                CellValue::Text(decode_pg_nd_array(ty, raw)?)
            }
            Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::UNKNOWN | Type::XML => {
                match std::str::from_utf8(raw) {
                    Ok(s) => CellValue::Text(s.to_owned()),
                    Err(_) => CellValue::Binary(raw.to_vec()),
                }
            }
            _ if ty.name().eq_ignore_ascii_case("citext")
                || matches!(ty.kind(), tokio_postgres::types::Kind::Enum(_)) =>
            {
                match std::str::from_utf8(raw) {
                    Ok(s) => CellValue::Text(s.to_owned()),
                    Err(_) => CellValue::Binary(raw.to_vec()),
                }
            }
            // Any other binary-encoded built-in/extension type without a dedicated decoder stays
            // lossless `CellValue::Binary` rather than misinterpreting random bytes as UTF-8 text.
            _ => CellValue::Binary(raw.to_vec()),
        };
        Ok(Self(val))
    }

    fn accepts(_ty: &Type) -> bool {
        true
    }
}

fn extract_pg_cell(row: &tokio_postgres::Row, idx: usize, ty: &Type) -> QbResult<CellValue> {
    match row.try_get::<_, Option<UniversalPgCell>>(idx) {
        Ok(Some(UniversalPgCell(cell))) => Ok(cell),
        Ok(None) => Ok(CellValue::Null),
        Err(e) => Err(QbError::new(
            ErrorCode::Internal,
            format!(
                "failed to decode postgres column #{idx} ({}): {e}",
                ty.name()
            ),
        )),
    }
}

fn decode_pg_timetz(raw: &[u8]) -> Result<String, Box<dyn Error + Sync + Send>> {
    if raw.len() != 12 {
        return Err("invalid PostgreSQL TIMETZ payload length".into());
    }
    let micros = read_i64_be(&raw[0..8])?;
    let tz_secs = read_i32_be(&raw[8..12])?;
    // PostgreSQL TIMETZ offset is seconds west of UTC (positive = negative UTC offset).
    let east = -i64::from(tz_secs);
    let sign = if east >= 0 { '+' } else { '-' };
    let abs = east.unsigned_abs();
    let hh = abs / 3600;
    let mm = (abs % 3600) / 60;
    let ss = abs % 60;
    if ss == 0 {
        Ok(format!("{}{sign}{hh:02}:{mm:02}", format_pg_time(micros)))
    } else {
        Ok(format!(
            "{}{sign}{hh:02}:{mm:02}:{ss:02}",
            format_pg_time(micros)
        ))
    }
}

fn decode_pg_interval(raw: &[u8]) -> Result<String, Box<dyn Error + Sync + Send>> {
    if raw.len() != 16 {
        return Err("invalid PostgreSQL INTERVAL payload length".into());
    }
    let micros = read_i64_be(&raw[0..8])?;
    let days = read_i32_be(&raw[8..12])?;
    let months = read_i32_be(&raw[12..16])?;
    let years = months / 12;
    let rem_months = months % 12;
    let mut parts = Vec::new();
    if years != 0 {
        parts.push(format!(
            "{years} year{}",
            if years.unsigned_abs() == 1 { "" } else { "s" }
        ));
    }
    if rem_months != 0 {
        parts.push(format!(
            "{rem_months} mon{}",
            if rem_months.unsigned_abs() == 1 {
                ""
            } else {
                "s"
            }
        ));
    }
    if days != 0 {
        parts.push(format!(
            "{days} day{}",
            if days.unsigned_abs() == 1 { "" } else { "s" }
        ));
    }
    if micros != 0 || parts.is_empty() {
        let sign = if micros < 0 { "-" } else { "" };
        parts.push(format!(
            "{sign}{}",
            format_pg_time_u64(micros.unsigned_abs())
        ));
    }
    Ok(parts.join(" "))
}

fn decode_pg_money(raw: &[u8]) -> Result<String, Box<dyn Error + Sync + Send>> {
    let cents = read_i64_be(raw)?;
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    Ok(format!("{sign}{}.{:02}", abs / 100, abs % 100))
}

fn decode_pg_macaddr(raw: &[u8], expected: usize) -> Result<String, Box<dyn Error + Sync + Send>> {
    if raw.len() != expected {
        return Err("invalid PostgreSQL MACADDR payload length".into());
    }
    let parts: Vec<String> = raw.iter().map(|b| format!("{b:02x}")).collect();
    Ok(parts.join(":"))
}

fn decode_pg_bit(raw: &[u8]) -> Result<String, Box<dyn Error + Sync + Send>> {
    if raw.len() < 4 {
        return Err("invalid PostgreSQL BIT/VARBIT payload length".into());
    }
    let bit_len = read_i32_be(&raw[0..4])?;
    if bit_len < 0 {
        return Err("negative PostgreSQL BIT/VARBIT length".into());
    }
    let bit_len = bit_len as usize;
    let needed_bytes = bit_len.div_ceil(8);
    if raw.len() != 4 + needed_bytes {
        return Err("truncated PostgreSQL BIT/VARBIT payload".into());
    }
    let mut out = String::with_capacity(bit_len);
    for idx in 0..bit_len {
        let byte = raw[4 + (idx / 8)];
        let bit = (byte >> (7 - (idx % 8))) & 1;
        out.push(if bit == 1 { '1' } else { '0' });
    }
    Ok(out)
}

/// Maximum array nesting dimensions permitted by PostgreSQL (`MAXDIM` = 6).
const MAX_PG_ARRAY_DIMS: usize = 6;

/// Generic N-dimensional PostgreSQL binary array decoder supporting arbitrary element types
/// (including `TEXT[][]`, `INT4[][]`, `BOOL[]`, `FLOAT8[]`, `NUMERIC[]`, `UUID[]`, `JSONB[]`).
fn decode_pg_nd_array(ty: &Type, raw: &[u8]) -> Result<String, Box<dyn Error + Sync + Send>> {
    use postgres_protocol::types::array_from_sql;
    use tokio_postgres::fallible_iterator::FallibleIterator;
    use tokio_postgres::types::Kind;

    let elem_ty = match ty.kind() {
        Kind::Array(elem) => elem,
        _ => return Err("expected PostgreSQL array type".into()),
    };
    let arr = array_from_sql(raw)?;
    let mut dims = Vec::new();
    let mut dim_iter = arr.dimensions();
    while let Some(d) = dim_iter.next()? {
        if dims.len() >= MAX_PG_ARRAY_DIMS {
            return Err("PostgreSQL array exceeds MAXDIM (6) dimensions".into());
        }
        let dim_len = usize::try_from(d.len).map_err(|_| "negative array dimension")?;
        if dim_len == 0 {
            return Err("invalid zero-length PostgreSQL array dimension".into());
        }
        dims.push(dim_len);
    }
    let mut flat = Vec::new();
    let mut val_iter = arr.values();
    while let Some(opt_bytes) = val_iter.next()? {
        match opt_bytes {
            None => flat.push(None),
            Some(elem_raw) => {
                let UniversalPgCell(cell) = UniversalPgCell::from_sql(elem_ty, elem_raw)?;
                let formatted = match cell {
                    CellValue::Binary(bytes) => {
                        let mut hex = String::with_capacity(2 + bytes.len() * 2);
                        hex.push_str("\\x");
                        for b in bytes {
                            use std::fmt::Write;
                            let _ = write!(&mut hex, "{b:02x}");
                        }
                        hex
                    }
                    other => other.display_text(),
                };
                flat.push(Some(formatted));
            }
        }
    }
    if dims.is_empty() {
        return Ok("{}".to_owned());
    }
    let expected = dims
        .iter()
        .try_fold(1usize, |acc, &d| acc.checked_mul(d))
        .ok_or("PostgreSQL array dimension overflow")?;
    if expected != flat.len() {
        return Err("PostgreSQL array dimensions do not match element count".into());
    }
    let mut cursor = 0usize;
    Ok(format_nd_array(&dims, &flat, &mut cursor))
}

fn format_nd_array(dims: &[usize], flat: &[Option<String>], cursor: &mut usize) -> String {
    if dims.len() == 1 {
        let count = dims[0];
        let end = (*cursor + count).min(flat.len());
        let slice = &flat[*cursor..end];
        *cursor = end;
        return format_pg_text_array(slice.iter().map(|v| v.as_deref()));
    }
    let mut groups = Vec::with_capacity(dims[0]);
    for _ in 0..dims[0] {
        groups.push(format_nd_array(&dims[1..], flat, cursor));
    }
    format!("{{{}}}", groups.join(","))
}

fn read_i32_be(raw: &[u8]) -> Result<i32, Box<dyn Error + Sync + Send>> {
    let bytes: [u8; 4] = raw
        .try_into()
        .map_err(|_| "invalid 4-byte PostgreSQL integer payload")?;
    Ok(i32::from_be_bytes(bytes))
}

fn read_i64_be(raw: &[u8]) -> Result<i64, Box<dyn Error + Sync + Send>> {
    let bytes: [u8; 8] = raw
        .try_into()
        .map_err(|_| "invalid 8-byte PostgreSQL integer payload")?;
    Ok(i64::from_be_bytes(bytes))
}

fn format_pg_text_array<'a>(items: impl Iterator<Item = Option<&'a str>>) -> String {
    let parts: Vec<String> = items
        .map(|opt| match opt {
            None => "NULL".to_owned(),
            Some(s) => {
                let needs_quote = s.is_empty()
                    || s.eq_ignore_ascii_case("NULL")
                    || s.chars()
                        .any(|c| matches!(c, ',' | '{' | '}' | '"' | '\\') || c.is_whitespace());
                if needs_quote {
                    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
                } else {
                    s.to_owned()
                }
            }
        })
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// Decode PostgreSQL binary `INET` / `CIDR` (`[family, bits, is_cidr, addr_len, addr...]`).
fn decode_pg_inet(raw: &[u8]) -> Result<String, Box<dyn Error + Sync + Send>> {
    if raw.len() < 4 {
        return Err("truncated PostgreSQL INET header".into());
    }
    let family = raw[0];
    let bits = raw[1];
    let is_cidr = raw[2] != 0;
    let addr_len = usize::from(raw[3]);
    if raw.len() < 4 + addr_len {
        return Err("truncated PostgreSQL INET address bytes".into());
    }
    let addr_bytes = &raw[4..4 + addr_len];
    match (family, addr_len) {
        (2, 4) => {
            let ip =
                std::net::Ipv4Addr::new(addr_bytes[0], addr_bytes[1], addr_bytes[2], addr_bytes[3]);
            if is_cidr || bits != 32 {
                Ok(format!("{ip}/{bits}"))
            } else {
                Ok(ip.to_string())
            }
        }
        (3, 16) => {
            let arr: [u8; 16] = addr_bytes.try_into()?;
            let ip = std::net::Ipv6Addr::from(arr);
            if is_cidr || bits != 128 {
                Ok(format!("{ip}/{bits}"))
            } else {
                Ok(ip.to_string())
            }
        }
        _ => Err("unsupported PostgreSQL INET address family".into()),
    }
}

/// Convert civil days since Unix epoch (1970-01-01) to `(year, month, day)` (Howard Hinnant's algorithm).
fn civil_from_days(z_days: i64) -> (i64, u32, u32) {
    let z = z_days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

/// PostgreSQL epoch `2000-01-01` is `10_957` days after Unix epoch `1970-01-01`.
const PG_EPOCH_UNIX_DAYS: i64 = 10_957;

fn format_pg_date(pg_days: i32) -> String {
    if pg_days == i32::MAX {
        return "infinity".to_owned();
    }
    if pg_days == i32::MIN {
        return "-infinity".to_owned();
    }
    let (y, m, d) = civil_from_days(i64::from(pg_days) + PG_EPOCH_UNIX_DAYS);
    if y <= 0 {
        format!("{:04}-{m:02}-{d:02} BC", 1 - y)
    } else {
        format!("{y:04}-{m:02}-{d:02}")
    }
}

fn format_pg_time(micros: i64) -> String {
    let total_secs = micros.div_euclid(1_000_000);
    let frac = micros.rem_euclid(1_000_000);
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if frac == 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        let trimmed = format!("{frac:06}").trim_end_matches('0').to_owned();
        format!("{h:02}:{m:02}:{s:02}.{trimmed}")
    }
}

fn format_pg_time_u64(micros: u64) -> String {
    let total_secs = micros / 1_000_000;
    let frac = micros % 1_000_000;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if frac == 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        let trimmed = format!("{frac:06}").trim_end_matches('0').to_owned();
        format!("{h:02}:{m:02}:{s:02}.{trimmed}")
    }
}

fn format_pg_timestamp(pg_micros: i64, with_tz: bool) -> String {
    if pg_micros == i64::MAX {
        return "infinity".to_owned();
    }
    if pg_micros == i64::MIN {
        return "-infinity".to_owned();
    }
    let day_micros: i64 = 86_400_000_000;
    let pg_days = pg_micros.div_euclid(day_micros);
    let time_micros = pg_micros.rem_euclid(day_micros);
    let (y, m, d) = civil_from_days(pg_days + PG_EPOCH_UNIX_DAYS);
    let time_part = format_pg_time(time_micros);
    let tz_suffix = if with_tz { "Z" } else { "" };
    if y <= 0 {
        format!("{:04}-{m:02}-{d:02} {time_part}{tz_suffix} BC", 1 - y)
    } else {
        format!("{y:04}-{m:02}-{d:02} {time_part}{tz_suffix}")
    }
}

/// Decode PostgreSQL binary `NUMERIC` (base-10000 digits) with exact decimal precision.
fn decode_pg_numeric(raw: &[u8]) -> Result<String, Box<dyn Error + Sync + Send>> {
    if raw.len() < 8 {
        return Err("truncated PostgreSQL NUMERIC header".into());
    }
    let ndigits = u16::from_be_bytes([raw[0], raw[1]]) as usize;
    let weight = i16::from_be_bytes([raw[2], raw[3]]);
    let sign = u16::from_be_bytes([raw[4], raw[5]]);
    let dscale = u16::from_be_bytes([raw[6], raw[7]]) as usize;

    match sign {
        0x0000 | 0x4000 => {}
        0xC000 => return Ok("NaN".to_owned()),
        0xD000 => return Ok("Infinity".to_owned()),
        0xF000 => return Ok("-Infinity".to_owned()),
        _ => return Err("invalid PostgreSQL NUMERIC sign bits".into()),
    }

    if raw.len() != 8 + ndigits * 2 {
        return Err("invalid PostgreSQL NUMERIC payload length".into());
    }
    let mut digits = Vec::with_capacity(ndigits);
    for i in 0..ndigits {
        let off = 8 + i * 2;
        let d = u16::from_be_bytes([raw[off], raw[off + 1]]);
        if d >= 10_000 {
            return Err("invalid base-10000 PostgreSQL NUMERIC digit".into());
        }
        digits.push(d);
    }

    let mut out = String::new();
    if sign == 0x4000 {
        out.push('-');
    }

    if ndigits == 0 || weight < 0 {
        out.push('0');
    } else {
        for i in 0..=(weight as usize) {
            let group = digits.get(i).copied().unwrap_or(0);
            if i == 0 {
                out.push_str(&group.to_string());
            } else {
                out.push_str(&format!("{group:04}"));
            }
        }
    }

    if dscale > 0 {
        out.push('.');
        let mut frac = String::new();
        let leading_zero_groups = if weight < -1 {
            ((-i32::from(weight) - 1) as usize).min(dscale / 4 + 1)
        } else {
            0
        };
        for _ in 0..leading_zero_groups {
            frac.push_str("0000");
        }
        let start_idx = if weight >= 0 {
            (i32::from(weight) + 1) as usize
        } else {
            0
        };
        for &g in digits.iter().skip(start_idx) {
            frac.push_str(&format!("{g:04}"));
        }
        while frac.len() < dscale {
            frac.push('0');
        }
        frac.truncate(dscale);
        out.push_str(&frac);
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_pg_date_timestamp_and_exact_numeric() {
        assert_eq!(format_pg_date(0), "2000-01-01");
        assert_eq!(format_pg_date(9_840), "2026-12-10");
        assert_eq!(format_pg_timestamp(0, true), "2000-01-01 00:00:00Z");
        assert_eq!(
            format_pg_timestamp(3_661_500_000, false),
            "2000-01-01 01:01:01.5"
        );

        // -12345.67 => ndigits=3, weight=1, sign=0x4000 (-), dscale=2, digits=[1, 2345, 6700]
        let mut raw = Vec::new();
        raw.extend_from_slice(&3u16.to_be_bytes());
        raw.extend_from_slice(&1i16.to_be_bytes());
        raw.extend_from_slice(&0x4000u16.to_be_bytes());
        raw.extend_from_slice(&2u16.to_be_bytes());
        raw.extend_from_slice(&1u16.to_be_bytes());
        raw.extend_from_slice(&2345u16.to_be_bytes());
        raw.extend_from_slice(&6700u16.to_be_bytes());
        assert_eq!(decode_pg_numeric(&raw).unwrap(), "-12345.67");

        // 0.0042 => ndigits=1, weight=-1, sign=0, dscale=4, digits=[42]
        let mut small = Vec::new();
        small.extend_from_slice(&1u16.to_be_bytes());
        small.extend_from_slice(&(-1i16).to_be_bytes());
        small.extend_from_slice(&0u16.to_be_bytes());
        small.extend_from_slice(&4u16.to_be_bytes());
        small.extend_from_slice(&42u16.to_be_bytes());
        assert_eq!(decode_pg_numeric(&small).unwrap(), "0.0042");

        // Binary INET IPv4 host & CIDR subnet
        assert_eq!(
            decode_pg_inet(&[2, 32, 0, 4, 127, 0, 0, 1]).unwrap(),
            "127.0.0.1"
        );
        assert_eq!(
            decode_pg_inet(&[2, 24, 1, 4, 10, 0, 4, 0]).unwrap(),
            "10.0.4.0/24"
        );

        // Quoted TEXT[] formatting distinguishes SQL NULL vs string "NULL" and escapes commas/quotes
        let arr = format_pg_text_array(
            [Some("hello, world"), Some("NULL"), None, Some("a\"b")].into_iter(),
        );
        assert_eq!(arr, r#"{"hello, world","NULL",NULL,"a\"b"}"#);
    }
}
