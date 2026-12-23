//! Q-163 (D-080): a project linked to a Workspace of the reference tool (ManagedProjectGUID / VaultGUID in the project
//! file). open_project answers a warning, the first save of the session answers it too and still saves; the window's
//! own warning on open does not block the tools; nothing is refused.

use serde_json::{json, Value};
use tr_mcp::Server;
use tr_ui::TracetiumApp;

struct Client {
    app: TracetiumApp,
    server: Server,
    id: u64,
}

impl Client {
    fn new() -> Client {
        Client {
            app: TracetiumApp::new(),
            server: Server::new(),
            id: 0,
        }
    }
    fn tool(&mut self, name: &str, args: Value) -> Value {
        self.id += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.id, "method": "tools/call",
            "params": {"name": name, "arguments": args}});
        let resp = self
            .server
            .handle(&mut self.app, &line.to_string())
            .unwrap();
        let v: Value = serde_json::from_str(&resp).unwrap();
        assert!(v.get("error").is_none(), "{name}: protocol error {v}");
        v["result"].clone()
    }
    fn ok(&mut self, name: &str, args: Value) -> Value {
        let r = self.tool(name, args);
        assert_eq!(r["isError"], false, "{name}: {r}");
        r["structuredContent"].clone()
    }
}

#[test]
fn a_workspace_linked_project_warns_on_open_and_first_save_and_is_not_refused() {
    let dir = std::env::temp_dir().join(format!("tr-mcp-wslink-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let linked = dir.join("Linked.PrjPcb");
    std::fs::write(
        &linked,
        "[Design]\r\nVersion=1.0\r\nManagedProjectGUID={0F1E2D3C-4B5A-4978-8796-A5B4C3D2E1F0}\r\nVaultGUID={1}\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\n",
    )
    .unwrap();
    let mut c = Client::new();
    let o = c.ok(
        "open_project",
        json!({"path": linked.display().to_string()}),
    );
    assert_eq!(o["warning"], tr_ui::wslink::WARNING, "{o}");
    // the window shows its notice, which does not make the tools wait
    assert_eq!(c.app.ws_ask, Some(tr_ui::wslink::WsAsk::Open));
    c.ok(
        "place_net_label",
        json!({"document": "Top.SchDoc", "at": {"x": 500, "y": 500}, "name": "WS_A"}),
    );
    let s = c.ok("save", json!({"document": "Top.SchDoc"}));
    assert_eq!(s["saved"], json!(["Top.SchDoc"]), "{s}");
    assert_eq!(s["warning"], tr_ui::wslink::WARNING, "{s}");
    assert!(c
        .app
        .messages
        .iter()
        .any(|m| m.starts_with("[Warning] This project is linked to a Workspace")));
    // the second save of the session: no warning
    c.ok(
        "place_net_label",
        json!({"document": "Top.SchDoc", "at": {"x": 800, "y": 500}, "name": "WS_B"}),
    );
    let s = c.ok("save", json!({}));
    assert_eq!(s["saved"], json!(["Top.SchDoc"]), "{s}");
    assert!(s.get("warning").is_none(), "{s}");
    // a project without the mark: no warning
    let o = c.ok(
        "open_project",
        json!({"path": dir.join("Demo.PrjPcb").display().to_string()}),
    );
    assert!(o.get("warning").is_none(), "{o}");
    assert_eq!(c.app.ws_ask, None);
    let _ = std::fs::remove_dir_all(&dir);
}
