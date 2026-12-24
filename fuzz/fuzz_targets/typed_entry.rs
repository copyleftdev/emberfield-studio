//! Whatever is typed into a value box of the editor, for every type it offers, is either read
//! or refused with a message, never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;

const KINDS: [&str; 12] = [
    "string", "int64", "double", "boolean", "null", "timestamp", "bytes", "reference", "geopoint",
    "vector", "map", "array",
];
const ROOT: &str = "projects/p/databases/(default)/documents";

fuzz_target!(|text: &str| {
    for kind in KINDS {
        if let Ok(value) = ef_core::entry::parse(kind, text, ROOT) {
            // What the editor shows back for the value it just read.
            let _ = ef_core::entry::editable(&value, ROOT);
        }
    }
});
