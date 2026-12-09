//! Codex keeps a session as JSON lines in `~/.codex/sessions/<y>/<m>/<d>/rollout-*.jsonl`: a `session_meta`,
//! the model of each turn (`turn_context`), the tokens of each reply (`token_count`), the calls and their
//! outputs (`response_item`), and how each turn ended (`task_complete`, `turn_aborted`).

use std::sync::LazyLock;

use forjen_contract::lab::{Outcome, Step, Tokens};
use regex::Regex;
use serde_json::Value;

use super::{Builder, Context, command_steps};
use crate::time;

pub const SOURCE: &str = "codex";

fn str_at<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The command a call runs: a string, or a list of words (`["bash", "-lc", "cargo test"]`).
fn command_of(arguments: &Value) -> String {
    let words = |list: &Vec<Value>| -> String {
        let parts: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
        match parts.as_slice() {
            [shell, flag, script] if shell.ends_with("sh") && flag.starts_with('-') => script.to_string(),
            _ => parts.join(" "),
        }
    };
    for key in ["cmd", "command"] {
        match arguments.get(key) {
            Some(Value::String(text)) => return text.clone(),
            Some(Value::Array(list)) => return words(list),
            _ => {}
        }
    }
    String::new()
}

/// An exit code a call's output reports.
fn exit_code(output: &str) -> Option<i64> {
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)(?:exit(?:ed with)? code:?\s*|"exit_code"\s*:\s*|process exited with code\s+)(-?\d+)"#).expect("fixed pattern")
    });
    CODE.captures(output).and_then(|c| c[1].parse().ok())
}

struct Reader<'a> {
    builder: Builder,
    ctx: &'a Context<'a>,
    id: String,
    model: String,
    outcome: Outcome,
}

impl Reader<'_> {
    fn meta(&mut self, payload: &Value) {
        self.id = str_at(payload, "id").to_string();
        self.builder.place(str_at(payload, "cwd"), self.ctx);
        self.builder.branch(payload.get("git").map_or("", |git| str_at(git, "branch")));
        self.builder.session.agent_version = str_at(payload, "cli_version").to_string();
    }

    fn event(&mut self, payload: &Value) {
        match str_at(payload, "type") {
            "token_count" => {
                let Some(usage) = payload.get("info").and_then(|i| i.get("last_token_usage")) else { return };
                let n = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
                let cached = n("cached_input_tokens");
                let tokens = Tokens {
                    input: n("input_tokens").saturating_sub(cached),
                    output: n("output_tokens"),
                    cache_read: cached,
                    cache_write: n("cache_write_input_tokens"),
                };
                let model = self.model.clone();
                self.builder.reply(&model, tokens);
            }
            "task_complete" => self.outcome = Outcome::Completed,
            "turn_aborted" => self.outcome = Outcome::Interrupted,
            "task_started" => self.outcome = Outcome::Unknown,
            _ => {}
        }
    }

    fn item(&mut self, payload: &Value, at: f64) {
        let call = str_at(payload, "call_id");
        match str_at(payload, "type") {
            "function_call" => {
                let name = str_at(payload, "name");
                let arguments: Value = serde_json::from_str(str_at(payload, "arguments")).unwrap_or_default();
                let steps = if matches!(name, "shell" | "exec_command" | "shell_command" | "container.exec") {
                    command_steps(&command_of(&arguments), at)
                } else {
                    Vec::new()
                };
                self.builder.call(call, name, at, steps);
            }
            "local_shell_call" => {
                let line = payload.get("action").map(command_of).unwrap_or_default();
                self.builder.call(call, "local_shell", at, command_steps(&line, at));
            }
            "custom_tool_call" => {
                let name = str_at(payload, "name");
                let steps = if name == "apply_patch" { vec![Step::Edit { at }] } else { Vec::new() };
                self.builder.call(call, name, at, steps);
            }
            "function_call_output" | "custom_tool_call_output" | "local_shell_call_output" => {
                let output = match payload.get("output") {
                    Some(Value::String(text)) => text.clone(),
                    Some(other) => other.to_string(),
                    None => String::new(),
                };
                let failed = exit_code(&output).is_some_and(|code| code != 0);
                self.builder.result(call, Some(at), failed, &output);
            }
            _ => {}
        }
    }

    fn line(&mut self, record: &Value) {
        let at = time::parse(str_at(record, "timestamp"));
        self.builder.seen(at);
        let payload = record.get("payload").unwrap_or(&Value::Null);
        match str_at(record, "type") {
            "session_meta" => self.meta(payload),
            "turn_context" => self.model = str_at(payload, "model").to_string(),
            "event_msg" => self.event(payload),
            "response_item" => self.item(payload, at.unwrap_or(self.builder.session.ended)),
            _ => {}
        }
    }
}

/// One session from the text of its rollout file.
pub fn read(text: &str, ctx: &Context) -> Option<forjen_contract::lab::Session> {
    let mut reader = Reader { builder: Builder::new(SOURCE, ctx.max_steps), ctx, id: String::new(), model: String::new(), outcome: Outcome::Unknown };
    for line in text.lines() {
        if let Ok(record) = serde_json::from_str::<Value>(line) {
            reader.line(&record);
        }
    }
    reader.builder.session.outcome = reader.outcome;
    let id = reader.id.clone();
    reader.builder.finish(&id, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_command_however_it_is_written() {
        assert_eq!(command_of(&serde_json::json!({"cmd": "cargo test"})), "cargo test");
        assert_eq!(command_of(&serde_json::json!({"command": ["bash", "-lc", "git status && ls"]})), "git status && ls");
        assert_eq!(command_of(&serde_json::json!({"command": ["rg", "x"]})), "rg x");
    }

    #[test]
    fn reads_an_exit_code() {
        assert_eq!(exit_code("Exit code: 1\nWall time: 2s"), Some(1));
        assert_eq!(exit_code(r#"{"output":"","metadata":{"exit_code":0}}"#), Some(0));
        assert_eq!(exit_code("Process exited with code 101"), Some(101));
        assert_eq!(exit_code("all good"), None);
    }
}
