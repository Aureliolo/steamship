#![no_main]
#![expect(
    clippy::panic,
    reason = "a panic is how a fuzz target reports what it found"
)]

use libfuzzer_sys::fuzz_target;
use steamship::likeness;

fuzz_target!(|data: &[u8]| {
    let (file, served) = data.split_at(data.len().checked_div(2).unwrap_or(0));
    match likeness::compare(file, served) {
        Ok(alike) if alike.differing > alike.compared => {
            panic!("more differ than compared: {alike:?}")
        }
        Err(why) if why.is_empty() => panic!("refused with no reason"),
        Ok(_) | Err(_) => {}
    }
});
