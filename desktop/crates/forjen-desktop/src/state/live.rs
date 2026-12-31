//! The live flow, followed while its screen is open: one `forjen lab live --follow`, which says each change
//! as it happens. Leaving the screen, choosing another organization or closing the app ends it; nothing
//! is followed in the background. Only a first reading that has not ended when the screen is left goes on, for
//! a while: what it read is there when the person comes back.

use forjen_desktop_core::i18n::tr;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use forjen_contract::live::LiveFlow;
use forjen_desktop_core::exec::{CancelToken, Flow};
use forjen_desktop_core::gateway::{Capabilities, Shared};
use forjen_desktop_core::live::{self, Change};
use forjen_desktop_core::request::Org;
use forjen_desktop_core::source::{Problem, Source};
use gpui_kit::{App, AsyncApp, Context, WeakEntity};

use crate::actions::Module;
use crate::hub::Hub;

/// Repositories followed when no organization is chosen: the most recently active ones of this machine.
const MACHINE_REPOS: usize = 30;
/// Attempts to start again a follow that ended by itself, before saying it stopped.
const ATTEMPTS: u32 = 6;
/// How long a follow has to last for the next one that ends to be counted from the first again.
const LASTED: Duration = Duration::from_secs(60);
/// How long a first reading may go on once its screen is left.
const UNSEEN: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq)]
struct Asked {
    org: Option<Org>,
    roots: Vec<PathBuf>,
}

#[derive(Default)]
pub struct Live {
    pub flow: Source<Arc<LiveFlow>>,
    /// What changed while it was followed, the newest first.
    pub changes: VecDeque<Change>,
    /// Bumped with each document, so that what is drawn from it is made again only then.
    pub revision: u64,
    asked: Option<Asked>,
    /// What the document held answers: kept when the screen is left, to be shown again with its age.
    shows: Option<Asked>,
    stop: Option<CancelToken>,
    /// FORJEN said something since it was last started: before that, what is shown is from another time.
    answered: bool,
    /// It said everything once since then, what is uncommitted included.
    whole: bool,
    /// Its screen was left before that: when it is ended all the same.
    until: Option<Instant>,
    attempt: u32,
}

impl Live {
    /// Whether FORJEN is being followed now: what is shown is as it happens.
    pub fn following(&self) -> bool {
        self.started() && self.answered
    }

    /// Whether FORJEN was asked, answered or not yet.
    pub fn started(&self) -> bool {
        self.stop.is_some()
    }

    /// Its screen is not shown. Returns whether it goes on, and whether that begins now.
    fn unseen(&mut self, now: Instant) -> (bool, bool) {
        let begins = self.until.is_none();
        let until = *self.until.get_or_insert(now + UNSEEN);
        (self.started() && !self.whole && now < until, begins)
    }

    fn end(&mut self) {
        self.until = None;
        if let Some(stop) = self.stop.take() {
            stop.cancel();
        }
    }

    fn arrived(&mut self, answer: Result<LiveFlow, Problem>) {
        // Nor is what changes while its screen is not shown.
        self.answered &= self.until.is_none();
        match answer {
            Ok(flow) => {
                self.whole = !flow.nodes.iter().any(live::board::uncounted);
                // What changed while nobody looked has no moment: only what is seen to change is news.
                if let Some(last) = self.flow.value().filter(|_| self.answered) {
                    live::remember(&mut self.changes, live::changes(last, &flow));
                }
                self.answered = true;
                self.flow.settle(Ok(Arc::new(flow)), SystemTime::now());
            }
            Err(problem) => self.flow.settle(Err(problem), SystemTime::now()),
        }
        self.revision += 1;
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.end();
    }
}

fn wanted(hub: &Hub) -> Option<Asked> {
    if hub.module != Module::Live {
        return None;
    }
    let org = hub.org.org();
    let roots = match hub.org.harness_root() {
        Some(root) => vec![root.to_path_buf()],
        None if org.is_some() => vec![],
        None => hub.projects().iter().filter_map(|p| p.root().cloned()).filter(|root| root.is_dir()).take(MACHINE_REPOS).collect(),
    };
    Some(Asked { org, roots })
}

/// Follows what the screen shows, or nothing when it is not open. Called whenever that may have changed;
/// following the same thing already is left alone.
pub fn ensure(hub: &mut Hub, cx: &mut Context<Hub>) {
    let Some(asked) = wanted(hub) else { return leave(hub, cx) };
    hub.live.until = None;
    if hub.live.asked.as_ref() != Some(&asked) {
        hub.live.end();
        // Another organization's work is never shown as this one's, not even while the new one is read.
        // Returning to the screen shows what was last known, with its age, until FORJEN answers.
        if hub.live.shows.as_ref() != Some(&asked) {
            (hub.live.flow, hub.live.shows) = (Source::Idle, None);
            hub.live.changes.clear();
            hub.live.revision += 1;
        }
        (hub.live.attempt, hub.live.asked) = (0, None);
    } else if hub.live.started() {
        return;
    }
    let Some(caps) = hub.caps.value().cloned() else {
        // Asked again once it is known what this FORJEN offers; that it cannot be known is said.
        if let Some(problem) = hub.caps.problem().cloned() {
            hub.live.arrived(Err(problem));
        }
        return;
    };
    (hub.live.asked, hub.live.shows) = (Some(asked.clone()), Some(asked.clone()));
    if asked.roots.is_empty() {
        let why = if asked.org.is_some() {
            tr("choose the harness folder of this organization in Settings")
        } else {
            tr("no repository was seen on this machine yet")
        };
        hub.live.arrived(Err(Problem::Refused { code: None, message: why.into() }));
        return;
    }
    start(hub, asked, caps, cx);
}

/// Its screen is not shown: nothing is followed, but for a first reading that has not ended.
fn leave(hub: &mut Hub, cx: &mut Context<Hub>) {
    let (goes_on, begins) = hub.live.unseen(cx.background_executor().now());
    if !goes_on {
        hub.live.end();
        hub.live.asked = None;
    } else if begins {
        end_later(cx);
    }
}

/// Asks again whether a reading nobody sees goes on, once its time is over.
fn end_later(cx: &mut Context<Hub>) {
    cx.spawn(async move |this: WeakEntity<Hub>, cx: &mut AsyncApp| {
        cx.background_executor().timer(UNSEEN).await;
        let _ = this.update(cx, ensure);
    })
    .detach();
}

/// Reads everything again (⌘R).
pub fn restart(hub: &mut Hub, cx: &mut Context<Hub>) {
    hub.live.end();
    hub.live.attempt = 0;
    ensure(hub, cx);
}

type Answers = async_channel::Sender<Result<LiveFlow, Problem>>;

fn read(client: &Shared, caps: &Capabilities, asked: &Asked, stop: &CancelToken, sender: &Answers) {
    let mut send = |answer| if sender.send_blocking(answer).is_ok() { Flow::Continue } else { Flow::Stop };
    let ended = client.lab_as(asked.org.as_ref()).live(caps, asked.roots.clone(), stop, &mut send);
    let problem = match ended {
        Err(problem) => Some(problem),
        Ok(Some(code)) if code != 0 => Some(Problem::Refused { code: Some(code), message: tr("FORJEN could not follow these repositories").into() }),
        Ok(_) => None,
    };
    if let Some(problem) = problem.filter(|_| !stop.is_cancelled()) {
        let _ = sender.send_blocking(Err(problem));
    }
}

fn start(hub: &mut Hub, asked: Asked, caps: Capabilities, cx: &mut Context<Hub>) {
    let Some(client) = hub.reader.client() else { return };
    let stop = hub.reader.token();
    (hub.live.stop, hub.live.answered, hub.live.whole) = (Some(stop.clone()), false, false);
    let began = cx.background_executor().now();
    hub.live.flow.begin();
    let (sender, receiver) = async_channel::bounded(16);
    let (job, token) = (asked.clone(), stop.clone());
    run(move || read(&client, &caps, &job, &token, &sender), cx);
    cx.spawn(async move |this: WeakEntity<Hub>, cx: &mut AsyncApp| {
        while let Ok(answer) = receiver.recv().await {
            let kept = this.update(cx, |hub, cx| receive(hub, answer, &asked, &stop, cx));
            if !matches!(kept, Ok(true)) {
                return;
            }
        }
        let pause = this.update(cx, |hub, cx| if stop.is_cancelled() { None } else { ended(hub, began, cx) });
        if let Ok(Some(pause)) = pause {
            cx.background_executor().timer(pause).await;
            let _ = this.update(cx, ensure);
        }
    })
    .detach();
}

/// Takes an answer, if it is still of what is followed. Returns whether it is.
fn receive(hub: &mut Hub, answer: Result<LiveFlow, Problem>, asked: &Asked, stop: &CancelToken, cx: &mut Context<Hub>) -> bool {
    if stop.is_cancelled() || hub.live.asked.as_ref() != Some(asked) {
        return false;
    }
    hub.live.arrived(answer);
    if hub.live.until.is_some() {
        // Nobody sees it: it ends here if that was all of the first reading.
        leave(hub, cx);
    }
    cx.notify();
    true
}

/// A follow ended by itself: how long to wait before it is started again, longer each time, and nothing once
/// it was tried enough.
fn ended(hub: &mut Hub, began: Instant, cx: &mut Context<Hub>) -> Option<Duration> {
    let lasted = cx.background_executor().now().duration_since(began) >= LASTED;
    hub.live.stop = None;
    hub.live.attempt = if lasted { 1 } else { hub.live.attempt + 1 };
    let again = hub.live.attempt <= ATTEMPTS;
    if !again && hub.live.flow.problem().is_none() {
        hub.live.arrived(Err(Problem::Refused {
            code: None,
            message: tr("FORJEN stopped each time it was asked to follow: read again to try once more").into(),
        }));
    }
    cx.notify();
    again.then(|| Duration::from_millis(500 << hub.live.attempt.min(5)))
}

/// A follow lasts as long as its screen: a thread of its own, not one of the app's pool. The headless
/// tests answer at once from a recording, on their scheduler.
fn run(job: impl FnOnce() + Send + 'static, cx: &App) {
    if cfg!(test) {
        use gpui_kit::AppContext as _;
        cx.background_spawn(async move { job() }).detach();
    } else {
        std::thread::spawn(job);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_nobody_sees_ends_in_time_or_once_it_said_everything() {
        let now = Instant::now();
        let mut live = Live::default();
        live.stop = Some(CancelToken::new());
        assert_eq!(live.unseen(now), (true, true));
        assert_eq!(live.unseen(now + UNSEEN / 2), (true, false), "asking again gives it no more time");
        assert_eq!(live.unseen(now + UNSEEN), (false, false));
        live.whole = true;
        assert_eq!(live.unseen(now), (false, false));
    }
}
