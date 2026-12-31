use crate::tools::debug_vm::{DebugVm, StepMode, StopReason};
use crate::tools::lsp::{read_rpc_message, write_rpc_message};
use serde_json::{json, Value};
use std::io;
use std::path::Path;

pub struct DapServer {
    seq: u64,
    vm: Option<DebugVm>,
    pending_breakpoints: Vec<(String, Vec<usize>)>,
    stop_on_entry: bool,
    pub should_exit: bool,
}

impl Default for DapServer {
    fn default() -> Self {
        Self::new()
    }
}

impl DapServer {
    pub fn new() -> Self {
        Self {
            seq: 1,
            vm: None,
            pending_breakpoints: Vec::new(),
            stop_on_entry: false,
            should_exit: false,
        }
    }

    fn next_seq(&mut self) -> u64 {
        let s = self.seq;
        self.seq += 1;
        s
    }

    fn response(&mut self, req_seq: u64, command: &str, body: Value) -> Value {
        let seq = self.next_seq();
        json!({
            "seq": seq,
            "type": "response",
            "request_seq": req_seq,
            "success": true,
            "command": command,
            "body": body
        })
    }

    fn event(&mut self, name: &str, body: Value) -> Value {
        let seq = self.next_seq();
        json!({
            "seq": seq,
            "type": "event",
            "event": name,
            "body": body
        })
    }

    fn emit_stop_or_exit(&mut self, reason: StopReason) -> Vec<Value> {
        let mut out = Vec::new();
        let drained: Vec<String> = if let Some(vm) = &mut self.vm {
            vm.outputs.drain(..).collect()
        } else {
            Vec::new()
        };
        for line in drained {
            out.push(self.event("output", json!({ "category": "stdout", "output": format!("{line}\n") })));
        }
        match reason {
            StopReason::Terminated => {
                out.push(self.event("terminated", json!({})));
                out.push(self.event("exited", json!({ "exitCode": 0 })));
            }
            StopReason::Breakpoint => {
                out.push(self.event("stopped", json!({ "reason": "breakpoint", "threadId": 1 })));
            }
            StopReason::Step => {
                out.push(self.event("stopped", json!({ "reason": "step", "threadId": 1 })));
            }
            StopReason::Entry => {
                out.push(self.event("stopped", json!({ "reason": "entry", "threadId": 1 })));
            }
        }
        out
    }

    pub fn handle_message(&mut self, msg: &Value) -> Vec<Value> {
        let req_seq = msg.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
        let cmd = msg.get("command").and_then(|v| v.as_str()).unwrap_or("");
        let args = msg.get("arguments").cloned().unwrap_or(Value::Null);

        match cmd {
            "initialize" => vec![
                self.response(
                    req_seq,
                    cmd,
                    json!({
                        "supportsConfigurationDoneRequest": true,
                        "supportsEvaluateForHovers": true,
                        "supportsStepBack": false
                    }),
                ),
                self.event("initialized", json!({})),
            ],
            "launch" => {
                let program = args["program"].as_str().unwrap_or("");
                self.stop_on_entry = args["stopOnEntry"].as_bool().unwrap_or(false);
                match DebugVm::from_file(Path::new(program)) {
                    Ok(mut vm) => {
                        for (f, ls) in &self.pending_breakpoints {
                            vm.set_breakpoints(f, ls.clone());
                        }
                        self.vm = Some(vm);
                        vec![self.response(req_seq, cmd, json!({}))]
                    }
                    Err(e) => {
                        let seq = self.next_seq();
                        vec![json!({
                            "seq": seq,
                            "type": "response",
                            "request_seq": req_seq,
                            "success": false,
                            "command": cmd,
                            "message": e
                        })]
                    }
                }
            }
            "setBreakpoints" => {
                let path = args["source"]["path"].as_str().unwrap_or("").to_string();
                let lines: Vec<usize> = args["breakpoints"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|b| b["line"].as_u64().map(|n| n as usize))
                            .collect()
                    })
                    .unwrap_or_default();
                let verified: Vec<Value> = lines
                    .iter()
                    .map(|&l| json!({ "verified": true, "line": l }))
                    .collect();
                if let Some(vm) = &mut self.vm {
                    vm.set_breakpoints(&path, lines);
                } else {
                    self.pending_breakpoints.push((path, lines));
                }
                vec![self.response(req_seq, cmd, json!({ "breakpoints": verified }))]
            }
            "configurationDone" => {
                let mut out = vec![self.response(req_seq, cmd, json!({}))];
                if self.stop_on_entry {
                    out.extend(self.emit_stop_or_exit(StopReason::Entry));
                } else if let Some(vm) = &mut self.vm {
                    let reason = vm.run_until_stop(StepMode::Continue);
                    out.extend(self.emit_stop_or_exit(reason));
                }
                out
            }
            "threads" => vec![self.response(
                req_seq,
                cmd,
                json!({ "threads": [{ "id": 1, "name": "main" }] }),
            )],
            "stackTrace" => {
                let frames: Vec<Value> = self
                    .vm
                    .as_ref()
                    .map(|vm| {
                        vm.frames()
                            .into_iter()
                            .map(|f| {
                                json!({
                                    "id": f.id,
                                    "name": f.name,
                                    "line": f.line,
                                    "column": 1,
                                    "source": { "path": f.file }
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let total = frames.len();
                vec![self.response(req_seq, cmd, json!({ "stackFrames": frames, "totalFrames": total }))]
            }
            "scopes" => {
                let frame_id = args["frameId"].as_u64().unwrap_or(1);
                vec![self.response(
                    req_seq,
                    cmd,
                    json!({
                        "scopes": [{
                            "name": "Locals",
                            "variablesReference": frame_id,
                            "expensive": false
                        }]
                    }),
                )]
            }
            "variables" => {
                let vref = args["variablesReference"].as_u64().unwrap_or(1) as usize;
                let mut vars = Vec::new();
                if let Some(vm) = &self.vm {
                    if let Some(frame) = vm.frames().into_iter().find(|f| f.id == vref) {
                        for (k, v) in frame.locals {
                            vars.push(json!({
                                "name": k,
                                "value": v.display(),
                                "type": v.type_name(),
                                "variablesReference": 0
                            }));
                        }
                    }
                }
                vars.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
                vec![self.response(req_seq, cmd, json!({ "variables": vars }))]
            }
            "continue" => {
                let mut out = vec![self.response(req_seq, cmd, json!({ "allThreadsContinued": true }))];
                if let Some(vm) = &mut self.vm {
                    let r = vm.run_until_stop(StepMode::Continue);
                    out.extend(self.emit_stop_or_exit(r));
                }
                out
            }
            "next" => {
                let mut out = vec![self.response(req_seq, cmd, json!({}))];
                if let Some(vm) = &mut self.vm {
                    let d = vm.stack_depth();
                    let r = vm.run_until_stop(StepMode::StepOver(d));
                    out.extend(self.emit_stop_or_exit(r));
                }
                out
            }
            "stepIn" => {
                let mut out = vec![self.response(req_seq, cmd, json!({}))];
                if let Some(vm) = &mut self.vm {
                    let r = vm.run_until_stop(StepMode::StepIn);
                    out.extend(self.emit_stop_or_exit(r));
                }
                out
            }
            "stepOut" => {
                let mut out = vec![self.response(req_seq, cmd, json!({}))];
                if let Some(vm) = &mut self.vm {
                    let d = vm.stack_depth();
                    let r = vm.run_until_stop(StepMode::StepOut(d));
                    out.extend(self.emit_stop_or_exit(r));
                }
                out
            }
            "evaluate" => {
                let expr = args["expression"].as_str().unwrap_or("");
                let result = self
                    .vm
                    .as_mut()
                    .map(|vm| vm.eval_expr_str(expr))
                    .unwrap_or_default();
                vec![self.response(req_seq, cmd, json!({ "result": result, "variablesReference": 0 }))]
            }
            "disconnect" => {
                self.should_exit = true;
                vec![self.response(req_seq, cmd, json!({}))]
            }
            _ => vec![self.response(req_seq, cmd, json!({}))],
        }
    }
}

pub fn run_stdio_dap() -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = io::BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut server = DapServer::new();
    while let Some(msg) = read_rpc_message(&mut reader).map_err(|e| e.to_string())? {
        let responses = server.handle_message(&msg);
        for resp in responses {
            write_rpc_message(&mut writer, &resp).map_err(|e| e.to_string())?;
        }
        if server.should_exit {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dap_breakpoints_stepping_stack_variables_and_evaluate() {
        std::fs::create_dir_all("dist").ok();
        let file = "dist/__m7_dap_sample.bag";
        std::fs::write(
            file,
            "<!DOCTYPE app.windows>\nvar x: num = 10\nvar y: num = x + 5\nvar z: num = y * 2\nprint(\"z={z}\")\n",
        )
        .expect("write sample");

        let mut dap = DapServer::new();
        let init = dap.handle_message(&json!({ "seq": 1, "type": "request", "command": "initialize" }));
        assert_eq!(init[0]["success"], true);
        assert_eq!(init[1]["event"], "initialized");

        let _ = dap.handle_message(&json!({
            "seq": 2, "type": "request", "command": "launch",
            "arguments": { "program": file, "stopOnEntry": false }
        }));
        let bp = dap.handle_message(&json!({
            "seq": 3, "type": "request", "command": "setBreakpoints",
            "arguments": { "source": { "path": file }, "breakpoints": [{ "line": 4 }] }
        }));
        assert_eq!(bp[0]["body"]["breakpoints"][0]["verified"], true);

        let cfg = dap.handle_message(&json!({ "seq": 4, "type": "request", "command": "configurationDone" }));
        assert!(cfg.iter().any(|m| m["event"] == "stopped" && m["body"]["reason"] == "breakpoint"));

        let st = dap.handle_message(&json!({ "seq": 5, "type": "request", "command": "stackTrace" }));
        assert_eq!(st[0]["body"]["stackFrames"][0]["line"], 4);

        let vars = dap.handle_message(&json!({
            "seq": 6, "type": "request", "command": "variables",
            "arguments": { "variablesReference": 1 }
        }));
        let vlist = vars[0]["body"]["variables"].as_array().unwrap();
        assert!(vlist.iter().any(|v| v["name"] == "x" && v["value"] == "10"));
        assert!(vlist.iter().any(|v| v["name"] == "y" && v["value"] == "15"));

        let ev = dap.handle_message(&json!({
            "seq": 7, "type": "request", "command": "evaluate",
            "arguments": { "expression": "x + y" }
        }));
        assert_eq!(ev[0]["body"]["result"], "25");

        let next = dap.handle_message(&json!({ "seq": 8, "type": "request", "command": "next" }));
        assert!(next.iter().any(|m| m["event"] == "stopped" && m["body"]["reason"] == "step"));

        let cont = dap.handle_message(&json!({ "seq": 9, "type": "request", "command": "continue" }));
        assert!(cont.iter().any(|m| m["event"] == "output" && m["body"]["output"].as_str().unwrap().contains("z=30")));
        assert!(cont.iter().any(|m| m["event"] == "terminated"));

        let _ = std::fs::remove_file(file);
    }
}
