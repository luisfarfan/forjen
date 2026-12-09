//! How the hub reaches FORJEN: the client, the reads in flight, and the token that stops them all.

use std::collections::HashSet;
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
    shutdown: CancelToken,
}

fn no_binary() -> Problem {
    Problem::Unreachable("the forjen binary was not found: install FORJEN, or set its path in Settings (or FORJEN_DESKTOP_BIN)".into())
}

/// A queue apart, for demonstrations and tests (`FORJEN_ISOLATED_ENGINE` passed through as is).
fn isolated_env() -> Vec<(String, String)> {
    std::env::var("FORJEN_ISOLATED_ENGINE").map(|dir| vec![("FORJEN_ISOLATED_ENGINE".to_owned(), dir)]).unwrap_or_default()
}

impl Reader {
    pub fn new(given: Option<Arc<dyn Gateway>>) -> Self {
        Reader { binary: None, client: None, given, in_flight: HashSet::new(), shutdown: CancelToken::new() }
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
    }

    pub fn busy(&self, key: &str) -> bool {
        self.in_flight.contains(key)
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
