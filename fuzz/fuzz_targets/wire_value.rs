//! Any JSON is either refused or read as a Firestore value, never a panic; and a value that was
//! read encodes to JSON that reads back to the same encoding.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let Ok(value) = ef_value::decode_str(text) else {
        return;
    };
    let encoded = ef_value::encode(&value);
    let again = ef_value::decode(encoded.clone())
        .unwrap_or_else(|error| panic!("the encoding does not decode: {encoded}\n{error:?}"));
    assert_eq!(ef_value::encode(&again), encoded, "the encoding is not stable");
});
