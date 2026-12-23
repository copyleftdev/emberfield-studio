//! Witnesses for the value model: wire round trips, ordering, paths and timestamps.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    unused_results,
    reason = "test helpers sit outside #[test] functions, where clippy.toml's test allowances stop"
)]

use core::cmp::Ordering;
use ef_value::{
    FieldPath, Fields, GeoPoint, Kind, MAX_DEPTH, PathError, Timestamp, Value, WireError, compare,
    decode, decode_str, encode, encode_pretty,
};
use serde_json::json;

/// SplitMix64: a small seeded generator, so a failure names its seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn double(&mut self) -> f64 {
        match self.below(8) {
            0 => f64::NAN,
            1 => f64::INFINITY,
            2 => f64::NEG_INFINITY,
            3 => -0.0,
            4 => 0.0,
            _ => f64::from_bits(self.next()),
        }
    }

    fn integer(&mut self) -> i64 {
        match self.below(6) {
            0 => i64::MAX,
            1 => i64::MIN,
            2 => 0,
            3 => (1 << 53) + 1,
            _ => i64::from_ne_bytes(self.next().to_ne_bytes()),
        }
    }

    fn text(&mut self) -> String {
        let pool = [
            "", "a", "a.b", "`", "\\", "naïve", "日本", "x y", "__name__", "\u{0}",
        ];
        pool[usize::try_from(self.below(10)).unwrap()].to_owned()
    }

    fn scalar(&mut self) -> Value {
        match self.below(10) {
            0 => Value::Null,
            1 => Value::Boolean(self.below(2) == 0),
            2 => Value::Integer(self.integer()),
            3 => Value::Double(self.double()),
            4 => {
                let seconds = i64::try_from(self.below(315_537_897_600)).unwrap() - 62_135_596_800;
                let nanos = u32::try_from(self.below(1_000_000_000)).unwrap();
                Value::Timestamp(Timestamp::new(seconds, nanos).unwrap())
            }
            5 => Value::String(self.text()),
            6 => Value::Bytes(
                self.next().to_le_bytes()[..usize::try_from(self.below(9)).unwrap()].to_vec(),
            ),
            7 => Value::Reference(format!(
                "projects/p/databases/(default)/documents/c/{}",
                self.below(9)
            )),
            8 => Value::GeoPoint(GeoPoint {
                latitude: self.double(),
                longitude: self.double(),
            }),
            _ => Value::Vector((0..self.below(4)).map(|_| self.double()).collect()),
        }
    }

    /// A value nested at most `depth` deep.
    fn value(&mut self, depth: usize) -> Value {
        if depth == 0 || self.below(3) == 0 {
            return self.scalar();
        }
        let count = self.below(4);
        if self.below(2) == 0 {
            Value::Array((0..count).map(|_| self.value(depth - 1)).collect())
        } else {
            let mut fields = Fields::new();
            for _ in 0..count {
                let key = format!("k{}{}", self.below(5), self.text());
                fields.insert(key, self.value(depth - 1));
            }
            Value::Map(fields)
        }
    }
}

const SEEDS: u64 = 2_000;

#[test]
fn wire_round_trip_is_identity() {
    for seed in 0..SEEDS {
        let value = Rng(seed).value(6);
        let json = encode(&value);
        let back = decode(json.clone()).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        assert_eq!(back, value, "seed {seed}");
        assert_eq!(encode(&back), json, "seed {seed}");
        let text = encode_pretty(&value);
        assert_eq!(decode_str(&text).unwrap(), value, "seed {seed} via text");
    }
}

#[test]
fn int64_extremes_survive_as_strings() {
    for i in [i64::MIN, -1, 0, 9_007_199_254_740_993, i64::MAX] {
        let json = encode(&Value::Integer(i));
        assert_eq!(json, json!({ "integerValue": i.to_string() }));
        assert_eq!(decode(json).unwrap(), Value::Integer(i));
    }
    assert!(decode(json!({"integerValue": "9223372036854775808"})).is_err());
    assert!(decode(json!({"integerValue": "9.2.3"})).is_err());
    assert!(decode(json!({"integerValue": 1.5})).is_err());
    assert_eq!(
        decode(json!({"integerValue": 7})).unwrap(),
        Value::Integer(7)
    );
}

#[test]
fn distinct_empties_stay_distinct() {
    let cases = [
        (json!({"nullValue": null}), Kind::Null),
        (json!({"stringValue": ""}), Kind::String),
        (json!({"booleanValue": false}), Kind::Boolean),
        (json!({"integerValue": "0"}), Kind::Integer),
        (json!({"doubleValue": 0.0}), Kind::Double),
        (json!({"arrayValue": {}}), Kind::Array),
        (json!({"mapValue": {}}), Kind::Map),
        (json!({"bytesValue": ""}), Kind::Bytes),
    ];
    let values: Vec<Value> = cases
        .iter()
        .map(|(j, _)| decode(j.clone()).unwrap())
        .collect();
    for (index, (json, kind)) in cases.iter().enumerate() {
        assert_eq!(values[index].kind(), *kind);
        assert_eq!(&encode(&values[index]), json);
        for (other, value) in values.iter().enumerate() {
            assert_eq!(index == other, values[index] == *value);
        }
    }
}

#[test]
fn identity_is_bitwise_for_doubles() {
    assert_ne!(Value::Double(0.0), Value::Double(-0.0));
    assert_ne!(Value::Integer(1), Value::Double(1.0));
    assert_eq!(Value::Double(f64::NAN), Value::Double(f64::NAN));
    assert_eq!(
        compare(&Value::Double(0.0), &Value::Double(-0.0)),
        Ordering::Equal
    );
    assert_eq!(
        compare(&Value::Integer(1), &Value::Double(1.0)),
        Ordering::Equal
    );
}

#[test]
fn unknown_tags_round_trip_untouched() {
    let json = json!({"decimal128Value": {"hi": "1", "lo": [1, 2, {"x": null}]}});
    let value = decode(json.clone()).unwrap();
    assert_eq!(value.kind(), Kind::Opaque);
    assert_eq!(encode(&value), json);
}

#[test]
fn malformed_values_are_refused() {
    assert_eq!(decode(json!({})), Err(WireError::NotOneTag));
    assert_eq!(decode(json!("paid")), Err(WireError::NotOneTag));
    assert_eq!(
        decode(json!({"stringValue": "a", "nullValue": null})),
        Err(WireError::NotOneTag)
    );
    for bad in [
        json!({"stringValue": 1}),
        json!({"booleanValue": "true"}),
        json!({"nullValue": 0}),
        json!({"doubleValue": "nan"}),
        json!({"bytesValue": "not base64!"}),
        json!({"timestampValue": "2026-02-30T00:00:00Z"}),
        json!({"arrayValue": {"values": {}}}),
        json!({"arrayValue": {"values": [], "extra": 1}}),
        json!({"mapValue": {"fields": []}}),
        json!({"geoPointValue": {"latitude": "north"}}),
    ] {
        assert!(
            matches!(decode(bad.clone()), Err(WireError::Shape { .. })),
            "{bad}"
        );
    }
    assert!(matches!(decode_str("{"), Err(WireError::Json(_))));
}

#[test]
fn depth_is_bounded() {
    let mut json = json!({"nullValue": null});
    for _ in 0..MAX_DEPTH {
        json = json!({"arrayValue": {"values": [{"mapValue": {"fields": {"a": json}}}]}});
    }
    assert_eq!(decode(json), Err(WireError::TooDeep));
    let mut ok = json!({"nullValue": null});
    for _ in 0..MAX_DEPTH {
        ok = json!({"mapValue": {"fields": {"a": ok}}});
    }
    assert_eq!(decode(ok).unwrap().depth(), MAX_DEPTH);
}

#[test]
fn vector_is_recognised_and_survives() {
    let json = json!({"mapValue": {"fields": {
        "__type__": {"stringValue": "__vector__"},
        "value": {"arrayValue": {"values": [{"doubleValue": 1.5}, {"doubleValue": -2.0}]}}
    }}});
    let value = decode(json.clone()).unwrap();
    assert_eq!(value, Value::Vector(vec![1.5, -2.0]));
    assert_eq!(encode(&value), json);
    // An integer element means it is an ordinary map, not a vector.
    let not = json!({"mapValue": {"fields": {
        "__type__": {"stringValue": "__vector__"},
        "value": {"arrayValue": {"values": [{"integerValue": "1"}]}}
    }}});
    assert_eq!(decode(not).unwrap().kind(), Kind::Map);
}

fn v(json: serde_json::Value) -> Value {
    decode(json).unwrap()
}

#[test]
fn ordering_follows_firestore_type_order() {
    let ascending = [
        v(json!({"nullValue": null})),
        v(json!({"booleanValue": false})),
        v(json!({"booleanValue": true})),
        v(json!({"doubleValue": "NaN"})),
        v(json!({"doubleValue": "-Infinity"})),
        v(json!({"integerValue": "-9223372036854775808"})),
        v(json!({"doubleValue": -0.5})),
        v(json!({"integerValue": "0"})),
        v(json!({"doubleValue": 0.5})),
        v(json!({"integerValue": "9007199254740992"})),
        v(json!({"integerValue": "9007199254740993"})),
        v(json!({"doubleValue": 9_007_199_254_740_994.0})),
        v(json!({"integerValue": "9223372036854775807"})),
        v(json!({"doubleValue": 9_223_372_036_854_775_808.0})),
        v(json!({"doubleValue": "Infinity"})),
        v(json!({"timestampValue": "0001-01-01T00:00:00Z"})),
        v(json!({"timestampValue": "2026-12-22T18:22:04.000001Z"})),
        v(json!({"stringValue": ""})),
        v(json!({"stringValue": "Z"})),
        v(json!({"stringValue": "a"})),
        v(json!({"stringValue": "é"})),
        v(json!({"bytesValue": ""})),
        v(json!({"bytesValue": "AQ=="})),
        v(json!({"referenceValue": "projects/p/databases/d/documents/a/b"})),
        v(json!({"referenceValue": "projects/p/databases/d/documents/a/b/c/d"})),
        v(json!({"referenceValue": "projects/p/databases/d/documents/a0/b"})),
        v(json!({"geoPointValue": {"latitude": -1.0, "longitude": 5.0}})),
        v(json!({"geoPointValue": {"latitude": 0.0, "longitude": -5.0}})),
        v(json!({"arrayValue": {}})),
        v(json!({"arrayValue": {"values": [{"integerValue": "1"}]}})),
        v(json!({"arrayValue": {"values": [{"integerValue": "1"}, {"nullValue": null}]}})),
        v(json!({"arrayValue": {"values": [{"integerValue": "2"}]}})),
        Value::Vector(vec![9.0]),
        Value::Vector(vec![1.0, 1.0]),
        v(json!({"mapValue": {}})),
        v(json!({"mapValue": {"fields": {"a": {"integerValue": "1"}}}})),
        v(json!({"mapValue": {"fields": {"a": {"integerValue": "1"}, "b": {"nullValue": null}}}})),
        v(json!({"mapValue": {"fields": {"a": {"integerValue": "2"}}}})),
        v(json!({"mapValue": {"fields": {"b": {"nullValue": null}}}})),
    ];
    for (i, a) in ascending.iter().enumerate() {
        for (j, b) in ascending.iter().enumerate() {
            assert_eq!(compare(a, b), i.cmp(&j), "{i} vs {j}: {a:?} vs {b:?}");
        }
    }
}

#[test]
fn ordering_is_a_total_preorder_on_random_values() {
    let values: Vec<Value> = (0..300).map(|seed| Rng(seed).value(3)).collect();
    for a in &values {
        assert_eq!(compare(a, a), Ordering::Equal);
        for b in &values {
            assert_eq!(compare(a, b), compare(b, a).reverse());
        }
    }
    let mut sorted = values.clone();
    sorted.sort_by(compare);
    for pair in sorted.windows(2) {
        assert_ne!(compare(&pair[0], &pair[1]), Ordering::Greater);
    }
    for triple in sorted.windows(3) {
        assert_ne!(compare(&triple[0], &triple[2]), Ordering::Greater);
    }
}

#[test]
fn field_paths_keep_literal_dots() {
    let dotted = FieldPath::field("a.b").unwrap();
    assert_eq!(dotted.to_string(), "`a.b`");
    assert_eq!(FieldPath::parse("`a.b`").unwrap(), dotted);
    assert_eq!(FieldPath::parse("a.b").unwrap().segments(), ["a", "b"]);
    assert_ne!(FieldPath::parse("a.b").unwrap(), dotted);
    let odd = FieldPath::new(vec!["x`y\\z".into(), "1st".into(), "ok_1".into()]).unwrap();
    assert_eq!(odd.to_string(), "`x\\`y\\\\z`.`1st`.ok_1");
    assert_eq!(FieldPath::parse(&odd.to_string()).unwrap(), odd);
    assert_eq!(FieldPath::parse(""), Err(PathError::Empty));
    assert_eq!(FieldPath::parse("a..b"), Err(PathError::EmptySegment));
    assert_eq!(FieldPath::parse("a."), Err(PathError::EmptySegment));
    assert_eq!(FieldPath::parse("`a"), Err(PathError::UnclosedQuote));
    assert_eq!(FieldPath::parse("`a`b"), Err(PathError::AfterQuote));
    assert_eq!(FieldPath::parse("a b"), Err(PathError::NeedsQuote(' ')));
    assert_eq!(FieldPath::parse("`a\\n`"), Err(PathError::BadEscape));
}

#[test]
fn field_path_text_round_trips_for_any_segments() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed);
        let count = 1 + rng.below(4);
        let segments: Vec<String> = (0..count)
            .map(|_| format!("{}{}", rng.text(), rng.below(3)))
            .collect();
        let path = FieldPath::new(segments).unwrap();
        assert_eq!(
            FieldPath::parse(&path.to_string()).unwrap(),
            path,
            "seed {seed}"
        );
    }
}

#[test]
fn get_follows_literal_segments_and_reports_missing() {
    let doc = v(json!({"mapValue": {"fields": {
        "a.b": {"integerValue": "1"},
        "a": {"mapValue": {"fields": {"b": {"nullValue": null}}}}
    }}}));
    assert_eq!(
        doc.get(&FieldPath::field("a.b").unwrap()),
        Some(&Value::Integer(1))
    );
    assert_eq!(
        doc.get(&FieldPath::parse("a.b").unwrap()),
        Some(&Value::Null)
    );
    assert_eq!(doc.get(&FieldPath::parse("a.c").unwrap()), None);
    assert_eq!(doc.get(&FieldPath::parse("a.b.c").unwrap()), None);
}

#[test]
fn timestamps_parse_print_and_bound() {
    let cases = [
        ("1970-01-01T00:00:00Z", 0, 0),
        ("0001-01-01T00:00:00Z", -62_135_596_800, 0),
        (
            "9999-12-31T23:59:59.999999999Z",
            253_402_300_799,
            999_999_999,
        ),
        ("2026-12-22T18:22:04.123456Z", 1_797_963_724, 123_456_000),
        ("2024-02-29T12:00:00.500Z", 1_709_208_000, 500_000_000),
    ];
    for (text, seconds, nanos) in cases {
        let parsed = Timestamp::parse(text).unwrap();
        assert_eq!(
            (parsed.seconds(), parsed.nanos()),
            (seconds, nanos),
            "{text}"
        );
        assert_eq!(parsed.to_string(), text);
    }
    let offset = Timestamp::parse("2026-12-22T10:22:04-08:00").unwrap();
    assert_eq!(offset.to_string(), "2026-12-22T18:22:04Z");
    for bad in [
        "2026-12-22",
        "2026-13-01T00:00:00Z",
        "2025-02-29T00:00:00Z",
        "2026-12-22T24:00:00Z",
        "2026-12-22T00:00:00",
        "2026-12-22T00:00:00.Z",
        "2026-12-22T00:00:00.1234567890Z",
        "2026-12-22T00:00:00Zjunk",
        "0000-12-31T23:59:59Z",
        "0001-01-01T00:00:00+00:01",
    ] {
        assert!(Timestamp::parse(bad).is_err(), "{bad}");
    }
    assert!(Timestamp::new(0, 1_000_000_000).is_err());
}

#[test]
fn timestamp_text_round_trips_across_the_range() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed);
        let seconds = i64::try_from(rng.below(315_537_897_600)).unwrap() - 62_135_596_800;
        let nanos = u32::try_from(rng.below(1_000_000_000)).unwrap();
        let stamp = Timestamp::new(seconds, nanos).unwrap();
        assert_eq!(
            Timestamp::parse(&stamp.to_string()).unwrap(),
            stamp,
            "seed {seed}"
        );
    }
}
