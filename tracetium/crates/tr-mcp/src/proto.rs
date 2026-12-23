//! JSON-RPC 2.0 framing of the Model Context Protocol's stdio transport: one JSON object per line, no embedded
//! newlines, UTF-8. Batches (arrays) are refused – the protocol revisions this server speaks do not use them.

use serde_json::{json, Value};

/// Protocol revisions this server can speak, newest first. `initialize` answers with the client's revision when it is
/// listed here, else with the newest one (the client then decides whether it can go on).
pub const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// Longest request line taken (bytes). A longer line is answered with a parse error and dropped.
pub const MAX_LINE: usize = 4 * 1024 * 1024;

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;

/// One line from the client.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// A request: the answer must carry the same `id` (string or number, kept as sent).
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    /// A notification: never answered.
    Notification { method: String, params: Value },
    /// A response to something the server asked – this server asks nothing, so it is ignored.
    Response,
    /// Not a valid message: the error response to send (already a complete line).
    Invalid(String),
}

/// Parse one line. Empty lines give `None` (ignored).
pub fn parse(line: &str) -> Option<Incoming> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.trim().is_empty() {
        return None;
    }
    if line.len() > MAX_LINE {
        return Some(Incoming::Invalid(error(
            &Value::Null,
            PARSE_ERROR,
            &format!("line longer than {MAX_LINE} bytes"),
        )));
    }
    let v: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(Incoming::Invalid(error(
                &Value::Null,
                PARSE_ERROR,
                &format!("not JSON: {e}"),
            )))
        }
    };
    let Some(o) = v.as_object() else {
        let what = if v.is_array() {
            "batches are not supported – send one message per line"
        } else {
            "a message must be a JSON object"
        };
        return Some(Incoming::Invalid(error(
            &Value::Null,
            INVALID_REQUEST,
            what,
        )));
    };
    let id = o.get("id").cloned();
    let id_ok = |i: &Value| i.is_string() || i.is_number();
    if o.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(Incoming::Invalid(error(
            id.as_ref().filter(|i| id_ok(i)).unwrap_or(&Value::Null),
            INVALID_REQUEST,
            "\"jsonrpc\" must be \"2.0\"",
        )));
    }
    let Some(method) = o.get("method").and_then(Value::as_str) else {
        if o.contains_key("result") || o.contains_key("error") {
            return Some(Incoming::Response);
        }
        return Some(Incoming::Invalid(error(
            id.as_ref().filter(|i| id_ok(i)).unwrap_or(&Value::Null),
            INVALID_REQUEST,
            "\"method\" is missing",
        )));
    };
    let params = o.get("params").cloned().unwrap_or(Value::Null);
    if !(params.is_null() || params.is_object() || params.is_array()) {
        return Some(Incoming::Invalid(error(
            id.as_ref().filter(|i| id_ok(i)).unwrap_or(&Value::Null),
            INVALID_REQUEST,
            "\"params\" must be an object",
        )));
    }
    Some(match id {
        None => Incoming::Notification {
            method: method.to_string(),
            params,
        },
        Some(id) if id_ok(&id) => Incoming::Request {
            id,
            method: method.to_string(),
            params,
        },
        Some(_) => Incoming::Invalid(error(
            &Value::Null,
            INVALID_REQUEST,
            "\"id\" must be a string or a number",
        )),
    })
}

/// A success response line (no trailing newline).
pub fn result(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

/// An error response line (no trailing newline).
pub fn error(id: &Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_notification_response() {
        let r = parse(r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#).unwrap();
        assert_eq!(
            r,
            Incoming::Request {
                id: json!(7),
                method: "ping".into(),
                params: Value::Null
            }
        );
        let r =
            parse("{\"jsonrpc\":\"2.0\",\"id\":\"a\",\"method\":\"tools/list\",\"params\":{}}\r\n");
        assert!(matches!(r, Some(Incoming::Request { id, .. }) if id == json!("a")));
        let n = parse(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).unwrap();
        assert!(matches!(n, Incoming::Notification { .. }));
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#),
            Some(Incoming::Response)
        );
        assert_eq!(parse("   \n"), None);
    }

    #[test]
    fn invalid_lines_get_the_right_code() {
        let code = |line: &str| match parse(line) {
            Some(Incoming::Invalid(l)) => {
                let v: Value = serde_json::from_str(&l).unwrap();
                assert_eq!(v["jsonrpc"], "2.0");
                v["error"]["code"].as_i64().unwrap()
            }
            other => panic!("expected Invalid, got {other:?}"),
        };
        assert_eq!(code("{nonsense"), PARSE_ERROR);
        assert_eq!(code("[]"), INVALID_REQUEST);
        assert_eq!(code("42"), INVALID_REQUEST);
        assert_eq!(code(r#"{"id":1,"method":"ping"}"#), INVALID_REQUEST);
        assert_eq!(code(r#"{"jsonrpc":"2.0","id":1}"#), INVALID_REQUEST);
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#),
            INVALID_REQUEST
        );
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":3}"#),
            INVALID_REQUEST
        );
        let long = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"x","params":{{"a":"{}"}}}}"#,
            "y".repeat(MAX_LINE)
        );
        assert_eq!(code(&long), PARSE_ERROR);
    }

    #[test]
    fn responses_are_single_lines_with_the_id_as_sent() {
        let l = result(&json!("abc"), json!({"text": "two\nlines"}));
        assert!(!l.contains('\n'));
        let v: Value = serde_json::from_str(&l).unwrap();
        assert_eq!(v["id"], "abc");
        let l = error(&json!(3), METHOD_NOT_FOUND, "no such method");
        let v: Value = serde_json::from_str(&l).unwrap();
        assert_eq!(v["id"], 3);
        assert_eq!(v["error"]["code"], METHOD_NOT_FOUND);
    }
}
