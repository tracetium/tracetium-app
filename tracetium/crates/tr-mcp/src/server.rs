//! The MCP methods: `initialize`, `ping`, `tools/list`, `tools/call` and the notifications. One request line in,
//! at most one response line out; the application is only touched by `tools/call`.

use crate::proto::{self, Incoming};
use crate::session::{self, ToolError};
use crate::{schema, tools};
use serde_json::{json, Value};
use tr_ui::TracetiumApp;

/// What the client is told about using the server (shown to the assistant by clients that pass it on).
pub const INSTRUCTIONS: &str = "Tracetium is a schematic and board editor running as a window next to this chat; \
the user sees every change you make and can undo it. Call get_status first. Sheet coordinates are in mil (x right, \
y up), board coordinates in mm. Each tool that changes a document is one undo step. Checks never run by themselves: \
call validate after schematic edits. Tools are refused while the application waits for the user (an open question or \
window) – ask the user to answer it. Nothing outside the open project's folder is written and no file is deleted.";

/// Server state of one connection.
pub struct Server {
    tools: Vec<tools::ToolDef>,
    /// `initialize` was answered.
    pub initialized: bool,
    /// Protocol revision agreed in `initialize`.
    pub protocol: &'static str,
    /// Tool calls answered so far (status line, tests).
    pub calls: u64,
    /// The last tool call in one line: "<tool> – <result text>" (shown to the user by the host).
    pub last_call: Option<String>,
    /// A call whose answer comes in a later frame: its request id and what it waits for (a `get_image` call waits
    /// for the window's frame, a `dfm_check` and a calculation of the power analysis for their worker – Q-151). While
    /// it waits no other request is taken (answers keep the order of the requests).
    pub pending: Option<(Value, Pending)>,
    /// Long checks answer from a later frame instead of blocking the window (set by the pump; a bare server – tests,
    /// scripts – answers every call at once).
    pub async_jobs: bool,
}

/// What a waiting call waits for.
pub enum Pending {
    Image(session::ImageJob),
    /// The DFM check of this board document runs on its worker.
    Dfm(String),
    /// The impedance of a rail or a capacitor proposal is calculated on the worker.
    Power(crate::power::Job),
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

impl Server {
    pub fn new() -> Server {
        Server {
            tools: tools::all(),
            initialized: false,
            protocol: proto::PROTOCOL_VERSIONS[0],
            calls: 0,
            last_call: None,
            pending: None,
            async_jobs: false,
        }
    }

    /// Handle one line from the client; `Some(line)` = the response to write (without the newline). `None` also
    /// for a `get_image` call: its answer comes later through [`Server::finish`] (see `pending`).
    pub fn handle(&mut self, app: &mut TracetiumApp, line: &str) -> Option<String> {
        match proto::parse(line)? {
            Incoming::Invalid(resp) => Some(resp),
            Incoming::Response | Incoming::Notification { .. } => None,
            Incoming::Request { id, method, params } => {
                match self.request(app, &id, &method, &params) {
                    Ok(Some(v)) => Some(proto::result(&id, v)),
                    Ok(None) => None,
                    Err((code, msg)) => Some(proto::error(&id, code, &msg)),
                }
            }
        }
    }

    fn request(
        &mut self,
        app: &mut TracetiumApp,
        id: &Value,
        method: &str,
        params: &Value,
    ) -> Result<Option<Value>, (i64, String)> {
        let v = match method {
            "initialize" => {
                let asked = params.get("protocolVersion").and_then(Value::as_str);
                self.protocol = proto::PROTOCOL_VERSIONS
                    .iter()
                    .copied()
                    .find(|v| Some(*v) == asked)
                    .unwrap_or(proto::PROTOCOL_VERSIONS[0]);
                self.initialized = true;
                json!({
                    "protocolVersion": self.protocol,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "tracetium", "title": "Tracetium", "version": tr_ui::VERSION},
                    "instructions": INSTRUCTIONS,
                })
            }
            "ping" => json!({}),
            "tools/list" => json!({
                "tools": self.tools.iter().map(tools::listing).collect::<Vec<_>>(),
            }),
            "tools/call" => return self.call(app, id, params),
            _ => return Err((proto::METHOD_NOT_FOUND, format!("unknown method {method}"))),
        };
        Ok(Some(v))
    }

    fn call(
        &mut self,
        app: &mut TracetiumApp,
        id: &Value,
        params: &Value,
    ) -> Result<Option<Value>, (i64, String)> {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return Err((proto::INVALID_PARAMS, "tools/call needs \"name\"".into()));
        };
        let Some(tool) = self.tools.iter().find(|t| t.name == name) else {
            return Err((proto::INVALID_PARAMS, format!("unknown tool {name}")));
        };
        let empty = json!({});
        let args = match params.get("arguments") {
            None | Some(Value::Null) => &empty,
            Some(a) => a,
        };
        if let Err(e) = schema::check(&tool.input, args, "") {
            return Err((proto::INVALID_PARAMS, format!("{name}: {e}")));
        }
        if name == "get_image" {
            // two halves: prepare now, cut the picture out of the frame the window draws next
            return match guarded(app, name, |app| session::image_prepare(app, args)) {
                Ok(job) => {
                    self.pending = Some((id.clone(), Pending::Image(job)));
                    Ok(None)
                }
                Err(e) => Ok(Some(self.finish(name, Err(e), None))),
            };
        }
        if name == "dfm_check" && self.async_jobs {
            // the check runs on its worker; the pump answers from the frame that sees it finished
            return match guarded(app, name, |app| session::dfm_check_start(app, args)) {
                Ok(doc) => {
                    self.pending = Some((id.clone(), Pending::Dfm(doc)));
                    Ok(None)
                }
                Err(e) => Ok(Some(self.finish(name, Err(e), None))),
            };
        }
        if self.async_jobs && crate::power::calculates(name) {
            return match guarded(app, name, |app| crate::power::start(app, name, args)) {
                Ok(job) => {
                    self.pending = Some((id.clone(), Pending::Power(job)));
                    Ok(None)
                }
                Err(e) => Ok(Some(self.finish(name, Err(e), None))),
            };
        }
        let res = if tool.edits {
            session::not_busy(app)
        } else {
            Ok(())
        }
        .and_then(|()| guarded(app, name, |app| session::call(app, name, args)));
        Ok(Some(self.finish(name, res, None)))
    }

    /// The `tools/call` result of a finished tool. Content order: the picture of `get_image` (PNG bytes), the summary
    /// for a person, then the structured content again as JSON text (MCP 2025-06-18: a tool returning structured
    /// content should also return it serialized in a text block, for clients that read only `content`).
    pub fn finish(&mut self, name: &str, res: session::ToolResult, png: Option<&[u8]>) -> Value {
        self.calls += 1;
        match res {
            Ok(okv) => {
                self.last_call = Some(format!("{name} – {}", okv.text));
                let mut content = Vec::new();
                if let Some(png) = png {
                    content.push(
                        json!({"type": "image", "data": crate::image::base64(png), "mimeType": "image/png"}),
                    );
                }
                content.push(json!({"type": "text", "text": okv.text}));
                content.push(json_text(&okv.data));
                json!({
                    "content": content,
                    "structuredContent": okv.data,
                    "isError": false,
                })
            }
            Err(e) => {
                self.last_call = Some(format!("{name} – refused: {}", e.message));
                let text = match &e.hint {
                    Some(h) => format!("{} ({h})", e.message),
                    None => e.message.clone(),
                };
                let data = e.to_json();
                json!({
                    "content": [{"type": "text", "text": text}, json_text(&data)],
                    "structuredContent": data,
                    "isError": true,
                })
            }
        }
    }
}

/// A text content block holding `data` serialized as JSON (the same value as `structuredContent`).
fn json_text(data: &Value) -> Value {
    json!({"type": "text", "text": data.to_string()})
}

/// Undo depth of every loaded document (to take back a half-done change after a panic inside a tool).
fn depths(app: &TracetiumApp) -> Vec<(String, bool, usize)> {
    let Some(p) = app.project.as_ref() else {
        return Vec::new();
    };
    let sheets = p
        .sheets
        .iter()
        .filter_map(|(d, e)| Some((d.clone(), false, e.as_ref().ok()?.undo_depth())));
    let boards = p
        .boards
        .iter()
        .filter_map(|(d, b)| Some((d.clone(), true, b.as_ref().ok()?.ed.undo_depth())));
    sheets.chain(boards).collect()
}

/// Run the tool; a panic inside it becomes the error `failed` and every document goes back to the undo depth it had
/// before the call – the application keeps running.
fn guarded<T>(
    app: &mut TracetiumApp,
    name: &str,
    tool: impl FnOnce(&mut TracetiumApp) -> Result<T, ToolError>,
) -> Result<T, ToolError> {
    let before = depths(app);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tool(app)));
    match r {
        Ok(r) => r,
        Err(_) => {
            if let Some(p) = app.project.as_mut() {
                for (doc, board, depth) in before {
                    if board {
                        if let Some(ed) = p.board_editor(&doc) {
                            if ed.undo_depth() > depth {
                                ed.rollback_to(depth);
                            }
                        }
                    } else if let Some(ed) = p.editor(&doc) {
                        if ed.undo_depth() > depth {
                            ed.rollback_to(depth);
                        }
                    }
                }
            }
            Err(ToolError::new(
                "failed",
                format!("{name} stopped with an internal error; the documents were put back as they were"),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q-359: every answer carries `structuredContent` and the same JSON in a text block after the summary; the
    /// picture of `get_image` stays the first block.
    #[test]
    fn every_answer_has_the_structured_content_also_as_json_text_after_the_summary() {
        let mut srv = Server::new();
        let parse = |b: &Value| serde_json::from_str::<Value>(b["text"].as_str().unwrap()).unwrap();
        let data = json!({"document": "Top.SchDoc", "count": 3, "items": [{"id": "a"}]});
        let r = srv.finish(
            "list_objects",
            session::ok("3 objects on Top.SchDoc", data.clone()),
            None,
        );
        assert_eq!(r["isError"], false);
        assert_eq!(r["structuredContent"], data);
        let c = r["content"].as_array().unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(
            c[0],
            json!({"type": "text", "text": "3 objects on Top.SchDoc"})
        );
        assert_eq!(c[1]["type"], "text");
        assert_eq!(parse(&c[1]), r["structuredContent"]);

        let r = srv.finish(
            "get_image",
            session::ok("picture 2x1", json!({"width": 2})),
            Some(&[1, 2, 3]),
        );
        let c = r["content"].as_array().unwrap();
        assert_eq!(c.len(), 3);
        assert_eq!(c[0]["type"], "image");
        assert_eq!(c[0]["mimeType"], "image/png");
        assert_eq!(c[1]["text"], "picture 2x1");
        assert_eq!(parse(&c[2]), r["structuredContent"]);

        let e = ToolError::new("invalid", "no such document").hint("call list_documents");
        let r = srv.finish("get_sheet", Err(e), None);
        assert_eq!(r["isError"], true);
        let c = r["content"].as_array().unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0]["text"], "no such document (call list_documents)");
        assert_eq!(r["structuredContent"]["code"], "invalid");
        assert_eq!(parse(&c[1]), r["structuredContent"]);
    }

    #[test]
    fn a_panic_inside_a_tool_is_answered_and_the_document_put_back() {
        let dir = std::env::temp_dir().join(format!("tr-mcp-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let mut app = TracetiumApp::new();
        app.open_project(&prj).unwrap();
        let p = app.project.as_mut().unwrap();
        p.load("Top.SchDoc").unwrap();
        let objects = p.sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .live()
            .count();
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let r: session::ToolResult = guarded(&mut app, "broken_tool", |app| {
            let ed = app.project.as_mut().unwrap().editor("Top.SchDoc").unwrap();
            let at = tr_model::units::Point::mil(100.0, 100.0);
            ed.add(tr_io_refeda::schdoc::new::junction(at), "Half Done");
            panic!("tool bug");
        });
        std::panic::set_hook(hook);
        let e = r.unwrap_err();
        assert_eq!(e.code, "failed");
        assert!(e.message.contains("broken_tool"));
        let ed = app.project.as_mut().unwrap().editor("Top.SchDoc").unwrap();
        assert_eq!(
            ed.sheet.live().count(),
            objects,
            "the half-done change is gone"
        );
        assert_ne!(ed.undo_label(), Some("Half Done"));
        assert!(!ed.is_dirty());
    }
}
