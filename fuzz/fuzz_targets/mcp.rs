#![no_main]

use libfuzzer_sys::fuzz_target;
use steamship::mcp::{self, Incoming, Outcome, Session, State};

fuzz_target!(|data: &[u8]| {
    for full_access in [false, true] {
        let mut session = Session::new(full_access);
        let mut input = data;
        let mut line = Vec::new();
        while matches!(mcp::read_line(&mut input, &mut line), Ok(true)) {
            match session.receive(&line) {
                Incoming::Reply(reply) => {
                    assert!(reply.is_object(), "a reply that is no object: {reply}");
                    assert!(!reply.to_string().contains('\n'), "a reply over two lines");
                }
                Incoming::Call(call) => {
                    let sent = String::from_utf8_lossy(&line).into_owned();
                    let mut outcome = Outcome::new(State::Done, sent.clone());
                    outcome.report = vec![sent];
                    outcome.data = Some(call.arguments);
                    let answer = mcp::result(&call.id, call.era, &outcome).to_string();
                    if let Some(hidden) = answer.chars().find(|character| {
                        matches!(character, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}')
                    }) {
                        let found = u32::from(hidden);
                        // The id is the client's own and goes back as it came.
                        assert!(
                            call.id.to_string().contains(hidden),
                            "{found:x} reached a result"
                        );
                    }
                }
                Incoming::Cancelled(_) | Incoming::Nothing => {}
            }
        }
    }
});
