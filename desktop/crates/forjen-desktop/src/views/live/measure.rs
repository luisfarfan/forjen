//! What a frame of the picture costs, for docs/evidence.md. With `FORJEN_DESKTOP_REPORT_FRAMES=N` the
//! picture pans and zooms by itself for N frames once it is drawn, as fast as the screen asks for them,
//! and says on stderr what each took. Without it nothing here runs.

use std::time::{Duration, Instant};

use forjen_desktop_core::live::layout::Camera;

pub struct Frames {
    left: usize,
    begun: Option<Instant>,
    work: Vec<f64>,
    apart: Vec<f64>,
    seen: u64,
}

impl Frames {
    pub fn asked() -> Option<Frames> {
        let left = std::env::var("FORJEN_DESKTOP_REPORT_FRAMES").ok()?.parse().ok()?;
        Some(Frames { left, begun: None, work: vec![], apart: vec![], seen: 0 })
    }

    /// A frame begins: where to look from, while there are frames left.
    pub fn begin(&mut self, from: Camera, (w, h): (f32, f32)) -> Option<Camera> {
        let now = Instant::now();
        if let Some(last) = self.begun.replace(now).filter(|_| self.left > 0) {
            self.apart.push(ms(now - last));
        }
        self.left = self.left.checked_sub(1)?;
        let t = self.left as f32 / 60.;
        let way = Camera { x: t.sin().mul_add(6., from.x), y: (t * 0.7).cos().mul_add(4., from.y), ..from };
        Some(way.zoomed((t * 1.3).sin().mul_add(0.01, 1.), w / 2., h / 2.))
    }

    /// The picture was painted; `said` is when FORJEN made the document it shows.
    pub fn painted(&mut self, revision: u64, said: f64) {
        if std::mem::replace(&mut self.seen, revision) != revision {
            eprintln!("forjen-desktop: revision {revision} painted {:.0} ms after FORJEN made it", (super::lists::now() - said) * 1000.);
        }
        let Some(begun) = self.begun else { return };
        if self.left > 0 {
            self.work.push(ms(begun.elapsed()));
        } else if !self.work.is_empty() {
            report("work of a frame", &mut self.work);
            report("between frames", &mut self.apart);
        }
    }
}

fn ms(of: Duration) -> f64 {
    of.as_secs_f64() * 1000.
}

fn report(what: &str, all: &mut Vec<f64>) {
    all.sort_by(f64::total_cmp);
    let at = |q: f64| all.get(((all.len() as f64 - 1.) * q) as usize).copied().unwrap_or_default();
    eprintln!("forjen-desktop: {what}: p50 {:.2} ms, p95 {:.2} ms, p99 {:.2} ms, n={}", at(0.5), at(0.95), at(0.99), all.len());
    all.clear();
}
