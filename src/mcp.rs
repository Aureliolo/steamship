pub mod clean;
pub mod tools;

use std::io::{self, BufRead, Read as _};

use serde_json::{Map, Value, json};

use crate::cli;
use clean::{clean, report};
use tools::{FULL_ACCESS_HINT, FULL_ACCESS_INSTRUCTIONS, INSTRUCTIONS, Tool};

pub const LARGEST: usize = 1 << 20;
pub const MODERN: &str = "2026-07-28";
pub const LEGACY: [&str; 2] = ["2025-11-25", "2025-06-18"];

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const UNSUPPORTED_VERSION: i32 = -32022;

const META: &str = "_meta";
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const CACHED_FOR_MS: u32 = 3_600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Era {
    Legacy,
    Modern,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub id: Value,
    pub era: Era,
    pub tool: Tool,
    pub arguments: Map<String, Value>,
    pub progress: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    Reply(Value),
    Call(Call),
    Cancelled(Value),
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Done,
    Running,
    Cancelled,
    Refused,
    Failed,
    NeedsLogin,
    Unfinished,
    Limited,
}

impl State {
    pub const ALL: [Self; 8] = [
        Self::Done,
        Self::Running,
        Self::Cancelled,
        Self::Refused,
        Self::Failed,
        Self::NeedsLogin,
        Self::Unfinished,
        Self::Limited,
    ];

    #[must_use]
    pub fn of_exit(code: Option<i32>) -> Self {
        match code.and_then(|code| u8::try_from(code).ok()) {
            Some(0) => Self::Done,
            Some(cli::REFUSED) => Self::Refused,
            Some(cli::LOGIN) => Self::NeedsLogin,
            Some(cli::UNFINISHED) => Self::Unfinished,
            Some(cli::LIMITED) => Self::Limited,
            _ => Self::Failed,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Running => "running",
            Self::Cancelled => "cancelled",
            Self::Refused => "refused",
            Self::Failed => "failed",
            Self::NeedsLogin => "needs_login",
            Self::Unfinished => "unfinished",
            Self::Limited => "limited",
        }
    }

    const fn is_error(self) -> bool {
        !matches!(self, Self::Done | Self::Running | Self::Cancelled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub state: State,
    pub summary: String,
    pub report: Vec<String>,
    pub next: Option<String>,
    pub run: Option<String>,
    pub data: Option<Map<String, Value>>,
    pub answers: bool,
}

impl Outcome {
    #[must_use]
    pub const fn new(state: State, summary: String) -> Self {
        Self {
            state,
            summary,
            report: Vec::new(),
            next: None,
            run: None,
            data: None,
            answers: false,
        }
    }

    fn structured(&self) -> Value {
        let mut structured = Map::new();
        let mut put = |key: &str, value: Value| {
            drop(structured.insert(key.to_owned(), value));
        };
        put("state", self.state.name().into());
        put("summary", clean(&self.summary).replace('\n', " ").into());
        put("report", report(&self.report).into());
        if let Some(next) = &self.next {
            put("next", clean(next).into());
        }
        if let Some(run) = &self.run {
            put("run", clean(run).into());
        }
        if let Some(data) = &self.data {
            put("data", clean::value(&Value::Object(data.clone())));
        }
        Value::Object(structured)
    }
}

/// Reads one line, without its newline. A line past [`LARGEST`] is cut just over it, so that
/// [`Session::receive`] refuses it, and the rest of it is thrown away.
///
/// # Errors
/// When the input cannot be read.
pub fn read_line<R>(input: &mut R, line: &mut Vec<u8>) -> io::Result<bool>
where
    R: BufRead,
{
    line.clear();
    let most = u64::try_from(LARGEST).map_or(u64::MAX, |most| most.saturating_add(1));
    if (&mut *input).take(most).read_until(b'\n', line)? == 0 {
        return Ok(false);
    }
    if line.pop_if(|byte| *byte == b'\n').is_none() {
        let _: usize = input.skip_until(b'\n')?;
    }
    Ok(true)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Session {
    full_access: bool,
    opened: bool,
}

impl Session {
    #[must_use]
    pub const fn new(full_access: bool) -> Self {
        Self {
            full_access,
            opened: false,
        }
    }

    #[must_use]
    pub fn receive(&mut self, line: &[u8]) -> Incoming {
        if line.len() > LARGEST {
            return refuse(None, INVALID_REQUEST, "The line is over 1 MiB");
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            return Incoming::Nothing;
        }
        let Ok(message) = serde_json::from_slice::<Value>(line) else {
            return refuse(None, PARSE_ERROR, "The line is not JSON");
        };
        let Value::Object(message) = message else {
            let why = if message.is_array() {
                "Batches are not supported. Send one message on each line"
            } else {
                "A message is a JSON object"
            };
            return refuse(None, INVALID_REQUEST, why);
        };
        let id = message.get("id");
        let usable = id.filter(|id| is_id(id));
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            return if message.contains_key("result") || message.contains_key("error") {
                Incoming::Nothing
            } else {
                refuse(usable, INVALID_REQUEST, "The message has no method")
            };
        };
        if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return refuse(usable, INVALID_REQUEST, "\"jsonrpc\" is not \"2.0\"");
        }
        let params = message.get("params");
        let Some(id) = id else {
            return notification(method, params);
        };
        if !is_id(id) {
            return refuse(None, INVALID_REQUEST, "An id is a text or a whole number");
        }
        let empty = Map::new();
        let params = match params {
            None => &empty,
            Some(Value::Object(params)) => params,
            Some(_) => return refuse(Some(id), INVALID_PARAMS, "\"params\" is not an object"),
        };
        self.request(id, method, params)
    }

    fn request(&mut self, id: &Value, method: &str, params: &Map<String, Value>) -> Incoming {
        if method == "initialize" {
            return self.initialize(id, params);
        }
        let meta = params.get(META).and_then(Value::as_object);
        let era = if matches!(method, "server/discover" | "subscriptions/listen")
            || meta.is_some_and(|meta| {
                meta.contains_key(VERSION_KEY) || meta.contains_key(CAPABILITIES_KEY)
            }) {
            if let Some(refusal) = unmet(id, meta) {
                return refusal;
            }
            Era::Modern
        } else if self.opened || method == "ping" {
            Era::Legacy
        } else {
            return refuse(
                Some(id),
                INVALID_PARAMS,
                &format!("\"_meta\" has no \"{VERSION_KEY}\", and no initialize came first"),
            );
        };
        match (era, method) {
            (Era::Modern, "server/discover") => {
                Incoming::Reply(answer(id, era, discovery(self.instructions())))
            }
            (Era::Modern, "subscriptions/listen") => Incoming::Reply(acknowledged(id)),
            (Era::Legacy, "ping") => Incoming::Reply(answer(id, era, json!({}))),
            (_, "tools/list") if params.contains_key("cursor") => {
                refuse(Some(id), INVALID_PARAMS, "Unknown cursor. List without one")
            }
            (_, "tools/list") => Incoming::Reply(answer(id, era, listing(era, self.full_access))),
            (_, "tools/call") => call(id, era, params, self.full_access),
            _ => refuse(Some(id), METHOD_NOT_FOUND, "Method not found"),
        }
    }

    const fn instructions(self) -> &'static str {
        if self.full_access {
            FULL_ACCESS_INSTRUCTIONS
        } else {
            INSTRUCTIONS
        }
    }

    fn initialize(&mut self, id: &Value, params: &Map<String, Value>) -> Incoming {
        let Some(asked) = params.get("protocolVersion").and_then(Value::as_str) else {
            return refuse(
                Some(id),
                INVALID_PARAMS,
                "The handshake needs a \"protocolVersion\" text",
            );
        };
        self.opened = true;
        let [latest, _] = LEGACY;
        let version = LEGACY
            .into_iter()
            .find(|known| *known == asked)
            .unwrap_or(latest);
        Incoming::Reply(answer(
            id,
            Era::Legacy,
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": server(),
                "instructions": self.instructions(),
            }),
        ))
    }
}

#[must_use]
pub fn result(id: &Value, era: Era, outcome: &Outcome) -> Value {
    let structured = outcome.structured();
    answer(
        id,
        era,
        json!({
            "content": [{"type": "text", "text": structured.to_string()}],
            "structuredContent": structured,
            "isError": !outcome.answers && outcome.state.is_error(),
        }),
    )
}

#[must_use]
pub fn progress(token: &Value, seconds: u64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "notifications/progress",
        "params": {"progressToken": token, "progress": seconds, "message": clean(message)},
    })
}

fn is_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

fn notification(method: &str, params: Option<&Value>) -> Incoming {
    let named = params.and_then(|params| params.get("requestId"));
    match named {
        Some(id) if method == "notifications/cancelled" && is_id(id) => {
            Incoming::Cancelled(id.clone())
        }
        _ => Incoming::Nothing,
    }
}

fn unmet(id: &Value, meta: Option<&Map<String, Value>>) -> Option<Incoming> {
    let empty = Map::new();
    let given = meta.unwrap_or(&empty);
    let field = |key: &str| given.get(key);
    let missing = |key: &str| {
        Some(refuse(
            Some(id),
            INVALID_PARAMS,
            &format!("\"_meta\" has no \"{key}\""),
        ))
    };
    let Some(version) = field(VERSION_KEY).and_then(Value::as_str) else {
        return missing(VERSION_KEY);
    };
    if version != MODERN {
        let [latest, older] = LEGACY;
        return Some(Incoming::Reply(error(
            Some(id),
            UNSUPPORTED_VERSION,
            "Unsupported protocol version",
            Some(json!({"supported": [MODERN, latest, older], "requested": clean(version)})),
        )));
    }
    if !field(CAPABILITIES_KEY).is_some_and(Value::is_object) {
        return missing(CAPABILITIES_KEY);
    }
    None
}

fn call(id: &Value, era: Era, params: &Map<String, Value>, full_access: bool) -> Incoming {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return refuse(Some(id), INVALID_PARAMS, "tools/call needs a \"name\" text");
    };
    let Some(tool) = Tool::named(name, full_access) else {
        let instead = if !full_access && name == Tool::Command.name() {
            FULL_ACCESS_HINT.to_owned()
        } else {
            Tool::choices(full_access)
        };
        return refuse(
            Some(id),
            INVALID_PARAMS,
            &format!("Unknown tool: {}. {instead}", clean(name)),
        );
    };
    let arguments = match params.get("arguments") {
        None => Map::new(),
        Some(Value::Object(arguments)) => arguments.clone(),
        Some(_) => return refuse(Some(id), INVALID_PARAMS, "\"arguments\" is not an object"),
    };
    if let Err(why) = tool.check(&arguments, full_access) {
        return Incoming::Reply(result(id, era, &Outcome::new(State::Refused, why)));
    }
    let progress = params
        .get(META)
        .and_then(|meta| meta.get("progressToken"))
        .filter(|token| is_id(token))
        .cloned();
    Incoming::Call(Call {
        id: id.clone(),
        era,
        tool,
        arguments,
        progress,
    })
}

fn server() -> Value {
    json!({"name": "steamship", "title": "steamship", "version": env!("CARGO_PKG_VERSION")})
}

fn discovery(instructions: &str) -> Value {
    json!({
        "supportedVersions": [MODERN],
        "capabilities": {"tools": {}},
        "instructions": instructions,
        "ttlMs": CACHED_FOR_MS,
        "cacheScope": "private",
    })
}

fn listing(era: Era, full_access: bool) -> Value {
    let tools = tools::list(full_access);
    match era {
        Era::Legacy => json!({"tools": tools}),
        Era::Modern => json!({"tools": tools, "ttlMs": CACHED_FOR_MS, "cacheScope": "private"}),
    }
}

fn acknowledged(id: &Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "notifications/subscriptions/acknowledged",
        "params": {
            "_meta": {"io.modelcontextprotocol/subscriptionId": id},
            "notifications": {},
        },
    })
}

fn answer(id: &Value, era: Era, mut result: Value) -> Value {
    if era == Era::Modern
        && let Some(fields) = result.as_object_mut()
    {
        drop(fields.insert("resultType".to_owned(), "complete".into()));
        drop(fields.insert(
            META.to_owned(),
            json!({"io.modelcontextprotocol/serverInfo": server()}),
        ));
    }
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn refuse(id: Option<&Value>, code: i32, message: &str) -> Incoming {
    Incoming::Reply(error(id, code, message, None))
}

fn error(id: Option<&Value>, code: i32, message: &str, data: Option<Value>) -> Value {
    let mut failure = json!({"code": code, "message": message});
    if let Some(data) = data
        && let Some(fields) = failure.as_object_mut()
    {
        drop(fields.insert("data".to_owned(), data));
    }
    let mut reply = json!({"jsonrpc": "2.0", "error": failure});
    if let Some(id) = id
        && let Some(fields) = reply.as_object_mut()
    {
        drop(fields.insert("id".to_owned(), id.clone()));
    }
    reply
}

#[cfg(test)]
mod tests;
