//! Live-server tests for the network drivers (Postgres, MySQL/MariaDB,
//! MSSQL, H2) — TASKS 9.3–9.6.
//!
//! These are **`#[ignore]`-gated**: `cargo test -p firecanvas-db` must stay
//! green with no services running. Each test targets whichever server is
//! reachable via env vars; if none is configured the test returns early.
//!
//! To run against a real server:
//!
//! ```sh
//! FC_TEST_PG_URL="postgres://user:pw@localhost:5432/db" \
//! FC_TEST_MYSQL_URL="mysql://user:pw@localhost:3306/db" \
//! FC_TEST_MSSQL="host=localhost port=1433 user=sa password=… db=master" \
//! cargo test -p firecanvas-db --test live_network -- --ignored
//! ```
//!
//! (URLs are parsed here rather than built by the crate so the tests can
//! point at arbitrary instances; the crate itself builds URLs from
//! `ConnectionDef` — see the unit tests per driver.)

use firecanvas_db::{ConnectionDef, DbClient, DbDriver, EnvSecretResolver};
use serde_json::json;
use std::sync::Arc;

fn client() -> DbClient {
    DbClient::new(Arc::new(EnvSecretResolver))
}

/// Parses `k=v k=v` pairs (used for MSSQL, whose creds don't fit a URL well).
fn parse_kv(s: &str) -> Vec<(String, String)> {
    s.split_whitespace()
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

fn kv_get<'a>(kvs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    kvs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

async fn roundtrip(client: &DbClient, def: &ConnectionDef, placeholder: &str) {
    // Isolated per-test table name; tolerant cleanup first (may not exist).
    let _ = client.exec(def, "DROP TABLE fc_db_live_test", &[]).await;

    client
        .exec(def, &format!("CREATE TABLE fc_db_live_test (id INT, name VARCHAR(64))"), &[])
        .await
        .expect("create table");

    let ins = client
        .exec(def, &format!("INSERT INTO fc_db_live_test (id, name) VALUES ({ph}, {ph})", ph = placeholder), &[
            json!(1),
            json!("firecanvas-live"),
        ])
        .await
        .expect("insert");
    assert_eq!(ins.rows_affected, 1, "one row inserted");

    let q = client
        .query(def, &format!("SELECT id, name FROM fc_db_live_test WHERE id = {ph}", ph = placeholder), &[json!(1)])
        .await
        .expect("select");
    assert_eq!(q.columns, vec!["id", "name"]);
    assert_eq!(q.rows, vec![json!([1, "firecanvas-live"])]);

    client.exec(def, "DROP TABLE fc_db_live_test", &[]).await.expect("drop table");
}

/// Postgres live test (TASKS 9.3). Skipped unless `FC_TEST_PG_URL` is set.
#[tokio::test]
#[ignore = "needs a live PostgreSQL server; set FC_TEST_PG_URL"]
async fn live_postgres() {
    let Some(url) = std::env::var("FC_TEST_PG_URL").ok() else {
        eprintln!("FC_TEST_PG_URL not set — skipping");
        return;
    };
    // Parse "postgres://user:pw@host:port/db" into a ConnectionDef + env ref.
    let (def, pw) = parse_pg_url(&url, "fc_test_pg_pw");
    std::env::set_var(&def.secret_ref, &pw);
    roundtrip(&client(), &def, "$1").await;
}

/// MySQL live test (TASKS 9.4). Skipped unless `FC_TEST_MYSQL_URL` is set.
#[tokio::test]
#[ignore = "needs a live MySQL/MariaDB server; set FC_TEST_MYSQL_URL"]
async fn live_mysql() {
    let Some(url) = std::env::var("FC_TEST_MYSQL_URL").ok() else {
        eprintln!("FC_TEST_MYSQL_URL not set — skipping");
        return;
    };
    let (def, pw) = parse_mysql_url(&url, "fc_test_mysql_pw");
    std::env::set_var(&def.secret_ref, &pw);
    roundtrip(&client(), &def, "?").await;
}

/// MSSQL live test (TASKS 9.5, tiberius). Skipped unless `FC_TEST_MSSQL` is
/// set to `host=… port=1433 user=… password=… db=master`.
#[tokio::test]
#[ignore = "needs a live SQL Server; set FC_TEST_MSSQL=\"host=… user=… password=… db=…\""]
async fn live_mssql() {
    let Some(cfg) = std::env::var("FC_TEST_MSSQL").ok() else {
        eprintln!("FC_TEST_MSSQL not set — skipping");
        return;
    };
    let kvs = parse_kv(&cfg);
    let def = ConnectionDef {
        name: "fc_live_mssql".into(),
        driver: DbDriver::Mssql,
        host: kv_get(&kvs, "host").unwrap_or("localhost").to_owned(),
        port: kv_get(&kvs, "port").and_then(|p| p.parse().ok()),
        database: kv_get(&kvs, "db").unwrap_or("master").to_owned(),
        user: kv_get(&kvs, "user").unwrap_or("sa").to_owned(),
        secret_ref: "env:FC_TEST_MSSQL_PW".into(),
    };
    if let Some(pw) = kv_get(&kvs, "password") {
        std::env::set_var("FC_TEST_MSSQL_PW", pw);
    }
    roundtrip(&client(), &def, "@P1").await;
}

/// H2 live test (TASKS 9.6) — same roundtrip through the PostgreSQL wire.
/// Skipped unless `FC_TEST_H2_URL` is set (a `postgres://` URL pointing at
/// an H2 server started in PostgreSQL mode, e.g.
/// `java -cp h2.jar org.h2.tools.Server -pg -pgPort 9092`).
#[tokio::test]
#[ignore = "needs a live H2 in PostgreSQL server mode; set FC_TEST_H2_URL"]
async fn live_h2() {
    let Some(url) = std::env::var("FC_TEST_H2_URL").ok() else {
        eprintln!("FC_TEST_H2_URL not set — skipping");
        return;
    };
    let (def, pw) = parse_pg_url(&url, "fc_test_h2_pw");
    std::env::set_var(&def.secret_ref, &pw);
    roundtrip(&client(), &def, "$1").await;
}

/// `postgres://user:pw@host:port/db` → `(ConnectionDef, password)`.
fn parse_pg_url(url: &str, secret_ref: &str) -> (ConnectionDef, String) {
    let rest = url.strip_prefix("postgres://").expect("postgres:// URL");
    let (auth, hostport_db) = rest.split_once('@').unwrap_or(("", rest));
    let (user, pw) = auth.split_once(':').unwrap_or((auth, ""));
    let (hostport, db) = hostport_db.rsplit_once('/').unwrap_or((hostport_db, ""));
    let (host, port) = hostport.rsplit_once(':').unwrap_or((hostport, "5432"));
    (
        ConnectionDef {
            name: "fc_live".into(),
            driver: if std::env::var("FC_TEST_H2_URL").is_ok() && secret_ref.contains("h2") {
                DbDriver::H2
            } else {
                DbDriver::Postgres
            },
            host: host.to_owned(),
            port: Some(port.parse().expect("port")),
            database: db.to_owned(),
            user: user.to_owned(),
            secret_ref: format!("env:{secret_ref}"),
        },
        pw.to_owned(),
    )
}

/// `mysql://user:pw@host:port/db` → `(ConnectionDef, password)`.
fn parse_mysql_url(url: &str, secret_ref: &str) -> (ConnectionDef, String) {
    let rest = url.strip_prefix("mysql://").expect("mysql:// URL");
    let (auth, hostport_db) = rest.split_once('@').unwrap_or(("", rest));
    let (user, pw) = auth.split_once(':').unwrap_or((auth, ""));
    let (hostport, db) = hostport_db.rsplit_once('/').unwrap_or((hostport_db, ""));
    let (host, port) = hostport.rsplit_once(':').unwrap_or((hostport, "3306"));
    (
        ConnectionDef {
            name: "fc_live".into(),
            driver: DbDriver::Mysql,
            host: host.to_owned(),
            port: Some(port.parse().expect("port")),
            database: db.to_owned(),
            user: user.to_owned(),
            secret_ref: format!("env:{secret_ref}"),
        },
        pw.to_owned(),
    )
}
