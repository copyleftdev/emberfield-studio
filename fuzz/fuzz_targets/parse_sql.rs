//! Any text is either refused with diagnostics or read as a query, never a panic; and a query
//! that was read prints as text that reads back to the same print.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let Ok(query) = ef_query::parse(text) else {
        return;
    };
    let printed = query.to_sql();
    let again = ef_query::parse(&printed)
        .unwrap_or_else(|problems| panic!("the print does not parse: {printed}\n{problems:?}"));
    assert_eq!(again.to_sql(), printed, "the print is not stable");
    // What the app does with every parsed query before it runs.
    let _ = query.notes();
    let _ = ef_query::page_order(&query);
});
