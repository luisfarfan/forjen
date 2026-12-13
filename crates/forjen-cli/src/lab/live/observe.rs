//! `forjen lab observe FILE`: what a provider said of pull requests, releases, deployments and served
//! revisions, one `delivery-observation` per line, kept in the lab of the organization. Whoever asks the
//! provider (`gh`, `glab`, a probe) writes the lines: FORJEN reaches no network and holds no credential.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;

use forjen_contract::exit;
use forjen_contract::live::{DeliveryKind, DeliveryObservation};

/// Bytes read at once, and observations kept of each kind in each repository, the newest first.
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const KEPT: usize = 200;
/// How far ahead of this machine's clock another's may be, in seconds.
const AHEAD: f64 = 300.0;

pub fn file() -> PathBuf {
    super::super::dir().join("deliveries.jsonl")
}

pub fn kept() -> BTreeMap<String, DeliveryObservation> {
    lines(&std::fs::read_to_string(file()).unwrap_or_default()).0
}

/// What is kept, and the lines this FORJEN cannot read: a newer one wrote them, and they are its own.
fn lines(text: &str) -> (BTreeMap<String, DeliveryObservation>, Vec<String>) {
    let (mut all, mut others) = (BTreeMap::new(), Vec::new());
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        match serde_json::from_str::<DeliveryObservation>(line) {
            Ok(one) => drop(all.insert(one.key(), one)),
            Err(_) => others.push(line.to_string()),
        }
    }
    (all, others)
}

/// Where a line could not be read, and not what it says there: serde quotes the value it refused.
fn unread(error: &serde_json::Error) -> String {
    let text = error.to_string();
    let field = text.strip_prefix("unknown field ").or_else(|| text.strip_prefix("missing field ")).and_then(|rest| rest.split('`').nth(1));
    let about = field.filter(|f| f.len() <= 40).map(|f| format!(", at field `{f}`")).unwrap_or_default();
    format!("not a delivery-observation{about} (column {})", error.column())
}

/// Every line, or none: half an answer kept would read as the whole of it.
fn parse(text: &str, now: f64) -> Result<Vec<DeliveryObservation>, String> {
    let written = text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty());
    let one = |(at, line): (usize, &str)| {
        let said: DeliveryObservation = serde_json::from_str(line).map_err(|e| format!("line {}: {}", at + 1, unread(&e)))?;
        if said.schema != forjen_contract::SCHEMA {
            return Err(format!("line {}: schema {}, this FORJEN reads {}", at + 1, said.schema, forjen_contract::SCHEMA));
        }
        said.check().map_err(|e| format!("line {}: {e}", at + 1))?;
        // One from the future would stand over every later answer.
        if said.at.max(said.observed) > now + AHEAD {
            return Err(format!("line {}: at or observed is later than now: both are Unix seconds", at + 1));
        }
        Ok(said)
    };
    written.map(one).collect()
}

/// Joins what was said with what was kept: the last answer about each thing stands, whatever the order
/// they arrive in. Returns how many said something new.
fn merge(all: &mut BTreeMap<String, DeliveryObservation>, said: Vec<DeliveryObservation>) -> usize {
    let mut news = 0;
    for one in said {
        match all.get(&one.key()) {
            Some(known) if known.observed >= one.observed => {}
            _ => {
                news += 1;
                all.insert(one.key(), one);
            }
        }
    }
    let mut newest: Vec<(&String, &DeliveryObservation)> = all.iter().collect();
    newest.sort_by(|a, b| b.1.at.total_cmp(&a.1.at).then_with(|| a.0.cmp(b.0)));
    let mut count: BTreeMap<(String, DeliveryKind), usize> = BTreeMap::new();
    let old = |(key, one): (&String, &DeliveryObservation)| {
        let n = count.entry((one.repository.clone(), one.kind)).or_default();
        *n += 1;
        (*n > KEPT).then(|| key.clone())
    };
    let dropped: Vec<String> = newest.into_iter().filter_map(old).collect();
    dropped.iter().for_each(|key| drop(all.remove(key)));
    news
}

/// `path`: a file, or `-` for what is piped in.
pub fn observe(path: &str) -> Result<i32, String> {
    let mut text = String::new();
    let read = if path == "-" {
        std::io::stdin().take(MAX_BYTES + 1).read_to_string(&mut text)
    } else {
        std::fs::File::open(path).and_then(|f| f.take(MAX_BYTES + 1).read_to_string(&mut text))
    };
    read.map_err(|e| format!("{path}: {e}"))?;
    if text.len() as u64 > MAX_BYTES {
        return Err(format!("{path} is larger than {MAX_BYTES} bytes: nothing was kept"));
    }
    let said = parse(&text, forjen_engine::sys::now())?;
    let mut redactor = super::super::redactor();
    let total = said.len();
    let clean: Vec<DeliveryObservation> = said.into_iter().filter_map(|d| super::super::clean(d, &mut redactor)).collect();
    let _turn = super::super::turn()?;
    let (mut all, others) = lines(&std::fs::read_to_string(file()).unwrap_or_default());
    let news = merge(&mut all, clean);
    if news > 0 {
        let ours = all.values().filter_map(|v| serde_json::to_string(v).ok());
        let text: String = ours.chain(others).map(|l| l + "\n").collect();
        crate::materialize::write_atomic(&file(), text.as_bytes())?;
        println!("{news} of {total} observation(s) said something new; {} kept.", all.len());
    } else {
        println!("Nothing to do: {total} observation(s), none newer than what is kept.");
    }
    Ok(exit::PASS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: u32, observed: f64, state: &str) -> String {
        format!(
            r#"{{"schema":1,"source":"github","source_id":"pull/{id}","kind":"pull","repository":"acme/api","state":"{state}","name":"{id}","commit":"{}","at":{observed},"observed":{observed}}}"#,
            "a".repeat(40)
        )
    }

    #[test]
    fn the_last_answer_stands_whatever_the_order_and_a_repeated_one_changes_nothing() {
        let mut all = BTreeMap::new();
        assert_eq!(merge(&mut all, parse(&line(1, 20.0, "merged"), 1e9).unwrap()), 1);
        assert_eq!(merge(&mut all, parse(&line(1, 10.0, "open"), 1e9).unwrap()), 0, "an older answer that arrives late is not news");
        assert_eq!(merge(&mut all, parse(&line(1, 20.0, "merged"), 1e9).unwrap()), 0);
        assert_eq!(all.values().next().unwrap().state, forjen_contract::live::DeliveryState::Merged);
    }

    #[test]
    fn one_line_that_is_wrong_keeps_none() {
        let text = format!("{}\n{}", line(1, 1.0, "open"), line(2, 1.0, "open").replace(&"a".repeat(40), "main"));
        assert!(parse(&text, 1e9).unwrap_err().starts_with("line 2"));
        assert!(parse("{\"schema\":1,\"token\":\"x\"}", 1e9).is_err(), "a field nobody reads is refused");
    }

    #[test]
    fn what_is_kept_of_a_repository_is_bounded() {
        let mut all = BTreeMap::new();
        let many: Vec<DeliveryObservation> = (0..KEPT as u32 + 5).flat_map(|n| parse(&line(n, 1.0 + f64::from(n), "open"), 1e9).unwrap()).collect();
        merge(&mut all, many);
        assert_eq!(all.len(), KEPT);
        assert!(!all.contains_key("github:acme/api:pull/0"), "the oldest go first");
    }

    #[test]
    fn an_answer_from_the_future_is_refused_and_what_is_refused_is_not_repeated() {
        assert!(parse(&line(1, 1_000_000.0 * 1e6, "open"), 1e9).unwrap_err().contains("later than now"), "milliseconds are not seconds");
        assert!(parse(&line(1, 1e9 + 60.0, "open"), 1e9).is_ok(), "clocks differ by a little");
        let url = |url: &str| line(1, 1.0, "open").replace("\"at\"", &format!("\"url\":\"{url}\",\"at\""));
        for said in [
            url("https://me:hunter2@example.com/x"),
            url("http://hunter2.example.com"),
            line(1, 1.0, "hunter2"),
            line(1, 1.0, "open").replace(&"a".repeat(40), "hunter2"),
        ] {
            let why = parse(&said, 1e9).unwrap_err();
            assert!(why.starts_with("line 1") && !why.contains("hunter2"), "{why}");
        }
        assert!(parse(&url("https://example.com/a@b"), 1e9).is_ok());
    }

    #[test]
    fn lines_a_newer_forjen_kept_are_carried_over() {
        let newer = line(2, 1.0, "open").replace("\"schema\":1", "\"schema\":1,\"new\":true");
        let (all, others) = lines(&format!("{}\n{newer}\n", line(1, 1.0, "open")));
        assert_eq!((all.len(), others), (1, vec![newer]));
    }
}
