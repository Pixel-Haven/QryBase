//! Clean-room pure-Rust Apache Kafka binary wire protocol Tier-1 Stream driver (`DataModel::Stream`).
//!
//! Zero C/`librdkafka`/OpenSSL dependencies: uses `tokio`, `tokio-rustls`, and `aws-lc-rs`
//! for TCP/TLS transport, SASL (`PLAIN`, `SCRAM-SHA-256`, `SCRAM-SHA-512`), and RecordBatch v2.

pub mod command;
pub mod protocol;
pub mod sasl;

use command::{KafkaCommand, OffsetSpec, parse_kafka_command};
use protocol::{
    API_API_VERSIONS, API_CREATE_TOPICS, API_DELETE_TOPICS, API_DESCRIBE_GROUPS, API_FETCH,
    API_LIST_GROUPS, API_LIST_OFFSETS, API_METADATA, API_PRODUCE, API_SASL_AUTHENTICATE,
    API_SASL_HANDSHAKE, BrokerMeta, ClusterMetadata, KafkaRecord, KafkaWriter, MAX_FRAME_BYTES,
    check_kafka_error, decode_api_versions_v0, decode_create_topics_v0, decode_delete_topics_v0,
    decode_describe_groups_v1, decode_fetch_v4, decode_list_groups_v1, decode_list_offsets_v1,
    decode_metadata_v1, decode_produce_v3, decode_sasl_authenticate_v0, decode_sasl_handshake_v1,
    encode_api_versions_v0, encode_create_topics_v0, encode_delete_topics_v0,
    encode_describe_groups_v1, encode_fetch_v4, encode_list_groups_v1, encode_list_offsets_v1,
    encode_metadata_v1, encode_produce_v3, encode_sasl_authenticate_v0, encode_sasl_handshake_v1,
    encode_single_record_batch_v2,
};
use qb_core::{
    CellValue, ColumnInfo, ColumnMeta, ColumnType, ColumnarResultSet, DataModel, DatabaseInfo,
    DriverCapabilities, ErrorCode, QbError, QbResult, SchemaInfo, TableInfo, TlsMode,
};
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, ServerName};
use sasl::{SaslMechanism, ScramClient, build_plain_payload};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use zeroize::Zeroizing;

const CLIENT_ID: &str = "qrybase-kafka";
const IO_TIMEOUT: Duration = Duration::from_secs(12);
const FETCH_MAX_WAIT_MS: i32 = 400;
const FETCH_MAX_BYTES: i32 = 4 * 1024 * 1024;
const FETCH_PART_MAX_BYTES: i32 = 1024 * 1024;

enum KafkaStream {
    Plain(TcpStream),
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
}

impl std::fmt::Debug for KafkaStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plain(_) => f.write_str("KafkaStream::Plain"),
            Self::Tls(_) => f.write_str("KafkaStream::Tls"),
        }
    }
}

impl AsyncRead for KafkaStream {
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

impl AsyncWrite for KafkaStream {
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

fn build_kafka_tls_config(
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
        if roots.is_empty() {
            return Err(QbError::new(
                ErrorCode::TlsVerificationFailed,
                "no trusted root certificates available for Kafka TLS verification",
            ));
        }
    }

    if matches!(tls_mode, TlsMode::VerifyCa) {
        let inner =
            rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider)
                .build()
                .map_err(|e| {
                    QbError::new(
                        ErrorCode::TlsVerificationFailed,
                        format!("build CA verifier: {e}"),
                    )
                })?;
        let cfg = builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(VerifyCaVerifier { inner }))
            .with_no_client_auth();
        return Ok(Arc::new(cfg));
    }

    let cfg = builder.with_root_certificates(roots).with_no_client_auth();
    Ok(Arc::new(cfg))
}

#[derive(Debug)]
struct BrokerConnection {
    stream: KafkaStream,
    next_corr_id: i32,
    tls_active: bool,
    poisoned: bool,
}

impl BrokerConnection {
    async fn connect(
        host: &str,
        port: u16,
        username: Option<&str>,
        password: Option<&str>,
        sasl_mechanism: SaslMechanism,
        tls_mode: TlsMode,
        ca_path: Option<&Path>,
    ) -> QbResult<Self> {
        let (stream, tls_active) = match tls_mode {
            TlsMode::Disable => {
                let tcp = tokio::time::timeout(IO_TIMEOUT, TcpStream::connect((host, port)))
                    .await
                    .map_err(|_| {
                        QbError::new(
                            ErrorCode::TransportFailed,
                            format!("Kafka TCP connect to {host}:{port} timed out"),
                        )
                    })?
                    .map_err(|e| {
                        QbError::new(
                            ErrorCode::TransportFailed,
                            format!("Kafka TCP connect to {host}:{port} failed: {e}"),
                        )
                    })?;
                (KafkaStream::Plain(tcp), false)
            }
            TlsMode::Prefer => match Self::connect_tls(host, port, tls_mode, ca_path).await {
                Ok(tls) => (KafkaStream::Tls(Box::new(tls)), true),
                Err(_) => {
                    let tcp = tokio::time::timeout(IO_TIMEOUT, TcpStream::connect((host, port)))
                        .await
                        .map_err(|_| {
                            QbError::new(
                                ErrorCode::TransportFailed,
                                format!("Kafka TCP connect to {host}:{port} timed out"),
                            )
                        })?
                        .map_err(|e| {
                            QbError::new(
                                ErrorCode::TransportFailed,
                                format!("Kafka TCP connect to {host}:{port} failed: {e}"),
                            )
                        })?;
                    (KafkaStream::Plain(tcp), false)
                }
            },
            TlsMode::Require | TlsMode::VerifyCa | TlsMode::VerifyFull => {
                let tls = Self::connect_tls(host, port, tls_mode, ca_path).await?;
                (KafkaStream::Tls(Box::new(tls)), true)
            }
        };

        let mut conn = Self {
            stream,
            next_corr_id: 1,
            tls_active,
            poisoned: false,
        };

        // 1. Verify broker speaks Kafka wire protocol via ApiVersions v0
        let av_resp = conn
            .rpc(API_API_VERSIONS, 0, encode_api_versions_v0())
            .await?;
        let _apis = decode_api_versions_v0(&av_resp)?;

        // 2. Perform SASL authentication when configured or credentials provided
        let effective_mech = if sasl_mechanism != SaslMechanism::None {
            sasl_mechanism
        } else if username.is_some_and(|u| !u.is_empty()) || password.is_some_and(|p| !p.is_empty())
        {
            SaslMechanism::Plain
        } else {
            SaslMechanism::None
        };

        if effective_mech != SaslMechanism::None {
            conn.authenticate_sasl(
                effective_mech,
                username.unwrap_or(""),
                password.unwrap_or(""),
            )
            .await?;
        }

        Ok(conn)
    }

    async fn connect_tls(
        host: &str,
        port: u16,
        tls_mode: TlsMode,
        ca_path: Option<&Path>,
    ) -> QbResult<tokio_rustls::client::TlsStream<TcpStream>> {
        let tcp = tokio::time::timeout(IO_TIMEOUT, TcpStream::connect((host, port)))
            .await
            .map_err(|_| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    format!("Kafka TLS connect to {host}:{port} timed out"),
                )
            })?
            .map_err(|e| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    format!("Kafka TLS connect to {host}:{port} failed: {e}"),
                )
            })?;
        let tls_cfg = build_kafka_tls_config(ca_path, tls_mode)?;
        let server_name = ServerName::try_from(host.to_owned()).map_err(|_| {
            QbError::new(
                ErrorCode::TlsVerificationFailed,
                format!("invalid TLS server name '{host}'"),
            )
        })?;
        let connector = tokio_rustls::TlsConnector::from(tls_cfg);
        tokio::time::timeout(IO_TIMEOUT, connector.connect(server_name, tcp))
            .await
            .map_err(|_| {
                QbError::new(
                    ErrorCode::TlsVerificationFailed,
                    format!("Kafka TLS handshake with {host}:{port} timed out"),
                )
            })?
            .map_err(|e| {
                QbError::new(
                    ErrorCode::TlsVerificationFailed,
                    format!("Kafka TLS handshake failed: {e}"),
                )
            })
    }

    async fn authenticate_sasl(
        &mut self,
        mechanism: SaslMechanism,
        username: &str,
        password: &str,
    ) -> QbResult<()> {
        let hs_resp = self
            .rpc(
                API_SASL_HANDSHAKE,
                1,
                encode_sasl_handshake_v1(mechanism.wire_name())?,
            )
            .await?;
        let (hs_err, enabled) = decode_sasl_handshake_v1(&hs_resp)?;
        if hs_err != 0 {
            let avail = if enabled.is_empty() {
                String::new()
            } else {
                format!(" (broker supports: {})", enabled.join(", "))
            };
            return Err(QbError::new(
                ErrorCode::AuthenticationFailed,
                format!(
                    "Kafka SASL handshake failed for {}: {} (code {hs_err}){avail}",
                    mechanism.wire_name(),
                    protocol::kafka_error_message(hs_err)
                ),
            ));
        }

        match mechanism {
            SaslMechanism::None => Ok(()),
            SaslMechanism::Plain => {
                let payload = build_plain_payload(username, password);
                let resp = self
                    .rpc(
                        API_SASL_AUTHENTICATE,
                        0,
                        encode_sasl_authenticate_v0(&payload)?,
                    )
                    .await?;
                let (err, msg, _) = decode_sasl_authenticate_v0(&resp)?;
                if err != 0 {
                    return Err(QbError::new(
                        ErrorCode::AuthenticationFailed,
                        format!(
                            "Kafka SASL/PLAIN authentication failed: {}",
                            msg.unwrap_or_else(|| protocol::kafka_error_message(err).to_owned())
                        ),
                    ));
                }
                Ok(())
            }
            SaslMechanism::ScramSha256 | SaslMechanism::ScramSha512 => {
                let (mut scram, client_first) = ScramClient::start(mechanism, username, password)?;
                let r1 = self
                    .rpc(
                        API_SASL_AUTHENTICATE,
                        0,
                        encode_sasl_authenticate_v0(&client_first)?,
                    )
                    .await?;
                let (err1, msg1, server_first) = decode_sasl_authenticate_v0(&r1)?;
                if err1 != 0 {
                    return Err(QbError::new(
                        ErrorCode::AuthenticationFailed,
                        format!(
                            "Kafka {} step 1 failed: {}",
                            mechanism.wire_name(),
                            msg1.unwrap_or_else(|| protocol::kafka_error_message(err1).to_owned())
                        ),
                    ));
                }

                let client_final = scram.step_server_first(&server_first)?;
                let r2 = self
                    .rpc(
                        API_SASL_AUTHENTICATE,
                        0,
                        encode_sasl_authenticate_v0(&client_final)?,
                    )
                    .await?;
                let (err2, msg2, server_final) = decode_sasl_authenticate_v0(&r2)?;
                if err2 != 0 {
                    return Err(QbError::new(
                        ErrorCode::AuthenticationFailed,
                        format!(
                            "Kafka {} step 2 failed: {}",
                            mechanism.wire_name(),
                            msg2.unwrap_or_else(|| protocol::kafka_error_message(err2).to_owned())
                        ),
                    ));
                }
                scram.verify_server_final(&server_final)?;
                Ok(())
            }
        }
    }

    async fn rpc(
        &mut self,
        api_key: i16,
        api_version: i16,
        body: KafkaWriter,
    ) -> QbResult<Vec<u8>> {
        if self.poisoned {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "Kafka broker connection was poisoned after a previous I/O failure; reconnect",
            ));
        }
        let corr_id = self.next_corr_id;
        self.next_corr_id = self.next_corr_id.wrapping_add(1).max(1);
        let framed = body.into_framed_request(api_key, api_version, corr_id, CLIENT_ID)?;

        let io_res: QbResult<Vec<u8>> = async {
            tokio::time::timeout(IO_TIMEOUT, self.stream.write_all(&framed))
                .await
                .map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "Kafka request write timed out")
                })?
                .map_err(|e| {
                    QbError::new(
                        ErrorCode::TransportFailed,
                        format!("Kafka request write failed: {e}"),
                    )
                })?;
            tokio::time::timeout(IO_TIMEOUT, self.stream.flush())
                .await
                .map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "Kafka request flush timed out")
                })?
                .map_err(|e| {
                    QbError::new(
                        ErrorCode::TransportFailed,
                        format!("Kafka request flush failed: {e}"),
                    )
                })?;

            let mut len_buf = [0u8; 4];
            tokio::time::timeout(IO_TIMEOUT, self.stream.read_exact(&mut len_buf))
                .await
                .map_err(|_| {
                    QbError::new(ErrorCode::TransportFailed, "Kafka response read timed out")
                })?
                .map_err(|e| {
                    QbError::new(
                        ErrorCode::TransportFailed,
                        format!("Kafka response header read failed: {e}"),
                    )
                })?;
            let frame_len_i32 = i32::from_be_bytes(len_buf);
            if frame_len_i32 < 4 {
                return Err(QbError::new(
                    ErrorCode::TransportFailed,
                    format!("invalid Kafka response frame length {frame_len_i32}"),
                ));
            }
            let frame_len = usize::try_from(frame_len_i32).unwrap_or(0);
            if frame_len > MAX_FRAME_BYTES {
                return Err(QbError::new(
                    ErrorCode::TransportFailed,
                    format!("Kafka response frame {frame_len} exceeds 32 MiB safety limit"),
                ));
            }
            let mut payload = vec![0u8; frame_len];
            tokio::time::timeout(IO_TIMEOUT, self.stream.read_exact(&mut payload))
                .await
                .map_err(|_| {
                    QbError::new(
                        ErrorCode::TransportFailed,
                        "Kafka response payload read timed out",
                    )
                })?
                .map_err(|e| {
                    QbError::new(
                        ErrorCode::TransportFailed,
                        format!("Kafka response payload read failed: {e}"),
                    )
                })?;

            let resp_corr = i32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
            if resp_corr != corr_id {
                return Err(QbError::new(
                    ErrorCode::TransportFailed,
                    format!(
                        "Kafka correlation ID mismatch (expected {corr_id}, received {resp_corr})"
                    ),
                ));
            }
            Ok(payload.split_off(4))
        }
        .await;

        if io_res.is_err() {
            self.poisoned = true;
        }
        io_res
    }
}

/// Active Apache Kafka cluster driver.
#[derive(Debug)]
pub struct KafkaDriver {
    bootstrap_host: String,
    bootstrap_port: u16,
    username: Option<String>,
    password: Option<Zeroizing<String>>,
    sasl_mechanism: SaslMechanism,
    tls_mode: TlsMode,
    ca_path: Option<PathBuf>,
    conn: BrokerConnection,
    server_version: String,
}

impl KafkaDriver {
    #[must_use]
    pub const fn capabilities() -> DriverCapabilities {
        DriverCapabilities {
            data_model: DataModel::Stream,
            supports_schemas: false,
            supports_transactions: false,
            supports_ddl_preview: false,
            supports_explain: false,
            supports_cancel: false,
        }
    }

    /// Connect to an Apache Kafka (or Redpanda / MSK / Confluent) cluster.
    /// `host` may be a single hostname or a comma-separated list of `host[:port]` bootstrap servers.
    #[allow(clippy::too_many_arguments)]
    pub async fn connect_tcp_with_tls(
        host: &str,
        port: u16,
        username: Option<&str>,
        password: Option<&str>,
        sasl_mechanism: SaslMechanism,
        tls_mode: TlsMode,
        ca_path: Option<&Path>,
    ) -> QbResult<Self> {
        let candidates = parse_bootstrap_servers(host, port)?;
        let mut last_err: Option<QbError> = None;

        for (h, p) in candidates {
            match BrokerConnection::connect(
                &h,
                p,
                username,
                password,
                sasl_mechanism,
                tls_mode,
                ca_path,
            )
            .await
            {
                Ok(mut conn) => {
                    let meta_resp = conn.rpc(API_METADATA, 1, encode_metadata_v1(None)?).await?;
                    let meta = decode_metadata_v1(&meta_resp)?;
                    let broker_count = meta.brokers.len();
                    let mech_tag = if sasl_mechanism == SaslMechanism::None {
                        ""
                    } else {
                        match sasl_mechanism {
                            SaslMechanism::Plain => " · SASL/PLAIN",
                            SaslMechanism::ScramSha256 => " · SCRAM-256",
                            SaslMechanism::ScramSha512 => " · SCRAM-512",
                            SaslMechanism::None => "",
                        }
                    };
                    let server_version = format!(
                        "Apache Kafka ({broker_count} broker{}{mech_tag})",
                        if broker_count == 1 { "" } else { "s" }
                    );
                    return Ok(Self {
                        bootstrap_host: h,
                        bootstrap_port: p,
                        username: username.filter(|u| !u.is_empty()).map(str::to_owned),
                        password: password
                            .filter(|pw| !pw.is_empty())
                            .map(|pw| Zeroizing::new(pw.to_owned())),
                        sasl_mechanism,
                        tls_mode,
                        ca_path: ca_path.map(Path::to_path_buf),
                        conn,
                        server_version,
                    });
                }
                Err(e) => {
                    last_err = Some(e);
                }
            }
        }

        Err(last_err.unwrap_or_else(|| {
            QbError::new(
                ErrorCode::TransportFailed,
                "no reachable Kafka bootstrap broker",
            )
        }))
    }

    #[must_use]
    pub fn server_version(&self) -> &str {
        &self.server_version
    }

    #[must_use]
    pub const fn tls_active(&self) -> bool {
        self.conn.tls_active
    }

    async fn ensure_connected(&mut self) -> QbResult<()> {
        if !self.conn.poisoned {
            return Ok(());
        }
        self.conn = BrokerConnection::connect(
            &self.bootstrap_host,
            self.bootstrap_port,
            self.username.as_deref(),
            self.password.as_deref().map(String::as_str),
            self.sasl_mechanism,
            self.tls_mode,
            self.ca_path.as_deref(),
        )
        .await?;
        Ok(())
    }

    async fn connect_broker(&self, broker: &BrokerMeta) -> QbResult<BrokerConnection> {
        let port = u16::try_from(broker.port).unwrap_or(self.bootstrap_port);
        BrokerConnection::connect(
            &broker.host,
            port,
            self.username.as_deref(),
            self.password.as_deref().map(String::as_str),
            self.sasl_mechanism,
            self.tls_mode,
            self.ca_path.as_deref(),
        )
        .await
    }

    pub async fn fetch_metadata(&mut self, topics: Option<&[&str]>) -> QbResult<ClusterMetadata> {
        self.ensure_connected().await?;
        let resp = self
            .conn
            .rpc(API_METADATA, 1, encode_metadata_v1(topics)?)
            .await?;
        decode_metadata_v1(&resp)
    }

    pub async fn list_databases(&mut self) -> QbResult<Vec<DatabaseInfo>> {
        let meta = self.fetch_metadata(None).await?;
        let mut out = vec![DatabaseInfo {
            name: "kafka".to_owned(),
            size_bytes: None,
            is_default: true,
        }];
        for b in meta.brokers {
            out.push(DatabaseInfo {
                name: format!("broker-{}:{}", b.node_id, b.port),
                size_bytes: None,
                is_default: false,
            });
        }
        Ok(out)
    }

    /// Introspect Kafka cluster topics as QryBase sidebar tables (`partition`, `offset`, `timestamp`, `key`, `value`, `headers`).
    pub async fn introspect_schema(&mut self) -> QbResult<SchemaInfo> {
        let meta = self.fetch_metadata(None).await?;
        let mut topics = meta.topics;
        topics.sort_by(|a, b| a.name.cmp(&b.name));

        let mut tables = Vec::with_capacity(topics.len());
        for t in topics {
            if t.error_code != 0 || t.is_internal {
                continue;
            }
            let part_ids: Vec<i32> = t.partitions.iter().map(|p| p.partition_id).collect();
            let est_rows = self.estimate_topic_messages(&t.name, &part_ids).await.ok();
            tables.push(TableInfo {
                schema: "kafka".to_owned(),
                name: t.name,
                estimated_rows: est_rows,
                columns: kafka_message_columns(),
                indexes: Vec::new(),
                foreign_keys: Vec::new(),
                stats: None,
            });
        }

        Ok(SchemaInfo {
            name: "kafka".to_owned(),
            tables,
            views: Vec::new(),
            functions: Vec::new(),
        })
    }

    async fn list_offsets_on_broker(
        &mut self,
        broker: Option<&BrokerMeta>,
        topic: &str,
        partitions: &[i32],
        timestamp: i64,
    ) -> QbResult<Vec<protocol::PartitionOffset>> {
        if partitions.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(b) = broker
            && (b.host != self.bootstrap_host || i32::from(self.bootstrap_port) != b.port)
            && let Ok(mut bconn) = self.connect_broker(b).await
            && let Ok(resp) = bconn
                .rpc(
                    API_LIST_OFFSETS,
                    1,
                    encode_list_offsets_v1(topic, partitions, timestamp)?,
                )
                .await
            && let Ok(parsed) = decode_list_offsets_v1(&resp)
        {
            return Ok(parsed);
        }
        self.ensure_connected().await?;
        let resp = self
            .conn
            .rpc(
                API_LIST_OFFSETS,
                1,
                encode_list_offsets_v1(topic, partitions, timestamp)?,
            )
            .await?;
        decode_list_offsets_v1(&resp)
    }

    async fn estimate_topic_messages(&mut self, topic: &str, partitions: &[i32]) -> QbResult<u64> {
        if partitions.is_empty() {
            return Ok(0);
        }
        let earliest = self
            .list_offsets_on_broker(None, topic, partitions, -2)
            .await?;
        let latest = self
            .list_offsets_on_broker(None, topic, partitions, -1)
            .await?;
        let low_map: BTreeMap<i32, i64> = earliest
            .into_iter()
            .filter(|o| o.error_code == 0 && o.offset >= 0)
            .map(|o| (o.partition_id, o.offset))
            .collect();
        let mut total = 0u64;
        for hi in latest {
            if hi.error_code == 0 && hi.offset >= 0 {
                let lo = low_map.get(&hi.partition_id).copied().unwrap_or(0);
                if hi.offset > lo {
                    total = total.saturating_add(u64::try_from(hi.offset - lo).unwrap_or(0));
                }
            }
        }
        Ok(total)
    }

    pub async fn create_topic(
        &mut self,
        name: &str,
        num_partitions: i32,
        replication_factor: i16,
    ) -> QbResult<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "Kafka topic name cannot be empty",
            ));
        }
        self.ensure_connected().await?;
        let resp = self
            .conn
            .rpc(
                API_CREATE_TOPICS,
                0,
                encode_create_topics_v0(
                    trimmed,
                    num_partitions.max(1),
                    replication_factor.max(1),
                    10_000,
                )?,
            )
            .await?;
        let results = decode_create_topics_v0(&resp)?;
        for (tname, err) in results {
            check_kafka_error(err, &format!("CreateTopic '{tname}'"))?;
        }
        Ok(())
    }

    pub async fn delete_topic(&mut self, name: &str) -> QbResult<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "Kafka topic name cannot be empty",
            ));
        }
        self.ensure_connected().await?;
        let resp = self
            .conn
            .rpc(
                API_DELETE_TOPICS,
                0,
                encode_delete_topics_v0(trimmed, 10_000)?,
            )
            .await?;
        let results = decode_delete_topics_v0(&resp)?;
        for (tname, err) in results {
            check_kafka_error(err, &format!("DeleteTopic '{tname}'"))?;
        }
        Ok(())
    }

    pub async fn produce_message(
        &mut self,
        topic: &str,
        partition: i32,
        key: Option<&[u8]>,
        value: Option<&[u8]>,
        headers: &[(String, Vec<u8>)],
    ) -> QbResult<protocol::ProducePartitionResponse> {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        let batch = encode_single_record_batch_v2(now_ms, key, value, headers)?;
        let req = encode_produce_v3(topic, partition, &batch, 1, 10_000)?;

        // Try partition leader if different from bootstrap, falling back to bootstrap broker.
        let meta = self.fetch_metadata(Some(&[topic])).await.ok();
        let leader_broker = meta.as_ref().and_then(|m| {
            let leader_id = m
                .topics
                .iter()
                .find(|t| t.name == topic)?
                .partitions
                .iter()
                .find(|p| p.partition_id == partition)?
                .leader_id;
            m.brokers.iter().find(|b| b.node_id == leader_id).cloned()
        });

        let raw_resp = if let Some(b) = leader_broker
            && (b.host != self.bootstrap_host || i32::from(self.bootstrap_port) != b.port)
            && let Ok(mut bconn) = self.connect_broker(&b).await
        {
            bconn.rpc(API_PRODUCE, 3, req).await?
        } else {
            self.ensure_connected().await?;
            self.conn.rpc(API_PRODUCE, 3, req).await?
        };

        let decoded = decode_produce_v3(&raw_resp)?;
        for (_, parts) in decoded {
            if let Some(p) = parts.into_iter().next() {
                check_kafka_error(p.error_code, &format!("Produce '{topic}'[{partition}]"))?;
                return Ok(p);
            }
        }
        Err(QbError::new(
            ErrorCode::TransportFailed,
            "Kafka broker returned empty Produce response",
        ))
    }

    pub async fn consume_topic(
        &mut self,
        topic: &str,
        partition_filter: Option<i32>,
        offset_spec: &OffsetSpec,
        limit: usize,
    ) -> QbResult<Vec<KafkaRecord>> {
        let meta = self.fetch_metadata(Some(&[topic])).await?;
        let topic_meta = meta
            .topics
            .iter()
            .find(|t| t.name == topic)
            .ok_or_else(|| {
                QbError::new(
                    ErrorCode::NotFound,
                    format!("Kafka topic '{topic}' not found"),
                )
            })?;
        check_kafka_error(topic_meta.error_code, &format!("Topic '{topic}'"))?;

        let broker_map: BTreeMap<i32, BrokerMeta> = meta
            .brokers
            .iter()
            .map(|b| (b.node_id, b.clone()))
            .collect();

        let mut target_partitions: Vec<&protocol::PartitionMeta> = topic_meta
            .partitions
            .iter()
            .filter(|p| partition_filter.is_none_or(|want| p.partition_id == want))
            .collect();
        target_partitions.sort_by_key(|p| p.partition_id);
        if target_partitions.is_empty() {
            return Ok(Vec::new());
        }

        // Group partitions by leader broker ID
        let mut by_leader: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
        for p in &target_partitions {
            by_leader
                .entry(p.leader_id)
                .or_default()
                .push(p.partition_id);
        }

        let per_part_limit = (limit / target_partitions.len().max(1)).max(10) as i64;
        let mut all_records = Vec::new();

        for (leader_id, part_ids) in by_leader {
            let leader = broker_map.get(&leader_id);
            let earliest = self
                .list_offsets_on_broker(leader, topic, &part_ids, -2)
                .await?;
            let latest = self
                .list_offsets_on_broker(leader, topic, &part_ids, -1)
                .await?;

            let low_map: BTreeMap<i32, i64> = earliest
                .into_iter()
                .filter(|o| o.error_code == 0)
                .map(|o| (o.partition_id, o.offset.max(0)))
                .collect();
            let high_map: BTreeMap<i32, i64> = latest
                .into_iter()
                .filter(|o| o.error_code == 0)
                .map(|o| (o.partition_id, o.offset.max(0)))
                .collect();

            let mut fetch_list: Vec<(i32, i64)> = Vec::new();
            for pid in &part_ids {
                let lo = low_map.get(pid).copied().unwrap_or(0);
                let hi = high_map.get(pid).copied().unwrap_or(0);
                if hi <= lo {
                    continue;
                }
                let start_offset = match offset_spec {
                    OffsetSpec::Earliest => lo,
                    OffsetSpec::Latest => hi.saturating_sub(1).max(lo),
                    OffsetSpec::Recent => hi.saturating_sub(per_part_limit).max(lo),
                    OffsetSpec::Exact(n) => (*n).clamp(lo, hi),
                };
                if start_offset < hi {
                    fetch_list.push((*pid, start_offset));
                }
            }
            if fetch_list.is_empty() {
                continue;
            }

            let fetch_req = encode_fetch_v4(
                topic,
                &fetch_list,
                FETCH_MAX_WAIT_MS,
                FETCH_MAX_BYTES,
                FETCH_PART_MAX_BYTES,
            )?;

            let raw_resp = if let Some(b) = leader
                && (b.host != self.bootstrap_host || i32::from(self.bootstrap_port) != b.port)
                && let Ok(mut bconn) = self.connect_broker(b).await
            {
                bconn.rpc(API_FETCH, 4, fetch_req).await?
            } else {
                self.ensure_connected().await?;
                self.conn.rpc(API_FETCH, 4, fetch_req).await?
            };

            let mut records = decode_fetch_v4(&raw_resp)?;
            all_records.append(&mut records);
        }

        // Order newest-first when browsing Recent/Latest, or ascending when Earliest/Exact.
        match offset_spec {
            OffsetSpec::Recent | OffsetSpec::Latest => {
                all_records.sort_by(|a, b| {
                    b.timestamp_ms
                        .cmp(&a.timestamp_ms)
                        .then_with(|| b.offset.cmp(&a.offset))
                });
            }
            OffsetSpec::Earliest | OffsetSpec::Exact(_) => {
                all_records.sort_by(|a, b| {
                    a.partition
                        .cmp(&b.partition)
                        .then_with(|| a.offset.cmp(&b.offset))
                });
            }
        }
        all_records.truncate(limit);
        Ok(all_records)
    }

    /// Execute any Kafka console command (`TOPICS`, `BROKERS`, `DESCRIBE`, `OFFSETS`, `CONSUME`,
    /// `PRODUCE`, `GROUPS`, `CREATE TOPIC`, `DELETE TOPIC`, or `SELECT * FROM <topic>`).
    pub async fn execute_command(
        &mut self,
        raw_cmd: &str,
        max_rows: usize,
    ) -> QbResult<ColumnarResultSet> {
        let start = Instant::now();
        let default_limit = if max_rows == 0 {
            100
        } else {
            max_rows.min(5000)
        };
        let parsed = parse_kafka_command(raw_cmd, default_limit)?;

        let mut rs = match parsed {
            KafkaCommand::ListTopics => {
                let meta = self.fetch_metadata(None).await?;
                let mut topics = meta.topics;
                topics.sort_by(|a, b| a.name.cmp(&b.name));
                let mut rs = ColumnarResultSet::new(vec![
                    col_meta("topic", ColumnType::Text),
                    col_meta("partitions", ColumnType::Int64),
                    col_meta("replication_factor", ColumnType::Int64),
                    col_meta("internal", ColumnType::Bool),
                    col_meta("messages_estimate", ColumnType::Int64),
                ]);
                for t in topics {
                    let rep = t
                        .partitions
                        .first()
                        .map_or(0i64, |p| i64::try_from(p.replicas.len()).unwrap_or(0));
                    let part_ids: Vec<i32> = t.partitions.iter().map(|p| p.partition_id).collect();
                    let est = if t.error_code == 0 {
                        self.estimate_topic_messages(&t.name, &part_ids)
                            .await
                            .ok()
                            .and_then(|v| i64::try_from(v).ok())
                    } else {
                        None
                    };
                    rs.push_row(vec![
                        CellValue::Text(t.name),
                        CellValue::Int64(i64::try_from(t.partitions.len()).unwrap_or(0)),
                        CellValue::Int64(rep),
                        CellValue::Bool(t.is_internal),
                        est.map_or(CellValue::Null, CellValue::Int64),
                    ]);
                }
                rs
            }
            KafkaCommand::ListBrokers => {
                let meta = self.fetch_metadata(None).await?;
                let mut rs = ColumnarResultSet::new(vec![
                    col_meta("node_id", ColumnType::Int64),
                    col_meta("host", ColumnType::Text),
                    col_meta("port", ColumnType::Int64),
                    col_meta("rack", ColumnType::Text),
                    col_meta("is_controller", ColumnType::Bool),
                ]);
                for b in meta.brokers {
                    rs.push_row(vec![
                        CellValue::Int64(i64::from(b.node_id)),
                        CellValue::Text(b.host),
                        CellValue::Int64(i64::from(b.port)),
                        b.rack.map_or(CellValue::Null, CellValue::Text),
                        CellValue::Bool(b.node_id == meta.controller_id),
                    ]);
                }
                rs
            }
            KafkaCommand::DescribeTopic { topic } | KafkaCommand::TopicOffsets { topic } => {
                let meta = self.fetch_metadata(Some(&[&topic])).await?;
                let topic_meta = meta
                    .topics
                    .iter()
                    .find(|t| t.name == topic)
                    .ok_or_else(|| {
                        QbError::new(
                            ErrorCode::NotFound,
                            format!("Kafka topic '{topic}' not found"),
                        )
                    })?;
                check_kafka_error(topic_meta.error_code, &format!("Describe '{topic}'"))?;
                let mut parts = topic_meta.partitions.clone();
                parts.sort_by_key(|p| p.partition_id);
                let pids: Vec<i32> = parts.iter().map(|p| p.partition_id).collect();
                let earliest = self
                    .list_offsets_on_broker(None, &topic, &pids, -2)
                    .await
                    .unwrap_or_default();
                let latest = self
                    .list_offsets_on_broker(None, &topic, &pids, -1)
                    .await
                    .unwrap_or_default();
                let low_map: BTreeMap<i32, i64> = earliest
                    .into_iter()
                    .map(|o| (o.partition_id, o.offset))
                    .collect();
                let high_map: BTreeMap<i32, i64> = latest
                    .into_iter()
                    .map(|o| (o.partition_id, o.offset))
                    .collect();

                let mut rs = ColumnarResultSet::new(vec![
                    col_meta("partition", ColumnType::Int64),
                    col_meta("leader", ColumnType::Int64),
                    col_meta("replicas", ColumnType::Text),
                    col_meta("isr", ColumnType::Text),
                    col_meta("earliest_offset", ColumnType::Int64),
                    col_meta("latest_offset", ColumnType::Int64),
                    col_meta("messages", ColumnType::Int64),
                ]);
                for p in parts {
                    let lo = low_map.get(&p.partition_id).copied().unwrap_or(0);
                    let hi = high_map.get(&p.partition_id).copied().unwrap_or(0);
                    let count = (hi - lo).max(0);
                    rs.push_row(vec![
                        CellValue::Int64(i64::from(p.partition_id)),
                        CellValue::Int64(i64::from(p.leader_id)),
                        CellValue::Text(format!("{:?}", p.replicas)),
                        CellValue::Text(format!("{:?}", p.isr)),
                        CellValue::Int64(lo),
                        CellValue::Int64(hi),
                        CellValue::Int64(count),
                    ]);
                }
                rs
            }
            KafkaCommand::Consume {
                topic,
                partition,
                offset,
                limit,
            } => {
                let effective_limit = if max_rows > 0 {
                    limit.min(max_rows)
                } else {
                    limit
                };
                let records = self
                    .consume_topic(&topic, partition, &offset, effective_limit)
                    .await?;
                records_to_result_set(records)?
            }
            KafkaCommand::Produce {
                topic,
                partition,
                key,
                value,
                headers,
            } => {
                let raw_headers: Vec<(String, Vec<u8>)> = headers
                    .into_iter()
                    .map(|(k, v)| (k, v.into_bytes()))
                    .collect();
                let ack = self
                    .produce_message(
                        &topic,
                        partition,
                        key.as_deref().map(str::as_bytes),
                        Some(value.as_bytes()),
                        &raw_headers,
                    )
                    .await?;
                let mut rs = ColumnarResultSet::new(vec![
                    col_meta("topic", ColumnType::Text),
                    col_meta("partition", ColumnType::Int64),
                    col_meta("offset", ColumnType::Int64),
                    col_meta("status", ColumnType::Text),
                ]);
                rs.push_row(vec![
                    CellValue::Text(topic),
                    CellValue::Int64(i64::from(ack.partition_id)),
                    CellValue::Int64(ack.base_offset),
                    CellValue::Text("PRODUCED".to_owned()),
                ]);
                rs.affected_rows = Some(1);
                rs
            }
            KafkaCommand::ListGroups => {
                self.ensure_connected().await?;
                let resp = self
                    .conn
                    .rpc(API_LIST_GROUPS, 1, encode_list_groups_v1())
                    .await?;
                let groups = decode_list_groups_v1(&resp)?;
                let group_ids: Vec<&str> = groups.iter().map(|g| g.group_id.as_str()).collect();
                let descriptions = if group_ids.is_empty() {
                    Vec::new()
                } else {
                    let d_resp = self
                        .conn
                        .rpc(
                            API_DESCRIBE_GROUPS,
                            1,
                            encode_describe_groups_v1(&group_ids)?,
                        )
                        .await?;
                    decode_describe_groups_v1(&d_resp).unwrap_or_default()
                };
                let desc_map: BTreeMap<String, (String, usize)> = descriptions
                    .into_iter()
                    .map(|d| (d.group_id, (d.state, d.members.len())))
                    .collect();

                let mut rs = ColumnarResultSet::new(vec![
                    col_meta("group_id", ColumnType::Text),
                    col_meta("protocol_type", ColumnType::Text),
                    col_meta("state", ColumnType::Text),
                    col_meta("members", ColumnType::Int64),
                ]);
                for g in groups {
                    let (state, members) = desc_map
                        .get(&g.group_id)
                        .cloned()
                        .unwrap_or_else(|| ("Unknown".to_owned(), 0));
                    rs.push_row(vec![
                        CellValue::Text(g.group_id),
                        CellValue::Text(g.protocol_type),
                        CellValue::Text(state),
                        CellValue::Int64(i64::try_from(members).unwrap_or(0)),
                    ]);
                }
                rs
            }
            KafkaCommand::DescribeGroup { group_id } => {
                self.ensure_connected().await?;
                let d_resp = self
                    .conn
                    .rpc(
                        API_DESCRIBE_GROUPS,
                        1,
                        encode_describe_groups_v1(&[group_id.as_str()])?,
                    )
                    .await?;
                let descriptions = decode_describe_groups_v1(&d_resp)?;
                let mut rs = ColumnarResultSet::new(vec![
                    col_meta("group_id", ColumnType::Text),
                    col_meta("state", ColumnType::Text),
                    col_meta("protocol_type", ColumnType::Text),
                    col_meta("member_id", ColumnType::Text),
                    col_meta("client_id", ColumnType::Text),
                    col_meta("client_host", ColumnType::Text),
                ]);
                for d in descriptions {
                    check_kafka_error(d.error_code, &format!("DescribeGroup '{}'", d.group_id))?;
                    if d.members.is_empty() {
                        rs.push_row(vec![
                            CellValue::Text(d.group_id),
                            CellValue::Text(d.state),
                            CellValue::Text(d.protocol_type),
                            CellValue::Null,
                            CellValue::Null,
                            CellValue::Null,
                        ]);
                    } else {
                        for m in d.members {
                            rs.push_row(vec![
                                CellValue::Text(d.group_id.clone()),
                                CellValue::Text(d.state.clone()),
                                CellValue::Text(d.protocol_type.clone()),
                                CellValue::Text(m.member_id),
                                CellValue::Text(m.client_id),
                                CellValue::Text(m.client_host),
                            ]);
                        }
                    }
                }
                rs
            }
            KafkaCommand::CreateTopic {
                topic,
                partitions,
                replication_factor,
            } => {
                self.create_topic(&topic, partitions, replication_factor)
                    .await?;
                let mut rs = ColumnarResultSet::new(vec![
                    col_meta("topic", ColumnType::Text),
                    col_meta("partitions", ColumnType::Int64),
                    col_meta("replication_factor", ColumnType::Int64),
                    col_meta("status", ColumnType::Text),
                ]);
                rs.push_row(vec![
                    CellValue::Text(topic),
                    CellValue::Int64(i64::from(partitions)),
                    CellValue::Int64(i64::from(replication_factor)),
                    CellValue::Text("CREATED".to_owned()),
                ]);
                rs.affected_rows = Some(1);
                rs
            }
            KafkaCommand::DeleteTopic { topic } => {
                self.delete_topic(&topic).await?;
                let mut rs = ColumnarResultSet::new(vec![
                    col_meta("topic", ColumnType::Text),
                    col_meta("status", ColumnType::Text),
                ]);
                rs.push_row(vec![
                    CellValue::Text(topic),
                    CellValue::Text("DELETED".to_owned()),
                ]);
                rs.affected_rows = Some(1);
                rs
            }
        };

        rs.execution_time_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(0);
        Ok(rs)
    }
}

fn col_meta(name: &str, col_type: ColumnType) -> ColumnMeta {
    let type_name = match col_type {
        ColumnType::Int64 => "int64",
        ColumnType::Float64 => "float64",
        ColumnType::Decimal => "decimal",
        ColumnType::Text => "text",
        ColumnType::Bool => "bool",
        ColumnType::Timestamp => "timestamp",
        ColumnType::Json => "json",
        ColumnType::Binary => "binary",
    };
    ColumnMeta {
        name: name.to_owned(),
        type_name: type_name.to_owned(),
        col_type,
        is_primary_key: name == "offset",
        foreign_key_table: None,
    }
}

fn kafka_message_columns() -> Vec<ColumnInfo> {
    vec![
        ColumnInfo {
            name: "partition".to_owned(),
            data_type: "int32".to_owned(),
            nullable: false,
            default_expr: None,
            is_primary_key: true,
            extra: None,
            comment: None,
        },
        ColumnInfo {
            name: "offset".to_owned(),
            data_type: "int64".to_owned(),
            nullable: false,
            default_expr: None,
            is_primary_key: true,
            extra: None,
            comment: None,
        },
        ColumnInfo {
            name: "timestamp".to_owned(),
            data_type: "timestamp".to_owned(),
            nullable: true,
            default_expr: None,
            is_primary_key: false,
            extra: None,
            comment: None,
        },
        ColumnInfo {
            name: "key".to_owned(),
            data_type: "text".to_owned(),
            nullable: true,
            default_expr: None,
            is_primary_key: false,
            extra: None,
            comment: None,
        },
        ColumnInfo {
            name: "value".to_owned(),
            data_type: "json".to_owned(),
            nullable: true,
            default_expr: None,
            is_primary_key: false,
            extra: None,
            comment: None,
        },
        ColumnInfo {
            name: "headers".to_owned(),
            data_type: "json".to_owned(),
            nullable: true,
            default_expr: None,
            is_primary_key: false,
            extra: None,
            comment: None,
        },
    ]
}

fn records_to_result_set(records: Vec<KafkaRecord>) -> QbResult<ColumnarResultSet> {
    let mut rs = ColumnarResultSet::new(vec![
        col_meta("partition", ColumnType::Int64),
        col_meta("offset", ColumnType::Int64),
        col_meta("timestamp", ColumnType::Timestamp),
        col_meta("key", ColumnType::Text),
        col_meta("value", ColumnType::Json),
        col_meta("headers", ColumnType::Json),
    ]);
    for rec in records {
        let ts_cell = if rec.timestamp_ms > 0 {
            CellValue::Timestamp(format_epoch_ms_iso8601(rec.timestamp_ms))
        } else {
            CellValue::Null
        };
        let key_cell = rec
            .key
            .map(|b| CellValue::Text(String::from_utf8_lossy(&b).into_owned()))
            .unwrap_or(CellValue::Null);
        let val_cell = match rec.value {
            None => CellValue::Null,
            Some(b) => {
                let text = String::from_utf8_lossy(&b).into_owned();
                let trimmed = text.trim();
                if (trimmed.starts_with('{') && trimmed.ends_with('}'))
                    || (trimmed.starts_with('[') && trimmed.ends_with(']'))
                {
                    CellValue::Json(text)
                } else {
                    CellValue::Text(text)
                }
            }
        };
        let hdr_cell = if rec.headers.is_empty() {
            CellValue::Null
        } else {
            let mut map = serde_json::Map::new();
            for (hk, hv) in rec.headers {
                let v = hv
                    .map(|b| serde_json::Value::String(String::from_utf8_lossy(&b).into_owned()))
                    .unwrap_or(serde_json::Value::Null);
                map.insert(hk, v);
            }
            CellValue::Json(serde_json::Value::Object(map).to_string())
        };
        rs.push_row(vec![
            CellValue::Int64(i64::from(rec.partition)),
            CellValue::Int64(rec.offset),
            ts_cell,
            key_cell,
            val_cell,
            hdr_cell,
        ]);
    }
    Ok(rs)
}

/// Convert Unix epoch milliseconds to an ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SS.mmmZ`).
fn format_epoch_ms_iso8601(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let millis = ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let sec_of_day = secs.rem_euclid(86_400);
    let hour = sec_of_day / 3600;
    let minute = (sec_of_day % 3600) / 60;
    let second = sec_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm (exact proleptic Gregorian calendar).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

fn parse_bootstrap_servers(raw_host: &str, default_port: u16) -> QbResult<Vec<(String, u16)>> {
    let mut out = Vec::new();
    for entry in raw_host.split(',') {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(bracketed) = trimmed.strip_prefix('[') {
            if let Some((ip, rest)) = bracketed.split_once(']') {
                let port = rest
                    .strip_prefix(':')
                    .and_then(|p| p.parse::<u16>().ok())
                    .unwrap_or(default_port);
                out.push((ip.to_owned(), port));
            }
        } else if let Some((h, p_str)) = trimmed.rsplit_once(':')
            && !h.contains(':')
            && let Ok(p) = p_str.parse::<u16>()
        {
            out.push((h.to_owned(), p));
        } else {
            out.push((trimmed.to_owned(), default_port));
        }
    }
    if out.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "Kafka bootstrap host cannot be empty",
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::{digest, hmac, pbkdf2};
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as B64;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use protocol::{KafkaReader, crc32c, decode_record_batches};
    use std::io::Write;
    use std::num::NonZeroU32;
    use tokio::net::TcpListener;

    #[test]
    fn crc32c_matches_rfc3720_vector() {
        assert_eq!(crc32c(b"123456789"), 0xe306_9283);
    }

    #[test]
    fn record_batch_v2_roundtrip_and_gzip() {
        let batch = encode_single_record_batch_v2(
            1_700_000_000_000,
            Some(b"order-42"),
            Some(br#"{"status":"paid","total":1999}"#),
            &[("trace-id".to_owned(), b"abc-123".to_vec())],
        );
        assert!(batch.is_ok());
        let bytes = batch.unwrap_or_default();
        let mut decoded = Vec::new();
        assert!(decode_record_batches(&bytes, 2, &mut decoded).is_ok());
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].partition, 2);
        assert_eq!(decoded[0].offset, 0);
        assert_eq!(decoded[0].key.as_deref(), Some(&b"order-42"[..]));
        assert_eq!(
            decoded[0].value.as_deref(),
            Some(&br#"{"status":"paid","total":1999}"#[..])
        );
        assert_eq!(decoded[0].headers.len(), 1);
        assert_eq!(decoded[0].headers[0].0, "trace-id");

        // Now verify GZIP-compressed RecordBatch v2 decoding
        let raw_records = &bytes[61..];
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        assert!(gz.write_all(raw_records).is_ok());
        let compressed = gz.finish().unwrap_or_default();

        let mut tail = KafkaWriter::new();
        tail.put_i16(1); // compression = gzip
        tail.put_i32(0);
        tail.put_i64(1_700_000_000_000);
        tail.put_i64(1_700_000_000_000);
        tail.put_i64(-1);
        tail.put_i16(-1);
        tail.put_i32(-1);
        tail.put_i32(1);
        tail.put_raw(&compressed);
        let tail_bytes = tail.into_bytes();
        let mut gz_batch = KafkaWriter::new();
        gz_batch.put_i64(7);
        gz_batch.put_i32(i32::try_from(4 + 1 + 4 + tail_bytes.len()).unwrap_or(0));
        gz_batch.put_i32(0);
        gz_batch.put_i8(2);
        gz_batch.put_u32(crc32c(&tail_bytes));
        gz_batch.put_raw(&tail_bytes);

        let mut gz_decoded = Vec::new();
        assert!(decode_record_batches(&gz_batch.into_bytes(), 0, &mut gz_decoded).is_ok());
        assert_eq!(gz_decoded.len(), 1);
        assert_eq!(gz_decoded[0].offset, 7);
        assert_eq!(gz_decoded[0].key.as_deref(), Some(&b"order-42"[..]));
    }

    #[test]
    fn kafka_command_parser_handles_all_forms() {
        assert_eq!(
            parse_kafka_command("TOPICS", 50).ok(),
            Some(KafkaCommand::ListTopics)
        );
        assert_eq!(
            parse_kafka_command("CONSUME orders PARTITION 1 OFFSET earliest LIMIT 25", 50).ok(),
            Some(KafkaCommand::Consume {
                topic: "orders".to_owned(),
                partition: Some(1),
                offset: OffsetSpec::Earliest,
                limit: 25,
            })
        );
        assert_eq!(
            parse_kafka_command(r#"SELECT * FROM "kafka"."orders" LIMIT 10"#, 50).ok(),
            Some(KafkaCommand::Consume {
                topic: "orders".to_owned(),
                partition: None,
                offset: OffsetSpec::Recent,
                limit: 10,
            })
        );
        assert_eq!(
            parse_kafka_command(
                r#"PRODUCE orders PARTITION 2 KEY 'u-1' VALUE '{"ok":true}' HEADER 'src' 'qb'"#,
                50
            )
            .ok(),
            Some(KafkaCommand::Produce {
                topic: "orders".to_owned(),
                partition: 2,
                key: Some("u-1".to_owned()),
                value: r#"{"ok":true}"#.to_owned(),
                headers: vec![("src".to_owned(), "qb".to_owned())],
            })
        );
        assert_eq!(
            parse_kafka_command("CREATE TOPIC payments PARTITIONS 6 REPLICATION 3", 50).ok(),
            Some(KafkaCommand::CreateTopic {
                topic: "payments".to_owned(),
                partitions: 6,
                replication_factor: 3,
            })
        );
        assert_eq!(
            parse_kafka_command("DELETE TOPIC payments", 50).ok(),
            Some(KafkaCommand::DeleteTopic {
                topic: "payments".to_owned(),
            })
        );
    }

    async fn spawn_mock_kafka_broker(require_scram: bool) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.ok();
        assert!(listener.is_some());
        let Some(listener) = listener else {
            return (0, tokio::spawn(async {}));
        };
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        let handle = tokio::spawn(async move {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut stored_batches: Vec<Vec<u8>> = Vec::new();
            if let Ok(initial) = encode_single_record_batch_v2(
                1_700_000_000_000,
                Some(b"k0"),
                Some(br#"{"event":"seed"}"#),
                &[],
            ) {
                stored_batches.push(initial);
            }
            let mut topics = vec!["orders".to_owned()];
            let mut scram_server_sig: Option<Vec<u8>> = None;

            loop {
                let mut len_buf = [0u8; 4];
                if sock.read_exact(&mut len_buf).await.is_err() {
                    break;
                }
                let frame_len = usize::try_from(i32::from_be_bytes(len_buf)).unwrap_or(0);
                let mut frame = vec![0u8; frame_len];
                if sock.read_exact(&mut frame).await.is_err() {
                    break;
                }
                let mut r = KafkaReader::new(&frame);
                let Ok(api_key) = r.read_i16() else { break };
                let Ok(_api_ver) = r.read_i16() else { break };
                let Ok(corr_id) = r.read_i32() else { break };
                let Ok(_client_id) = r.read_string() else {
                    break;
                };

                let mut resp = KafkaWriter::new();
                resp.put_i32(corr_id);

                match api_key {
                    API_API_VERSIONS => {
                        resp.put_i16(0);
                        resp.put_i32(2);
                        resp.put_i16(API_PRODUCE);
                        resp.put_i16(0);
                        resp.put_i16(8);
                        resp.put_i16(API_FETCH);
                        resp.put_i16(0);
                        resp.put_i16(11);
                    }
                    API_SASL_HANDSHAKE => {
                        let _mech = r.read_string().unwrap_or_default();
                        resp.put_i16(0);
                        resp.put_i32(2);
                        let _ = resp.put_string("PLAIN");
                        let _ = resp.put_string("SCRAM-SHA-256");
                    }
                    API_SASL_AUTHENTICATE => {
                        let auth_bytes = r.read_bytes().unwrap_or_default();
                        if !require_scram {
                            let ok = auth_bytes == b"\0alice\0secret";
                            resp.put_i16(if ok { 0 } else { 58 });
                            let _ = resp.put_nullable_string(None);
                            let _ = resp.put_bytes(b"");
                        } else if scram_server_sig.is_none() {
                            // SCRAM step 1
                            let s = String::from_utf8_lossy(&auth_bytes);
                            let bare = s.strip_prefix("n,,").unwrap_or(&s);
                            let client_nonce = bare
                                .split(',')
                                .find_map(|p| p.strip_prefix("r="))
                                .unwrap_or("");
                            let combined_nonce = format!("{client_nonce}srvnonce123");
                            let salt = b"0123456789abcdef";
                            let server_first =
                                format!("r={combined_nonce},s={},i=4096", B64.encode(salt));
                            let mut sp = vec![0u8; 32];
                            if let Some(iters) = NonZeroU32::new(4096) {
                                pbkdf2::derive(
                                    pbkdf2::PBKDF2_HMAC_SHA256,
                                    iters,
                                    salt,
                                    b"secret",
                                    &mut sp,
                                );
                            }
                            let sp_key = hmac::Key::new(hmac::HMAC_SHA256, &sp);
                            let server_key = hmac::sign(&sp_key, b"Server Key");
                            let auth_msg =
                                format!("{bare},{server_first},c=biws,r={combined_nonce}");
                            let sk = hmac::Key::new(hmac::HMAC_SHA256, server_key.as_ref());
                            let sig = hmac::sign(&sk, auth_msg.as_bytes()).as_ref().to_vec();
                            let _ = digest::digest(&digest::SHA256, &sp);
                            scram_server_sig = Some(sig);

                            resp.put_i16(0);
                            let _ = resp.put_nullable_string(None);
                            let _ = resp.put_bytes(server_first.as_bytes());
                        } else {
                            let sig = scram_server_sig.take().unwrap_or_default();
                            let server_final = format!("v={}", B64.encode(sig));
                            resp.put_i16(0);
                            let _ = resp.put_nullable_string(None);
                            let _ = resp.put_bytes(server_final.as_bytes());
                        }
                    }
                    API_METADATA => {
                        resp.put_i32(1); // 1 broker
                        resp.put_i32(1); // node_id
                        let _ = resp.put_string("127.0.0.1");
                        resp.put_i32(i32::from(port));
                        let _ = resp.put_nullable_string(Some("rack-a"));
                        resp.put_i32(1); // controller_id
                        resp.put_i32(i32::try_from(topics.len()).unwrap_or(0));
                        for t in &topics {
                            resp.put_i16(0);
                            let _ = resp.put_string(t);
                            resp.put_i8(0); // not internal
                            resp.put_i32(1); // 1 partition
                            resp.put_i16(0);
                            resp.put_i32(0); // partition 0
                            resp.put_i32(1); // leader 1
                            resp.put_i32(1);
                            resp.put_i32(1); // replica 1
                            resp.put_i32(1);
                            resp.put_i32(1); // isr 1
                        }
                    }
                    API_LIST_OFFSETS => {
                        let _rep = r.read_i32().unwrap_or(-1);
                        let _tc = r.read_i32().unwrap_or(0);
                        let tname = r.read_string().unwrap_or_default();
                        let _pc = r.read_i32().unwrap_or(0);
                        let pid = r.read_i32().unwrap_or(0);
                        let ts = r.read_i64().unwrap_or(-1);
                        let off = if ts == -2 {
                            0
                        } else {
                            i64::try_from(stored_batches.len()).unwrap_or(0)
                        };
                        resp.put_i32(1);
                        let _ = resp.put_string(&tname);
                        resp.put_i32(1);
                        resp.put_i32(pid);
                        resp.put_i16(0);
                        resp.put_i64(0);
                        resp.put_i64(off);
                    }
                    API_FETCH => {
                        let _ = r.read_i32();
                        let _ = r.read_i32();
                        let _ = r.read_i32();
                        let _ = r.read_i32();
                        let _ = r.read_i8();
                        let _ = r.read_i32();
                        let tname = r.read_string().unwrap_or_default();
                        let mut combined = Vec::new();
                        for (idx, b) in stored_batches.iter().enumerate() {
                            let mut patched = b.clone();
                            let off_bytes = (idx as i64).to_be_bytes();
                            patched[0..8].copy_from_slice(&off_bytes);
                            combined.extend_from_slice(&patched);
                        }
                        resp.put_i32(0); // throttle
                        resp.put_i32(1); // 1 topic
                        let _ = resp.put_string(&tname);
                        resp.put_i32(1); // 1 partition
                        resp.put_i32(0); // partition 0
                        resp.put_i16(0); // error 0
                        resp.put_i64(i64::try_from(stored_batches.len()).unwrap_or(0));
                        resp.put_i64(i64::try_from(stored_batches.len()).unwrap_or(0));
                        resp.put_i32(0); // aborted txns
                        let _ = resp.put_nullable_bytes(Some(&combined));
                    }
                    API_PRODUCE => {
                        let _ = r.read_nullable_string();
                        let _ = r.read_i16();
                        let _ = r.read_i32();
                        let _ = r.read_i32();
                        let tname = r.read_string().unwrap_or_default();
                        let _ = r.read_i32();
                        let pid = r.read_i32().unwrap_or(0);
                        let batch = r.read_bytes().unwrap_or_default();
                        let new_off = i64::try_from(stored_batches.len()).unwrap_or(0);
                        stored_batches.push(batch);
                        resp.put_i32(1);
                        let _ = resp.put_string(&tname);
                        resp.put_i32(1);
                        resp.put_i32(pid);
                        resp.put_i16(0);
                        resp.put_i64(new_off);
                        resp.put_i64(-1);
                        resp.put_i32(0);
                    }
                    API_LIST_GROUPS => {
                        resp.put_i32(0);
                        resp.put_i16(0);
                        resp.put_i32(1);
                        let _ = resp.put_string("billing-consumers");
                        let _ = resp.put_string("consumer");
                    }
                    API_DESCRIBE_GROUPS => {
                        resp.put_i32(0);
                        resp.put_i32(1);
                        resp.put_i16(0);
                        let _ = resp.put_string("billing-consumers");
                        let _ = resp.put_string("Stable");
                        let _ = resp.put_string("consumer");
                        let _ = resp.put_string("range");
                        resp.put_i32(1);
                        let _ = resp.put_string("m-1");
                        let _ = resp.put_string("worker-1");
                        let _ = resp.put_string("/10.0.0.5");
                        let _ = resp.put_bytes(b"");
                        let _ = resp.put_bytes(b"");
                    }
                    API_CREATE_TOPICS => {
                        let _ = r.read_i32();
                        let name = r.read_string().unwrap_or_default();
                        if !topics.contains(&name) {
                            topics.push(name.clone());
                        }
                        resp.put_i32(1);
                        let _ = resp.put_string(&name);
                        resp.put_i16(0);
                    }
                    API_DELETE_TOPICS => {
                        let _ = r.read_i32();
                        let name = r.read_string().unwrap_or_default();
                        topics.retain(|t| t != &name);
                        resp.put_i32(1);
                        let _ = resp.put_string(&name);
                        resp.put_i16(0);
                    }
                    _ => break,
                }

                let body = resp.into_bytes();
                let len = i32::try_from(body.len()).unwrap_or(0).to_be_bytes();
                if sock.write_all(&len).await.is_err() || sock.write_all(&body).await.is_err() {
                    break;
                }
            }
        });
        (port, handle)
    }

    #[tokio::test]
    async fn full_kafka_driver_flow_with_sasl_plain() {
        let (port, _srv) = spawn_mock_kafka_broker(false).await;
        let drv = KafkaDriver::connect_tcp_with_tls(
            "127.0.0.1",
            port,
            Some("alice"),
            Some("secret"),
            SaslMechanism::Plain,
            TlsMode::Disable,
            None,
        )
        .await;
        assert!(drv.is_ok(), "connect failed: {:?}", drv.err());
        let Ok(mut drv) = drv else { return };

        let schema = drv.introspect_schema().await;
        assert!(schema.is_ok());
        let schema = schema.unwrap_or(SchemaInfo {
            name: String::new(),
            tables: Vec::new(),
            views: Vec::new(),
            functions: Vec::new(),
        });
        assert_eq!(schema.tables.len(), 1);
        assert_eq!(schema.tables[0].name, "orders");
        assert_eq!(schema.tables[0].estimated_rows, Some(1));

        // Produce a message then consume it back
        let prod = drv
            .execute_command(
                r#"PRODUCE orders KEY 'ord-2' VALUE '{"status":"shipped"}' HEADER 'env' 'prod'"#,
                50,
            )
            .await;
        assert!(prod.is_ok(), "produce failed: {:?}", prod.err());
        let consumed = drv
            .execute_command("CONSUME orders OFFSET earliest LIMIT 10", 50)
            .await;
        assert!(consumed.is_ok(), "consume failed: {:?}", consumed.err());
        let rs = consumed.unwrap_or_else(|_| ColumnarResultSet::new(Vec::new()));
        assert_eq!(rs.row_count, 2);

        // Groups & topic lifecycle
        let groups = drv.execute_command("GROUPS", 50).await;
        assert!(groups.is_ok());
        assert_eq!(groups.map(|r| r.row_count).unwrap_or(0), 1);

        let created = drv
            .execute_command("CREATE TOPIC payments PARTITIONS 3 REPLICATION 1", 50)
            .await;
        assert!(created.is_ok());
        let topics = drv.execute_command("TOPICS", 50).await;
        assert_eq!(topics.map(|r| r.row_count).unwrap_or(0), 2);

        let deleted = drv.execute_command("DELETE TOPIC payments", 50).await;
        assert!(deleted.is_ok());
    }

    #[tokio::test]
    async fn kafka_driver_authenticates_with_scram_sha256() {
        let (port, _srv) = spawn_mock_kafka_broker(true).await;
        let drv = KafkaDriver::connect_tcp_with_tls(
            "127.0.0.1",
            port,
            Some("alice"),
            Some("secret"),
            SaslMechanism::ScramSha256,
            TlsMode::Disable,
            None,
        )
        .await;
        assert!(drv.is_ok(), "SCRAM-SHA-256 connect failed: {:?}", drv.err());
    }
}
