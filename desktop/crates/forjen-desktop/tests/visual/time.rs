//! Made-up answers about where time goes, in FORJEN's shape: a check's whole time (`slow`) beside the part
//! that says what is wrong with it, and how long its runs take.

use forjen_desktop_core::gateway::Recording;
use forjen_desktop_core::request::Request as R;
use serde_json::{Value, json};

use crate::demo;

/// What the screen shows in the states the usual demo is not in.
#[derive(Clone, Copy, Debug)]
pub enum State {
    Empty,
    One,
    /// Many checks, long names, and waiting for a turn among the biggest costs.
    Many,
    /// A FORJEN before bottlenecks.
    Old,
}

impl State {
    pub const ALL: [State; 4] = [State::Empty, State::One, State::Many, State::Old];
}

/// A check: repository, name, hours, runs, usual and slow seconds.
type Ran<'a> = (&'a str, &'a str, f64, u32, f64, f64);

const USUAL: [Ran; 5] = [
    ("api", "test", 9.42, 64, 490., 815.),
    ("web", "e2e", 4.6, 41, 385., 790.),
    ("api", "lint", 2.1, 38, 190., 260.),
    ("search", "build", 1.7, 33, 171., 340.),
    ("billing", "test", 1.1, 29, 128., 205.),
];

fn measure(kind: &str, (repo, check, hours, runs): (&str, &str, f64, u32), tried: Value) -> Value {
    let what = match kind {
        "slow" => "the time the check's runs took",
        "waiting" => "the time its runs waited for a turn",
        "repeated" => "proved again what an earlier pass had proven (same content, same command)",
        _ => "the time its failed runs took",
    };
    json!({"id": format!("{kind}:{repo}:{check}"), "kind": kind, "repo": repo, "check": check, "hours": hours, "runs": runs,
           "confidence": if runs > 30 { "high" } else { "medium" }, "score": hours, "measure": format!("{runs} run(s), {hours:.1} h: {what}"),
           "evidence": [demo::FAILED, "dd88ddc79034b87836c8c22382a749e2"], "tried": tried})
}

fn slow((repo, check, hours, runs, ..): Ran, tried: Value) -> Value {
    measure("slow", (repo, check, hours, runs), tried)
}

fn report(runs: u32, bottlenecks: Vec<Value>) -> String {
    json!({"schema": 1, "forjen": "0.13.0", "from": 1796000000.0, "to": 1798592000.0, "runs": runs, "bottlenecks": bottlenecks,
           "unknowns": ["31 run(s) name no repository: whose fix they would be cannot be told, and they are left out"]})
    .to_string()
}

pub fn bottlenecks() -> String {
    let shards = json!([{"file": "api-test-shards.toml", "name": "api tests in four shards", "status": "running"}]);
    let mut list: Vec<Value> = USUAL.iter().enumerate().map(|(i, c)| slow(*c, if i == 0 { shards.clone() } else { json!([]) })).collect();
    list.push(measure("flaky", ("web", "e2e", 3.1, 14), json!([])));
    list.push(measure("repeated", ("api", "lint", 1.2, 21), json!([])));
    list.push(measure("waiting", ("web", "e2e", 0.6, 41), json!([])));
    report(412, list)
}

/// The demo's flow with the times of `checks` beside what it already has.
fn flow_of(checks: &[Ran]) -> String {
    let mut flow: Value = serde_json::from_str(include_str!("../fixtures/flow.json")).expect("the demo's flow");
    let list = flow["verifications"].as_array_mut().expect("its checks");
    for (repo, check, hours, runs, usual, slowest) in checks {
        list.push(json!({"repo": repo, "slot": "", "tier": check, "source": "engine", "executions": runs, "cached": 0, "failed": 3,
                         "seconds": hours * 3600., "p50": usual, "p95": slowest, "reasons": []}));
    }
    flow.to_string()
}

pub fn flow() -> String {
    flow_of(&USUAL)
}

const LONG: &str = "integration tests against a real database, with every migration applied from the first one";

pub fn gateway_with(state: State) -> Recording {
    let (found, flow) = match state {
        State::Empty => (report(6, vec![]), flow()),
        State::One => (report(64, vec![slow(USUAL[0], json!([]))]), flow()),
        State::Many => many(),
        State::Old => {
            let schemas = concat!(include_str!("../fixtures/schema.txt"), "harness-report\n");
            return demo::gateway().answer("--version", 0, "forjen 0.4.0\n").answer("schema", 0, schemas);
        }
    };
    let (bottlenecks, lab) =
        (R::LabBottlenecks { since_days: 30, experiments: Some("/work/acme/experiments".into()) }, R::LabFlow { since_days: 30 });
    demo::gateway().answer(&demo::acme(bottlenecks), 0, &found).answer(&demo::args(&lab), 0, &flow).answer(&demo::acme(lab), 0, &flow)
}

fn many() -> (String, String) {
    let names: Vec<String> = (1..=15).map(|i| if i % 4 == 2 { LONG.to_owned() } else { format!("check {i}") }).collect();
    let repos = ["a-service-with-quite-a-long-name", "web", "search", "billing"];
    let checks: Vec<Ran> = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let (hours, runs) = (168. / (i + 1) as f64, 1600 - 90 * i as u32);
            // Half of the runs take a little less than the average; the slow ones pull it up.
            let mean = hours * 3600. / f64::from(runs);
            (repos[(i * 3 + i / 4) % 4], name.as_str(), hours, runs, mean * 0.8, mean * 2.4)
        })
        .collect();
    let adopted = json!([{"file": "a.toml", "name": "one", "status": "adopted"}, {"file": "b.toml", "name": "two", "status": "adopted"}]);
    let mut list: Vec<Value> = checks.iter().enumerate().map(|(i, c)| slow(*c, if i == 0 { adopted.clone() } else { json!([]) })).collect();
    list.push(measure("failing", (checks[2].0, checks[2].1, 40., 620), json!([])));
    list.push(measure("waiting", (checks[1].0, checks[1].1, 61., 1510), json!([])));
    (report(15_480, list), flow_of(&checks))
}
