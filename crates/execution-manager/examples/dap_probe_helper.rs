//! Test-only stdio DAP probe helper for Stage F2 bounded-deadline and Job Object
//! containment tests. Never packaged or exposed as a production capability.

use std::io::{BufRead, BufReader, Read, Write};
use std::time::Duration;

fn write_dap_response(msg: &serde_json::Value) {
    let body = msg.to_string();
    let frame = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(frame.as_bytes());
    let _ = out.flush();
}

fn read_dap_request(reader: &mut BufReader<std::io::StdinLock<'_>>) -> Option<serde_json::Value> {
    let mut content_len: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).ok()?;
        if n == 0 {
            return None;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':')
            && k.trim().eq_ignore_ascii_case("Content-Length")
        {
            content_len = v.trim().parse::<usize>().ok();
        }
    }
    let len = content_len?;
    if len == 0 || len > 1_048_576 {
        return None;
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--sleep-child") {
        std::thread::sleep(Duration::from_secs(60));
        return;
    }

    let stdin = std::io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let mut resp_seq = 1i64;
    let mut _child_guard: Option<std::process::Child> = None;

    while let Some(req) = read_dap_request(&mut reader) {
        let req_seq = req.get("seq").and_then(|v| v.as_i64()).unwrap_or(0);
        let cmd = req
            .get("command")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let arguments = req
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({}));

        if cmd == "next" && arguments.get("threadId").and_then(|v| v.as_i64()) == Some(999) {
            // Spawn a descendant and stall indefinitely to verify bounded DAP deadline
            // and Job Object tree termination.
            if let Ok(exe) = std::env::current_exe() {
                _child_guard = std::process::Command::new(exe)
                    .arg("--sleep-child")
                    .spawn()
                    .ok();
            }
            std::thread::sleep(Duration::from_secs(60));
            return;
        }

        let body = match cmd.as_str() {
            "initialize" => serde_json::json!({ "supportsConfigurationDoneRequest": true }),
            "launch" => serde_json::json!({ "launched": arguments }),
            "setBreakpoints" => serde_json::json!({ "breakpoints": [] }),
            "stackTrace" => serde_json::json!({
                "stackFrames": [{ "id": 101, "name": "Program.Main", "line": 7 }]
            }),
            "scopes" => serde_json::json!({
                "scopes": [{ "name": "Locals", "variablesReference": 202 }]
            }),
            "variables" => serde_json::json!({
                "variables": [{ "name": "a", "value": "5" }]
            }),
            _ => serde_json::json!({}),
        };

        let resp = serde_json::json!({
            "seq": resp_seq,
            "type": "response",
            "request_seq": req_seq,
            "success": true,
            "command": cmd,
            "body": body,
        });
        resp_seq += 1;
        write_dap_response(&resp);

        if cmd == "terminate" || cmd == "disconnect" {
            break;
        }
    }
}
