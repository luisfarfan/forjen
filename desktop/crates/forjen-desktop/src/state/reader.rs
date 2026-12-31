//! How the hub reaches FORJEN: the client, the reads in flight, and the token that stops them all.

use forjen_desktop_core::i18n::tr;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use forjen_desktop_core::exec::CancelToken;
use forjen_desktop_core::gateway::{Cli, Client, Gateway, Shared, locate_binary};
use forjen_desktop_core::source::Problem;
use gpui_kit::{AppContext as _, AsyncApp, Context, WeakEntity};

use crate::hub::Hub;

pub struct Reader {
    /// The binary in use, or "(recorded)" when the gateway was given.
    pub binary: Option<PathBuf>,
    client: Option<Arc<Shared>>,
    /// A gateway given at construction (tests, demonstrations): used instead of finding the binary.
    given: Option<Arc<dyn Gateway>>,
    in_flight: HashSet<String>,
    /// The newest request of each slot (a screen's document, a machine's snapshot): an answer to an
    /// older one is dropped when it arrives, so a slow old answer never replaces a newer state.
    latest: HashMap<String, u64>,
    /// The request number each key in flight was started as, so asking it again makes it the newest.
    asked: HashMap<String, u64>,
    /// The last number given in each slot: numbers are never given twice, even when `latest` goes back.
    issued: HashMap<String, u64>,
    shutdown: CancelToken,
}

fn no_binary() -> Problem {
    Problem::Unreachable(tr("the forjen binary was not found: install FORJEN, or set its path in Settings (or FORJEN_DESKTOP_BIN)").into())
}

/// A queue apart, for demonstrations and tests (`FORJEN_ISOLATED_ENGINE` passed through as is).
fn isolated_env() -> Vec<(String, String)> {
    std::env::var("FORJEN_ISOLATED_ENGINE").map(|dir| vec![("FORJEN_ISOLATED_ENGINE".to_owned(), dir)]).unwrap_or_default()
}

impl Reader {
    pub fn new(given: Option<Arc<dyn Gateway>>) -> Self {
        Reader {
            binary: None,
            client: None,
            given,
            in_flight: HashSet::new(),
            latest: HashMap::new(),
            asked: HashMap::new(),
            issued: HashMap::new(),
            shutdown: CancelToken::new(),
        }
    }

    /// Uses the given gateway, else finds the binary (`configured` first).
    pub fn connect(&mut self, configured: Option<&Path>) {
        if let Some(given) = self.given.clone() {
            self.binary = Some(PathBuf::from("(recorded)"));
            self.client = Some(Arc::new(Client::new(given)));
            return;
        }
        self.binary = locate_binary(configured);
        self.client = self.binary.clone().map(|binary| {
            let gateway: Arc<dyn Gateway> = Arc::new(Cli { binary, env: isolated_env() });
            Arc::new(Client::new(gateway))
        });
    }

    pub fn client(&self) -> Option<Arc<Shared>> {
        self.client.clone()
    }

    /// Marks `key` as being read; false when it already was.
    pub fn claim(&mut self, key: &str) -> bool {
        self.in_flight.insert(key.to_owned())
    }

    pub fn release(&mut self, key: &str) {
        self.in_flight.remove(key);
        self.asked.remove(key);
    }

    pub fn busy(&self, key: &str) -> bool {
        self.in_flight.contains(key)
    }

    /// Starts a new request in `slot`; earlier ones in it become stale.
    pub fn next_in(&mut self, slot: &str) -> u64 {
        let n = self.issued.entry(slot.to_owned()).or_default();
        *n += 1;
        self.latest.insert(slot.to_owned(), *n);
        *n
    }

    /// The number of a new request of `slot` for `key`, or none when the same question is on its way:
    /// asked again, its answer becomes the newest of the slot again, even if another question of the slot
    /// was asked in between (A, then B, then A).
    fn ask_latest(&mut self, slot: &str, key: &str) -> Option<u64> {
        if self.busy(key) {
            if let Some(n) = self.asked.get(key) {
                self.latest.insert(slot.to_owned(), *n);
            }
            return None;
        }
        let n = self.next_in(slot);
        self.asked.insert(key.to_owned(), n);
        Some(n)
    }

    /// Whether `n` is still the newest request of `slot`.
    pub fn is_latest(&self, slot: &str, n: u64) -> bool {
        self.latest.get(slot).is_some_and(|latest| *latest == n)
    }

    /// Like `fetch`, for a slot whose newest request is the only one that counts: `key` names the exact
    /// question (the same question already in flight is not asked twice), `slot` what it fills. An answer
    /// that arrives after a newer request of the same slot was made is dropped.
    pub fn fetch_latest<T, J, A>(&mut self, slot: &str, key: String, cx: &mut Context<Hub>, job: J, apply: A)
    where
        T: Send + 'static,
        J: FnOnce(&Shared, &CancelToken) -> Result<T, Problem> + Send + 'static,
        A: FnOnce(&mut Hub, Result<T, Problem>) + 'static,
    {
        let Some(n) = self.ask_latest(slot, &key) else { return };
        let slot = slot.to_owned();
        self.fetch(key, cx, job, move |hub, result| {
            if hub.reader.is_latest(&slot, n) {
                apply(hub, result);
            }
        });
    }

    /// A token for work that must stop when the app does.
    pub fn token(&self) -> CancelToken {
        self.shutdown.child()
    }

    /// Stops everything started; true when something was running (its commands need a moment to end).
    pub fn shutdown(&mut self) -> bool {
        self.shutdown.cancel();
        !self.in_flight.is_empty()
    }

    /// Runs `job` on the background executor and hands its result to `apply` on the main thread. A key
    /// already in flight is not asked again.
    pub fn fetch<T, J, A>(&mut self, key: String, cx: &mut Context<Hub>, job: J, apply: A)
    where
        T: Send + 'static,
        J: FnOnce(&Shared, &CancelToken) -> Result<T, Problem> + Send + 'static,
        A: FnOnce(&mut Hub, Result<T, Problem>) + 'static,
    {
        let Some(client) = self.client.clone() else {
            cx.spawn(async move |this: WeakEntity<Hub>, cx: &mut AsyncApp| {
                this.update(cx, |hub, cx| {
                    apply(hub, Err(no_binary()));
                    hub.settled(cx);
                })
                .ok();
            })
            .detach();
            return;
        };
        if !self.claim(&key) {
            return;
        }
        let cancel = self.shutdown.clone();
        cx.spawn(async move |this: WeakEntity<Hub>, cx: &mut AsyncApp| {
            let result = cx.background_spawn(async move { job(&client, &cancel) }).await;
            this.update(cx, |hub, cx| {
                hub.reader.release(&key);
                apply(hub, result);
                hub.settled(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_asked_again_while_on_its_way_is_the_newest_again() {
        let mut reader = Reader::new(None);
        let a = reader.ask_latest("slot", "a").unwrap();
        reader.claim("a");
        let b = reader.ask_latest("slot", "b").unwrap();
        reader.claim("b");
        assert!(reader.is_latest("slot", b) && !reader.is_latest("slot", a));
        assert_eq!(reader.ask_latest("slot", "a"), None, "not asked twice");
        assert!(reader.is_latest("slot", a), "A's answer is the one kept");
        assert!(!reader.is_latest("slot", b), "B's answer is dropped");
        reader.release("a");
        let again = reader.ask_latest("slot", "a").unwrap();
        assert!(reader.is_latest("slot", again) && again > b);
    }
}
