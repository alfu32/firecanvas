use serde_json::{json, Value};

use super::*;

fn run(bytes: &[u8], options: Value) -> Value {
    parse(bytes, &Options::from(Some(&options)).unwrap(), "").unwrap()
}

fn text(source: &str, options: Value) -> Value {
    run(source.as_bytes(), options)
}

#[test]
fn spreadsheets_give_typed_rows_in_column_order() {
    // written by LibreOffice: a blank row and column before the table
    for (format, bytes) in [
        ("xlsx", &include_bytes!("fixtures/orders.xlsx")[..]),
        ("ods", &include_bytes!("fixtures/orders.ods")[..]),
        ("xls", &include_bytes!("fixtures/orders.xls")[..]),
    ] {
        let table = run(bytes, json!({}));
        assert_eq!(table["format"], format);
        assert_eq!(table["sheets"], json!(["Orders", "Notes"]), "{format}");
        assert_eq!(table["columns"], json!(["id", "item", "price", "day", "paid"]), "{format}");
        // LibreOffice keeps booleans as numbers with a TRUE / FALSE format
        assert_eq!(
            table["rows"],
            json!([
                { "id": 1, "item": "Desk", "price": 129.5, "day": "2026-03-05", "paid": 1 },
                { "id": 2, "item": "Chair", "price": null, "day": "2026-04-17", "paid": 0 },
            ]),
            "{format}"
        );
        for sheet in [json!("notes"), json!(2)] {
            assert_eq!(run(bytes, json!({ "sheet": sheet }))["rows"], json!([{ "note": "second sheet" }]));
        }
        let error = parse(bytes, &Options::from(Some(&json!({ "sheet": "Nope" }))).unwrap(), "").unwrap_err();
        assert!(error.contains("Orders, Notes"), "{error}");
    }
}

#[test]
fn csv_guesses_the_delimiter_and_keeps_codes_as_text() {
    let table = text("\u{feff}code;name;qty;name\n007;\"Nut; small\";12;x\n;Bolt;-1.5\n\n", json!({}));
    assert_eq!(table["columns"], json!(["code", "name", "qty", "name 2"]));
    assert_eq!(
        table["rows"],
        json!([
            { "code": "007", "name": "Nut; small", "qty": 12, "name 2": "x" },
            { "code": null, "name": "Bolt", "qty": -1.5, "name 2": null },
        ])
    );
    assert_eq!(text("a\tb\n1\t2", json!({}))["rows"], json!([{ "a": 1, "b": 2 }]));
    assert_eq!(
        text("1|2", json!({ "header": false, "delimiter": "|" }))["rows"],
        json!([{ "column 1": 1, "column 2": 2 }])
    );
    assert_eq!(text("a\n1234567890123456789", json!({}))["rows"][0]["a"], "1234567890123456789");
    // a spreadsheet export in Latin-1
    assert_eq!(run(b"city\nZ\xfcrich", json!({}))["rows"][0]["city"], "Zürich");
}

#[test]
fn rows_beyond_the_limit_are_reported() {
    let source: String = std::iter::once("n".to_string()).chain((0..=MAX_ROWS).map(|n| n.to_string())).collect::<Vec<_>>().join("\n");
    for header in [true, false] {
        let table = text(&source, json!({ "header": header }));
        assert_eq!(table["rows"].as_array().unwrap().len(), MAX_ROWS);
        assert_eq!(table["truncated"], true);
    }
}

#[test]
fn html_tables_with_spans_and_nesting() {
    let source = r#"<html><body>
      <table id="prices"><tr><th colspan="2">product</th><th>price</th></tr>
        <tr><td rowspan="2">A</td><td>small<table><tr><td>inner</td></tr></table></td><td>1</td></tr>
        <tr><td> big
            one </td><td>2</td></tr></table>
      <table><caption>Totals</caption><tr><th>total</th></tr><tr><td>3</td></tr></table>
    </body></html>"#;
    let table = text(source, json!({}));
    assert_eq!(table["format"], "html");
    // the table inside a cell is listed too
    assert_eq!(table["sheets"], json!(["prices", "table 2", "Totals"]));
    assert_eq!(table["columns"], json!(["product", "column 2", "price"]));
    assert_eq!(
        table["rows"],
        json!([
            { "product": "A", "column 2": "small inner", "price": 1 },
            { "product": null, "column 2": "big one", "price": 2 },
        ])
    );
    assert_eq!(text(source, json!({ "sheet": "totals" }))["rows"], json!([{ "total": 3 }]));
}

#[test]
fn content_may_be_text_base64_or_bytes() {
    let xlsx = include_bytes!("fixtures/orders.xlsx");
    let encoded = base64::engine::general_purpose::STANDARD.encode(xlsx);
    for data in [
        json!(encoded),
        json!({ "base64": encoded }),
        json!(format!("data:application/vnd.ms-excel;base64,{encoded}")),
        json!(xlsx.to_vec()),
    ] {
        assert_eq!(content(&data).unwrap(), xlsx);
    }
    assert_eq!(content(&json!("a,b")).unwrap(), b"a,b");
    assert!(content(&json!(12)).is_err());
    assert!(parse(b"PK\x03\x04broken", &Options::from(None).unwrap(), "").is_err());
}
