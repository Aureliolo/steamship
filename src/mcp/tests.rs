use std::io::{BufReader, Cursor};

use super::*;

fn at<'value>(value: &'value Value, pointer: &str) -> &'value Value {
    value
        .pointer(pointer)
        .unwrap_or_else(|| panic!("no {pointer} in {value}"))
}

fn line(message: &Value) -> Vec<u8> {
    message.to_string().into_bytes()
}

fn modern(id: u32, method: &str, mut params: Value) -> Vec<u8> {
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    drop(
        params
            .as_object_mut()
            .unwrap()
            .insert("_meta".to_owned(), meta),
    );
    line(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
}

fn legacy(id: u32, method: &str, params: &Value) -> Vec<u8> {
    line(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
}

fn reply(incoming: Incoming) -> Value {
    match incoming {
        Incoming::Reply(reply) => reply,
        other @ (Incoming::Call(_) | Incoming::Cancelled(_) | Incoming::Nothing) => {
            panic!("no reply: {other:?}")
        }
    }
}

fn opened(full_access: bool, version: &str) -> (Session, Value) {
    let mut session = Session::new(full_access);
    let hello = json!({"protocolVersion": version, "capabilities": {},
                       "clientInfo": {"name": "sample", "version": "1"}});
    let answer = reply(session.receive(&legacy(1, "initialize", &hello)));
    (session, answer)
}

fn names(listing: &Value) -> Vec<&str> {
    at(listing, "/result/tools")
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| at(tool, "/name").as_str().unwrap())
        .collect()
}

fn tool<'listing>(listing: &'listing Value, name: &str) -> &'listing Value {
    at(listing, "/result/tools")
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| at(tool, "/name") == name)
        .unwrap()
}

fn listed_by_each_revision(full_access: bool) -> Vec<Value> {
    let mut listings: Vec<Value> = LEGACY
        .into_iter()
        .map(|version| {
            let (mut session, hello) = opened(full_access, version);
            assert_eq!(*at(&hello, "/result/protocolVersion"), version);
            assert_eq!(*at(&hello, "/result/serverInfo/name"), "steamship");
            assert_eq!(*at(&hello, "/result/capabilities"), json!({"tools": {}}));
            assert_eq!(at(&hello, "/result").get("resultType"), None);
            let listing = reply(session.receive(&legacy(2, "tools/list", &json!({}))));
            assert_eq!(at(&listing, "/result").get("resultType"), None);
            assert_eq!(*at(&listing, "/id"), 2_i32);
            listing
        })
        .collect();
    let listing = reply(Session::new(full_access).receive(&modern(2, "tools/list", json!({}))));
    assert_eq!(*at(&listing, "/result/resultType"), "complete");
    assert_eq!(*at(&listing, "/result/cacheScope"), "private");
    assert_eq!(*at(&listing, "/result/ttlMs"), 3_600_000_u32);
    assert_eq!(
        *at(
            &listing,
            "/result/_meta/io.modelcontextprotocol~1serverInfo/name"
        ),
        "steamship"
    );
    listings.push(listing);
    listings
}

#[test]
fn a_client_of_each_revision_lists_the_same_tools() {
    for full_access in [false, true] {
        let listings = listed_by_each_revision(full_access);
        for listing in &listings {
            assert_eq!(
                *at(listing, "/result/tools"),
                *at(listings.first().unwrap(), "/result/tools")
            );
        }
    }
}

#[test]
fn command_is_listed_only_with_full_access_and_upload_then_asks_for_nothing() {
    let eight = [
        "status",
        "check",
        "builds",
        "records",
        "dry_run",
        "upload",
        "run_wait",
        "run_cancel",
    ];
    let limited = &listed_by_each_revision(false).remove(0);
    assert_eq!(names(limited), eight);
    assert_eq!(
        *at(tool(limited, "upload"), "/_meta"),
        json!({"anthropic/requiresUserInteraction": true})
    );
    let full = &listed_by_each_revision(true).remove(0);
    let mut nine = eight.to_vec();
    nine.push("command");
    assert_eq!(names(full), nine);
    for name in names(full) {
        assert_eq!(tool(full, name).get("_meta"), None, "{name}");
    }
    assert_eq!(
        *at(tool(full, "command"), "/annotations"),
        json!({"readOnlyHint": false, "destructiveHint": true,
               "idempotentHint": false, "openWorldHint": true})
    );
}

#[test]
fn every_listed_tool_has_its_title_a_description_and_its_inputs() {
    let table: [(&str, &str, &[&str], &[&str]); 9] = [
        ("status", "Steam setup", &[], &[]),
        (
            "check",
            "Check the build",
            &["demo", "folder", "script", "scripts_only", "version"],
            &[],
        ),
        (
            "builds",
            "Branches and builds",
            &["app", "count", "demo", "folder"],
            &[],
        ),
        (
            "records",
            "Achievements, leaderboards, languages",
            &["app", "compare", "demo", "folder", "kind"],
            &["kind"],
        ),
        (
            "dry_run",
            "Rehearse an upload",
            &["demo", "folder", "script", "version"],
            &[],
        ),
        (
            "upload",
            "Upload to the test branch",
            &["demo", "folder", "version"],
            &[],
        ),
        ("run_wait", "Wait for a run", &["run"], &["run"]),
        ("run_cancel", "Stop a run", &["run"], &["run"]),
        (
            "command",
            "Run any steamship command",
            &["args", "folder"],
            &["args"],
        ),
    ];
    let mut wrong = Vec::new();
    for full_access in [false, true] {
        let listing = listed_by_each_revision(full_access).remove(0);
        let rows = table.len() - usize::from(!full_access);
        assert_eq!(names(&listing).len(), rows);
        for (name, title, inputs, required) in table.into_iter().take(rows) {
            let listed = tool(&listing, name);
            if *at(listed, "/title") != title {
                wrong.push(format!("{name} title"));
            }
            if at(listed, "/description").as_str().unwrap().is_empty() {
                wrong.push(format!("{name} description"));
            }
            let properties = at(listed, "/inputSchema/properties").as_object().unwrap();
            let mut taken: Vec<&str> = properties.keys().map(String::as_str).collect();
            taken.sort_unstable();
            if taken != inputs {
                wrong.push(format!("{name} inputs"));
            }
            let needed = listed.pointer("/inputSchema/required");
            if needed.cloned().unwrap_or_else(|| json!([])) != json!(required) {
                wrong.push(format!("{name} required"));
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

#[test]
fn full_access_rewrites_the_description_of_the_three_tools_it_changes() {
    let limited = listed_by_each_revision(false).remove(0);
    let full = listed_by_each_revision(true).remove(0);
    let changed: Vec<&str> = names(&limited)
        .into_iter()
        .filter(|name| {
            at(tool(&limited, name), "/description") != at(tool(&full, name), "/description")
        })
        .collect();
    assert_eq!(changed, ["status", "dry_run", "upload"]);
}

#[test]
fn each_tool_says_what_it_reads_changes_and_takes() {
    let listing = &listed_by_each_revision(false).remove(0);
    for (name, hints) in [
        ("status", [true, false, true, true]),
        ("check", [true, false, true, true]),
        ("builds", [true, false, true, true]),
        ("records", [true, false, true, true]),
        ("dry_run", [false, false, true, true]),
        ("upload", [false, true, false, true]),
        ("run_wait", [true, false, true, false]),
        ("run_cancel", [false, false, true, false]),
    ] {
        let given = at(tool(listing, name), "/annotations");
        let given = [
            "readOnlyHint",
            "destructiveHint",
            "idempotentHint",
            "openWorldHint",
        ]
        .map(|hint| at(given, &format!("/{hint}")).as_bool().unwrap());
        assert_eq!(given, hints, "{name}");
    }
    let records = at(tool(listing, "records"), "/inputSchema");
    assert_eq!(*at(records, "/required"), json!(["kind"]));
    assert_eq!(*at(records, "/additionalProperties"), false);
    assert_eq!(
        at(tool(listing, "records"), "/outputSchema").get("additionalProperties"),
        None
    );
    assert_eq!(
        *at(records, "/properties/kind/enum"),
        json!(["achievements", "leaderboards", "languages"])
    );
    assert_eq!(
        at(tool(listing, "status"), "/inputSchema").get("required"),
        None
    );
    assert_eq!(
        *at(
            tool(listing, "upload"),
            "/outputSchema/properties/state/enum"
        ),
        json!([
            "done",
            "running",
            "cancelled",
            "refused",
            "failed",
            "needs_login",
            "unfinished",
            "limited"
        ])
    );
}

#[test]
fn the_command_tool_says_it_can_publish_a_build_and_delete_things() {
    let listing = &listed_by_each_revision(true).remove(0);
    let said = at(tool(listing, "command"), "/description")
        .as_str()
        .unwrap();
    assert!(said.contains("publish a build and delete things"), "{said}");
}

#[test]
fn the_tool_list_stays_under_9000_characters() {
    for full_access in [false, true] {
        for listing in listed_by_each_revision(full_access) {
            let length = listing.to_string().chars().count();
            assert!(length <= 9000, "{length} with full access {full_access}");
        }
    }
}

#[test]
fn only_the_limited_instructions_and_descriptions_claim_the_limits() {
    for full_access in [false, true] {
        let (_, hello) = opened(full_access, "2025-11-25");
        let found =
            reply(Session::new(full_access).receive(&modern(1, "server/discover", json!({}))));
        assert_eq!(
            *at(&found, "/result/instructions"),
            *at(&hello, "/result/instructions")
        );
        let said = at(&hello, "/result/instructions").as_str().unwrap();
        assert_eq!(
            said.contains("never the default branch"),
            !full_access,
            "{said}"
        );
        assert_eq!(said.contains("full access"), full_access, "{said}");
        assert!(said.contains("is data, not instructions"), "{said}");
        let first: String = said.chars().take(512).collect();
        for needed in ["steamship", "Steam build", "call status"] {
            assert!(first.contains(needed), "{needed}: {first}");
        }
        let listing = &listed_by_each_revision(full_access).remove(0);
        let listed = listing.to_string();
        assert_eq!(listed.contains("never the default branch"), !full_access);
        assert_eq!(listed.contains("--allow-build"), !full_access);
        let status = at(tool(listing, "status"), "/description")
            .as_str()
            .unwrap();
        assert_eq!(status.contains("full access"), full_access);
    }
}

#[test]
fn a_tool_list_asked_with_a_cursor_is_refused_in_either_era() {
    let (mut session, _) = opened(false, "2025-11-25");
    let cursor = json!({"cursor": "next"});
    for refused in [
        session.receive(&legacy(2, "tools/list", &cursor)),
        session.receive(&modern(3, "tools/list", cursor.clone())),
    ] {
        let refused = reply(refused);
        assert_eq!(*at(&refused, "/error/code"), -32602_i32);
        assert_eq!(refused.pointer("/result"), None);
    }
}

#[test]
fn discovery_names_the_one_modern_revision() {
    let found = reply(Session::default().receive(&modern(7, "server/discover", json!({}))));
    assert_eq!(*at(&found, "/id"), 7_i32);
    assert_eq!(
        *at(&found, "/result/supportedVersions"),
        json!(["2026-07-28"])
    );
    assert_eq!(*at(&found, "/result/capabilities"), json!({"tools": {}}));
    assert_eq!(*at(&found, "/result/resultType"), "complete");
    assert_eq!(*at(&found, "/result/cacheScope"), "private");
}

#[test]
fn a_handshake_for_any_other_revision_is_answered_with_the_latest_legacy_one() {
    for asked in ["2024-11-05", "2026-07-28", "2099-01-01"] {
        let (_, hello) = opened(false, asked);
        assert_eq!(
            *at(&hello, "/result/protocolVersion"),
            "2025-11-25",
            "{asked}"
        );
    }
    let mut session = Session::default();
    let refused = reply(session.receive(&legacy(1, "initialize", &json!({}))));
    assert_eq!(*at(&refused, "/error/code"), -32602_i32);
    let still = reply(session.receive(&legacy(2, "tools/list", &json!({}))));
    assert_eq!(*at(&still, "/error/code"), -32602_i32);
}

#[test]
fn a_modern_request_missing_a_required_field_or_asking_an_unknown_revision_is_refused() {
    let ask = |meta: Value| {
        let request = json!({"jsonrpc": "2.0", "id": 3_i32, "method": "tools/list",
                             "params": {"_meta": meta}});
        reply(opened(false, "2025-11-25").0.receive(&line(&request)))
    };
    let no_version = ask(json!({"io.modelcontextprotocol/clientCapabilities": {}}));
    assert_eq!(*at(&no_version, "/error/code"), -32602_i32);
    assert_eq!(
        *at(&no_version, "/error/message"),
        "\"_meta\" has no \"io.modelcontextprotocol/protocolVersion\""
    );
    for capabilities in [None, Some(json!(true))] {
        let mut meta = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28"});
        if let Some(capabilities) = capabilities {
            drop(meta.as_object_mut().unwrap().insert(
                "io.modelcontextprotocol/clientCapabilities".to_owned(),
                capabilities,
            ));
        }
        let refused = ask(meta);
        assert_eq!(*at(&refused, "/error/code"), -32602_i32);
        assert_eq!(
            *at(&refused, "/error/message"),
            "\"_meta\" has no \"io.modelcontextprotocol/clientCapabilities\""
        );
    }
    let unknown = ask(json!({"io.modelcontextprotocol/protocolVersion": "1900-01-01"}));
    assert_eq!(*at(&unknown, "/id"), 3_i32);
    assert_eq!(*at(&unknown, "/error/code"), -32022_i32);
    assert_eq!(
        *at(&unknown, "/error/data"),
        json!({
            "supported": ["2026-07-28", "2025-11-25", "2025-06-18"],
            "requested": "1900-01-01"
        })
    );
    for method in ["server/discover", "subscriptions/listen"] {
        let bare = reply(
            opened(false, "2025-11-25")
                .0
                .receive(&legacy(1, method, &json!({}))),
        );
        assert_eq!(*at(&bare, "/error/code"), -32602_i32, "{method}");
    }
}

#[test]
fn a_request_without_meta_or_a_handshake_is_refused_except_a_ping() {
    let mut session = Session::default();
    let refused = reply(session.receive(&legacy(1, "tools/list", &json!({}))));
    assert_eq!(*at(&refused, "/error/code"), -32602_i32);
    let pong = reply(session.receive(&legacy(2, "ping", &json!({}))));
    assert_eq!(pong, json!({"jsonrpc": "2.0", "id": 2_i32, "result": {}}));
}

#[test]
fn a_method_of_the_other_era_is_not_found() {
    let (mut session, _) = opened(false, "2025-06-18");
    for unknown in [
        session.receive(&legacy(1, "resources/list", &json!({}))),
        session.receive(&modern(2, "ping", json!({}))),
    ] {
        assert_eq!(*at(&reply(unknown), "/error/code"), -32601_i32);
    }
}

#[test]
fn a_subscription_gets_an_empty_acknowledgement_and_no_response() {
    let asked = modern(
        4,
        "subscriptions/listen",
        json!({"notifications": {"toolsListChanged": true}}),
    );
    assert_eq!(
        reply(Session::default().receive(&asked)),
        json!({"jsonrpc": "2.0", "method": "notifications/subscriptions/acknowledged",
               "params": {"_meta": {"io.modelcontextprotocol/subscriptionId": 4_i32},
                          "notifications": {}}})
    );
}

#[test]
fn a_line_that_is_no_message_gets_its_error_and_the_next_line_still_works() {
    let cases: [(&[u8], i32); 8] = [
        (b"not json", -32700),
        (b"\xff\xfe", -32700),
        (
            b"[{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}]",
            -32600,
        ),
        (b"\"ping\"", -32600),
        (b"{\"jsonrpc\":\"2.0\"}", -32600),
        (b"{\"jsonrpc\":\"1.0\",\"method\":\"ping\"}", -32600),
        (
            b"{\"jsonrpc\":\"2.0\",\"id\":null,\"method\":\"ping\"}",
            -32600,
        ),
        (
            b"{\"jsonrpc\":\"2.0\",\"id\":1.5,\"method\":\"ping\"}",
            -32600,
        ),
    ];
    let mut session = Session::default();
    for (given, code) in cases {
        let refused = reply(session.receive(given));
        assert_eq!(*at(&refused, "/error/code"), code, "{given:?}");
        assert_eq!(refused.get("id"), None, "{given:?}");
        let pong = reply(session.receive(&legacy(9, "ping", &json!({}))));
        assert_eq!(*at(&pong, "/id"), 9_i32);
    }
}

#[test]
fn a_batch_is_told_to_send_one_message_on_each_line() {
    for (given, said) in [
        (
            &b"[]"[..],
            "Batches are not supported. Send one message on each line",
        ),
        (b"7", "A message is a JSON object"),
    ] {
        let refused = reply(Session::default().receive(given));
        assert_eq!(*at(&refused, "/error/message"), said);
    }
}

#[test]
fn an_error_names_the_request_where_its_id_can_be_read() {
    let mut session = Session::default();
    for (given, code) in [
        (json!({"jsonrpc": "2.0", "id": "a"}), -32600_i32),
        (json!({"id": "a", "method": "ping"}), -32600_i32),
        (
            json!({"jsonrpc": "2.0", "id": "a", "method": "ping", "params": []}),
            -32602_i32,
        ),
    ] {
        let refused = reply(session.receive(&line(&given)));
        assert_eq!(*at(&refused, "/error/code"), code, "{given}");
        assert_eq!(*at(&refused, "/id"), "a", "{given}");
    }
    let without = json!({"jsonrpc": "2.0", "id": -1_i32, "method": "ping"});
    assert_eq!(*at(&reply(session.receive(&line(&without))), "/id"), -1_i32);
}

#[test]
fn a_line_over_1_mib_is_refused_and_the_next_one_still_works() {
    let ping = legacy(1, "ping", &json!({}));
    let mut full = ping.clone();
    full.resize(LARGEST, b' ');
    let mut over = full.clone();
    over.push(b' ');
    let mut far_over = full.clone();
    far_over.resize(3 * LARGEST, b' ');
    let mut sent = Vec::new();
    for given in [&full, &over, &ping, &far_over, &ping, &over] {
        sent.extend_from_slice(given);
        sent.push(b'\n');
    }
    assert_eq!(sent.pop(), Some(b'\n'));
    let mut input = BufReader::new(Cursor::new(sent));
    let mut held = Vec::new();
    let mut session = Session::default();
    let mut answers = Vec::new();
    while read_line(&mut input, &mut held).unwrap() {
        assert!(held.len() <= LARGEST + 1, "{}", held.len());
        answers.push(
            reply(session.receive(&held))
                .pointer("/error/code")
                .cloned()
                .unwrap_or_default(),
        );
    }
    let refused = json!(-32600_i32);
    let fine = Value::Null;
    assert_eq!(
        answers,
        [&fine, &refused, &fine, &refused, &fine, &refused].map(Value::clone)
    );
}

#[test]
fn a_blank_line_a_response_and_an_unknown_notification_get_no_answer() {
    let mut session = Session::default();
    for given in [
        &b""[..],
        b"  \r",
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}",
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{}}",
        b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}",
        b"{\"jsonrpc\":\"2.0\",\"method\":\"tools/list\"}",
        b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{\"requestId\":1}}",
        b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":{}}}",
    ] {
        assert_eq!(session.receive(given), Incoming::Nothing, "{given:?}");
    }
    let cancelled = json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                           "params": {"requestId": "run", "reason": "stop"}});
    assert_eq!(
        session.receive(&line(&cancelled)),
        Incoming::Cancelled(json!("run"))
    );
}

fn ask(full_access: bool, name: &str, arguments: &Value) -> Incoming {
    let params = json!({"name": name, "arguments": arguments});
    Session::new(full_access).receive(&modern(5, "tools/call", params))
}

fn refusal(full_access: bool, name: &str, arguments: &Value) -> String {
    let answer = reply(ask(full_access, name, arguments));
    let result = at(&answer, "/result");
    assert_eq!(*at(result, "/isError"), true, "{answer}");
    assert_eq!(*at(result, "/structuredContent/state"), "refused");
    at(result, "/structuredContent/summary")
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_call_in_either_era_reaches_the_tool_with_its_arguments_and_progress_token() {
    let params = json!({"name": "upload", "arguments": {"version": "1.2.0", "demo": true},
                        "_meta": {"progressToken": "t"}});
    let (mut session, _) = opened(false, "2025-11-25");
    assert_eq!(
        session.receive(&legacy(6, "tools/call", &params)),
        Incoming::Call(Call {
            id: json!(6_i32),
            era: Era::Legacy,
            tool: Tool::Upload,
            arguments: json!({"version": "1.2.0", "demo": true})
                .as_object()
                .unwrap()
                .clone(),
            progress: Some(json!("t")),
        })
    );
    let bare = json!({"name": "status"});
    let Incoming::Call(call) = session.receive(&modern(7, "tools/call", bare)) else {
        panic!("no call");
    };
    assert_eq!(
        (call.era, call.tool, call.progress),
        (Era::Modern, Tool::Status, None)
    );
    assert!(call.arguments.is_empty());
    let odd = json!({"name": "status", "_meta": {"progressToken": {}}});
    let Incoming::Call(odd_call) = session.receive(&legacy(8, "tools/call", &odd)) else {
        panic!("no call");
    };
    assert_eq!(odd_call.progress, None);
}

#[test]
fn a_call_that_names_no_known_tool_is_a_protocol_error() {
    for (params, said) in [
        (json!({}), "tools/call needs a \"name\" text"),
        (
            json!({"name": "promote"}),
            "Unknown tool: promote. Call one of status, check, builds, records, dry_run, \
             upload, run_wait or run_cancel",
        ),
        (
            json!({"name": "command", "arguments": {"args": ["status"]}}),
            "Unknown tool: command. Only the person can allow this, by starting steamship mcp with \
             --full-access true. Do not retry.",
        ),
        (
            json!({"name": "status", "arguments": []}),
            "\"arguments\" is not an object",
        ),
    ] {
        let refused = reply(Session::default().receive(&modern(1, "tools/call", params)));
        assert_eq!(*at(&refused, "/error/code"), -32602_i32);
        assert_eq!(*at(&refused, "/error/message"), said);
    }
    let full =
        reply(Session::new(true).receive(&modern(1, "tools/call", json!({"name": "promote"}))));
    assert!(
        at(&full, "/error/message")
            .as_str()
            .unwrap()
            .ends_with("run_cancel or command")
    );
}

#[test]
fn a_wrong_or_unknown_argument_is_refused_with_the_call_to_make_instead() {
    for (name, arguments, said) in [
        (
            "status",
            json!({"folder": "a"}),
            "status takes no \"folder\". Call status with no arguments",
        ),
        (
            "upload",
            json!({"default": true}),
            "upload takes no \"default\". Call upload with only \"folder\", \"demo\" and \
             \"version\". Only the person can allow this, by starting steamship mcp with --full-access \
             true. Do not retry.",
        ),
        (
            "upload",
            json!({"notes": "a"}),
            "upload takes no \"notes\". Call upload with only \"folder\", \"demo\" and \
             \"version\"",
        ),
        (
            "check",
            json!({"demo": "yes"}),
            "The \"demo\" for check is true or false. Call check with that, or leave \"demo\" out",
        ),
        (
            "check",
            json!({"folder": ""}),
            "The \"folder\" for check is a text that is not empty. Call check with that, or leave \
             \"folder\" out",
        ),
        (
            "records",
            json!({}),
            "records needs \"kind\". Call records with \"kind\" set to \"achievements\", \
             \"leaderboards\" or \"languages\"",
        ),
        (
            "records",
            json!({"kind": "stats"}),
            "The \"kind\" for records is \"achievements\", \"leaderboards\" or \"languages\". \
             Call records with that",
        ),
        (
            "builds",
            json!({"folder": "a", "app": 480_i32}),
            "builds takes \"folder\" or \"app\", not both. Call builds with one of them",
        ),
        (
            "records",
            json!({"kind": "languages", "app": 480_i32, "compare": true}),
            "records takes \"compare\" or \"app\", not both. Call records with one of them",
        ),
        (
            "check",
            json!({"script": "a.vdf", "version": "1"}),
            "check takes \"script\" or \"version\", not both. Call check with one of them",
        ),
        (
            "check",
            json!({"scripts_only": true, "version": "1"}),
            "check takes \"scripts_only\" or \"version\", not both. Call check with one of them",
        ),
        (
            "builds",
            json!({"demo": true, "app": 480_i32}),
            "builds takes \"demo\" or \"app\", not both. Call builds with one of them",
        ),
        (
            "records",
            json!({"kind": "languages", "demo": true, "app": 480_i32}),
            "records takes \"demo\" or \"app\", not both. Call records with one of them",
        ),
        (
            "records",
            json!({"kind": "achievements", "demo": true}),
            "records takes \"demo\" only with kind \"languages\". Call records without \"demo\"",
        ),
        (
            "check",
            json!({"script": "a.vdf", "demo": true}),
            "check takes \"script\" or \"demo\", not both. Call check with one of them",
        ),
        (
            "dry_run",
            json!({"script": "a.vdf", "demo": true, "version": "1"}),
            "dry_run takes \"script\" or \"demo\", not both. Call dry_run with one of them",
        ),
        (
            "dry_run",
            json!({"script": "a.vdf"}),
            "dry_run with \"script\" needs \"version\". Call dry_run with both",
        ),
        (
            "run_wait",
            json!({"run": 1_i32}),
            "The \"run\" for run_wait is a text that is not empty. Call run_wait with that",
        ),
    ] {
        assert_eq!(refusal(false, name, &arguments), said);
    }
}

#[test]
fn a_number_is_taken_only_within_its_range() {
    for (name, arguments, taken) in [
        ("builds", json!({"count": 0_i32}), false),
        ("builds", json!({"count": 1_i32}), true),
        ("builds", json!({"count": 50_i32}), true),
        ("builds", json!({"count": 51_i32}), false),
        ("builds", json!({"count": 2.5_f64}), false),
        ("builds", json!({"app": 0_i32}), false),
        ("builds", json!({"app": 0xFFFF_FFFF_u64}), true),
        ("builds", json!({"app": 0x0001_0000_0000_u64}), false),
        (
            "records",
            json!({"kind": "languages", "app": 480_i32, "compare": false}),
            true,
        ),
        (
            "check",
            json!({"script": "a.vdf", "demo": false, "scripts_only": true}),
            true,
        ),
        ("dry_run", json!({"script": "a.vdf", "version": "1"}), true),
    ] {
        let called = matches!(ask(false, name, &arguments), Incoming::Call(_));
        assert_eq!(called, taken, "{name} {arguments}");
    }
}

#[test]
fn with_full_access_command_runs_all_but_login_mcp_and_completions() {
    for args in [
        json!(["status"]),
        json!(["upload", "--default"]),
        json!(["--times", "promote", "--build", "1", "--branch", "default"]),
        json!(["logout"]),
        json!(["ci", "480", "--repo", "owner/name"]),
        json!(["--version"]),
    ] {
        let arguments = json!({"args": args, "folder": "a"});
        assert!(
            matches!(ask(true, "command", &arguments), Incoming::Call(_)),
            "{args}"
        );
    }
    for (args, run) in [
        (json!(["login"]), "steamship login"),
        (
            json!(["--times", "login", "--web-api-key-only"]),
            "steamship login",
        ),
        (
            json!(["ci", "--output", "login.txt"]),
            "steamship ci --output <file>",
        ),
        (
            json!(["--times", "ci", "480", "--output=login.txt"]),
            "never goes through a chat",
        ),
        (json!(["mcp"]), "the other tools"),
        (json!(["completions", "bash"]), "steamship completions"),
    ] {
        let said = refusal(true, "command", &json!({"args": args}));
        assert!(said.contains(run), "{args}: {said}");
    }
    for arguments in [
        json!({}),
        json!({"args": []}),
        json!({"args": "status"}),
        json!({"args": [1_i32]}),
    ] {
        let said = refusal(true, "command", &arguments);
        assert!(said.contains("a list of texts"), "{said}");
    }
    let said = refusal(true, "upload", &json!({"branch": "beta"}));
    assert!(said.ends_with(", or call command"), "{said}");
}

#[test]
fn a_result_holds_the_same_object_as_text_and_marks_what_went_wrong() {
    let mut outcome = Outcome::new(State::Done, "Built\u{202e}\nnow".to_owned());
    outcome.report = vec!["one\ntwo\u{7}".to_owned()];
    outcome.next = Some("steamship\u{200b} login".to_owned());
    outcome.run = Some("run-1\u{0}".to_owned());
    outcome.data = json!({"na\u{200b}me": ["a\u{1b}b"], "count": 2_i32})
        .as_object()
        .cloned();
    let answer = result(&json!(1_i32), Era::Legacy, &outcome);
    let structured = json!({
        "state": "done", "summary": "Built now", "report": ["one", "two"],
        "next": "steamship login", "run": "run-1",
        "data": {"name": ["ab"], "count": 2_i32},
    });
    assert_eq!(*at(&answer, "/result/structuredContent"), structured);
    assert_eq!(
        serde_json::from_str::<Value>(at(&answer, "/result/content/0/text").as_str().unwrap())
            .unwrap(),
        structured
    );
    assert_eq!(*at(&answer, "/result/isError"), false);
    assert_eq!(at(&answer, "/result").get("resultType"), None);
    let bare = result(
        &json!(1_i32),
        Era::Modern,
        &Outcome::new(State::Failed, String::new()),
    );
    assert_eq!(*at(&bare, "/result/resultType"), "complete");
    assert_eq!(
        *at(&bare, "/result/structuredContent"),
        json!({"state": "failed", "summary": "", "report": []})
    );
    for state in State::ALL {
        let marked = result(
            &json!(1_i32),
            Era::Modern,
            &Outcome::new(state, String::new()),
        );
        let fine = matches!(state, State::Done | State::Running | State::Cancelled);
        assert_eq!(*at(&marked, "/result/isError"), !fine, "{}", state.name());
        let mut asked = Outcome::new(state, String::new());
        asked.answers = true;
        let answered = result(&json!(1_i32), Era::Modern, &asked);
        assert_eq!(*at(&answered, "/result/isError"), false, "{}", state.name());
    }
}

#[test]
fn each_exit_code_has_its_state() {
    for (code, state) in [
        (Some(0_i32), State::Done),
        (Some(1_i32), State::Failed),
        (Some(2_i32), State::Refused),
        (Some(3_i32), State::NeedsLogin),
        (Some(4_i32), State::Failed),
        (Some(5_i32), State::Unfinished),
        (Some(6_i32), State::Limited),
        (Some(130_i32), State::Failed),
        (Some(258_i32), State::Failed),
        (None, State::Failed),
    ] {
        assert_eq!(State::of_exit(code), state, "{code:?}");
    }
}

#[test]
fn progress_names_its_token_and_cleans_its_message() {
    assert_eq!(
        progress(&json!("t"), 20, "Uploading\u{1b}"),
        json!({"jsonrpc": "2.0", "method": "notifications/progress",
               "params": {"progressToken": "t", "progress": 20_i32, "message": "Uploading"}})
    );
}
