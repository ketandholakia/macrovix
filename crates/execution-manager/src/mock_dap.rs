use crate::limits::{
    MAX_BREAKPOINTS, MAX_DEBUG_SESSIONS, MAX_STACK_FRAMES, MAX_VARIABLE_BYTES, MAX_VARIABLES,
};
use crate::mock_runtime::MOCK_PROVENANCE;
use macrovix_protocol::execution::{
    BreakpointSpec, DebugSessionStartRequest, DebugSessionStatus, DebugStepRequest, StackFrame,
    VariableEntry,
};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
struct MockDebugSession {
    session_id: String,
    runtime: String,
    entry_point: String,
    state: String,
    step_index: u32,
    breakpoints: Vec<BreakpointSpec>,
    frames: Vec<StackFrame>,
    variables: Vec<VariableEntry>,
}

#[derive(Debug, Default)]
pub struct MockDebugAdapter {
    sessions: BTreeMap<String, MockDebugSession>,
}

impl MockDebugAdapter {
    pub fn start(
        &mut self,
        request: &DebugSessionStartRequest,
    ) -> Result<DebugSessionStatus, &'static str> {
        if request.runtime == "vba" {
            return Ok(DebugSessionStatus {
                session_id: request.session_id.clone(),
                runtime: request.runtime.clone(),
                provenance: "native-vbe-unsupported".to_string(),
                state: "unsupported".to_string(),
                frames: Vec::new(),
                variables: Vec::new(),
                message: "Programmatic VBA breakpoint/step control is unsupported; use native VBE handoff.".to_string(),
            });
        }
        if request.runtime != "mock" {
            return Err("External debug adapter requires T5-05 approval.");
        }
        if self.sessions.len() >= MAX_DEBUG_SESSIONS {
            return Err("Maximum concurrent mock debug sessions (4) reached.");
        }
        if request.breakpoints.len() > MAX_BREAKPOINTS {
            return Err("Breakpoint limit (128) exceeded.");
        }

        let frames = vec![StackFrame {
            id: 1,
            name: request.entry_point.clone(),
            source_path: request
                .breakpoints
                .first()
                .map_or_else(|| "src/Main.bas".to_string(), |b| b.source_path.clone()),
            line: request.breakpoints.first().map_or(1, |b| b.line),
        }];
        let variables = vec![
            VariableEntry {
                name: "stepIndex".to_string(),
                type_name: "Integer".to_string(),
                value_preview: "0".to_string(),
            },
            VariableEntry {
                name: "provenance".to_string(),
                type_name: "String".to_string(),
                value_preview: MOCK_PROVENANCE.to_string(),
            },
        ];

        let session = MockDebugSession {
            session_id: request.session_id.clone(),
            runtime: request.runtime.clone(),
            entry_point: request.entry_point.clone(),
            state: "paused".to_string(),
            step_index: 0,
            breakpoints: request.breakpoints.clone(),
            frames: frames.clone(),
            variables: variables.clone(),
        };
        self.sessions.insert(request.session_id.clone(), session);

        Ok(DebugSessionStatus {
            session_id: request.session_id.clone(),
            runtime: request.runtime.clone(),
            provenance: MOCK_PROVENANCE.to_string(),
            state: "paused".to_string(),
            frames,
            variables,
            message: "Mock debug session paused at entry breakpoint.".to_string(),
        })
    }

    pub fn set_breakpoints(
        &mut self,
        session_id: &str,
        breakpoints: Vec<BreakpointSpec>,
    ) -> Result<DebugSessionStatus, &'static str> {
        if breakpoints.len() > MAX_BREAKPOINTS {
            return Err("Breakpoint limit (128) exceeded.");
        }
        {
            let Some(session) = self.sessions.get_mut(session_id) else {
                return Err("Unknown or terminated debug session.");
            };
            if session.state == "terminated" {
                return Err("Debug session already terminated.");
            }
            session.breakpoints = breakpoints;
        }
        self.refresh_variables(session_id, "Updated mock breakpoints.")
    }

    pub fn step(&mut self, request: &DebugStepRequest) -> Result<DebugSessionStatus, &'static str> {
        let Some(session) = self.sessions.get_mut(&request.session_id) else {
            return Err("Unknown or terminated debug session.");
        };
        if session.state == "terminated" {
            return Err("Debug session already terminated.");
        }
        if request.frame_id != 0 && !session.frames.iter().any(|f| f.id == request.frame_id) {
            return Err("Stale or invalid stack frame reference.");
        }

        match request.action.as_str() {
            "terminate" => {
                session.state = "terminated".to_string();
                let status = DebugSessionStatus {
                    session_id: session.session_id.clone(),
                    runtime: session.runtime.clone(),
                    provenance: MOCK_PROVENANCE.to_string(),
                    state: "terminated".to_string(),
                    frames: Vec::new(),
                    variables: Vec::new(),
                    message: "Mock debug session terminated.".to_string(),
                };
                self.sessions.remove(&request.session_id);
                Ok(status)
            }
            "pause" => {
                if session.state == "paused" {
                    return Err("Debug session is already paused.");
                }
                session.state = "paused".to_string();
                self.refresh_variables(request.session_id.as_str(), "Paused mock debug session.")
            }
            "continue" => {
                session.step_index += 1;
                if let Some(bp) = session.breakpoints.first().cloned() {
                    session.state = "paused".to_string();
                    if let Some(top) = session.frames.first_mut() {
                        top.source_path = bp.source_path;
                        top.line = bp.line;
                    }
                    self.refresh_variables(
                        request.session_id.as_str(),
                        "Continued to next mock breakpoint.",
                    )
                } else {
                    session.state = "running".to_string();
                    self.refresh_variables(
                        request.session_id.as_str(),
                        "Running mock debug session.",
                    )
                }
            }
            "stepInto" => {
                if session.state != "paused" {
                    return Err("Debug session must be paused to step.");
                }
                session.step_index += 1;
                if session.frames.len() < MAX_STACK_FRAMES {
                    session.frames.insert(
                        0,
                        StackFrame {
                            id: (session.frames.len() + 1) as u32,
                            name: format!("{}::helper", session.entry_point),
                            source_path: "src/Helpers.bas".to_string(),
                            line: 4 + session.step_index,
                        },
                    );
                }
                self.refresh_variables(request.session_id.as_str(), "Stepped into mock helper.")
            }
            "stepOut" => {
                if session.state != "paused" {
                    return Err("Debug session must be paused to step.");
                }
                session.step_index += 1;
                if session.frames.len() > 1 {
                    session.frames.remove(0);
                }
                self.refresh_variables(request.session_id.as_str(), "Stepped out to caller frame.")
            }
            "stepOver" => {
                if session.state != "paused" {
                    return Err("Debug session must be paused to step.");
                }
                session.step_index += 1;
                if let Some(top) = session.frames.first_mut() {
                    top.line += 1;
                }
                self.refresh_variables(request.session_id.as_str(), "Stepped over in mock frame.")
            }
            _ => Err("Unsupported debug step action."),
        }
    }

    fn refresh_variables(
        &mut self,
        session_id: &str,
        message: &str,
    ) -> Result<DebugSessionStatus, &'static str> {
        let session = self
            .sessions
            .get_mut(session_id)
            .ok_or("Missing session.")?;
        let mut var_bytes = 0usize;
        let next_vars = vec![
            VariableEntry {
                name: "stepIndex".to_string(),
                type_name: "Integer".to_string(),
                value_preview: session.step_index.to_string(),
            },
            VariableEntry {
                name: "breakpointCount".to_string(),
                type_name: "Integer".to_string(),
                value_preview: session.breakpoints.len().to_string(),
            },
        ];
        for v in &next_vars {
            var_bytes += v.name.len() + v.value_preview.len();
        }
        if next_vars.len() <= MAX_VARIABLES && var_bytes <= MAX_VARIABLE_BYTES {
            session.variables = next_vars;
        }
        Ok(DebugSessionStatus {
            session_id: session.session_id.clone(),
            runtime: session.runtime.clone(),
            provenance: MOCK_PROVENANCE.to_string(),
            state: session.state.clone(),
            frames: session.frames.clone(),
            variables: session.variables.clone(),
            message: message.to_string(),
        })
    }
}
