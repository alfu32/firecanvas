//! Result types: columnar JSON, the currency between `firecanvas-db` and the
//! script bridge (DESIGN.md §7).

use serde_json::Value;

/// The result of a `db.query(...)` call.
///
/// Columnar JSON per DESIGN.md §7: `columns` holds the column names (in
/// result order) and `rows` holds one **JSON array per row**, positionally
/// aligned with `columns`. Use [`QueryResult::rows_as_objects`] when objects
/// keyed by column name are more convenient for script authors.
///
/// Cell mapping: `NULL` → `null`, integers/floats → JSON numbers, booleans →
/// JSON booleans, everything else (text, dates, timestamps, JSON columns,
/// binary…) → JSON strings. Drivers document the exact mapping.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct QueryResult {
    pub columns: Vec<String>,
    /// One JSON array per row, aligned with `columns`.
    pub rows: Vec<Value>,
}

impl QueryResult {
    /// Number of returned rows.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Rows as JSON objects keyed by column name (first occurrence wins for
    /// duplicate column names).
    pub fn rows_as_objects(&self) -> Vec<Value> {
        self.rows
            .iter()
            .map(|row| {
                let mut obj = serde_json::Map::new();
                if let Value::Array(cells) = row {
                    for (col, cell) in self.columns.iter().zip(cells) {
                        obj.entry(col.clone()).or_insert_with(|| cell.clone());
                    }
                }
                Value::Object(obj)
            })
            .collect()
    }
}

/// The result of a `db.exec(...)` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExecResult {
    /// Rows affected, as reported by the driver (summed across statements
    /// where the protocol reports per-statement counts).
    pub rows_affected: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rows_as_objects_zips_columns_with_cells() {
        let r = QueryResult {
            columns: vec!["id".into(), "name".into()],
            rows: vec![json!([1, "ada"]), json!([2, "grace"])],
        };
        assert_eq!(r.row_count(), 2);
        assert_eq!(
            r.rows_as_objects(),
            vec![json!({"id": 1, "name": "ada"}), json!({"id": 2, "name": "grace"})]
        );
    }
}
