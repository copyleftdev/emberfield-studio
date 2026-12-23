//! Witnesses for cell text and sampled columns.

#![allow(clippy::unwrap_used, unused_results, reason = "test helpers")]

use ef_core::columns::sample;
use ef_core::display::{Cell, MISSING, cell_text, double_text, glyph, value_text};
use ef_value::{Fields, Kind, Value, decode};
use serde_json::json;
use std::collections::BTreeSet;

fn v(json: serde_json::Value) -> Value {
    decode(json).unwrap()
}

#[test]
fn every_empty_looking_value_reads_differently() {
    let texts = [
        cell_text(Cell::Missing),
        value_text(&Value::Null),
        value_text(&Value::String(String::new())),
        value_text(&Value::Boolean(false)),
        value_text(&Value::Integer(0)),
        value_text(&Value::Double(0.0)),
        value_text(&Value::Double(-0.0)),
        value_text(&Value::Array(Vec::new())),
        value_text(&Value::Map(Fields::new())),
        value_text(&Value::Bytes(Vec::new())),
    ];
    assert_eq!(texts[0], MISSING);
    assert_eq!(&texts[1..7], ["null", "\"\"", "false", "0", "0.0", "-0.0"]);
    assert_eq!(&texts[7..], ["[ ] 0 items", "{ } 0 fields", "0 bytes"]);
    let distinct: BTreeSet<&String> = texts.iter().collect();
    assert_eq!(distinct.len(), texts.len());
}

#[test]
fn numbers_are_not_coerced() {
    assert_eq!(value_text(&Value::Integer(i64::MAX)), "9223372036854775807");
    assert_eq!(
        value_text(&Value::Integer(9_007_199_254_740_993)),
        "9007199254740993"
    );
    assert_eq!(value_text(&Value::Double(1249.0)), "1249.0");
    assert_eq!(double_text(f64::NAN), "NaN");
    assert_eq!(double_text(f64::NEG_INFINITY), "-Infinity");
    for bits in [
        1_u64,
        0x3FB9_9999_9999_999A,
        0x7FEF_FFFF_FFFF_FFFF,
        0x8000_0000_0000_0001,
    ] {
        let double = f64::from_bits(bits);
        assert_eq!(double_text(double).parse::<f64>().unwrap().to_bits(), bits);
    }
}

#[test]
fn containers_and_references_summarise() {
    let array = v(json!({"arrayValue": {"values": [{"nullValue": null}]}}));
    assert_eq!(value_text(&array), "[ ] 1 item");
    let reference = Value::Reference("projects/p/databases/(default)/documents/a/b".into());
    assert_eq!(value_text(&reference), "a/b");
    assert_eq!(value_text(&Value::Vector(vec![0.0; 3])), "⟨ ⟩ 3 dimensions");
    assert_eq!(
        value_text(&v(json!({"regexValue": {"p": "x"}}))),
        "Unsupported type (regexValue)"
    );
    assert_eq!(glyph(Kind::Integer), "123");
    assert_eq!(glyph(Kind::Null), "∅");
}

#[test]
fn columns_are_sampled_counted_and_stable() {
    let docs: Vec<Fields> = [
        json!({"status": {"stringValue": "paid"}, "total": {"doubleValue": 1.0}}),
        json!({"status": {"stringValue": "paid"}, "total": {"integerValue": "2"}, "a.b": {"nullValue": null}}),
        json!({"status": {"nullValue": null}}),
    ]
    .into_iter()
    .map(|fields| ef_value::decode_fields(fields.as_object().unwrap().clone()).unwrap())
    .collect();
    let columns = sample(&docs);
    let names: Vec<&str> = columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["status", "total", "a.b"]);
    assert_eq!(columns[0].present, 3);
    assert_eq!(columns[0].kinds, [Kind::Null, Kind::String]);
    assert_eq!(columns[1].kinds, [Kind::Integer, Kind::Double]);
    assert_eq!(columns[2].present, 1);
    assert_eq!(
        sample(docs.iter().rev()),
        columns,
        "order does not depend on document order"
    );
    assert!(sample(core::iter::empty()).is_empty());
}

#[test]
fn inspector_rows_flatten_only_what_is_expanded() {
    use ef_core::inspect::rows;
    let fields = ef_value::decode_fields(
        json!({
            "a.b": {"stringValue": "dot"},
            "items": {"arrayValue": {"values": [
                {"mapValue": {"fields": {"sku": {"stringValue": "x"}}}},
                {"integerValue": "2"}
            ]}},
            "meta": {"mapValue": {}}
        })
        .as_object()
        .unwrap()
        .clone(),
    )
    .unwrap();
    let closed = rows(&fields, &BTreeSet::new());
    let labels: Vec<&str> = closed.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["a.b", "items", "meta"]);
    assert!(closed[1].expandable && !closed[1].expanded);
    assert!(!closed[2].expandable, "an empty map has nothing to open");

    let mut expanded = BTreeSet::new();
    expanded.insert(closed[1].key.clone());
    let one = rows(&fields, &expanded);
    let labels: Vec<(usize, &str)> = one.iter().map(|r| (r.depth, r.label.as_str())).collect();
    assert_eq!(
        labels,
        [
            (0, "a.b"),
            (0, "items"),
            (1, "[0]"),
            (1, "[1]"),
            (0, "meta")
        ]
    );
    expanded.insert(one[2].key.clone());
    let two = rows(&fields, &expanded);
    assert_eq!(two[3].label, "sku");
    assert_eq!(two[3].depth, 2);
    let keys: BTreeSet<&String> = two.iter().map(|r| &r.key).collect();
    assert_eq!(keys.len(), two.len(), "keys are unique");
}

#[test]
fn invisible_and_reordering_characters_get_a_stand_in_and_long_text_is_cut() {
    use ef_core::display::{reference_elsewhere, reference_parts, shown};
    assert_eq!(shown("plain text", 100), "plain text");
    assert_eq!(shown("  two\tin  ", 100), "␣␣two␉in␣␣");
    assert_eq!(shown("a\nb\u{7f}", 100), "a␊b␡");
    // A right-to-left override would reverse what follows it; here it is spelled out.
    assert_eq!(shown("ab\u{202e}cd", 100), "ab⟦U+202E⟧cd");
    assert_eq!(shown("\u{feff}x\u{200b}", 100), "⟦U+FEFF⟧x⟦U+200B⟧");
    // Joiners and direction marks are part of ordinary text.
    assert_eq!(
        shown("👨\u{200d}👩 \u{200f}אב", 100),
        "👨\u{200d}👩 \u{200f}אב"
    );
    assert_eq!(shown("\u{a0}x", 100), "⟦U+00A0⟧x");
    assert_eq!(shown(&"é".repeat(5_000), 3), "ééé… (5000 characters)");
    assert_eq!(shown("abc", 3), "abc");
    let long = Value::String("x".repeat(1 << 20));
    assert!(value_text(&long).chars().count() < 2_100);

    let name = "projects/p/databases/d/documents/a/b";
    let parts = reference_parts(name).unwrap();
    assert_eq!(
        (parts.project, parts.database, parts.path),
        ("p", "d", "a/b")
    );
    assert_eq!(reference_elsewhere(name, "p", "d"), None);
    assert_eq!(
        reference_elsewhere(name, "p", "(default)").as_deref(),
        Some("database d")
    );
    assert_eq!(
        reference_elsewhere(name, "q", "d").as_deref(),
        Some("project p, database d")
    );
    assert!(reference_elsewhere("a/b", "p", "d").is_some());
}

#[test]
fn a_reference_elsewhere_says_where_and_one_here_does_not() {
    use ef_core::display::{Home, value_text_from};
    let home = Some(Home {
        project: "p",
        database: "(default)",
    });
    let here = Value::Reference("projects/p/databases/(default)/documents/a/b".to_owned());
    let other_db = Value::Reference("projects/p/databases/archive/documents/a/b".to_owned());
    let other_project = Value::Reference("projects/q/databases/archive/documents/a/b".to_owned());
    assert_eq!(value_text_from(&here, home), "a/b");
    assert_eq!(value_text_from(&other_db, home), "a/b (database archive)");
    assert_eq!(
        value_text_from(&other_project, home),
        "a/b (project q, database archive)"
    );
    // With no home there is nothing to be elsewhere from.
    assert_eq!(value_text_from(&other_db, None), "a/b");
}
