//! The UI bundle's entry point; trunk builds this binary to WebAssembly.

#![forbid(unsafe_code)]

fn main() {
    ef_ui::mount();
}
