//! The awkward documents: every value type at its extremes, names that need quoting, one field
//! with many types, documents at the size limits, and parents that do not exist.

use crate::rng::Rng;
use crate::{Ctx, Doc, Family, NOW, doc, geo, int, map, s, strings, time, time_nanos};
use ef_value::{Fields, Timestamp, Value};

pub(crate) fn families() -> Vec<Family> {
    vec![
        Family {
            name: "edge_types",
            purpose: "One document per value worth worrying about, each in a field called \
                      `value` with an `about` beside it. Sorting the collection by `value` shows \
                      Firestore's order across types.",
            build: types,
        },
        Family {
            name: "edge_names",
            purpose: "Field names, document IDs and collection IDs that need quoting or \
                      escaping: dots, backticks, spaces, SQL words, other scripts, names at the \
                      1,500-byte limit, and a dotted name beside a real nested path.",
            build: names,
        },
        Family {
            name: "edge_mixed",
            purpose: "One field, `v`, holding a different type from document to document, with \
                      integers and doubles interleaved, for sorting and filtering across types.",
            build: mixed,
        },
        Family {
            name: "edge_large",
            purpose: "Documents near Firestore's limits: about 1 MiB in one string, thousands \
                      of fields, a long array, a wide and deep map, and a document with 120 \
                      subcollections.",
            build: large,
        },
        Family {
            name: "phantoms",
            purpose: "Documents with no fields, and documents whose parent was never written \
                      (the console shows those parents in italics). Listing and deleting trees \
                      must cope with both.",
            build: phantoms,
        },
    ]
}

/// Every edge document that says what it is.
pub(crate) fn cases(ctx: &Ctx) -> Vec<Doc> {
    let mut out = types(ctx);
    out.extend(names(ctx));
    out.extend(large(ctx));
    out.extend(phantoms(ctx));
    out.retain(|doc| doc.fields.contains_key("about"));
    for doc in &mut out {
        if doc.path.len() > 90 {
            let start: String = doc.path.chars().take(60).collect();
            doc.path = format!("{start}… ({} bytes)", doc.path.len());
        }
    }
    out
}

fn case(collection: &str, name: &str, about: &str, value: Value) -> Doc {
    doc(format!("{collection}/{name}"), [("value", value), ("about", s(about))])
}

fn types(ctx: &Ctx) -> Vec<Doc> {
    let mut out = scalars();
    out.extend(texts());
    out.extend(containers(ctx));
    out
}

fn scalars() -> Vec<Doc> {
    let t = "edge_types";
    let stamp = |text: &str| Timestamp::parse(text).map_or(Value::Null, Value::Timestamp);
    vec![
        case(t, "null", "An explicit null.", Value::Null),
        case(t, "bool_false", "false", Value::Boolean(false)),
        case(t, "bool_true", "true", Value::Boolean(true)),
        case(t, "int_zero", "Integer 0. Equal to double 0.0 in queries, but a different type.", Value::Integer(0)),
        case(t, "int_min", "The smallest 64-bit integer.", Value::Integer(i64::MIN)),
        case(t, "int_max", "The largest 64-bit integer. JavaScript cannot hold it exactly.", Value::Integer(i64::MAX)),
        case(t, "int_past_double", "2^53 + 1: the first integer a double cannot hold.", Value::Integer(9_007_199_254_740_993)),
        case(t, "double_zero", "Double 0.0", Value::Double(0.0)),
        case(t, "double_negative_zero", "Double -0.0: equal to 0.0, printed differently.", Value::Double(-0.0)),
        case(t, "double_whole", "Double 3.0: must not be shown or saved as integer 3.", Value::Double(3.0)),
        case(t, "double_nan", "NaN: sorts before every other number and equals nothing.", Value::Double(f64::NAN)),
        case(t, "double_infinity", "Positive infinity.", Value::Double(f64::INFINITY)),
        case(t, "double_negative_infinity", "Negative infinity.", Value::Double(f64::NEG_INFINITY)),
        case(t, "double_smallest", "The smallest positive double.", Value::Double(f64::MIN_POSITIVE)),
        case(t, "double_largest", "The largest finite double.", Value::Double(f64::MAX)),
        case(t, "double_tenth", "0.1 + 0.2, which is not 0.3.", Value::Double(0.1 + 0.2)),
        case(t, "time_epoch", "1970-01-01T00:00:00Z", time(0)),
        case(t, "time_before_epoch", "A moment in 1969: negative seconds.", time_nanos(-1, 999_999_999)),
        case(t, "time_earliest", "The earliest timestamp Firestore holds.", stamp("0001-01-01T00:00:00Z")),
        case(t, "time_latest", "The latest timestamp Firestore holds, to the nanosecond.", stamp("9999-12-31T23:59:59.999999999Z")),
        case(t, "time_nanoseconds", "Nine fraction digits; Firestore keeps six.", time_nanos(NOW, 123_456_789)),
        case(t, "time_leap_day", "29 February 2024.", stamp("2024-02-29T12:00:00Z")),
        case(t, "geo_origin", "Latitude 0, longitude 0.", geo(0.0, 0.0)),
        case(t, "geo_north_pole", "Latitude 90.", geo(90.0, 0.0)),
        case(t, "geo_south_pole", "Latitude -90.", geo(-90.0, 0.0)),
        case(t, "geo_antimeridian_east", "Longitude 180.", geo(0.0, 180.0)),
        case(t, "geo_antimeridian_west", "Longitude -180: the same line as 180.", geo(0.0, -180.0)),
        case(t, "bytes_empty", "No bytes at all.", Value::Bytes(Vec::new())),
        case(t, "bytes_one_zero", "A single zero byte.", Value::Bytes(vec![0])),
        case(t, "bytes_every_value", "All 256 byte values in order.", Value::Bytes((0..=u8::MAX).collect())),
        case(t, "bytes_text", "Bytes that happen to be UTF-8 text.", Value::Bytes(b"plain text".to_vec())),
    ]
}

fn texts() -> Vec<Doc> {
    let t = "edge_types";
    vec![
        case(t, "string_empty", "The empty string: not null, not missing.", s("")),
        case(t, "string_space", "One space.", s(" ")),
        case(t, "string_whitespace", "Tabs, newlines and a non-breaking space only.", s("\t\n\r\u{a0}")),
        case(t, "string_padded", "Leading and trailing spaces that must survive an edit.", s("  padded  ")),
        case(t, "string_multiline", "Three lines.", s("first\nsecond\nthird")),
        case(t, "string_looks_like_number", "The string \"42\", not the number.", s("42")),
        case(t, "string_looks_like_bool", "The string \"true\".", s("true")),
        case(t, "string_looks_like_null", "The string \"null\".", s("null")),
        case(t, "string_looks_like_time", "A string that reads as a timestamp.", s("2026-12-01T00:00:00Z")),
        case(t, "string_looks_like_path", "A string that reads as a document path.", s("orders/ord_000001")),
        case(t, "string_json", "JSON kept as text.", s("{\"a\": [1, 2, {\"b\": null}]}")),
        case(t, "string_markup", "Markup that must be shown, never run.", s("<script>alert('x')</script><img src=x onerror=alert(1)>")),
        case(t, "string_sql", "Text that looks like SQL.", s("'; DROP TABLE orders; --")),
        case(t, "string_quotes", "Every kind of quote and a backslash.", s("'single' \"double\" `back` \\slash")),
        case(t, "string_control", "Control characters: bell, escape, unit separator.", s("a\u{7}b\u{1b}c\u{1f}d")),
        case(t, "string_right_to_left", "Arabic and Hebrew with a number inside.", s("طلب رقم 12345 הזמנה")),
        case(t, "string_bidi_override", "A right-to-left override character that reverses what follows.", s("invoice\u{202e}fdp.exe")),
        case(t, "string_emoji", "Emoji made of several code points.", s("👩🏽‍🚀 🏳️‍🌈 👨‍👩‍👧‍👦 🇯🇵")),
        case(t, "string_combining", "The same letter twice: one code point, then two.", s("é é")),
        case(t, "string_zero_width", "Zero-width space and joiner between letters.", s("zero\u{200b}width\u{200d}joined")),
        case(t, "string_surrogates", "Characters outside the basic plane.", s("𝒜𝓁𝑔𝑒𝒷𝓇𝒶 𐍈 🜁")),
        case(t, "string_1499_bytes", "One byte under the index limit for a string.", s(&"a".repeat(1499))),
        case(t, "string_1500_bytes", "Exactly the index limit: 1,500 bytes.", s(&"a".repeat(1500))),
        case(t, "string_1501_bytes", "One byte over: indexes hold only the first 1,500.", s(&"a".repeat(1501))),
        case(t, "string_long_word", "Twenty thousand characters with no space to wrap at.", s(&"x".repeat(20_000))),
    ]
}

fn containers(ctx: &Ctx) -> Vec<Doc> {
    let t = "edge_types";
    let every = vec![Value::Null, Value::Boolean(true), Value::Integer(1), Value::Double(1.5), time(NOW), s("text"), Value::Bytes(vec![1, 2]), ctx.reference("customers/cust_00000"), geo(1.0, 2.0), map([("k", s("v"))])];
    let mut deep = s("the twentieth level");
    for level in (2..20_usize).rev() {
        deep = map([(format!("level{level}").as_str(), deep)]);
    }
    vec![
        case(t, "array_empty", "An array with nothing in it.", Value::Array(Vec::new())),
        case(t, "array_every_type", "One of each type an array can hold.", Value::Array(every)),
        case(t, "array_of_nulls", "Three nulls.", Value::Array(vec![Value::Null; 3])),
        case(t, "array_duplicates", "The same value several times.", strings(&["a", "a", "b", "a"])),
        case(t, "array_of_maps", "Maps with different keys.", Value::Array(vec![map([("a", int(1))]), map([("b", int(2)), ("c", Value::Null)]), map([])])),
        case(t, "array_thousand", "A thousand numbers.", Value::Array((0..1000).map(int).collect())),
        case(t, "map_empty", "A map with no keys.", map([])),
        case(t, "map_of_empties", "Empty map, empty array, empty string, null: four ways to be empty.", map([("map", map([])), ("array", Value::Array(Vec::new())), ("string", s("")), ("null", Value::Null)])),
        case(t, "map_twenty_levels", "Maps nested to Firestore's limit of 20 levels.", deep),
        case(t, "map_numeric_keys", "Keys that look like array positions.", map([("0", s("zero")), ("1", s("one")), ("10", s("ten")), ("2", s("two"))])),
        case(t, "reference_existing", "A reference to a document that exists.", ctx.reference("customers/cust_00000")),
        case(t, "reference_missing", "A reference to a document that does not exist.", ctx.reference("customers/nobody")),
        case(t, "reference_deep", "A reference four levels down.", ctx.reference("warehouses/wh_lax1/zones/z_A/bins/b_01/counts/2026-11-30")),
        case(t, "reference_other_database", "A reference into another database of the project.", Value::Reference(ctx.root.replace("(default)", "archive") + "/orders_2019/o1")),
        case(t, "reference_other_project", "A reference into another project.", Value::Reference("projects/demo-somewhere-else/databases/(default)/documents/things/t1".to_owned())),
        case(t, "vector_one", "A vector with one dimension.", Value::Vector(vec![1.0])),
        case(t, "vector_small", "Three dimensions, one negative, one zero.", Value::Vector(vec![0.25, -1.5, 0.0])),
        case(t, "vector_largest", "2,048 dimensions, Firestore's most.", Value::Vector((0..2048).map(|n| f64::from(n) / 2048.0).collect())),
    ]
}

const FIELD_NAMES: &[&str] = &[
    "a.b",
    "a`b",
    "with space",
    " leading",
    "trailing ",
    "select",
    "from",
    "where",
    "order",
    "limit",
    "null",
    "true",
    "1digit",
    "dash-ed",
    "slash/ed",
    "back\\slash",
    "quote'd",
    "double\"d",
    "tab\there",
    "*",
    "[0]",
    "~tilde",
    "__almost_reserved",
    "ünïcödé",
    "日本語",
    "emoji🔥",
    "مفتاح",
    "UPPER",
    "upper",
];

fn names(_: &Ctx) -> Vec<Doc> {
    let mut awkward = Fields::new();
    for name in FIELD_NAMES {
        let _ = awkward.insert((*name).to_owned(), s(&format!("the field named {name:?}")));
    }
    let _ = awkward.insert("about".to_owned(), s("Field names that need backticks or escaping in a field path."));
    let long = "n".repeat(1500);
    let mut out = vec![
        Doc { path: "edge_names/awkward_fields".to_owned(), fields: awkward },
        doc(
            "edge_names/dotted_beside_nested".to_owned(),
            [
                ("a.b", s("the top-level field whose name contains a dot")),
                ("a", map([("b", s("the field b inside the map a")), ("c.d", map([("e", s("a dotted name inside a map"))]))])),
                ("about", s("`a.b` and a.b are different fields here; a field path must tell them apart.")),
            ],
        ),
        doc("edge_names/longest_field_name".to_owned(), [(long.as_str(), s("a 1,500-byte field name")), ("about", s("A field name at the 1,500-byte limit."))]),
    ];
    let ids = [
        ("with space", "A space in the ID."),
        (" padded ", "Leading and trailing spaces."),
        ("a.b", "A dot in the ID."),
        ("a%2Fb", "An encoded slash: percent signs are literal in IDs."),
        ("a+b", "A plus sign, which URLs read as a space."),
        ("a#b?c=d&e", "Characters that mean something in a URL."),
        ("UPPER", "Differs from `upper` only by case."),
        ("upper", "Differs from `UPPER` only by case."),
        ("0", "The ID 0."),
        ("00", "Not the same document as 0."),
        ("-1", "Looks like a negative number."),
        ("1e3", "Looks like a number in scientific form."),
        ("10", "Sorts before 9 as text."),
        ("9", "Sorts after 10 as text."),
        ("null", "The word null."),
        ("...", "Three dots (one or two alone are not allowed)."),
        ("日本語", "Japanese."),
        ("مرحبا", "Arabic, right to left."),
        ("emoji-🔥-🏕️", "Emoji."),
        ("é", "e with an acute accent as one code point."),
        ("e\u{301}", "e followed by a combining accent: looks the same as the one before, is not."),
        ("back`tick", "A backtick, which quotes names in SQL."),
        ("quote'and\"quote", "Both quote characters."),
        ("tab\there", "A tab inside the ID."),
    ];
    out.extend(ids.iter().map(|(id, about)| doc(format!("edge_ids/{id}"), [("about", s(about)), ("idBytes", int(id.len()))])));
    out.push(doc(format!("edge_ids/{}", "i".repeat(1500)), [("about", s("A document ID at the 1,500-byte limit.")), ("idBytes", int(1500))]));
    for collection in ["edge collection with spaces", "edge.dotted.collection", "edge-ünïcode-コレクション", "edge`backtick"] {
        out.push(doc(format!("{collection}/only"), [("about", s("A collection whose ID needs quoting in SQL."))]));
    }
    out
}

fn mixed(ctx: &Ctx) -> Vec<Doc> {
    (0..240_usize)
        .map(|number| {
            let mut rng = Rng::of("mixed", number);
            let half = i64::try_from(number / 24).unwrap_or(0);
            let (kind, v) = match number % 12 {
                0 => ("null", Value::Null),
                1 => ("boolean", Value::Boolean(rng.chance(500))),
                2 => ("integer", Value::Integer(half)),
                3 => ("double", Value::Double(crate::real(half) + 0.5)),
                4 => ("timestamp", time(NOW - rng.between(0, 900) * 86_400)),
                5 => ("string", s(rng.pick(&["apple", "Apple", "10", "9", "", "zebra", "éclair"]))),
                6 => ("bytes", Value::Bytes(vec![u8::try_from(rng.below(256)).unwrap_or(0); 1 + rng.below(4)])),
                7 => ("reference", ctx.reference(&format!("customers/cust_{:05}", rng.below(50)))),
                8 => ("geopoint", geo(crate::real(rng.between(-90, 90)), crate::real(rng.between(-180, 180)))),
                9 => ("array", Value::Array((0..rng.below(4)).map(int).collect())),
                10 => ("map", map([("k", int(rng.below(5)))])),
                _ => ("vector", Value::Vector(vec![rng.unit(), rng.unit()])),
            };
            doc(format!("edge_mixed/mix_{number:03}"), [("n", int(number)), ("kind", s(kind)), ("v", v)])
        })
        .collect()
}

fn large(_: &Ctx) -> Vec<Doc> {
    let mut many = Fields::new();
    for number in 0..4000_usize {
        let _ = many.insert(format!("f{number:04}"), int(number));
    }
    let _ = many.insert("about".to_owned(), s("Four thousand fields: more columns than a grid can show."));
    let mut wide = int(0);
    for level in 0..5_usize {
        let mut next = Fields::new();
        for key in 0..6_usize {
            let _ = next.insert(format!("l{level}k{key}"), wide.clone());
        }
        wide = Value::Map(next);
    }
    let mut out = vec![
        doc("edge_large/one_megabyte_string".to_owned(), [("about", s("One string of a million bytes; the document limit is 1,048,576.")), ("text", s(&"lorem ipsum ".repeat(83_333)))]),
        doc("edge_large/big_bytes".to_owned(), [("about", s("900,000 raw bytes.")), ("blob", Value::Bytes((0..900_000_u32).map(|n| u8::try_from(n % 251).unwrap_or(0)).collect()))]),
        Doc { path: "edge_large/four_thousand_fields".to_owned(), fields: many },
        doc("edge_large/long_array".to_owned(), [("about", s("An array of ten thousand numbers.")), ("numbers", Value::Array((0..10_000).map(int).collect()))]),
        doc("edge_large/wide_and_deep".to_owned(), [("about", s("A map six wide and five deep: 7,776 leaves.")), ("tree", wide)]),
        doc("edge_large/many_subcollections".to_owned(), [("about", s("A document with 120 subcollections, more than one page of collection IDs."))]),
    ];
    out.extend((0..120_usize).map(|number| doc(format!("edge_large/many_subcollections/sub_{number:03}/only"), [("n", int(number))])));
    out
}

fn phantoms(_: &Ctx) -> Vec<Doc> {
    let child = |path: &str| doc(path.to_owned(), [("note", s("My parent may not exist."))]);
    vec![
        doc("phantoms/README".to_owned(), [("about", s("`empty_alone` and `empty_with_children` exist with no fields. `missing_parent_1..3` and `missing_a` were never written; only documents below them exist."))]),
        doc("phantoms/empty_alone".to_owned(), []),
        doc("phantoms/empty_with_children".to_owned(), []),
        child("phantoms/empty_with_children/children/c1"),
        child("phantoms/empty_with_children/children/c2"),
        child("phantoms/missing_parent_1/children/c1"),
        child("phantoms/missing_parent_2/children/c1"),
        child("phantoms/missing_parent_2/children/c2"),
        child("phantoms/missing_parent_3/other/o1"),
        child("phantoms/missing_a/level/missing_b/leaf/l1"),
    ]
}
