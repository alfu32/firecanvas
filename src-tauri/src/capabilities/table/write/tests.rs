use serde_json::{json, Value};

use super::*;
use crate::capabilities::execute as call;
use crate::script::env::test_env::TestEnv;

/// A folder of its own below the system's temporary one.
fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("fc-upsert-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// `apply` on text: the outcome and the new text (the old when unchanged).
fn run(text: &str, key: &str, input: Value) -> Result<(usize, usize, usize, String), String> {
    let records = records(&input)?;
    let delimiter = delimiter_for(text.as_bytes(), &Options::from(None).unwrap(), "csv")?;
    let key = json!(key);
    let out = apply(text.as_bytes(), delimiter, true, Some(&key), &records)?;
    let new = out.content.map_or_else(|| text.to_string(), |c| String::from_utf8(c).unwrap());
    Ok((out.inserted, out.updated, out.unchanged, new))
}

const FILE: &str = "item,qty,price,code\n\"Desk\",2,129.50,007\nChair,8,40,008\n";

#[test]
fn a_known_key_updates_only_the_supplied_columns_and_others_are_inserted() {
    let (inserted, updated, unchanged, out) =
        run(FILE, "item", json!([{ "item": "Chair", "qty": 9 }, { "item": "Lamp", "price": 22.5 }])).unwrap();
    assert_eq!((inserted, updated, unchanged), (1, 1, 0));
    // the untouched row keeps its quotes and its spelling
    assert_eq!(out, "item,qty,price,code\n\"Desk\",2,129.50,007\nChair,9,40,008\nLamp,,22.5,\n");
    // again: nothing to do
    let (inserted, updated, unchanged, again) =
        run(&out, "item", json!([{ "item": "Chair", "qty": 9 }, { "item": "Lamp", "price": 22.5 }])).unwrap();
    assert_eq!((inserted, updated, unchanged), (0, 0, 2));
    assert_eq!(again, out);
    // a number spelled otherwise is no change; null empties a cell
    assert_eq!(run(FILE, "item", json!({ "item": "Desk", "price": 129.5 })).unwrap().2, 1);
    let out = run(FILE, "item", json!({ "item": "Desk", "qty": null })).unwrap().3;
    assert!(out.contains("Desk,,129.50,007\n"), "{out}");
}

#[test]
fn keys_may_be_several_columns_and_numbers() {
    let text = "shop,id,n\nA,1,x\nB,1,y\n";
    let out = run(text, "shop, id", json!({ "shop": "B", "id": 1.0, "n": "z" })).unwrap();
    assert_eq!((out.0, out.1), (0, 1));
    assert_eq!(out.3, "shop,id,n\nA,1,x\nB,1,z\n");
    // a code is text, not the number it looks like
    assert_eq!(run(FILE, "code", json!({ "code": 7, "qty": 1 })).unwrap().0, 1);
    assert_eq!(run(FILE, "code", json!({ "code": "007", "qty": 1 })).unwrap().1, 1);
}

#[test]
fn without_a_key_records_are_appended_and_the_shape_of_the_file_stays() {
    let out = run("\u{feff}a;b\r\n\r\n1;2", "", json!({ "b": "x;y", "a": "two\nlines" })).unwrap();
    assert_eq!(out.0, 1);
    assert_eq!(out.3, "\u{feff}a;b\r\n\r\n1;2\r\n\"two\nlines\";\"x;y\"");
    assert_eq!(run("a,b\n", "", json!([{ "a": 1 }, { "a": 1 }])).unwrap().3, "a,b\n1,\n1,\n");
}

#[test]
fn mistakes_write_nothing() {
    let double = "item,qty\nDesk,1\nDesk,2\nLamp,3\n";
    let error = run(double, "item", json!({ "item": "Lamp", "qty": 4 })).unwrap_err();
    assert!(error.contains("same key") && error.contains("Desk"), "{error}");
    for (key, input, expected) in [
        ("item", json!({ "item": "Desk", "colour": "red" }), "no column 'colour'"),
        ("item", json!([{ "item": "Desk", "qty": 5 }, { "qty": 4 }]), "lacks a value for the key"),
        ("nope", json!({ "item": "Desk" }), "no column 'nope'"),
        ("", json!(["a"]), "a record is an object"),
        ("", json!({}), "has no values"),
    ] {
        let error = run(FILE, key, input).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    assert!(run("", "", json!({ "a": 1 })).unwrap_err().contains("header"));
    // an unclosed quote would swallow what is added
    assert!(run("a,b\n1,\"open\n", "", json!({ "a": 2 })).unwrap_err().contains("safely"));
}

#[test]
fn the_file_needs_both_grants_and_is_replaced_whole() {
    let env = TestEnv::new();
    let dir = scratch("grants");
    let file = dir.join("stock.csv");
    std::fs::write(&file, "item,qty\nDesk,2\n").unwrap();
    let params = json!({ "path": file.display().to_string(), "records": { "item": "Desk", "qty": 3 }, "options": { "key": "item" } });
    let allow = || {
        let mut permissions = env.state.permissions.lock().unwrap();
        let request = permissions.list().pending.last().cloned().unwrap();
        permissions.grant(request.grant, None).unwrap();
        request.label
    };
    let upsert = || call(&env, "table", "upsert", &params);
    assert!(upsert().unwrap_err().starts_with("permission required"));
    assert!(allow().starts_with("read files in"));
    assert!(upsert().unwrap_err().starts_with("permission required"));
    assert!(allow().starts_with("write files in"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "item,qty\nDesk,2\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    }
    assert_eq!(upsert().unwrap(), json!({ "inserted": 0, "updated": 1, "unchanged": 0, "written": true }));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "item,qty\nDesk,3\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640);
    }
    assert_eq!(upsert().unwrap()["written"], json!(false));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file is left");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn spreadsheets_html_and_other_encodings_are_refused_untouched() {
    let env = TestEnv::new();
    let dir = scratch("refused");
    let files: [(&str, &[u8]); 6] = [
        ("a.xlsx", include_bytes!("../fixtures/orders.xlsx")),
        ("a.ods", include_bytes!("../fixtures/orders.ods")),
        ("a.xls", include_bytes!("../fixtures/orders.xls")),
        ("a.csv", include_bytes!("../fixtures/orders.xlsx")),
        ("b.html", b"<table><tr><th>item</th></tr></table>"),
        ("latin.csv", b"item\ncaf\xe9\n"),
    ];
    for (name, bytes) in files {
        let file = dir.join(name);
        std::fs::write(&file, bytes).unwrap();
        let params = json!({ "path": file.display().to_string(), "records": { "item": "Desk" } });
        let mut error = call(&env, "table", "upsert", &params).unwrap_err();
        while error.starts_with("permission required") {
            let mut permissions = env.state.permissions.lock().unwrap();
            let request = permissions.list().pending.last().cloned().unwrap();
            permissions.grant(request.grant, None).unwrap();
            drop(permissions);
            error = call(&env, "table", "upsert", &params).unwrap_err();
        }
        assert!(error.contains("read only") || error.contains("UTF-8"), "{name}: {error}");
        assert_eq!(std::fs::read(&file).unwrap(), bytes, "{name}");
    }
    std::fs::remove_dir_all(dir).ok();
}
