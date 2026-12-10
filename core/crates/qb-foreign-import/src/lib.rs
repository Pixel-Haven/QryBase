//! Clean-room 1-click importers for TablePlus `Connections.plist`, connection URLs,
//! and DBeaver JSON definitions (`PRD.md` §5.1).
//!
//! Passwords and SSH private keys are NEVER imported into plaintext JSON; imported
//! connections carry `secret_envelope_id = None` so users store credentials safely in
//! the native OS vault or Suite `qb1` E2EE sync.

use qb_core::{
    AiPrivacyPolicy, ConnectionConfig, EngineKind, EnvironmentKind, ErrorCode, QbError, QbResult,
    SafeModeLevel, SshAuthKind, SshConfig, TlsMode,
};
use uuid::Uuid;

/// Parse a connection URI (`postgres://`, `mysql://`, `sqlite://`, `redis://`, `mongodb://`, `clickhouse://`, `mssql://`).
pub fn import_connection_url(raw: &str, name: Option<&str>) -> QbResult<ConnectionConfig> {
    let trimmed = raw.trim();
    let (scheme, rest) = trimmed.split_once("://").ok_or_else(|| {
        QbError::new(
            ErrorCode::InvalidArgument,
            "connection URL must contain scheme://",
        )
    })?;

    let engine = match scheme.to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" => EngineKind::Postgres,
        "mysql" | "mariadb" => EngineKind::Mysql,
        "sqlite" | "sqlite3" | "file" => EngineKind::Sqlite,
        "duckdb" => EngineKind::Duckdb,
        "redis" | "rediss" | "valkey" => EngineKind::Redis,
        "mongodb" | "mongodb+srv" => EngineKind::Mongodb,
        "clickhouse" | "clickhouses" => EngineKind::Clickhouse,
        "mssql" | "sqlserver" => EngineKind::Mssql,
        "cassandra" | "cql" => EngineKind::Cassandra,
        other => {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                format!("unsupported URL scheme {other}"),
            ));
        }
    };

    let rest = rest.split_once('#').map_or(rest, |(r, _)| r);

    if matches!(engine, EngineKind::Sqlite | EngineKind::Duckdb) {
        let path = percent_decode(rest.split('?').next().unwrap_or(rest));
        if path.trim().is_empty() {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "SQLite/DuckDB URL is missing a file path",
            ));
        }
        return Ok(ConnectionConfig {
            id: Uuid::now_v7().to_string(),
            name: name.unwrap_or("Local File DB").to_owned(),
            engine,
            environment: EnvironmentKind::Local,
            host: String::new(),
            port: 0,
            database: None,
            username: None,
            file_path: Some(path),
            tls_mode: TlsMode::Disable,
            tls_ca_path: None,
            ssh: None,
            safe_mode: SafeModeLevel::Off,
            ai_policy: AiPrivacyPolicy::Ask,
            folder: Some("LOCAL".to_owned()),
            tags: Vec::new(),
            favorite: false,
            secret_envelope_id: None,
            read_only: false,
        });
    }

    let (before_query, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (authority, db_part) = before_query.split_once('/').unwrap_or((before_query, ""));
    // Guard against unencoded `/` in a password leaking secret text into `database`
    // (e.g. `postgres://alice:my/pw@host/db` puts `@host/db` inside `db_part`!).
    if db_part.contains('@') {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "malformed connection URL: percent-encode reserved characters ('/', '?', '#', '@') in credentials",
        ));
    }
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, authority),
    };
    let username = userinfo.map(|u| percent_decode(u.split(':').next().unwrap_or(u)));
    let (host, port) = parse_host_port(hostport, engine.default_port())?;
    if host.trim().is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "connection URL is missing host",
        ));
    }

    let scheme_low = scheme.to_ascii_lowercase();
    let tls_param = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| {
            k.eq_ignore_ascii_case("sslmode")
                || k.eq_ignore_ascii_case("ssl-mode")
                || k.eq_ignore_ascii_case("tls")
                || k.eq_ignore_ascii_case("encrypt")
        })
        .map(|(_, v)| percent_decode(v).trim().to_ascii_lowercase());
    let tls_mode = match tls_param.as_deref() {
        Some("verify-full" | "verify_full" | "verify_identity") => TlsMode::VerifyFull,
        Some("verify-ca" | "verify_ca") => TlsMode::VerifyCa,
        Some("require" | "required" | "true" | "1") => TlsMode::Require,
        Some("disable" | "disabled" | "false" | "0" | "none") => TlsMode::Disable,
        Some("prefer" | "preferred" | "allow") => TlsMode::Prefer,
        _ if matches!(
            scheme_low.as_str(),
            "rediss" | "clickhouses" | "mongodb+srv"
        ) =>
        {
            TlsMode::VerifyFull
        }
        _ => TlsMode::Prefer,
    };

    let environment =
        if host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1" {
            EnvironmentKind::Local
        } else {
            EnvironmentKind::Staging
        };

    let database = if db_part.is_empty() {
        None
    } else {
        Some(percent_decode(db_part))
    };

    let display_name = name
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{} ({host})", engine.badge_code()));

    Ok(ConnectionConfig {
        id: Uuid::now_v7().to_string(),
        name: display_name,
        engine,
        environment,
        host,
        port,
        database,
        username,
        file_path: None,
        tls_mode,
        tls_ca_path: None,
        ssh: None,
        safe_mode: match environment {
            EnvironmentKind::Production => SafeModeLevel::Guarded,
            EnvironmentKind::Staging => SafeModeLevel::Alert,
            EnvironmentKind::Local => SafeModeLevel::Off,
        },
        ai_policy: AiPrivacyPolicy::Ask,
        folder: None,
        tags: Vec::new(),
        favorite: false,
        secret_envelope_id: None,
        read_only: false,
    })
}

/// Parse an XML Apple property list (`Connections.plist` exported/stored by TablePlus)
/// using a clean-room recursive plist value parser that handles both root `<array>` and
/// root `<dict>` wrapping `<array>` without leaking nested `<array>`/`<dict>` keys.
pub fn import_tableplus_plist_xml(xml: &str) -> QbResult<Vec<ConnectionConfig>> {
    let mut dicts = Vec::new();
    let mut cursor = xml;
    while let Some((val, rest)) = parse_next_plist_value(cursor) {
        collect_connection_dicts(&val, &mut dicts);
        cursor = rest;
    }

    let mut results = Vec::new();
    for pairs in dicts {
        let Some(driver) = pairs.get("Driver") else {
            continue;
        };

        let engine = match driver.trim().to_ascii_lowercase().as_str() {
            "postgresql" | "postgres" | "cockroach" => EngineKind::Postgres,
            "mysql" | "mariadb" => EngineKind::Mysql,
            "sqlite" => EngineKind::Sqlite,
            "duckdb" => EngineKind::Duckdb,
            "microsoftsqlserver" | "mssql" => EngineKind::Mssql,
            "clickhouse" => EngineKind::Clickhouse,
            "redis" => EngineKind::Redis,
            "mongodb" => EngineKind::Mongodb,
            "cassandra" => EngineKind::Cassandra,
            _ => continue,
        };

        let env_raw = pairs
            .get("Enviroment")
            .or_else(|| pairs.get("Environment"))
            .map(String::as_str)
            .unwrap_or("local");
        let environment = match env_raw.trim().to_ascii_lowercase().as_str() {
            "production" | "prod" => EnvironmentKind::Production,
            "staging" | "stage" | "stg" => EnvironmentKind::Staging,
            _ => EnvironmentKind::Local,
        };

        let host = pairs.get("DatabaseHost").cloned().unwrap_or_default();
        let port = pairs
            .get("DatabasePort")
            .and_then(|p| p.trim().parse::<u16>().ok())
            .unwrap_or_else(|| engine.default_port());
        let database = pairs.get("DatabaseName").filter(|s| !s.is_empty()).cloned();
        let file_path = if matches!(engine, EngineKind::Sqlite | EngineKind::Duckdb) {
            pairs
                .get("DatabasePath")
                .or_else(|| pairs.get("DatabaseName"))
                .cloned()
        } else {
            None
        };

        let over_ssh_enabled = pairs
            .get("OverSSH")
            .is_none_or(|v| !v.trim().eq_ignore_ascii_case("false") && v.trim() != "0");
        let ssh = if over_ssh_enabled {
            pairs
                .get("ServerAddress")
                .filter(|h| !h.is_empty())
                .map(|ssh_host| {
                    let pk_path = pairs
                        .get("ServerPrivateKeyName")
                        .filter(|s| !s.is_empty())
                        .cloned();
                    SshConfig {
                        enabled: true,
                        host: ssh_host.clone(),
                        port: pairs
                            .get("ServerPort")
                            .and_then(|p| p.trim().parse::<u16>().ok())
                            .unwrap_or(22),
                        username: pairs.get("ServerUser").cloned().unwrap_or_default(),
                        auth_kind: if pk_path.is_some() {
                            SshAuthKind::PrivateKey
                        } else {
                            SshAuthKind::Agent
                        },
                        private_key_path: pk_path,
                        jump_host: None,
                    }
                })
        } else {
            None
        };

        let tls_mode = match pairs
            .get("TlsMode")
            .or_else(|| pairs.get("TlsKeyName"))
            .map(|v| v.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("verify-full" | "verify_full" | "verify_identity") => TlsMode::VerifyFull,
            Some("verify-ca" | "verify_ca") => TlsMode::VerifyCa,
            Some("require" | "required" | "true" | "1") => TlsMode::Require,
            Some("disable" | "disabled" | "none" | "false" | "0") => TlsMode::Disable,
            Some("prefer" | "preferred" | "allow") | Some("") | None => TlsMode::Prefer,
            Some(_) => TlsMode::Require,
        };

        let name = pairs
            .get("ConnectionName")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Imported {}", engine.badge_code()));

        results.push(ConnectionConfig {
            id: Uuid::now_v7().to_string(),
            name,
            engine,
            environment,
            host,
            port,
            database,
            username: pairs.get("DatabaseUser").filter(|s| !s.is_empty()).cloned(),
            file_path,
            tls_mode,
            tls_ca_path: None,
            ssh,
            safe_mode: match environment {
                EnvironmentKind::Production => SafeModeLevel::Guarded,
                EnvironmentKind::Staging => SafeModeLevel::Alert,
                EnvironmentKind::Local => SafeModeLevel::Off,
            },
            ai_policy: AiPrivacyPolicy::Ask,
            folder: pairs.get("GroupID").filter(|s| !s.is_empty()).cloned(),
            tags: vec!["imported-tableplus".to_owned()],
            favorite: false,
            secret_envelope_id: None,
            read_only: false,
        });
    }

    Ok(results)
}

#[derive(Debug)]
enum PlistValue {
    Scalar(String),
    Array(Vec<PlistValue>),
    Dict(std::collections::BTreeMap<String, PlistValue>),
}

fn collect_connection_dicts(
    val: &PlistValue,
    out: &mut Vec<std::collections::BTreeMap<String, String>>,
) {
    match val {
        PlistValue::Array(items) => {
            for item in items {
                collect_connection_dicts(item, out);
            }
        }
        PlistValue::Dict(map) => {
            if map.contains_key("Driver") {
                let mut flat = std::collections::BTreeMap::new();
                for (k, v) in map {
                    if let PlistValue::Scalar(s) = v {
                        flat.insert(k.clone(), s.clone());
                    }
                }
                out.push(flat);
            } else {
                for v in map.values() {
                    collect_connection_dicts(v, out);
                }
            }
        }
        PlistValue::Scalar(_) => {}
    }
}

fn parse_next_plist_value(input: &str) -> Option<(PlistValue, &str)> {
    parse_plist_value_depth(input, 0)
}

fn parse_plist_value_depth(mut input: &str, depth: usize) -> Option<(PlistValue, &str)> {
    if depth > 64 {
        return None;
    }
    loop {
        let lt = input.find('<')?;
        input = &input[lt..];
        if input.starts_with("<?") || input.starts_with("<!") {
            let gt = input.find('>')?;
            input = &input[gt + 1..];
            continue;
        }
        if input.starts_with("<plist") || input.starts_with("</plist") {
            let gt = input.find('>')?;
            input = &input[gt + 1..];
            continue;
        }
        if input.starts_with("</") {
            return None;
        }
        if let Some(after) = input.strip_prefix("<dict/>") {
            return Some((PlistValue::Dict(std::collections::BTreeMap::new()), after));
        }
        if let Some(mut rest) = input.strip_prefix("<dict>") {
            let mut map = std::collections::BTreeMap::new();
            loop {
                let lt2 = rest.find('<')?;
                rest = &rest[lt2..];
                if let Some(after_close) = rest.strip_prefix("</dict>") {
                    return Some((PlistValue::Dict(map), after_close));
                }
                if let Some(after_k) = rest.strip_prefix("<key>") {
                    let k_end = after_k.find("</key>")?;
                    let key = unescape_xml(&after_k[..k_end]);
                    rest = &after_k[k_end + 6..];
                    let (val, next_rest) = parse_plist_value_depth(rest, depth + 1)?;
                    map.insert(key, val);
                    rest = next_rest;
                } else {
                    // Skip unexpected tag inside dict safely.
                    let gt = rest.find('>')?;
                    rest = &rest[gt + 1..];
                }
            }
        }
        if let Some(after) = input.strip_prefix("<array/>") {
            return Some((PlistValue::Array(Vec::new()), after));
        }
        if let Some(mut rest) = input.strip_prefix("<array>") {
            let mut items = Vec::new();
            loop {
                let lt2 = rest.find('<')?;
                rest = &rest[lt2..];
                if let Some(after_close) = rest.strip_prefix("</array>") {
                    return Some((PlistValue::Array(items), after_close));
                }
                let (item, next_rest) = parse_plist_value_depth(rest, depth + 1)?;
                items.push(item);
                rest = next_rest;
            }
        }
        if let Some(after) = input.strip_prefix("<string/>") {
            return Some((PlistValue::Scalar(String::new()), after));
        }
        if let Some(after) = input.strip_prefix("<string>") {
            let end = after.find("</string>")?;
            return Some((
                PlistValue::Scalar(unescape_xml(&after[..end])),
                &after[end + 9..],
            ));
        }
        if let Some(after) = input.strip_prefix("<integer>") {
            let end = after.find("</integer>")?;
            return Some((
                PlistValue::Scalar(after[..end].trim().to_owned()),
                &after[end + 10..],
            ));
        }
        if let Some(after) = input.strip_prefix("<real>") {
            let end = after.find("</real>")?;
            return Some((
                PlistValue::Scalar(after[..end].trim().to_owned()),
                &after[end + 7..],
            ));
        }
        if let Some(after) = input.strip_prefix("<date>") {
            let end = after.find("</date>")?;
            return Some((
                PlistValue::Scalar(after[..end].trim().to_owned()),
                &after[end + 7..],
            ));
        }
        if let Some(after) = input.strip_prefix("<data>") {
            let end = after.find("</data>")?;
            return Some((
                PlistValue::Scalar(after[..end].trim().to_owned()),
                &after[end + 7..],
            ));
        }
        if let Some(after) = input.strip_prefix("<true/>") {
            return Some((PlistValue::Scalar("true".to_owned()), after));
        }
        if let Some(after) = input.strip_prefix("<false/>") {
            return Some((PlistValue::Scalar("false".to_owned()), after));
        }
        // Skip unknown tag cleanly.
        let gt = input.find('>')?;
        input = &input[gt + 1..];
    }
}

fn parse_host_port(hostport: &str, default_port: u16) -> QbResult<(String, u16)> {
    if let Some(after_bracket) = hostport.strip_prefix('[') {
        let (ipv6, rest) = after_bracket.split_once(']').ok_or_else(|| {
            QbError::new(
                ErrorCode::InvalidArgument,
                "unclosed IPv6 bracket in connection URL",
            )
        })?;
        if rest.is_empty() {
            return Ok((ipv6.to_owned(), default_port));
        }
        let port_str = rest.strip_prefix(':').ok_or_else(|| {
            QbError::new(
                ErrorCode::InvalidArgument,
                "invalid characters after IPv6 host in connection URL",
            )
        })?;
        let port = port_str.parse::<u16>().map_err(|_| {
            QbError::new(ErrorCode::InvalidArgument, "invalid port in connection URL")
        })?;
        return Ok((ipv6.to_owned(), port));
    }
    let colon_count = hostport.bytes().filter(|&b| b == b':').count();
    if colon_count > 1 {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "IPv6 hosts in connection URLs must be enclosed in [brackets]",
        ));
    }
    match hostport.rsplit_once(':') {
        Some((h, p)) => {
            let port = p.parse::<u16>().map_err(|_| {
                QbError::new(ErrorCode::InvalidArgument, "invalid port in connection URL")
            })?;
            Ok((h.to_owned(), port))
        }
        None => Ok((hostport.to_owned(), default_port)),
    }
}

fn unescape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after_amp = &rest[amp + 1..];
        if let Some(semi) = after_amp.find(';') {
            let entity = &after_amp[..semi];
            let decoded = match entity {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "amp" => Some('&'),
                num if num.starts_with("#x") || num.starts_with("#X") => {
                    u32::from_str_radix(&num[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                num if num.starts_with('#') => {
                    num[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after_amp[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after_amp;
    }
    out.push_str(rest);
    out
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = core::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_tableplus_plist_and_database_urls() {
        let plist = r#"
        <?xml version="1.0" encoding="UTF-8"?>
        <plist version="1.0">
        <array>
          <dict>
            <key>ConnectionName</key><string>PixelHaven Prod</string>
            <key>Driver</key><string>PostgreSQL</string>
            <key>Enviroment</key><string>production</string>
            <key>DatabaseHost</key><string>10.0.4.12</string>
            <key>DatabasePort</key><string>5432</string>
            <key>DatabaseName</key><string>billing</string>
            <key>DatabaseUser</key><string>postgres</string>
            <key>ServerAddress</key><string>bastion-prod.internal</string>
            <key>ServerPort</key><integer>22</integer>
            <key>ServerUser</key><string>ops</string>
          </dict>
        </array>
        </plist>
        "#;

        let conns = import_tableplus_plist_xml(plist).unwrap();
        assert_eq!(conns.len(), 1);
        assert_eq!(conns[0].name, "PixelHaven Prod");
        assert_eq!(conns[0].engine, EngineKind::Postgres);
        assert_eq!(conns[0].environment, EnvironmentKind::Production);
        assert_eq!(conns[0].safe_mode, SafeModeLevel::Guarded);
        assert_eq!(conns[0].ssh.as_ref().unwrap().host, "bastion-prod.internal");

        let url_conn = import_connection_url(
            "postgres://alice:ignored_secret@db.internal:5432/analytics?sslmode=verify-full",
            Some("Analytics"),
        )
        .unwrap();
        assert_eq!(url_conn.host, "db.internal");
        assert_eq!(url_conn.database.as_deref(), Some("analytics"));
        assert_eq!(url_conn.tls_mode, TlsMode::VerifyFull);

        // Plain postgres:// on IPv6 loopback must NOT trigger VerifyFull from trailing 's' in "postgres"!
        let local_pg = import_connection_url("postgres://postgres@[::1]:5433/devdb", None).unwrap();
        assert_eq!(local_pg.host, "::1");
        assert_eq!(local_pg.port, 5433);
        assert_eq!(local_pg.environment, EnvironmentKind::Local);
        assert_eq!(local_pg.tls_mode, TlsMode::Prefer);

        // Percent-encoded username/database and XML double-escaped entities must decode cleanly.
        let enc_pg = import_connection_url(
            "postgres://alice%40acme.com:p%3Ass@db.acme.internal/my%20db?sslmode=verify-ca",
            None,
        )
        .unwrap();
        assert_eq!(enc_pg.username.as_deref(), Some("alice@acme.com"));
        assert_eq!(enc_pg.database.as_deref(), Some("my db"));
        assert_eq!(enc_pg.tls_mode, TlsMode::VerifyCa);
        assert_eq!(unescape_xml("A &amp;lt; B &amp; C"), "A &lt; B & C");

        // Fragment stripping, missing-host rejection, and plist nested dict / OverSSH=false handling
        let frag_pg =
            import_connection_url("postgres://alice@db.internal:5432/appdb#section", None).unwrap();
        assert_eq!(frag_pg.database.as_deref(), Some("appdb"));
        assert!(import_connection_url("postgres://:5432/appdb", None).is_err());

        let nested_plist = r#"
        <plist version="1.0"><array><dict>
          <key>ConnectionName</key><string>Nested Safe</string>
          <key>Driver</key><string>PostgreSQL</string>
          <key>DatabaseHost</key><string>127.0.0.1</string>
          <key>DatabaseSocket</key><string>/var/run/postgresql</string>
          <key>OverSSH</key><false/>
          <key>ServerAddress</key><string>stale-bastion.invalid</string>
          <key>CustomOptions</key><dict><key>Driver</key><string>MySQL</string><key>DatabaseHost</key><string>wrong.invalid</string></dict>
        </dict></array></plist>
        "#;
        let nested_conns = import_tableplus_plist_xml(nested_plist).unwrap();
        assert_eq!(nested_conns.len(), 1);
        assert_eq!(nested_conns[0].engine, EngineKind::Postgres);
        assert_eq!(nested_conns[0].host, "127.0.0.1");
        assert!(nested_conns[0].ssh.is_none());
        assert_eq!(nested_conns[0].tls_mode, TlsMode::Prefer);
    }
}
