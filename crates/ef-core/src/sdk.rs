//! A query written as code: for the Firebase JavaScript SDK (the modular API a web app uses), or
//! for the Node.js Admin SDK (`firebase-admin`, which a server uses and which can also return
//! chosen fields and skip rows). Text to copy: this app never runs it.

use ef_query::{AggregateKind, FieldPath, Filter, Op, Projection, Query, UnaryOp};
use ef_value::Value;
use std::collections::BTreeSet;

/// The largest whole number JavaScript holds exactly: 2^53 - 1.
const SAFE: i64 = 9_007_199_254_740_991;

/// The code and what a reader should know about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    /// The JavaScript.
    pub code: String,
    /// Where the code cannot say exactly what the query says.
    pub notes: Vec<String>,
}

/// What is collected while the code is written.
#[derive(Default)]
struct Writer {
    imports: BTreeSet<&'static str>,
    notes: BTreeSet<String>,
    /// Whether the code is for the Admin SDK, whose calls hang off classes, not imports.
    admin: bool,
}

/// A JavaScript string literal, which is also a JSON one.
pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn number(double: f64) -> String {
    if double.is_nan() {
        "NaN".to_owned()
    } else if double.is_infinite() {
        (if double > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        })
        .to_owned()
    } else {
        format!("{double:?}")
    }
}

impl Writer {
    fn field(&mut self, path: &FieldPath) -> String {
        let parts = path.segments();
        if parts == ["__name__"] {
            if self.admin {
                let _new = self.imports.insert("FieldPath");
                return "FieldPath.documentId()".to_owned();
            }
            let _new = self.imports.insert("documentId");
            return "documentId()".to_owned();
        }
        let simple = |part: &String| {
            let mut chars = part.chars();
            chars
                .next()
                .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
                && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
        };
        if parts.iter().all(simple) {
            return quoted(&parts.join("."));
        }
        let _new = self.imports.insert("FieldPath");
        let parts: Vec<String> = parts.iter().map(|part| quoted(part)).collect();
        format!("new FieldPath({})", parts.join(", "))
    }

    /// A value that is not a list. `Err` names a kind the SDK code cannot carry.
    fn scalar(&mut self, value: &Value) -> Result<String, String> {
        Ok(match value {
            Value::Null => "null".to_owned(),
            Value::Boolean(flag) => flag.to_string(),
            Value::Integer(integer) => {
                if integer.checked_abs().is_none_or(|n| n > SAFE) {
                    let _new = self.notes.insert(format!(
                        "{integer} exceeds JavaScript's safe integer range: the SDK would round it. \
                         Emberfield keeps it exact."
                    ));
                }
                integer.to_string()
            }
            Value::Double(double) => number(*double),
            Value::String(text) => quoted(text),
            Value::Timestamp(stamp) => {
                let _new = self.imports.insert("Timestamp");
                let _new = self.notes.insert(
                    "A JavaScript Date holds milliseconds: a timestamp with finer precision is cut."
                        .to_owned(),
                );
                format!(
                    "Timestamp.fromDate(new Date({}))",
                    quoted(&stamp.to_string())
                )
            }
            Value::Reference(path) if self.admin => format!("db.doc({})", quoted(path)),
            Value::Reference(path) => {
                let _new = self.imports.insert("doc");
                format!("doc(db, {})", quoted(path))
            }
            Value::GeoPoint(point) => {
                let _new = self.imports.insert("GeoPoint");
                format!(
                    "new GeoPoint({}, {})",
                    number(point.latitude),
                    number(point.longitude)
                )
            }
            Value::Bytes(bytes) if self.admin => {
                let list: Vec<String> = bytes.iter().map(u8::to_string).collect();
                format!("Buffer.from([{}])", list.join(", "))
            }
            Value::Bytes(bytes) => {
                let _new = self.imports.insert("Bytes");
                let list: Vec<String> = bytes.iter().map(u8::to_string).collect();
                format!(
                    "Bytes.fromUint8Array(new Uint8Array([{}]))",
                    list.join(", ")
                )
            }
            Value::Array(_) | Value::Map(_) | Value::Vector(_) | Value::Opaque(_) => {
                return Err(format!("a {} as a compared value", value.kind().name()));
            }
        })
    }

    fn operand(&mut self, value: &Value) -> Result<String, String> {
        match value {
            Value::Array(items) => {
                let parts: Result<Vec<String>, String> =
                    items.iter().map(|item| self.scalar(item)).collect();
                Ok(format!("[{}]", parts?.join(", ")))
            }
            other => self.scalar(other),
        }
    }

    /// The name a filter call is written with: an import of the web SDK, or a static method
    /// of the Admin SDK's `Filter`.
    fn call(&mut self, name: &'static str) -> String {
        if self.admin {
            let _new = self.imports.insert("Filter");
            format!("Filter.{name}")
        } else {
            let _new = self.imports.insert(name);
            name.to_owned()
        }
    }

    fn leaf(&mut self, filter: &Filter) -> Result<String, String> {
        let call = self.call("where");
        match filter {
            Filter::Unary { path, op } => {
                let (op, value) = match op {
                    UnaryOp::IsNull => ("==", "null"),
                    UnaryOp::IsNotNull => ("!=", "null"),
                    UnaryOp::IsNan => ("==", "NaN"),
                    UnaryOp::IsNotNan => ("!=", "NaN"),
                };
                Ok(format!("{call}({}, \"{op}\", {value})", self.field(path)))
            }
            Filter::Field { path, op, value } => {
                let op = match op {
                    Op::Lt => "<",
                    Op::Le => "<=",
                    Op::Gt => ">",
                    Op::Ge => ">=",
                    Op::Eq => "==",
                    Op::Ne => "!=",
                    Op::ArrayContains => "array-contains",
                    Op::ArrayContainsAny => "array-contains-any",
                    Op::In => "in",
                    Op::NotIn => "not-in",
                };
                let value = self.operand(value)?;
                Ok(format!("{call}({}, \"{op}\", {value})", self.field(path)))
            }
            Filter::And(_) | Filter::Or(_) => {
                Err("a filter group where a condition belongs".to_owned())
            }
        }
    }

    /// The filter as one expression. No recursion: groups are opened and closed from a stack.
    fn filter(&mut self, root: &Filter) -> Result<String, String> {
        enum Step<'a> {
            Node(&'a Filter),
            Text(&'static str),
        }
        let mut out = String::new();
        let mut stack = vec![Step::Node(root)];
        while let Some(step) = stack.pop() {
            match step {
                Step::Text(text) => out.push_str(text),
                Step::Node(group @ (Filter::And(parts) | Filter::Or(parts))) => {
                    let name = if matches!(group, Filter::And(_)) {
                        "and"
                    } else {
                        "or"
                    };
                    out.push_str(&self.call(name));
                    out.push('(');
                    stack.push(Step::Text(")"));
                    for (index, part) in parts.iter().enumerate().rev() {
                        stack.push(Step::Node(part));
                        if index != 0 {
                            stack.push(Step::Text(", "));
                        }
                    }
                }
                Step::Node(leaf) => out.push_str(&self.leaf(leaf)?),
            }
        }
        Ok(out)
    }
}

fn aggregates(writer: &mut Writer, list: &[ef_query::Aggregate]) -> String {
    let mut parts = Vec::new();
    for aggregate in list {
        let call = match &aggregate.kind {
            AggregateKind::Count => {
                let _new = writer.imports.insert("count");
                "count()".to_owned()
            }
            AggregateKind::Sum(path) => {
                let _new = writer.imports.insert("sum");
                format!("sum({})", writer.field(path))
            }
            AggregateKind::Avg(path) => {
                let _new = writer.imports.insert("average");
                format!("average({})", writer.field(path))
            }
        };
        parts.push(format!("  {}: {call},", quoted(&aggregate.alias)));
    }
    let _new = writer.imports.insert("getAggregateFromServer");
    format!(
        "const snapshot = await getAggregateFromServer(q, {{\n{}\n}});\nconsole.log(snapshot.data());",
        parts.join("\n")
    )
}

/// The query as code for the Firebase JavaScript SDK.
///
/// # Errors
/// The query uses something that SDK has no call for; the message names it.
pub fn javascript(query: &Query) -> Result<Export, String> {
    let mut writer = Writer::default();
    if query.offset.is_some() {
        return Err("OFFSET: the web SDK pages with cursors and has no offset".to_owned());
    }
    let source = &query.source;
    let scope = if source.all_descendants {
        if source.parent.is_some() {
            return Err("a collection group below one document".to_owned());
        }
        let _new = writer.imports.insert("collectionGroup");
        format!("collectionGroup(db, {})", quoted(&source.collection_id))
    } else {
        let _new = writer.imports.insert("collection");
        let path = source.parent.as_ref().map_or_else(
            || source.collection_id.clone(),
            |parent| format!("{parent}/{}", source.collection_id),
        );
        format!("collection(db, {})", quoted(&path))
    };
    let mut lines = vec![format!("  {scope},")];
    if let Some(filter) = &query.filter {
        lines.push(format!("  {},", writer.filter(filter)?));
    }
    for order in &query.order_by {
        let _new = writer.imports.insert("orderBy");
        let direction = if order.descending { ", \"desc\"" } else { "" };
        lines.push(format!(
            "  orderBy({}{direction}),",
            writer.field(&order.path)
        ));
    }
    if let Some(limit) = query.limit {
        let _new = writer.imports.insert("limit");
        lines.push(format!("  limit({limit}),"));
    }
    let run = match &query.projection {
        Projection::All => {
            let _new = writer.imports.insert("getDocs");
            "const snapshot = await getDocs(q);\nsnapshot.forEach((doc) => console.log(doc.id, doc.data()));"
                .to_owned()
        }
        Projection::Fields(_) => {
            return Err(
                "chosen fields in SELECT: the web SDK always returns whole documents".to_owned(),
            );
        }
        Projection::Aggregates(list) => aggregates(&mut writer, list),
    };
    let _new = writer.imports.insert("query");
    let imports: Vec<&str> = writer.imports.iter().copied().collect();
    let code = format!(
        "import {{ {} }} from \"firebase/firestore\";\n\n// db is your Firestore instance: getFirestore(app)\nconst q = query(\n{}\n);\n{run}\n",
        imports.join(", "),
        lines.join("\n"),
    );
    Ok(Export {
        code,
        notes: writer.notes.into_iter().collect(),
    })
}

/// The aggregates of an Admin SDK query, run and printed.
fn admin_aggregates(writer: &mut Writer, list: &[ef_query::Aggregate]) -> String {
    let _new = writer.imports.insert("AggregateField");
    let mut parts = Vec::new();
    for aggregate in list {
        let call = match &aggregate.kind {
            AggregateKind::Count => "AggregateField.count()".to_owned(),
            AggregateKind::Sum(path) => format!("AggregateField.sum({})", writer.field(path)),
            AggregateKind::Avg(path) => format!("AggregateField.average({})", writer.field(path)),
        };
        parts.push(format!("  {}: {call},", quoted(&aggregate.alias)));
    }
    format!(
        "const snapshot = await q.aggregate({{\n{}\n}}).get();\nconsole.log(snapshot.data());",
        parts.join("\n")
    )
}

/// The query as code for the Node.js Admin SDK (`firebase-admin`). Unlike the web SDK it can
/// return chosen fields (`select`) and skip rows (`offset`).
///
/// # Errors
/// The query uses something that SDK has no call for; the message names it.
pub fn admin(query: &Query) -> Result<Export, String> {
    let mut writer = Writer {
        admin: true,
        ..Writer::default()
    };
    let _new = writer.imports.insert("getFirestore");
    let source = &query.source;
    let scope = if source.all_descendants {
        if source.parent.is_some() {
            return Err("a collection group below one document".to_owned());
        }
        format!(".collectionGroup({})", quoted(&source.collection_id))
    } else {
        let path = source.parent.as_ref().map_or_else(
            || source.collection_id.clone(),
            |parent| format!("{parent}/{}", source.collection_id),
        );
        format!(".collection({})", quoted(&path))
    };
    let mut lines = vec![format!("  {scope}")];
    if let Some(filter) = &query.filter {
        lines.push(format!("  .where({})", writer.filter(filter)?));
    }
    for order in &query.order_by {
        let direction = if order.descending { ", \"desc\"" } else { "" };
        let field = writer.field(&order.path);
        lines.push(format!("  .orderBy({field}{direction})"));
    }
    if let Some(limit) = query.limit {
        lines.push(format!("  .limit({limit})"));
    }
    if let Some(offset) = query.offset {
        lines.push(format!("  .offset({offset})"));
    }
    let run = match &query.projection {
        Projection::Aggregates(list) => admin_aggregates(&mut writer, list),
        projection => {
            if let Projection::Fields(paths) = projection {
                let fields: Vec<String> = paths.iter().map(|path| writer.field(path)).collect();
                lines.push(format!("  .select({})", fields.join(", ")));
            }
            "const snapshot = await q.get();\nsnapshot.forEach((doc) => console.log(doc.id, doc.data()));"
                .to_owned()
        }
    };
    let imports: Vec<&str> = writer.imports.iter().copied().collect();
    let code = format!(
        "import {{ {} }} from \"firebase-admin/firestore\";\n\n// The default app must be initialized first: initializeApp() from \"firebase-admin/app\"\nconst db = getFirestore();\nconst q = db\n{};\n{run}\n",
        imports.join(", "),
        lines.join("\n"),
    );
    Ok(Export {
        code,
        notes: writer.notes.into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::javascript;

    fn export(sql: &str) -> Result<super::Export, String> {
        javascript(&ef_query::parse(sql).map_err(|d| format!("{d:?}"))?)
    }

    #[test]
    fn a_query_is_written_as_modular_sdk_code_with_only_the_imports_it_uses() {
        let got = export(
            "SELECT * FROM orders WHERE status IN ('paid', 'sent') AND total >= 100 \
             ORDER BY total DESC, __name__ LIMIT 25",
        )
        .unwrap();
        let want = r#"import { and, collection, documentId, getDocs, limit, orderBy, query, where } from "firebase/firestore";

// db is your Firestore instance: getFirestore(app)
const q = query(
  collection(db, "orders"),
  and(where("status", "in", ["paid", "sent"]), where("total", ">=", 100)),
  orderBy("total", "desc"),
  orderBy(documentId()),
  limit(25),
);
const snapshot = await getDocs(q);
snapshot.forEach((doc) => console.log(doc.id, doc.data()));
"#;
        assert_eq!(got.code, want);
        assert!(got.notes.is_empty());
    }

    #[test]
    fn groups_typed_values_and_awkward_names_are_written_and_losses_are_noted() {
        let got = export(
            "SELECT * FROM COLLECTION_GROUP(items) WHERE (a = 1 OR `b c`.d = NULL) AND \
             n = 9007199254740993 AND at > TIMESTAMP '2026-12-20T00:00:00.000000001Z' AND \
             owner = REF('customers/c\"1') AND total != NAN",
        )
        .unwrap();
        for part in [
            "collectionGroup(db, \"items\")",
            "and(or(where(\"a\", \"==\", 1), where(new FieldPath(\"b c\", \"d\"), \"==\", null)), ",
            "where(\"n\", \"==\", 9007199254740993)",
            "Timestamp.fromDate(new Date(\"2026-12-20T00:00:00.000000001Z\"))",
            "doc(db, \"customers/c\\\"1\")",
            "where(\"total\", \"!=\", NaN)",
        ] {
            assert!(got.code.contains(part), "missing {part}\n{}", got.code);
        }
        assert_eq!(got.notes.len(), 2, "{:?}", got.notes);
        assert!(got.notes.iter().any(|n| n.contains("9007199254740993")));
    }

    #[test]
    fn aggregates_are_written_and_what_the_sdk_lacks_is_refused_by_name() {
        let got =
            export("SELECT COUNT(*), SUM(total) AS revenue FROM orders WHERE gift = TRUE").unwrap();
        assert!(got.code.contains(
            "getAggregateFromServer(q, {\n  \"count\": count(),\n  \"revenue\": sum(\"total\"),\n}"
        ));
        assert!(!got.code.contains("getDocs"));
        assert!(
            export("SELECT status FROM orders")
                .unwrap_err()
                .contains("whole documents")
        );
        assert!(
            export("SELECT * FROM orders LIMIT 5 OFFSET 5")
                .unwrap_err()
                .contains("OFFSET")
        );
    }

    fn server(sql: &str) -> Result<super::Export, String> {
        super::admin(&ef_query::parse(sql).map_err(|d| format!("{d:?}"))?)
    }

    #[test]
    fn the_admin_sdk_code_chains_calls_and_carries_chosen_fields_and_offset() {
        let got = server(
            "SELECT status, `ship to`.city FROM orders WHERE status IN ('paid', 'sent') AND \
             (total >= 100 OR owner = REF('customers/c1')) ORDER BY total DESC, __name__ \
             LIMIT 25 OFFSET 50",
        )
        .unwrap();
        let want = r#"import { FieldPath, Filter, getFirestore } from "firebase-admin/firestore";

// The default app must be initialized first: initializeApp() from "firebase-admin/app"
const db = getFirestore();
const q = db
  .collection("orders")
  .where(Filter.and(Filter.where("status", "in", ["paid", "sent"]), Filter.or(Filter.where("total", ">=", 100), Filter.where("owner", "==", db.doc("customers/c1")))))
  .orderBy("total", "desc")
  .orderBy(FieldPath.documentId())
  .limit(25)
  .offset(50)
  .select("status", new FieldPath("ship to", "city"));
const snapshot = await q.get();
snapshot.forEach((doc) => console.log(doc.id, doc.data()));
"#;
        assert_eq!(got.code, want);
    }

    #[test]
    fn the_admin_sdk_code_writes_aggregates_and_collection_groups() {
        let got = server(
            "SELECT COUNT(*), AVG(stars) AS mean FROM COLLECTION_GROUP(reviews) WHERE stars >= 4",
        )
        .unwrap();
        for part in [
            "import { AggregateField, Filter, getFirestore }",
            ".collectionGroup(\"reviews\")",
            ".where(Filter.where(\"stars\", \">=\", 4));",
            "q.aggregate({\n  \"count\": AggregateField.count(),\n  \"mean\": AggregateField.average(\"stars\"),\n}).get()",
        ] {
            assert!(got.code.contains(part), "missing {part}\n{}", got.code);
        }
    }
}
