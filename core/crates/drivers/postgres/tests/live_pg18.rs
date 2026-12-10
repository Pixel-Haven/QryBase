//! Live PostgreSQL 18 driver conformance test (`TEST_PG_PORT`).

use qb_core::CellValue;
use qb_driver_postgres::PostgresDriver;

#[tokio::test]
async fn live_postgres18_introspect_query_and_commit() {
    let Ok(port_str) = std::env::var("TEST_PG_PORT") else {
        return;
    };
    let port: u16 = port_str.parse().unwrap();

    let mut drv = PostgresDriver::connect_tcp(
        "127.0.0.1",
        port,
        "qrybase",
        Some("qrybase_test_password"),
        "qrybase_test",
    )
    .await
    .unwrap();
    assert!(drv.server_version().starts_with("18."));

    drv.execute_transaction(&[
        "DROP TABLE IF EXISTS pg_driver_smoke".to_owned(),
        "CREATE TABLE pg_driver_smoke (id UUID PRIMARY KEY DEFAULT uuidv7(), email TEXT NOT NULL, role TEXT NOT NULL)".to_owned(),
        "INSERT INTO pg_driver_smoke (email, role) VALUES ('maya@pixelhaven.dev', 'owner')".to_owned(),
    ])
    .await
    .unwrap();

    let dbs = drv.list_databases().await.unwrap();
    assert!(dbs.iter().any(|d| d.name == "qrybase_test"));

    let schema = drv.introspect_schema("public").await.unwrap();
    let tbl = schema
        .tables
        .iter()
        .find(|t| t.name == "pg_driver_smoke")
        .unwrap();
    assert_eq!(tbl.columns.len(), 3);
    assert!(
        tbl.columns
            .iter()
            .any(|c| c.name == "id" && c.is_primary_key)
    );
    assert!(tbl.stats.is_some());

    let rs = drv
        .execute_query("SELECT email, role FROM pg_driver_smoke", Some(50))
        .await
        .unwrap();
    assert_eq!(rs.row_count, 1);
    assert_eq!(
        rs.cell(0, 0),
        Some(CellValue::Text("maya@pixelhaven.dev".to_owned()))
    );
}
