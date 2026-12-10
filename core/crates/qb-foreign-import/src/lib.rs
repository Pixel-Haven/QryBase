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
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, authority),
    };
    let username = userinfo.map(|u| percent_decode(u.split(':').next().unwrap_or(u)));
    let (host, port) = parse_host_port(hostport, engine.default_port());
    if host.trim().is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "connection URL is missing host",
        ));
    }

    let scheme_low = scheme.to_ascii_lowercase();
    let sslmode = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| k.eq_ignore_ascii_case("sslmode"))
        .map(|(_, v)| v.to_ascii_lowercase());
    let tls_mode = match sslmode.as_deref() {
        Some("verify-full") => TlsMode::VerifyFull,
        Some("verify-ca") => TlsMode::VerifyCa,
        Some("require") => TlsMode::Require,
        Some("disable") => TlsMode::Disable,
        _ if matches!(scheme_low.as_str(), "rediss" | "clickhouses") => TlsMode::VerifyFull,
        _ => TlsMode::Prefer,
    };

    let environment = if host == "localhost" || host == "127.0.0.1" || host == "::1" {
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
        safe_mode: if environment == EnvironmentKind::Production {
            SafeModeLevel::Guarded
        } else {
            SafeModeLevel::Alert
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
/// cleanly without copying any third-party parser code.
pub fn import_tableplus_plist_xml(xml: &str) -> QbResult<Vec<ConnectionConfig>> {
    let mut results = Vec::new();
    let mut cursor = xml;

    while let Some(dict_start) = cursor.find("<dict>") {
        let after_start = &cursor[dict_start + 6..];
        let Some(dict_end) = find_matching_dict_end(after_start) else {
            break;
        };
        let block = &after_start[..dict_end];
        cursor = &after_start[dict_end + 7..];

        let pairs = extract_plist_dict_strings(block);
        let Some(driver) = pairs.get("Driver") else {
            continue;
        };

        let engine = match driver.to_ascii_lowercase().as_str() {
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
        let environment = match env_raw.to_ascii_lowercase().as_str() {
            "production" | "prod" => EnvironmentKind::Production,
            "staging" | "stage" | "stg" => EnvironmentKind::Staging,
            _ => EnvironmentKind::Local,
        };

        let host = pairs.get("DatabaseHost").cloned().unwrap_or_default();
        let port = pairs
            .get("DatabasePort")
            .and_then(|p| p.parse::<u16>().ok())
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
            .is_none_or(|v| !v.eq_ignore_ascii_case("false") && v != "0");
        let ssh = if over_ssh_enabled {
            pairs
                .get("ServerAddress")
                .filter(|h| !h.is_empty())
                .map(|ssh_host| SshConfig {
                    enabled: true,
                    host: ssh_host.clone(),
                    port: pairs
                        .get("ServerPort")
                        .and_then(|p| p.parse::<u16>().ok())
                        .unwrap_or(22),
                    username: pairs.get("ServerUser").cloned().unwrap_or_default(),
                    auth_kind: SshAuthKind::Agent,
                    private_key_path: pairs
                        .get("ServerPrivateKeyName")
                        .filter(|s| !s.is_empty())
                        .cloned(),
                    jump_host: None,
                })
        } else {
            None
        };

        let tls_mode = match pairs
            .get("TlsMode")
            .or_else(|| pairs.get("TlsKeyName"))
            .map(|v| v.to_ascii_lowercase())
            .as_deref()
        {
            Some("verify-full" | "verify_full") => TlsMode::VerifyFull,
            Some("verify-ca" | "verify_ca") => TlsMode::VerifyCa,
            Some("disable" | "disabled" | "none") => TlsMode::Disable,
            Some(v) if !v.is_empty() => TlsMode::Require,
            _ => TlsMode::Prefer,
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

fn extract_plist_dict_strings(block: &str) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    let mut rest = block;
    while let Some(k_start) = rest.find("<key>") {
        let after_k = &rest[k_start + 5..];
        let Some(k_end) = after_k.find("</key>") else {
            break;
        };
        let key = unescape_xml(&after_k[..k_end]);
        rest = &after_k[k_end + 6..];

        let trimmed = rest.trim_start();
        if let Some(after_s) = trimmed.strip_prefix("<string>") {
            if let Some(s_end) = after_s.find("</string>") {
                let val = unescape_xml(&after_s[..s_end]);
                map.insert(key, val);
                rest = &after_s[s_end + 9..];
            }
        } else if let Some(after_i) = trimmed.strip_prefix("<integer>")
            && let Some(i_end) = after_i.find("</integer>")
        {
            map.insert(key, after_i[..i_end].trim().to_owned());
            rest = &after_i[i_end + 10..];
        } else if let Some(after_t) = trimmed.strip_prefix("<true/>") {
            map.insert(key, "true".to_owned());
            rest = after_t;
        } else if let Some(after_f) = trimmed.strip_prefix("<false/>") {
            map.insert(key, "false".to_owned());
            rest = after_f;
        } else if let Some(after_d) = trimmed.strip_prefix("<dict>") {
            if let Some(d_end) = find_matching_dict_end(after_d) {
                rest = &after_d[d_end + 7..];
            } else {
                break;
            }
        }
    }
    map
}

fn parse_host_port(hostport: &str, default_port: u16) -> (String, u16) {
    if let Some(after_bracket) = hostport.strip_prefix('[')
        && let Some((ipv6, rest)) = after_bracket.split_once(']')
    {
        let port = rest
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(default_port);
        return (ipv6.to_owned(), port);
    }
    match hostport.rsplit_once(':') {
        Some((h, p)) => (h.to_owned(), p.parse::<u16>().unwrap_or(default_port)),
        None => (hostport.to_owned(), default_port),
    }
}

fn find_matching_dict_end(after_open: &str) -> Option<usize> {
    let mut depth: usize = 1;
    let mut idx: usize = 0;
    while idx < after_open.len() {
        let slice = &after_open[idx..];
        let next_open = slice.find("<dict>");
        let next_close = slice.find("</dict>");
        match (next_open, next_close) {
            (Some(o), Some(c)) if o < c => {
                depth += 1;
                idx += o + 6;
            }
            (_, Some(c)) => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx + c);
                }
                idx += c + 7;
            }
            _ => return None,
        }
    }
    None
}

fn unescape_xml(s: &str) -> String {
    // Replace &amp; LAST so double-encoded entities like &amp;lt; become &lt; instead of <.
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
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
