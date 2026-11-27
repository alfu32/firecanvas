//! SQLite end-to-end tests (TASKS 9.2): temp db file, DDL + DML through the
//! unified `Db` trait / `DbClient` facade, param binding, result mapping.
//!
//! These run in `cargo test -p firecanvas-db` with no external services —
//! SQLite is the only embedded engine in the matrix, so it carries the
//! integration weight for the whole crate.

use firecanvas_db::{ConnectionDef, Db, DbClient, DbDriver, EnvSecretResolver, ExecResult, QueryResult};
use serde_json::{json, Value};
use std::sync::Arc;

/// A ConnectionDef pointing at a fresh temp file (dropped on test exit).
fn temp_sqlite_def(name: &str, path: &std::path::Path) -> ConnectionDef {
    ConnectionDef {
        name: name.to_owned(),
        driver: DbDriver::Sqlite,
        host: String::new(),
        port: None,
        database: path.to_string_lossy().into_owned(),
        user: String::new(),
        secret_ref: String::new(),
    }
}

#[tokio::test]
async fn sqlite_create_insert_query_exec_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let def = temp_sqlite_def("local", &dir.path().join("test.sqlite"));
    let driver = firecanvas_db::drivers::sqlite::SqliteDriver;

    // DDL through exec (rows_affected 0 is fine for DDL).
    let created: ExecResult = driver
        .exec(&def, "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT, score REAL, active INTEGER)", &[], &EnvSecretResolver)
        .await
        .unwrap();
    assert_eq!(created.rows_affected, 0);

    // INSERT with params through exec → rows_affected.
    let ins = driver
        .exec(&def, "INSERT INTO t (name, score, active) VALUES (?, ?, ?)", &[
            json!("ada"),
            json!(9.5),
            json!(true),
        ], &EnvSecretResolver)
        .await
        .unwrap();
    assert_eq!(ins.rows_affected, 1);

    // SELECT with a bound param → columnar JSON.
    let q: QueryResult = driver
        .query(&def, "SELECT id, name, score, active FROM t WHERE score > ?", &[json!(1.0)], &EnvSecretResolver)
        .await
        .unwrap();
    assert_eq!(q.columns, vec!["id", "name", "score", "active"]);
    assert_eq!(q.row_count(), 1);
    // SQLite has no bool storage class: `true` binds as 1 (INTEGER) and
    // reads back as a number — script authors normalize (`active != 0`).
    assert_eq!(q.rows[0], json!([1, "ada", 9.5, 1]));

    // NULL and text round-trip.
    driver.exec(&def, "INSERT INTO t (name) VALUES (?)", &[Value::Null], &EnvSecretResolver).await.unwrap();
    let q = driver.query(&def, "SELECT name FROM t WHERE name IS NULL", &[], &EnvSecretResolver).await.unwrap();
    assert_eq!(q.rows, vec![json!([null])]);
}

#[tokio::test]
async fn sqlite_via_dbclient_facade_and_rows_as_objects() {
    let dir = tempfile::tempdir().unwrap();
    let def = temp_sqlite_def("local", &dir.path().join("test.sqlite"));

    let client = DbClient::new(Arc::new(EnvSecretResolver));
    client.exec(&def, "CREATE TABLE person (id INTEGER PRIMARY KEY, name TEXT)", &[]).await.unwrap();
    client.exec(&def, "INSERT INTO person (name) VALUES (?), (?)", &[json!("grace"), json!("linus")]).await.unwrap();

    let q = client.query(&def, "SELECT id, name FROM person ORDER BY id", &[]).await.unwrap();
    assert_eq!(q.columns, vec!["id", "name"]);
    assert_eq!(
        q.rows_as_objects(),
        vec![json!({"id": 1, "name": "grace"}), json!({"id": 2, "name": "linus"})]
    );
}

#[tokio::test]
async fn sqlite_errors_surface_as_query_errors() {
    let dir = tempfile::tempdir().unwrap();
    let def = temp_sqlite_def("local", &dir.path().join("test.sqlite"));
    let client = DbClient::new(Arc::new(EnvSecretResolver));

    // Table doesn't exist yet.
    let err = client.query(&def, "SELECT * FROM nope", &[]).await.unwrap_err();
    assert!(matches!(err, firecanvas_db::DbError::Query { .. }));

    // Syntax error.
    let err = client.query(&def, "SELEC 1", &[]).await.unwrap_err();
    assert!(matches!(err, firecanvas_db::DbError::Query { .. }));
}

#[tokio::test]
async fn sqlite_param_type_matrix() {
    let dir = tempfile::tempdir().unwrap();
    let def = temp_sqlite_def("local", &dir.path().join("test.sqlite"));
    let driver = firecanvas_db::drivers::sqlite::SqliteDriver;

    driver.exec(&def, "CREATE TABLE v (n INTEGER, r REAL, t TEXT, b BLOB)", &[], &EnvSecretResolver).await.unwrap();
    // Integer, float, string, bool (→ 1), and a JSON structure (→ text).
    driver
        .exec(&def, "INSERT INTO v VALUES (?, ?, ?, ?)", &[
            json!(42),
            json!(-2.5),
            json!("héllo"),
            json!({"k": [1, 2]}),
        ], &EnvSecretResolver)
        .await
        .unwrap();

    let q = driver.query(&def, "SELECT n, r, t, b FROM v", &[], &EnvSecretResolver).await.unwrap();
    assert_eq!(q.rows, vec![json!([42, -2.5, "héllo", r#"{"k":[1,2]}"#])]);
}
