//! `meldori-mcp` – MCP-Server (stdio, JSON-RPC 2.0) für Meldori.
//!
//! Läuft Meldori und ist „Steuerung durch KI-Assistenten“ in den Einstellungen an, steuert er die
//! laufende App live (man sieht jede Änderung und kann sie rückgängig machen). Sonst – oder mit
//! `--headless` – arbeitet er ohne Fenster mit eigenem Projekt (öffnen, bearbeiten, speichern,
//! exportieren).
//!
//! Einrichtung (z. B. Claude): Befehl = Pfad zu `meldori-mcp.exe` im Meldori-Ordner.

use editor_host::remote::{self, LiveReply, LiveRequest};
use editor_host::{Host, NoEvents, Paths};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::Arc;

enum Mode {
    Live { reader: BufReader<TcpStream>, writer: TcpStream, token: String },
    Headless(Arc<Host>),
}

fn paths() -> Paths {
    let id = std::env::var("MELDORI_IDENTIFIER").unwrap_or_else(|_| "com.meldori.app".into());
    Paths::for_identifier(&id).expect("Kein Benutzerordner (APPDATA)")
}

/// Verbindung zur laufenden App, falls sie Live-Steuerung anbietet.
fn connect_live(p: &Paths) -> Option<Mode> {
    let info: Value = serde_json::from_slice(&std::fs::read(p.data.join("mcp-live.json")).ok()?).ok()?;
    let port = info["port"].as_u64()? as u16;
    let stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    Some(Mode::Live { reader: BufReader::new(stream.try_clone().ok()?), writer: stream, token: info["token"].as_str()?.to_string() })
}

impl Mode {
    fn call(&mut self, name: &str, args: &Value) -> LiveReply {
        match self {
            Mode::Headless(host) => remote::to_live(remote::call(host, name, args)),
            Mode::Live { reader, writer, token } => {
                let req = LiveRequest { token: token.clone(), name: name.into(), args: args.clone() };
                let mut line = serde_json::to_string(&req).unwrap_or_default();
                line.push('\n');
                if writer.write_all(line.as_bytes()).is_err() {
                    return LiveReply { error: Some("Verbindung zu Meldori verloren".into()), ..Default::default() };
                }
                let mut resp = String::new();
                match reader.read_line(&mut resp) {
                    Ok(n) if n > 0 => serde_json::from_str(&resp).unwrap_or_else(|e| LiveReply { error: Some(e.to_string()), ..Default::default() }),
                    _ => LiveReply { error: Some("Meldori antwortet nicht".into()), ..Default::default() },
                }
            }
        }
    }

    fn describe(&self) -> &'static str {
        match self {
            Mode::Live { .. } => "live (laufende Meldori-App)",
            Mode::Headless(_) => "ohne Fenster",
        }
    }
}

fn result(reply: LiveReply) -> Value {
    if let Some(e) = reply.error {
        return json!({ "content": [{ "type": "text", "text": e }], "isError": true });
    }
    if let Some(png) = reply.png {
        return json!({ "content": [{ "type": "image", "data": png, "mimeType": "image/png" }] });
    }
    json!({ "content": [{ "type": "text", "text": reply.text.unwrap_or_default() }] })
}

fn main() {
    let headless = std::env::args().any(|a| a == "--headless");
    let p = paths();
    let mut mode = if headless { None } else { connect_live(&p) };
    let mut host_for_shutdown: Option<Arc<Host>> = None;
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines().map_while(Result::ok) {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(id) = msg.get("id").cloned() else { continue }; // Benachrichtigungen: keine Antwort
        let method = msg["method"].as_str().unwrap_or("");
        let params = &msg["params"];
        let res: Result<Value, (i64, String)> = match method {
            "initialize" => Ok(json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "meldori", "version": editor_host::APP_VERSION },
                "instructions": "Meldori ist ein Video-Editor. Zuerst get_project aufrufen. Zeiten in Sekunden. Mit preview_frame das Ergebnis ansehen. Jede Änderung lässt sich mit undo zurücknehmen."
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": remote::tools() })),
            "tools/call" => {
                let m = mode.get_or_insert_with(|| {
                    let h = Host::new(p.clone(), Box::new(NoEvents), false);
                    host_for_shutdown = Some(h.clone());
                    Mode::Headless(h)
                });
                let name = params["name"].as_str().unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                let mut r = result(m.call(name, &args));
                if name == "get_project"
                    && let Some(c) = r["content"][0]["text"].as_str().map(|s| format!("Modus: {}\n{s}", m.describe()))
                {
                    r["content"][0]["text"] = json!(c);
                }
                Ok(r)
            }
            _ => Err((-32601, format!("Unbekannte Methode {method}"))),
        };
        let out = match res {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, m)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": m } }),
        };
        let _ = writeln!(stdout, "{out}");
        let _ = stdout.flush();
    }
    if let Some(h) = host_for_shutdown {
        h.shutdown();
    }
}
