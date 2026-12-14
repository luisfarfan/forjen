//! Where each thing goes. The column is the stage of the cycle and the band the repository, both known
//! before anything is placed, so the only question left is the order within a column of a band: by where
//! what leads to it is, and by its identifier when that does not decide. No forces, no randomness, no
//! iteration until it settles: the same scene is the same picture, and a change in one repository moves
//! nothing in the bands above it.
//!
//! Sugiyama's method (Dagre and its ports, `layout-rs`) finds the columns and the bands this already has,
//! and reassigns both when an edge appears: `desktop/docs/live-graph.md` has the comparison.

use std::collections::BTreeMap;

use super::scene::{STAGES, Scene};

/// The picture's measures, in points at zoom 1.
pub const NODE: (f32, f32) = (192., 52.);
/// How wide a thing that is a count and a word is.
const COUNT: f32 = 136.;
pub const COLUMN_GAP: f32 = 44.;
/// Between counts, nearer: the eight stages of the organization are read at a glance.
const COUNT_GAP: f32 = 24.;
pub const ROW_GAP: f32 = 12.;
pub const LANE_HEAD: f32 = 34.;
pub const LANE_GAP: f32 = 18.;
pub const TOP: f32 = 34.;
pub const MARGIN: f32 = 20.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }

    pub fn touches(&self, other: &Rect) -> bool {
        self.x <= other.x + other.w && other.x <= self.x + self.w && self.y <= other.y + other.h && other.y <= self.y + self.h
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// One per item of the scene, in its order.
    pub nodes: Vec<Rect>,
    pub lanes: Vec<Rect>,
    /// The stages in use and where each column starts.
    pub columns: Vec<(usize, f32)>,
    pub size: (f32, f32),
}

fn node_width(scene: &Scene) -> f32 {
    if scene.counts { COUNT } else { NODE.0 }
}

fn column_gap(scene: &Scene) -> f32 {
    if scene.counts { COUNT_GAP } else { COLUMN_GAP }
}

pub fn place(scene: &Scene) -> Layout {
    let mut used = [false; STAGES.len()];
    scene.items.iter().for_each(|i| used[i.stage] = true);
    // In the organization every stage keeps its place: what begins in one repository moves nothing in another.
    // Elsewhere one nobody reached takes no room; the order of the rest never changes.
    used.iter_mut().for_each(|u| *u |= scene.counts);
    let columns: Vec<(usize, f32)> = (0..STAGES.len())
        .filter(|s| used[*s])
        .enumerate()
        .map(|(at, stage)| (stage, MARGIN + at as f32 * (node_width(scene) + column_gap(scene))))
        .collect();
    let x: BTreeMap<usize, f32> = columns.iter().copied().collect();
    let order = order(scene);
    let width = (columns.len().max(1) as f32).mul_add(node_width(scene) + column_gap(scene), -column_gap(scene));
    let mut nodes = vec![Rect::default(); scene.items.len()];
    let mut lanes = Vec::with_capacity(scene.lanes.len());
    let mut y = TOP;
    for lane in 0..scene.lanes.len() {
        let mut tallest = 0;
        for (stage, _) in &columns {
            let cell = order.get(&(lane, *stage)).map(Vec::as_slice).unwrap_or_default();
            tallest = tallest.max(cell.len());
            for (row, item) in cell.iter().enumerate() {
                nodes[*item] = Rect { x: x[stage], y: y + LANE_HEAD + row as f32 * (NODE.1 + ROW_GAP), w: node_width(scene), h: NODE.1 };
            }
        }
        let height = LANE_HEAD + tallest as f32 * (NODE.1 + ROW_GAP);
        lanes.push(Rect { x: MARGIN / 2., y, w: width + MARGIN, h: height });
        y += height + LANE_GAP;
    }
    Layout { nodes, lanes, columns, size: (width + 2. * MARGIN, y) }
}

/// The items of each band and column, in order: from the first column on, each after the mean of the rows
/// of what leads to it. One pass: more would trade the stability of the picture for fewer crossings.
fn order(scene: &Scene) -> BTreeMap<(usize, usize), Vec<usize>> {
    let mut into: Vec<Vec<usize>> = vec![Vec::new(); scene.items.len()];
    for link in scene.links.iter().filter(|l| scene.items[l.from].stage < scene.items[l.to].stage) {
        into[link.to].push(link.from);
    }
    let mut cells: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    scene.items.iter().enumerate().for_each(|(i, item)| cells.entry((item.stage, item.lane)).or_default().push(i));
    let mut row = vec![0f32; scene.items.len()];
    let mut out = BTreeMap::new();
    for ((stage, lane), mut cell) in cells {
        let pull = |i: usize| {
            let same: Vec<f32> = into[i].iter().filter(|from| scene.items[**from].lane == lane).map(|from| row[*from]).collect();
            // What nothing here leads to goes after what something does.
            if same.is_empty() { f32::MAX } else { same.iter().sum::<f32>() / same.len() as f32 }
        };
        let mut keyed: Vec<(f32, usize)> = cell.iter().map(|i| (pull(*i), *i)).collect();
        keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| scene.items[a.1].id.cmp(&scene.items[b.1].id)));
        cell = keyed.into_iter().map(|(_, i)| i).collect();
        cell.iter().enumerate().for_each(|(at, i)| row[*i] = at as f32);
        out.insert((lane, stage), cell);
    }
    out
}

/// Which way a person moves from a thing with the arrow keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// The nearest thing in that direction: along a relation first, sideways; else by distance, where being
/// out of line counts double.
pub fn neighbour(scene: &Scene, layout: &Layout, from: usize, to: Direction) -> Option<usize> {
    let here = layout.nodes.get(from)?.center();
    let ahead = |i: usize| {
        let (x, y) = layout.nodes[i].center();
        let (dx, dy) = (x - here.0, y - here.1);
        let (along, across) = match to {
            Direction::Left => (-dx, dy),
            Direction::Right => (dx, dy),
            Direction::Up => (-dy, dx),
            Direction::Down => (dy, dx),
        };
        (along > 1.).then(|| along + 2. * across.abs())
    };
    let nearest = |of: &mut dyn Iterator<Item = usize>| of.filter_map(|i| Some((ahead(i)?, i))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, i)| i);
    let related = scene.links.iter().filter_map(|l| match () {
        () if l.from == from => Some(l.to),
        () if l.to == from => Some(l.from),
        () => None,
    });
    let sideways = matches!(to, Direction::Left | Direction::Right);
    let along = if sideways { nearest(&mut related.into_iter()) } else { None };
    along.or_else(|| nearest(&mut (0..layout.nodes.len()).filter(|i| *i != from)))
}

/// Where the picture is seen from: screen = picture × zoom + offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

pub const ZOOM: (f32, f32) = (0.15, 2.5);
/// The smallest zoom a picture is first shown at.
const READ: f32 = 0.5;
/// What the names of the stages cover at the top of the view, at any zoom.
const HEAD: f32 = 30.;

impl Default for Camera {
    fn default() -> Self {
        Camera { x: 0., y: 0., zoom: 1. }
    }
}

impl Camera {
    pub fn to_screen(self, x: f32, y: f32) -> (f32, f32) {
        (x.mul_add(self.zoom, self.x), y.mul_add(self.zoom, self.y))
    }

    pub fn to_picture(self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.x) / self.zoom, (y - self.y) / self.zoom)
    }

    /// Zooms by `factor` and keeps what is under (`x`, `y`) under it.
    pub fn zoomed(self, factor: f32, x: f32, y: f32) -> Camera {
        let zoom = (self.zoom * factor).clamp(ZOOM.0, ZOOM.1);
        let (px, py) = self.to_picture(x, y);
        Camera { x: px.mul_add(-zoom, x), y: py.mul_add(-zoom, y), zoom }
    }

    /// As wide as the view and from its top, at a size that can be read: what does not fit is below.
    pub fn reading(size: (f32, f32), view: (f32, f32)) -> Camera {
        if size.0 <= 0. || view.0 <= 0. {
            return Camera::default();
        }
        let zoom = (view.0 / size.0).clamp(READ, 1.);
        Camera { x: ((view.0 - size.0 * zoom) / 2.).max(0.), y: (HEAD - TOP * zoom).max(0.), zoom }
    }

    /// The whole picture in view, never larger than life.
    pub fn fitting(size: (f32, f32), view: (f32, f32)) -> Camera {
        if size.0 <= 0. || size.1 <= 0. || view.0 <= 0. || view.1 <= 0. {
            return Camera::default();
        }
        let zoom = (view.0 / size.0).min(view.1 / size.1).clamp(ZOOM.0, 1.);
        Camera { x: (view.0 - size.0 * zoom) / 2., y: ((view.1 - size.1 * zoom) / 2.).min(MARGIN), zoom }
    }

    /// Moved as little as it takes for `rect` to be in view.
    pub fn showing(self, rect: &Rect, view: (f32, f32)) -> Camera {
        let (left, top) = self.to_screen(rect.x, rect.y);
        let (right, bottom) = self.to_screen(rect.x + rect.w, rect.y + rect.h);
        let shift = |low: f32, high: f32, size: f32| {
            if low < MARGIN {
                MARGIN - low
            } else if high > size - MARGIN {
                size - MARGIN - high
            } else {
                0.
            }
        };
        Camera { x: self.x + shift(left, right, view.0), y: self.y + shift(top, bottom, view.1), zoom: self.zoom }
    }

    /// Between two places: `t` from 0 to 1.
    pub fn between(self, to: Camera, t: f32) -> Camera {
        let mix = |a: f32, b: f32| (b - a).mul_add(t, a);
        Camera { x: mix(self.x, to.x), y: mix(self.y, to.y), zoom: mix(self.zoom, to.zoom) }
    }
}
