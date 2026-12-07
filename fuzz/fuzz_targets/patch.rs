#![no_main]

#[path = "../../crates/gui/src/patch/parse.rs"]
mod patch;

libfuzzer_sys::fuzz_target!(|input: &[u8]| {
    if let Ok(text) = std::str::from_utf8(input) {
        let _ = patch::parse(text);
    }
});
