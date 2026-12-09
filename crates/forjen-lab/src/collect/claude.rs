//! Claude Code keeps a session as JSON lines in `~/.claude/projects/<directory>/<session>.jsonl`. What is
//! read: when, where (working directory and branch), which model replied and what it spent, the tools it
//! called and how they ended. Prompts, replies and outputs are read only to see how a call ended, and are
//! not kept.

use std::collections::BTreeSet;

use forjen_contract::lab::{Outcome, Step, Tokens};
use serde_json::Value;

use super::{Builder, Context, command_steps};
use crate::time;

pub const SOURCE: &str = "claude-code";

/// Tools that change a file.
const EDITS: &[&str] = &["Edit", "Write", "MultiEdit", "NotebookEdit"];
/// Tools that start another agent.
const AGENTS: &[&str] = &["Task", "Agent"];

fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

fn str_at<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn tokens(usage: &Value) -> Tokens {
    let n = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
    Tokens {
        input: n("input_tokens"),
        output: n("output_tokens"),
        cache_read: n("cache_read_input_tokens"),
        cache_write: n("cache_creation_input_tokens"),
    }
}

/// The steps one tool call produces.
fn steps_of(name: &str, input: &Value, at: f64) -> Vec<Step> {
    match name {
        "Bash" => command_steps(str_at(input, "command"), at),
        "Skill" => {
            let skill = str_at(input, "skill");
            if skill.is_empty() { Vec::new() } else { vec![Step::Skill { at, name: skill.to_string(), version: String::new() }] }
        }
        "Read" => {
            crate::shape::skill_read(str_at(input, "file_path")).map(|name| Step::Skill { at, name, version: String::new() }).into_iter().collect()
        }
        _ if EDITS.contains(&name) => vec![Step::Edit { at }],
        _ => Vec::new(),
    }
}

struct Reader<'a> {
    builder: Builder,
    ctx: &'a Context<'a>,
    id: String,
    replies: BTreeSet<String>,
    last_stop: String,
    interrupted_last: bool,
}

impl Reader<'_> {
    fn assistant(&mut self, record: &Value, at: Option<f64>) {
        let message = record.get("message").unwrap_or(&Value::Null);
        // One reply is written as several records, one per block, each repeating its usage.
        let reply = str_at(message, "id");
        if !reply.is_empty() && self.replies.insert(reply.to_string()) {
            self.builder.reply(str_at(message, "model"), tokens(message.get("usage").unwrap_or(&Value::Null)));
        }
        if let Some(stop) = message.get("stop_reason").and_then(Value::as_str) {
            self.last_stop = stop.to_string();
            self.interrupted_last = false;
        }
        for block in message.get("content").and_then(Value::as_array).into_iter().flatten() {
            if str_at(block, "type") != "tool_use" {
                continue;
            }
            let name = str_at(block, "name");
            if AGENTS.contains(&name) {
                self.builder.session.subagents += 1;
            }
            let at = at.unwrap_or(self.builder.session.ended);
            self.builder.call(str_at(block, "id"), name, at, steps_of(name, block.get("input").unwrap_or(&Value::Null), at));
        }
    }

    fn user(&mut self, record: &Value, at: Option<f64>) {
        let content = record.get("message").and_then(|m| m.get("content")).unwrap_or(&Value::Null);
        if let Value::String(text) = content {
            self.interrupted_last = text.starts_with("[Request interrupted");
            return;
        }
        for block in content.as_array().into_iter().flatten() {
            match str_at(block, "type") {
                "tool_result" => {
                    let error = block.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                    let output = text_of(block.get("content").unwrap_or(&Value::Null));
                    self.builder.result(str_at(block, "tool_use_id"), at, error, &output);
                }
                "text" => self.interrupted_last = str_at(block, "text").starts_with("[Request interrupted"),
                _ => {}
            }
        }
    }

    fn line(&mut self, record: &Value) {
        let kind = str_at(record, "type");
        if !matches!(kind, "assistant" | "user" | "system") {
            return;
        }
        if self.id.is_empty() {
            self.id = str_at(record, "sessionId").to_string();
        }
        let at = time::parse(str_at(record, "timestamp"));
        self.builder.seen(at);
        self.builder.place(str_at(record, "cwd"), self.ctx);
        self.builder.branch(str_at(record, "gitBranch"));
        if self.builder.session.agent_version.is_empty() {
            self.builder.session.agent_version = str_at(record, "version").to_string();
        }
        match kind {
            "assistant" => self.assistant(record, at),
            "user" => self.user(record, at),
            _ => {}
        }
    }
}

/// One session from the text of its transcript. `None` when it holds no session (no record of a turn).
pub fn read(text: &str, ctx: &Context) -> Option<forjen_contract::lab::Session> {
    let mut reader = Reader {
        builder: Builder::new(SOURCE, ctx.max_steps),
        ctx,
        id: String::new(),
        replies: BTreeSet::new(),
        last_stop: String::new(),
        interrupted_last: false,
    };
    for line in text.lines() {
        if let Ok(record) = serde_json::from_str::<Value>(line) {
            reader.line(&record);
        }
    }
    reader.builder.session.outcome = match (reader.interrupted_last, reader.last_stop.as_str()) {
        (true, _) => Outcome::Interrupted,
        (false, "end_turn" | "stop_sequence") => Outcome::Completed,
        _ => Outcome::Unknown,
    };
    let id = reader.id.clone();
    reader.builder.finish(&id, ctx)
}
