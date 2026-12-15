//! Clean-room Apache Kafka binary wire protocol codec (v0–v4 non-flexible frames,
//! RecordBatch v2 + legacy MessageSet v0/v1, Castagnoli CRC32C, and ZigZag varints).

use flate2::read::GzDecoder;
use qb_core::{ErrorCode, QbError, QbResult};
use std::io::Read;

pub const API_PRODUCE: i16 = 0;
pub const API_FETCH: i16 = 1;
pub const API_LIST_OFFSETS: i16 = 2;
pub const API_METADATA: i16 = 3;
pub const API_DESCRIBE_GROUPS: i16 = 15;
pub const API_LIST_GROUPS: i16 = 16;
pub const API_SASL_HANDSHAKE: i16 = 17;
pub const API_API_VERSIONS: i16 = 18;
pub const API_CREATE_TOPICS: i16 = 19;
pub const API_DELETE_TOPICS: i16 = 20;
pub const API_SASL_AUTHENTICATE: i16 = 36;

/// Maximum incoming broker frame size accepted (32 MiB) to guard against hostile OOM frames.
pub const MAX_FRAME_BYTES: usize = 32 * 1024 * 1024;
/// Maximum decompressed GZIP RecordBatch payload (32 MiB) to defend against zip bombs.
const MAX_DECOMPRESSED_BATCH_BYTES: u64 = 32 * 1024 * 1024;

/// Castagnoli CRC32C polynomial (bit-reversed `0x82F63B78`) used by Kafka RecordBatch v2.
const CRC32C_POLY: u32 = 0x82F6_3B78;

/// Compute Castagnoli CRC32C over `data` (RFC 3720 / Kafka RecordBatch v2).
#[must_use]
pub fn crc32c(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (CRC32C_POLY & mask);
        }
    }
    !crc
}

/// Human-readable description for standard Apache Kafka broker error codes.
#[must_use]
pub fn kafka_error_message(code: i16) -> &'static str {
    match code {
        0 => "NONE",
        -1 => "UNKNOWN_SERVER_ERROR",
        1 => "OFFSET_OUT_OF_RANGE",
        2 => "CORRUPT_MESSAGE",
        3 => "UNKNOWN_TOPIC_OR_PARTITION",
        4 => "INVALID_FETCH_SIZE",
        5 => "LEADER_NOT_AVAILABLE",
        6 => "NOT_LEADER_OR_FOLLOWER",
        7 => "REQUEST_TIMED_OUT",
        8 => "BROKER_NOT_AVAILABLE",
        9 => "REPLICA_NOT_AVAILABLE",
        10 => "MESSAGE_TOO_LARGE",
        14 => "COORDINATOR_LOAD_IN_PROGRESS",
        15 => "COORDINATOR_NOT_AVAILABLE",
        16 => "NOT_COORDINATOR",
        17 => "INVALID_TOPIC_EXCEPTION",
        18 => "RECORD_LIST_TOO_LARGE",
        19 => "NOT_ENOUGH_REPLICAS",
        20 => "NOT_ENOUGH_REPLICAS_AFTER_APPEND",
        21 => "INVALID_REQUIRED_ACKS",
        24 => "INVALID_GROUP_ID",
        29 => "TOPIC_AUTHORIZATION_FAILED",
        30 => "GROUP_AUTHORIZATION_FAILED",
        31 => "CLUSTER_AUTHORIZATION_FAILED",
        33 => "UNSUPPORTED_SASL_MECHANISM",
        34 => "ILLEGAL_SASL_STATE",
        35 => "UNSUPPORTED_VERSION",
        36 => "TOPIC_ALREADY_EXISTS",
        37 => "INVALID_PARTITIONS",
        38 => "INVALID_REPLICATION_FACTOR",
        41 => "NOT_CONTROLLER",
        42 => "INVALID_REQUEST",
        58 => "SASL_AUTHENTICATION_FAILED",
        69 => "GROUP_ID_NOT_FOUND",
        _ => "KAFKA_BROKER_ERROR",
    }
}

pub fn check_kafka_error(code: i16, context: &str) -> QbResult<()> {
    if code == 0 {
        return Ok(());
    }
    let err_code = match code {
        29..=31 => ErrorCode::PermissionDenied,
        33 | 34 | 58 => ErrorCode::AuthenticationFailed,
        3 | 69 => ErrorCode::NotFound,
        36 => ErrorCode::Conflict,
        17 | 24 | 37 | 38 | 42 => ErrorCode::InvalidArgument,
        35 => ErrorCode::UnsupportedFeature,
        _ => ErrorCode::TransportFailed,
    };
    Err(QbError::new(
        err_code,
        format!("{context}: {} (code {code})", kafka_error_message(code)),
    ))
}

/// Big-endian Kafka protocol writer.
#[derive(Debug, Default)]
pub struct KafkaWriter {
    buf: Vec<u8>,
}

impl KafkaWriter {
    #[must_use]
    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(256),
        }
    }

    pub fn put_i8(&mut self, v: i8) {
        self.buf.push(v as u8);
    }

    pub fn put_i16(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn put_i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn put_u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn put_i64(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    pub fn put_string(&mut self, s: &str) -> QbResult<()> {
        let len = i16::try_from(s.len()).map_err(|_| {
            QbError::new(
                ErrorCode::InvalidArgument,
                "Kafka string exceeds i16 length",
            )
        })?;
        self.put_i16(len);
        self.buf.extend_from_slice(s.as_bytes());
        Ok(())
    }

    pub fn put_nullable_string(&mut self, s: Option<&str>) -> QbResult<()> {
        match s {
            None => {
                self.put_i16(-1);
                Ok(())
            }
            Some(v) => self.put_string(v),
        }
    }

    pub fn put_bytes(&mut self, data: &[u8]) -> QbResult<()> {
        let len = i32::try_from(data.len()).map_err(|_| {
            QbError::new(ErrorCode::InvalidArgument, "Kafka bytes exceed i32 length")
        })?;
        self.put_i32(len);
        self.buf.extend_from_slice(data);
        Ok(())
    }

    pub fn put_nullable_bytes(&mut self, data: Option<&[u8]>) -> QbResult<()> {
        match data {
            None => {
                self.put_i32(-1);
                Ok(())
            }
            Some(v) => self.put_bytes(v),
        }
    }

    pub fn put_varint(&mut self, value: i32) {
        let zigzag = ((value << 1) ^ (value >> 31)) as u32;
        self.put_uvarint32(zigzag);
    }

    pub fn put_varlong(&mut self, value: i64) {
        let zigzag = ((value << 1) ^ (value >> 63)) as u64;
        self.put_uvarint64(zigzag);
    }

    fn put_uvarint32(&mut self, mut v: u32) {
        while (v & !0x7F) != 0 {
            self.buf.push(((v & 0x7F) as u8) | 0x80);
            v >>= 7;
        }
        self.buf.push((v & 0x7F) as u8);
    }

    fn put_uvarint64(&mut self, mut v: u64) {
        while (v & !0x7F) != 0 {
            self.buf.push(((v & 0x7F) as u8) | 0x80);
            v >>= 7;
        }
        self.buf.push((v & 0x7F) as u8);
    }

    pub fn put_raw(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    pub fn into_framed_request(
        self,
        api_key: i16,
        api_version: i16,
        correlation_id: i32,
        client_id: &str,
    ) -> QbResult<Vec<u8>> {
        let mut header = Self::new();
        header.put_i16(api_key);
        header.put_i16(api_version);
        header.put_i32(correlation_id);
        header.put_string(client_id)?;
        let total = header
            .buf
            .len()
            .checked_add(self.buf.len())
            .ok_or_else(|| QbError::new(ErrorCode::InvalidArgument, "Kafka frame size overflow"))?;
        let total_i32 = i32::try_from(total).map_err(|_| {
            QbError::new(ErrorCode::InvalidArgument, "Kafka frame exceeds i32 size")
        })?;
        let mut framed = Vec::with_capacity(4 + total);
        framed.extend_from_slice(&total_i32.to_be_bytes());
        framed.extend_from_slice(&header.buf);
        framed.extend_from_slice(&self.buf);
        Ok(framed)
    }
}

/// Bounds-checked big-endian Kafka protocol reader.
#[derive(Debug)]
pub struct KafkaReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> KafkaReader<'a> {
    #[must_use]
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    #[must_use]
    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn take(&mut self, n: usize) -> QbResult<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or_else(|| {
            QbError::new(ErrorCode::TransportFailed, "Kafka frame offset overflow")
        })?;
        if end > self.data.len() {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "truncated Kafka protocol frame",
            ));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    pub fn read_i8(&mut self) -> QbResult<i8> {
        Ok(self.take(1)?[0] as i8)
    }

    pub fn read_bool(&mut self) -> QbResult<bool> {
        Ok(self.take(1)?[0] != 0)
    }

    pub fn read_i16(&mut self) -> QbResult<i16> {
        let b = self.take(2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }

    pub fn read_i32(&mut self) -> QbResult<i32> {
        let b = self.take(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u32(&mut self) -> QbResult<u32> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_i64(&mut self) -> QbResult<i64> {
        let b = self.take(8)?;
        Ok(i64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_string(&mut self) -> QbResult<String> {
        let len = self.read_i16()?;
        if len < 0 {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "unexpected null Kafka string",
            ));
        }
        let bytes = self.take(usize::try_from(len).unwrap_or(0))?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    pub fn read_nullable_string(&mut self) -> QbResult<Option<String>> {
        let len = self.read_i16()?;
        if len < 0 {
            return Ok(None);
        }
        let bytes = self.take(usize::try_from(len).unwrap_or(0))?;
        Ok(Some(String::from_utf8_lossy(bytes).into_owned()))
    }

    pub fn read_bytes(&mut self) -> QbResult<Vec<u8>> {
        let len = self.read_i32()?;
        if len < 0 {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                "unexpected null Kafka bytes",
            ));
        }
        let n = usize::try_from(len).unwrap_or(0);
        Ok(self.take(n)?.to_vec())
    }

    pub fn read_nullable_bytes(&mut self) -> QbResult<Option<Vec<u8>>> {
        let len = self.read_i32()?;
        if len < 0 {
            return Ok(None);
        }
        let n = usize::try_from(len).unwrap_or(0);
        Ok(Some(self.take(n)?.to_vec()))
    }

    pub fn read_varint(&mut self) -> QbResult<i32> {
        let mut raw: u32 = 0;
        let mut shift = 0u32;
        for _ in 0..5 {
            let b = self.take(1)?[0];
            raw |= u32::from(b & 0x7F) << shift;
            if (b & 0x80) == 0 {
                return Ok(((raw >> 1) as i32) ^ -((raw & 1) as i32));
            }
            shift += 7;
        }
        Err(QbError::new(
            ErrorCode::TransportFailed,
            "malformed Kafka varint",
        ))
    }

    pub fn read_varlong(&mut self) -> QbResult<i64> {
        let mut raw: u64 = 0;
        let mut shift = 0u32;
        for _ in 0..10 {
            let b = self.take(1)?[0];
            raw |= u64::from(b & 0x7F) << shift;
            if (b & 0x80) == 0 {
                return Ok(((raw >> 1) as i64) ^ -((raw & 1) as i64));
            }
            shift += 7;
        }
        Err(QbError::new(
            ErrorCode::TransportFailed,
            "malformed Kafka varlong",
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiVersionRange {
    pub api_key: i16,
    pub min_version: i16,
    pub max_version: i16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerMeta {
    pub node_id: i32,
    pub host: String,
    pub port: i32,
    pub rack: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartitionMeta {
    pub error_code: i16,
    pub partition_id: i32,
    pub leader_id: i32,
    pub replicas: Vec<i32>,
    pub isr: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicMeta {
    pub error_code: i16,
    pub name: String,
    pub is_internal: bool,
    pub partitions: Vec<PartitionMeta>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterMetadata {
    pub brokers: Vec<BrokerMeta>,
    pub controller_id: i32,
    pub topics: Vec<TopicMeta>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartitionOffset {
    pub partition_id: i32,
    pub error_code: i16,
    pub timestamp: i64,
    pub offset: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KafkaRecord {
    pub partition: i32,
    pub offset: i64,
    pub timestamp_ms: i64,
    pub key: Option<Vec<u8>>,
    pub value: Option<Vec<u8>>,
    pub headers: Vec<(String, Option<Vec<u8>>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSummary {
    pub group_id: String,
    pub protocol_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupDescription {
    pub error_code: i16,
    pub group_id: String,
    pub state: String,
    pub protocol_type: String,
    pub protocol_data: String,
    pub members: Vec<GroupMemberDescription>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupMemberDescription {
    pub member_id: String,
    pub client_id: String,
    pub client_host: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProducePartitionResponse {
    pub partition_id: i32,
    pub error_code: i16,
    pub base_offset: i64,
    pub log_append_time_ms: i64,
}

/// Encode `ApiVersions` v0 request body.
#[must_use]
pub fn encode_api_versions_v0() -> KafkaWriter {
    KafkaWriter::new()
}

pub fn decode_api_versions_v0(body: &[u8]) -> QbResult<Vec<ApiVersionRange>> {
    let mut r = KafkaReader::new(body);
    let err = r.read_i16()?;
    check_kafka_error(err, "ApiVersions")?;
    let count = r.read_i32()?;
    if count < 0 {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(usize::try_from(count).unwrap_or(0).min(256));
    for _ in 0..count {
        out.push(ApiVersionRange {
            api_key: r.read_i16()?,
            min_version: r.read_i16()?,
            max_version: r.read_i16()?,
        });
    }
    Ok(out)
}

/// Encode `SaslHandshake` v1 request body.
pub fn encode_sasl_handshake_v1(mechanism: &str) -> QbResult<KafkaWriter> {
    let mut w = KafkaWriter::new();
    w.put_string(mechanism)?;
    Ok(w)
}

pub fn decode_sasl_handshake_v1(body: &[u8]) -> QbResult<(i16, Vec<String>)> {
    let mut r = KafkaReader::new(body);
    let err = r.read_i16()?;
    let count = r.read_i32()?;
    let mut mechs = Vec::new();
    if count > 0 {
        for _ in 0..count {
            mechs.push(r.read_string()?);
        }
    }
    Ok((err, mechs))
}

/// Encode `SaslAuthenticate` v0 request body.
pub fn encode_sasl_authenticate_v0(auth_bytes: &[u8]) -> QbResult<KafkaWriter> {
    let mut w = KafkaWriter::new();
    w.put_bytes(auth_bytes)?;
    Ok(w)
}

pub fn decode_sasl_authenticate_v0(body: &[u8]) -> QbResult<(i16, Option<String>, Vec<u8>)> {
    let mut r = KafkaReader::new(body);
    let err = r.read_i16()?;
    let msg = r.read_nullable_string()?;
    let bytes = r.read_bytes()?;
    Ok((err, msg, bytes))
}

/// Encode `Metadata` v1 request body (`topics = None` fetches all topics).
pub fn encode_metadata_v1(topics: Option<&[&str]>) -> QbResult<KafkaWriter> {
    let mut w = KafkaWriter::new();
    match topics {
        None => w.put_i32(-1),
        Some(list) => {
            let count = i32::try_from(list.len()).map_err(|_| {
                QbError::new(ErrorCode::InvalidArgument, "too many topics in Metadata")
            })?;
            w.put_i32(count);
            for t in list {
                w.put_string(t)?;
            }
        }
    }
    Ok(w)
}

pub fn decode_metadata_v1(body: &[u8]) -> QbResult<ClusterMetadata> {
    let mut r = KafkaReader::new(body);
    let broker_count = r.read_i32()?;
    let mut brokers = Vec::new();
    if broker_count > 0 {
        for _ in 0..broker_count {
            brokers.push(BrokerMeta {
                node_id: r.read_i32()?,
                host: r.read_string()?,
                port: r.read_i32()?,
                rack: r.read_nullable_string()?,
            });
        }
    }
    let controller_id = r.read_i32()?;
    let topic_count = r.read_i32()?;
    let mut topics = Vec::new();
    if topic_count > 0 {
        for _ in 0..topic_count {
            let error_code = r.read_i16()?;
            let name = r.read_string()?;
            let is_internal = r.read_bool()?;
            let part_count = r.read_i32()?;
            let mut partitions = Vec::new();
            if part_count > 0 {
                for _ in 0..part_count {
                    let p_err = r.read_i16()?;
                    let partition_id = r.read_i32()?;
                    let leader_id = r.read_i32()?;
                    let rep_count = r.read_i32()?;
                    let mut replicas = Vec::new();
                    if rep_count > 0 {
                        for _ in 0..rep_count {
                            replicas.push(r.read_i32()?);
                        }
                    }
                    let isr_count = r.read_i32()?;
                    let mut isr = Vec::new();
                    if isr_count > 0 {
                        for _ in 0..isr_count {
                            isr.push(r.read_i32()?);
                        }
                    }
                    partitions.push(PartitionMeta {
                        error_code: p_err,
                        partition_id,
                        leader_id,
                        replicas,
                        isr,
                    });
                }
            }
            topics.push(TopicMeta {
                error_code,
                name,
                is_internal,
                partitions,
            });
        }
    }
    Ok(ClusterMetadata {
        brokers,
        controller_id,
        topics,
    })
}

/// Encode `ListOffsets` v1 (`timestamp = -2` earliest, `-1` latest).
pub fn encode_list_offsets_v1(
    topic: &str,
    partitions: &[i32],
    timestamp: i64,
) -> QbResult<KafkaWriter> {
    let mut w = KafkaWriter::new();
    w.put_i32(-1); // replica_id = -1 (ordinary consumer)
    w.put_i32(1); // 1 topic
    w.put_string(topic)?;
    let pcount = i32::try_from(partitions.len()).map_err(|_| {
        QbError::new(
            ErrorCode::InvalidArgument,
            "too many partitions in ListOffsets",
        )
    })?;
    w.put_i32(pcount);
    for &p in partitions {
        w.put_i32(p);
        w.put_i64(timestamp);
    }
    Ok(w)
}

pub fn decode_list_offsets_v1(body: &[u8]) -> QbResult<Vec<PartitionOffset>> {
    let mut r = KafkaReader::new(body);
    let tcount = r.read_i32()?;
    let mut out = Vec::new();
    if tcount > 0 {
        for _ in 0..tcount {
            let _topic = r.read_string()?;
            let pcount = r.read_i32()?;
            if pcount > 0 {
                for _ in 0..pcount {
                    out.push(PartitionOffset {
                        partition_id: r.read_i32()?,
                        error_code: r.read_i16()?,
                        timestamp: r.read_i64()?,
                        offset: r.read_i64()?,
                    });
                }
            }
        }
    }
    Ok(out)
}

/// Encode `Fetch` v4 request for one topic + list of `(partition_id, fetch_offset)`.
pub fn encode_fetch_v4(
    topic: &str,
    partition_offsets: &[(i32, i64)],
    max_wait_ms: i32,
    max_bytes: i32,
    partition_max_bytes: i32,
) -> QbResult<KafkaWriter> {
    let mut w = KafkaWriter::new();
    w.put_i32(-1); // replica_id
    w.put_i32(max_wait_ms);
    w.put_i32(1); // min_bytes
    w.put_i32(max_bytes);
    w.put_i8(0); // isolation_level = READ_UNCOMMITTED
    w.put_i32(1); // 1 topic
    w.put_string(topic)?;
    let pcount = i32::try_from(partition_offsets.len())
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "too many partitions in Fetch"))?;
    w.put_i32(pcount);
    for &(part, offset) in partition_offsets {
        w.put_i32(part);
        w.put_i64(offset);
        w.put_i32(partition_max_bytes);
    }
    Ok(w)
}

/// Decode `Fetch` v4 response and extract all Kafka records across partitions.
pub fn decode_fetch_v4(body: &[u8]) -> QbResult<Vec<KafkaRecord>> {
    let mut r = KafkaReader::new(body);
    let _throttle_ms = r.read_i32()?;
    let tcount = r.read_i32()?;
    let mut out = Vec::new();
    if tcount <= 0 {
        return Ok(out);
    }
    for _ in 0..tcount {
        let _topic = r.read_string()?;
        let pcount = r.read_i32()?;
        if pcount <= 0 {
            continue;
        }
        for _ in 0..pcount {
            let partition_id = r.read_i32()?;
            let err_code = r.read_i16()?;
            let _high_watermark = r.read_i64()?;
            let _last_stable_offset = r.read_i64()?;
            let aborted_count = r.read_i32()?;
            if aborted_count > 0 {
                for _ in 0..aborted_count {
                    let _producer_id = r.read_i64()?;
                    let _first_offset = r.read_i64()?;
                }
            }
            let record_bytes = r.read_nullable_bytes()?;
            if err_code != 0 {
                check_kafka_error(err_code, &format!("Fetch partition {partition_id}"))?;
            }
            if let Some(raw) = record_bytes
                && !raw.is_empty()
            {
                decode_record_batches(&raw, partition_id, &mut out)?;
            }
        }
    }
    Ok(out)
}

/// Decode one or more Kafka RecordBatch v2 (or legacy MessageSet v0/v1) frames into `out`.
pub fn decode_record_batches(
    raw: &[u8],
    partition: i32,
    out: &mut Vec<KafkaRecord>,
) -> QbResult<()> {
    let mut r = KafkaReader::new(raw);
    while r.remaining() >= 12 {
        let base_offset = r.read_i64()?;
        let batch_len_i32 = r.read_i32()?;
        if batch_len_i32 <= 0 {
            break;
        }
        let batch_len = usize::try_from(batch_len_i32).unwrap_or(0);
        if batch_len > r.remaining() {
            // Kafka brokers may return a partial trailing batch when `max_bytes` is hit.
            break;
        }
        let batch_slice = r.take(batch_len)?;
        if batch_slice.len() < 5 {
            break;
        }
        let magic = batch_slice[4];
        if magic == 2 {
            decode_record_batch_v2(base_offset, batch_slice, partition, out)?;
        } else if magic == 0 || magic == 1 {
            decode_legacy_message(base_offset, batch_slice, partition, out)?;
        } else {
            return Err(QbError::new(
                ErrorCode::UnsupportedFeature,
                format!("unsupported Kafka record magic byte {magic}"),
            ));
        }
    }
    Ok(())
}

fn decode_record_batch_v2(
    base_offset: i64,
    batch_slice: &[u8],
    partition: i32,
    out: &mut Vec<KafkaRecord>,
) -> QbResult<()> {
    let mut br = KafkaReader::new(batch_slice);
    let _leader_epoch = br.read_i32()?;
    let _magic = br.read_i8()?;
    let expected_crc = br.read_u32()?;
    let crc_region = &batch_slice[9..];
    let computed_crc = crc32c(crc_region);
    if computed_crc != expected_crc {
        return Err(QbError::new(
            ErrorCode::TransportFailed,
            format!(
                "Kafka RecordBatch CRC32C mismatch (expected {expected_crc:#010x}, got {computed_crc:#010x})"
            ),
        ));
    }

    let attributes = br.read_i16()?;
    let compression = attributes & 0x07;
    let is_control_batch = (attributes & 0x20) != 0;
    let _last_offset_delta = br.read_i32()?;
    let first_timestamp = br.read_i64()?;
    let _max_timestamp = br.read_i64()?;
    let _producer_id = br.read_i64()?;
    let _producer_epoch = br.read_i16()?;
    let _base_sequence = br.read_i32()?;
    let records_count = br.read_i32()?;
    if is_control_batch || records_count <= 0 {
        return Ok(());
    }

    let payload_slice = br.take(br.remaining())?;
    let owned_payload: Vec<u8>;
    let records_bytes: &[u8] = match compression {
        0 => payload_slice,
        1 => {
            let mut decoder = GzDecoder::new(payload_slice).take(MAX_DECOMPRESSED_BATCH_BYTES + 1);
            let mut decompressed = Vec::new();
            decoder.read_to_end(&mut decompressed).map_err(|e| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    format!("Kafka gzip RecordBatch decode failed: {e}"),
                )
            })?;
            if (decompressed.len() as u64) > MAX_DECOMPRESSED_BATCH_BYTES {
                return Err(QbError::new(
                    ErrorCode::TransportFailed,
                    "Kafka gzip RecordBatch exceeded 32 MiB safety bound",
                ));
            }
            owned_payload = decompressed;
            &owned_payload
        }
        2 => {
            return Err(QbError::new(
                ErrorCode::UnsupportedFeature,
                "Kafka Snappy-compressed RecordBatch is not yet supported; use uncompressed or gzip topics",
            ));
        }
        3 => {
            return Err(QbError::new(
                ErrorCode::UnsupportedFeature,
                "Kafka LZ4-compressed RecordBatch is not yet supported; use uncompressed or gzip topics",
            ));
        }
        4 => {
            return Err(QbError::new(
                ErrorCode::UnsupportedFeature,
                "Kafka Zstd-compressed RecordBatch is not yet supported; use uncompressed or gzip topics",
            ));
        }
        other => {
            return Err(QbError::new(
                ErrorCode::UnsupportedFeature,
                format!("unknown Kafka compression codec {other}"),
            ));
        }
    };

    let mut rr = KafkaReader::new(records_bytes);
    for _ in 0..records_count {
        if rr.remaining() == 0 {
            break;
        }
        let rec_len = rr.read_varint()?;
        if rec_len < 0 {
            break;
        }
        let rec_slice = rr.take(usize::try_from(rec_len).unwrap_or(0))?;
        let mut rec_r = KafkaReader::new(rec_slice);
        let _rec_attrs = rec_r.read_i8()?;
        let ts_delta = rec_r.read_varlong()?;
        let offset_delta = rec_r.read_varint()?;

        let key_len = rec_r.read_varint()?;
        let key = if key_len < 0 {
            None
        } else {
            Some(rec_r.take(usize::try_from(key_len).unwrap_or(0))?.to_vec())
        };

        let val_len = rec_r.read_varint()?;
        let value = if val_len < 0 {
            None
        } else {
            Some(rec_r.take(usize::try_from(val_len).unwrap_or(0))?.to_vec())
        };

        let header_count = rec_r.read_varint()?;
        let mut headers = Vec::new();
        if header_count > 0 {
            for _ in 0..header_count {
                let hk_len = rec_r.read_varint()?;
                let hk = if hk_len < 0 {
                    String::new()
                } else {
                    String::from_utf8_lossy(rec_r.take(usize::try_from(hk_len).unwrap_or(0))?)
                        .into_owned()
                };
                let hv_len = rec_r.read_varint()?;
                let hv = if hv_len < 0 {
                    None
                } else {
                    Some(rec_r.take(usize::try_from(hv_len).unwrap_or(0))?.to_vec())
                };
                headers.push((hk, hv));
            }
        }

        out.push(KafkaRecord {
            partition,
            offset: base_offset.saturating_add(i64::from(offset_delta)),
            timestamp_ms: first_timestamp.saturating_add(ts_delta),
            key,
            value,
            headers,
        });
    }
    Ok(())
}

fn decode_legacy_message(
    offset: i64,
    slice: &[u8],
    partition: i32,
    out: &mut Vec<KafkaRecord>,
) -> QbResult<()> {
    let mut r = KafkaReader::new(slice);
    let _crc = r.read_u32()?;
    let magic = r.read_i8()?;
    let _attrs = r.read_i8()?;
    let ts = if magic == 1 { r.read_i64()? } else { 0 };
    let key = r.read_nullable_bytes()?;
    let value = r.read_nullable_bytes()?;
    out.push(KafkaRecord {
        partition,
        offset,
        timestamp_ms: ts,
        key,
        value,
        headers: Vec::new(),
    });
    Ok(())
}

/// Encode a single-record Kafka RecordBatch v2 (`magic = 2`) with valid CRC32C.
pub fn encode_single_record_batch_v2(
    timestamp_ms: i64,
    key: Option<&[u8]>,
    value: Option<&[u8]>,
    headers: &[(String, Vec<u8>)],
) -> QbResult<Vec<u8>> {
    // Inner record body
    let mut rec_body = KafkaWriter::new();
    rec_body.put_i8(0); // attributes
    rec_body.put_varlong(0); // timestamp_delta
    rec_body.put_varint(0); // offset_delta
    match key {
        None => rec_body.put_varint(-1),
        Some(k) => {
            let klen = i32::try_from(k.len()).map_err(|_| {
                QbError::new(ErrorCode::InvalidArgument, "Kafka key exceeds i32 length")
            })?;
            rec_body.put_varint(klen);
            rec_body.put_raw(k);
        }
    }
    match value {
        None => rec_body.put_varint(-1),
        Some(v) => {
            let vlen = i32::try_from(v.len()).map_err(|_| {
                QbError::new(ErrorCode::InvalidArgument, "Kafka value exceeds i32 length")
            })?;
            rec_body.put_varint(vlen);
            rec_body.put_raw(v);
        }
    }
    let hcount = i32::try_from(headers.len())
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "too many Kafka record headers"))?;
    rec_body.put_varint(hcount);
    for (hk, hv) in headers {
        let hk_len = i32::try_from(hk.len())
            .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "Kafka header key too large"))?;
        rec_body.put_varint(hk_len);
        rec_body.put_raw(hk.as_bytes());
        let hv_len = i32::try_from(hv.len()).map_err(|_| {
            QbError::new(ErrorCode::InvalidArgument, "Kafka header value too large")
        })?;
        rec_body.put_varint(hv_len);
        rec_body.put_raw(hv);
    }
    let rec_body_bytes = rec_body.into_bytes();

    let mut rec = KafkaWriter::new();
    let rec_len = i32::try_from(rec_body_bytes.len()).map_err(|_| {
        QbError::new(
            ErrorCode::InvalidArgument,
            "Kafka record exceeds i32 length",
        )
    })?;
    rec.put_varint(rec_len);
    rec.put_raw(&rec_body_bytes);
    let rec_bytes = rec.into_bytes();

    // Everything from `attributes` onward (covered by CRC32C)
    let mut crc_tail = KafkaWriter::new();
    crc_tail.put_i16(0); // attributes: uncompressed, CreateTime
    crc_tail.put_i32(0); // last_offset_delta
    crc_tail.put_i64(timestamp_ms); // first_timestamp
    crc_tail.put_i64(timestamp_ms); // max_timestamp
    crc_tail.put_i64(-1); // producer_id (non-idempotent)
    crc_tail.put_i16(-1); // producer_epoch
    crc_tail.put_i32(-1); // base_sequence
    crc_tail.put_i32(1); // records_count = 1
    crc_tail.put_raw(&rec_bytes);
    let tail_bytes = crc_tail.into_bytes();
    let checksum = crc32c(&tail_bytes);

    let batch_len = i32::try_from(4 + 1 + 4 + tail_bytes.len()).map_err(|_| {
        QbError::new(
            ErrorCode::InvalidArgument,
            "Kafka RecordBatch exceeds i32 size",
        )
    })?;

    let mut batch = KafkaWriter::new();
    batch.put_i64(0); // base_offset
    batch.put_i32(batch_len);
    batch.put_i32(0); // partition_leader_epoch
    batch.put_i8(2); // magic = 2
    batch.put_u32(checksum);
    batch.put_raw(&tail_bytes);
    Ok(batch.into_bytes())
}

/// Encode `Produce` v3 request for a single topic/partition RecordBatch.
pub fn encode_produce_v3(
    topic: &str,
    partition: i32,
    record_batch: &[u8],
    acks: i16,
    timeout_ms: i32,
) -> QbResult<KafkaWriter> {
    let mut w = KafkaWriter::new();
    w.put_nullable_string(None)?; // transactional_id
    w.put_i16(acks);
    w.put_i32(timeout_ms);
    w.put_i32(1); // 1 topic
    w.put_string(topic)?;
    w.put_i32(1); // 1 partition
    w.put_i32(partition);
    w.put_bytes(record_batch)?;
    Ok(w)
}

pub fn decode_produce_v3(body: &[u8]) -> QbResult<Vec<(String, Vec<ProducePartitionResponse>)>> {
    let mut r = KafkaReader::new(body);
    let tcount = r.read_i32()?;
    let mut out = Vec::new();
    if tcount > 0 {
        for _ in 0..tcount {
            let name = r.read_string()?;
            let pcount = r.read_i32()?;
            let mut parts = Vec::new();
            if pcount > 0 {
                for _ in 0..pcount {
                    parts.push(ProducePartitionResponse {
                        partition_id: r.read_i32()?,
                        error_code: r.read_i16()?,
                        base_offset: r.read_i64()?,
                        log_append_time_ms: r.read_i64()?,
                    });
                }
            }
            out.push((name, parts));
        }
    }
    let _throttle_ms = r.read_i32()?;
    Ok(out)
}

/// Encode `ListGroups` v1 request body.
#[must_use]
pub fn encode_list_groups_v1() -> KafkaWriter {
    KafkaWriter::new()
}

pub fn decode_list_groups_v1(body: &[u8]) -> QbResult<Vec<GroupSummary>> {
    let mut r = KafkaReader::new(body);
    let _throttle_ms = r.read_i32()?;
    let err = r.read_i16()?;
    check_kafka_error(err, "ListGroups")?;
    let count = r.read_i32()?;
    let mut out = Vec::new();
    if count > 0 {
        for _ in 0..count {
            out.push(GroupSummary {
                group_id: r.read_string()?,
                protocol_type: r.read_string()?,
            });
        }
    }
    Ok(out)
}

/// Encode `DescribeGroups` v1 request body.
pub fn encode_describe_groups_v1(group_ids: &[&str]) -> QbResult<KafkaWriter> {
    let mut w = KafkaWriter::new();
    let count = i32::try_from(group_ids.len())
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "too many group IDs"))?;
    w.put_i32(count);
    for g in group_ids {
        w.put_string(g)?;
    }
    Ok(w)
}

pub fn decode_describe_groups_v1(body: &[u8]) -> QbResult<Vec<GroupDescription>> {
    let mut r = KafkaReader::new(body);
    let _throttle_ms = r.read_i32()?;
    let count = r.read_i32()?;
    let mut out = Vec::new();
    if count > 0 {
        for _ in 0..count {
            let error_code = r.read_i16()?;
            let group_id = r.read_string()?;
            let state = r.read_string()?;
            let protocol_type = r.read_string()?;
            let protocol_data = r.read_string()?;
            let mcount = r.read_i32()?;
            let mut members = Vec::new();
            if mcount > 0 {
                for _ in 0..mcount {
                    let member_id = r.read_string()?;
                    let client_id = r.read_string()?;
                    let client_host = r.read_string()?;
                    let _metadata = r.read_bytes()?;
                    let _assignment = r.read_bytes()?;
                    members.push(GroupMemberDescription {
                        member_id,
                        client_id,
                        client_host,
                    });
                }
            }
            out.push(GroupDescription {
                error_code,
                group_id,
                state,
                protocol_type,
                protocol_data,
                members,
            });
        }
    }
    Ok(out)
}

/// Encode `CreateTopics` v0 request body.
pub fn encode_create_topics_v0(
    name: &str,
    num_partitions: i32,
    replication_factor: i16,
    timeout_ms: i32,
) -> QbResult<KafkaWriter> {
    let mut w = KafkaWriter::new();
    w.put_i32(1); // 1 topic
    w.put_string(name)?;
    w.put_i32(num_partitions);
    w.put_i16(replication_factor);
    w.put_i32(0); // replica_assignment = empty (broker auto-assigns)
    w.put_i32(0); // config_entries = empty
    w.put_i32(timeout_ms);
    Ok(w)
}

pub fn decode_create_topics_v0(body: &[u8]) -> QbResult<Vec<(String, i16)>> {
    let mut r = KafkaReader::new(body);
    let count = r.read_i32()?;
    let mut out = Vec::new();
    if count > 0 {
        for _ in 0..count {
            let name = r.read_string()?;
            let err = r.read_i16()?;
            out.push((name, err));
        }
    }
    Ok(out)
}

/// Encode `DeleteTopics` v0 request body.
pub fn encode_delete_topics_v0(name: &str, timeout_ms: i32) -> QbResult<KafkaWriter> {
    let mut w = KafkaWriter::new();
    w.put_i32(1);
    w.put_string(name)?;
    w.put_i32(timeout_ms);
    Ok(w)
}

pub fn decode_delete_topics_v0(body: &[u8]) -> QbResult<Vec<(String, i16)>> {
    let mut r = KafkaReader::new(body);
    let count = r.read_i32()?;
    let mut out = Vec::new();
    if count > 0 {
        for _ in 0..count {
            let name = r.read_string()?;
            let err = r.read_i16()?;
            out.push((name, err));
        }
    }
    Ok(out)
}
