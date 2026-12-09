//! Certifies the desktop's history path against a real `forjen` and a queue of any size: it reads every
//! page the way the Executions screen does (cursor, else a growing limit), holds at most `HELD` runs, and
//! times the first page, the whole walk, a search and a filter, with the memory this process holds.
//!
//! `FORJEN_ISOLATED_ENGINE=/path/to/queue cargo run --release --example certify -- /path/to/forjen`

use std::time::Instant;

use forjen_desktop_core::exec::CancelToken;
use forjen_desktop_core::gateway::{Cli, Client};
use forjen_desktop_core::history::{Filter, History};
use forjen_desktop_core::model::run::Outcome;
use forjen_desktop_core::request::{Machine, RunFilter};

const PAGE: u32 = 2000;
const HELD: usize = 250_000;

fn rss_mb() -> f64 {
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse::<f64>().unwrap_or(0.0) / 1024.0
}

fn main() {
    let binary = std::env::args().nth(1).expect("the forjen binary");
    let env: Vec<(String, String)> =
        ["FORJEN_ISOLATED_ENGINE", "FORJEN_HOME"].iter().filter_map(|k| std::env::var(k).ok().map(|v| ((*k).to_owned(), v))).collect();
    let client = Client::new(Cli { binary: binary.into(), env });
    let cancel = CancelToken::new();
    let caps = client.capabilities(&cancel).expect("forjen answers");
    println!("forjen {} · cursors {}", caps.version, caps.cursors());
    let before = rss_mb();

    let started = Instant::now();
    let first = client.runs(&Machine::Local, &RunFilter { limit: PAGE, ..Default::default() }, &cancel).expect("first page");
    let mut history = History::default();
    let mut next = first.next.clone();
    history.replace(first.runs);
    println!("first page: {} runs in {:.0} ms", history.len(), started.elapsed().as_secs_f64() * 1000.0);

    let mut pages = 1;
    let mut let_go = 0;
    // Up to the cap; the cursor of what is left is kept, as the Executions screen keeps it ("Load older").
    while history.len() < HELD {
        let Some(cursor) = next.take() else { break };
        let page = client.runs(&Machine::Local, &RunFilter { limit: PAGE, cursor: Some(cursor), ..Default::default() }, &cancel).expect("page");
        next = page.next.clone();
        history.append_page(page.runs);
        let_go += history.truncate(HELD);
        pages += 1;
    }
    let walk = started.elapsed();
    println!(
        "walk: {} pages, {} runs held (at most {HELD}), {} let go, more left: {}, in {:.2} s ({:.0} ms a page)",
        pages,
        history.len(),
        let_go,
        next.is_some(),
        walk.as_secs_f64(),
        walk.as_secs_f64() * 1000.0 / f64::from(pages)
    );
    let ids: std::collections::HashSet<&str> = history.runs().iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids.len(), history.len(), "no run held twice");
    assert!(history.runs().windows(2).all(|w| w[0].requested >= w[1].requested), "newest first");

    let t = Instant::now();
    let found = history.select(&Filter { text: "repo-17".into(), ..Default::default() });
    println!("search 'repo-17': {} matches in {:.1} ms", found.len(), t.elapsed().as_secs_f64() * 1000.0);
    let t = Instant::now();
    let failed = history.select(&Filter { outcome: Some(Outcome::Failed), ..Default::default() });
    println!("filter failed: {} in {:.1} ms", failed.len(), t.elapsed().as_secs_f64() * 1000.0);
    let t = Instant::now();
    let fresh = client.runs(&Machine::Local, &RunFilter { limit: 50, ..Default::default() }, &cancel).expect("live");
    let changed = history.merge(&fresh.runs);
    println!("live merge of the newest 50: changed {changed} in {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    println!("memory: {:.0} MB before, {:.0} MB holding {} runs", before, rss_mb(), history.len());
}
