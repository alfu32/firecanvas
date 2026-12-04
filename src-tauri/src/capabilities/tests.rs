use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;

use firecanvas_core::{ConnectionDef, DbDriver};
use serde_json::{json, Value};

use super::*;
use crate::script::env::test_env::TestEnv;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fc-cap-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// Grant whatever was asked for last.
fn allow_pending(env: &TestEnv) -> String {
    let mut permissions = env.state.permissions.lock().unwrap();
    let request = permissions.list().pending.last().cloned().expect("a pending request");
    permissions.grant(request.grant, None).unwrap();
    request.label
}

#[cfg(unix)] // uses symbolic links
#[test]
fn files_need_a_grant_and_cannot_leave_the_folder() {
    let env = TestEnv::new();
    let dir = scratch("fs");
    let inside = dir.join("granted");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::write(dir.join("secret.txt"), "s").unwrap();
    std::fs::write(inside.join("a.txt"), "hello").unwrap();
    std::os::unix::fs::symlink(dir.join("secret.txt"), inside.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(dir.join("new.txt"), inside.join("dangling.txt")).unwrap();
    let call = |method: &str, params: Value| execute(&env, "fs", method, &params);
    let file = |p: PathBuf| json!({ "path": p.display().to_string() });

    let refused = call("readFile", file(inside.join("a.txt"))).unwrap_err();
    assert!(refused.starts_with("permission required"), "{refused}");
    assert_eq!(env.events().len(), 1);
    call("readFile", file(inside.join("a.txt"))).unwrap_err();
    assert_eq!(env.events().len(), 1, "asked once");
    assert!(allow_pending(&env).ends_with("granted"));

    assert_eq!(call("readFile", file(inside.join("a.txt"))).unwrap(), json!("hello"));
    assert_eq!(call("list", file(inside.clone())).unwrap(), json!(["a.txt", "dangling.txt", "link.txt"]));
    assert!(call("readFile", file(inside.join("link.txt"))).is_err(), "symlink out");
    assert!(call("readFile", file(inside.join("../secret.txt"))).is_err(), "dot-dot out");
    assert_eq!(call("exists", file(inside.join("nope"))).unwrap(), json!(false));

    // reading does not grant writing
    let write = |p: PathBuf| json!({ "path": p.display().to_string(), "content": "x" });
    assert!(call("writeFile", write(inside.join("b.txt"))).is_err());
    allow_pending(&env);
    call("writeFile", write(inside.join("b.txt"))).unwrap();
    assert!(call("writeFile", write(inside.join("dangling.txt"))).is_err());
    assert!(!dir.join("new.txt").exists());
    assert!(call("readFile", json!({ "path": "a.txt" })).unwrap_err().contains("save the document"));
    std::fs::remove_dir_all(dir).ok();
}

/// A one-thread HTTP server answering `/go` with a redirect to `target`.
fn serve(redirect_to: Option<String>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(4) {
            let mut stream = stream.unwrap();
            let mut buffer = [0u8; 2048];
            let n = stream.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let reply = match (&redirect_to, request.contains(" /go ")) {
                (Some(to), true) => format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
                _ => "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 7\r\nConnection: close\r\n\r\n{\"v\":1}".to_string(),
            };
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    port
}

#[test]
fn http_asks_per_host_including_redirect_targets() {
    let env = TestEnv::new();
    let other = serve(None);
    let port = serve(Some(format!("http://127.0.0.1:{other}/data")));
    let fetch = |url: String| execute(&env, "http", "fetch", &json!({ "url": url }));

    assert!(fetch(format!("http://127.0.0.1:{port}/x")).is_err());
    allow_pending(&env);
    let ok = fetch(format!("http://127.0.0.1:{port}/x")).unwrap();
    assert_eq!((ok["status"].as_u64(), ok["body"].as_str()), (Some(200), Some("{\"v\":1}")));

    let blocked = fetch(format!("http://127.0.0.1:{port}/go")).unwrap_err();
    assert!(blocked.contains(&other.to_string()), "{blocked}");
    assert!(fetch("file:///etc/passwd".into()).unwrap_err().contains("only http"));
}

#[test]
fn database_calls_need_a_grant_for_the_exact_definition() {
    let env = TestEnv::new();
    let dir = scratch("db");
    let path = dir.join("t.sqlite");
    std::fs::write(&path, "").unwrap();
    let def = ConnectionDef::new("sales", DbDriver::Sqlite, "", path.display().to_string(), "");
    env.state.doc.lock().unwrap().connections.push(def);
    let call = |method: &str, sql: &str| {
        execute(&env, "db", method, &json!({ "connection": "sales", "sql": sql, "params": [] }))
    };

    assert!(call("query", "select 1").unwrap_err().starts_with("permission required"));
    assert!(allow_pending(&env).contains("SQLite file"));
    call("exec", "create table t (region text, amount integer)").unwrap();
    assert_eq!(call("exec", "insert into t values ('EU', 5)").unwrap()["affected"], json!(1));
    let rows = call("query", "select * from t").unwrap();
    assert_eq!(rows["rows"], json!([{ "region": "EU", "amount": 5 }]));

    env.state.doc.lock().unwrap().connections[0].database = dir.join("other.sqlite").display().to_string();
    assert!(call("query", "select 1").unwrap_err().starts_with("permission required"), "changed definition");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn document_databases_need_no_grant_and_follow_the_document() {
    use crate::{history, ops};
    let env = TestEnv::new();
    let dir = scratch("embedded");
    let state = &env.state;
    ops::create_database(state, "stock").unwrap();
    assert!(ops::create_database(state, "stock").is_err());
    let taken = ConnectionDef::new("stock", DbDriver::Sqlite, "", "x.sqlite", "");
    assert!(ops::save_connection(state, taken, None).is_err(), "one name, one database");

    let call = |sql: &str| execute(&env, "db", "query", &json!({ "connection": "stock", "sql": sql }));
    let count = || call("select count(*) as n from t").unwrap()["rows"][0]["n"].clone();
    state.history.lock().unwrap().clear();
    call("create table t (x)").unwrap();
    assert!(state.history.lock().unwrap().unsaved() && !state.history.lock().unwrap().can_undo());
    call("insert into t values (1)").unwrap();
    assert!(env.events().iter().all(|(name, _)| name != "permissions-changed"), "nothing asked");
    assert!(env.state.permissions.lock().unwrap().list().pending.is_empty());
    let outside = dir.join("o.sqlite").display().to_string();
    assert!(call(&format!("attach database '{outside}' as o")).is_err());
    assert!(!dir.join("o.sqlite").exists());

    // saved with the document, under any name, and back on opening
    let path = dir.join("a.fcx");
    ops::save_document(state, Some(&path)).unwrap();
    call("select * from t").unwrap();
    assert!(!state.history.lock().unwrap().unsaved(), "reading changes nothing");
    call("insert into t values (2)").unwrap();
    ops::open_document(state, &path).unwrap();
    assert_eq!(count(), json!(1), "what was not saved is gone");
    let copy = dir.join("b.fcx");
    ops::save_document(state, Some(&copy)).unwrap();
    ops::new_document(state);
    assert!(call("select 1").unwrap_err().contains("no database or connection"));
    ops::open_document(state, &copy).unwrap();
    assert_eq!(count(), json!(1));

    // undo does not take data back; deleting can be undone, data included
    let step = |change: &dyn Fn()| {
        let before = state.doc.lock().unwrap().clone();
        change();
        let doc = state.doc.lock().unwrap();
        state.history.lock().unwrap().record(before, &doc);
    };
    step(&|| {
        ops::create_entity(state, "rect", 0.0, 0.0, 1.0, 1.0, None, None).unwrap();
    });
    call("insert into t values (3)").unwrap();
    history::step(state, false).unwrap();
    assert_eq!(count(), json!(2));
    step(&|| ops::delete_database(state, "stock").unwrap());
    assert!(call("select 1").is_err());
    history::step(state, false).unwrap();
    assert_eq!(count(), json!(2));
    history::step(state, true).unwrap();
    assert!(call("select 1").is_err());
    history::step(state, false).unwrap();
    assert_eq!(count(), json!(2));

    let snapshot = crate::commands::snapshot(state);
    assert!(snapshot.document.databases[0].image.is_empty() && snapshot.databases[0].bytes > 0);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn grants_persist_per_document_path() {
    let dir = scratch("store");
    let doc = dir.join("a.fcx");
    std::fs::write(&doc, "").unwrap();
    let mut p = permissions::Permissions::default();
    p.store = Some(dir.join("conf/permissions.json"));
    let grant = Grant::Net { host: "example.org:443".into() };
    p.grant(grant.clone(), Some(&doc)).unwrap();
    p.open(None);
    assert!(!p.allows(&grant));
    p.open(Some(&doc));
    assert!(p.allows(&grant));
    p.revoke(&grant, Some(&doc)).unwrap();
    p.open(Some(&doc));
    assert!(!p.allows(&grant));
    std::fs::remove_dir_all(dir).ok();
}

/// TLS needs the network: `cargo test -p firecanvas -- --ignored https`.
#[test]
#[ignore = "network"]
fn https_works_with_the_linked_crypto_libraries() {
    let env = TestEnv::new();
    env.state.permissions.lock().unwrap().grant(Grant::Net { host: "github.com:443".into() }, None).unwrap();
    let reply = execute(&env, "http", "fetch", &json!({ "url": "https://github.com/robots.txt" })).unwrap();
    assert_eq!(reply["status"], json!(200));
}
