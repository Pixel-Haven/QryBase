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
        "DROP TABLE IF EXISTS pg_driver_fk_child".to_owned(),
        "DROP TABLE IF EXISTS pg_driver_fk_parent".to_owned(),
        "DROP PROCEDURE IF EXISTS pg_driver_noop()".to_owned(),
        "DROP TABLE IF EXISTS pg_driver_smoke".to_owned(),
        "CREATE TABLE pg_driver_smoke (id UUID PRIMARY KEY DEFAULT uuidv7(), email TEXT NOT NULL, role TEXT NOT NULL)".to_owned(),
        "INSERT INTO pg_driver_smoke (email, role) VALUES ('maya@pixelhaven.dev', 'owner')".to_owned(),
        "CREATE PROCEDURE pg_driver_noop() LANGUAGE SQL AS $$ SELECT 1; $$".to_owned(),
        "CREATE TABLE pg_driver_fk_parent (a INT NOT NULL, b INT NOT NULL, PRIMARY KEY (a, b))".to_owned(),
        "CREATE TABLE pg_driver_fk_child (id INT PRIMARY KEY, pa INT, pb INT, FOREIGN KEY (pa, pb) REFERENCES pg_driver_fk_parent (a, b) ON DELETE CASCADE)".to_owned(),
    ])
    .await
    .unwrap();

    let dbs = drv.list_databases().await.unwrap();
    assert!(dbs.iter().any(|d| d.name == "qrybase_test"));

    // Must introspect schemas containing PostgreSQL PROCEDUREs (NULL return type) and
    // composite foreign keys without panicking or producing a Cartesian product!
    let schema = drv.introspect_schema("public").await.unwrap();
    assert!(schema.functions.iter().any(|f| f.name == "pg_driver_noop"));
    let child_tbl = schema
        .tables
        .iter()
        .find(|t| t.name == "pg_driver_fk_child")
        .unwrap();
    assert_eq!(child_tbl.foreign_keys.len(), 2);
    assert_eq!(child_tbl.foreign_keys[0].column, "pa");
    assert_eq!(child_tbl.foreign_keys[0].ref_column, "a");
    assert_eq!(
        child_tbl.foreign_keys[0].on_delete.as_deref(),
        Some("CASCADE")
    );
    assert_eq!(child_tbl.foreign_keys[1].column, "pb");
    assert_eq!(child_tbl.foreign_keys[1].ref_column, "b");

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
