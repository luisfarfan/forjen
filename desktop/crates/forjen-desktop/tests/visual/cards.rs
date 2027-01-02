//! PRISM's audit, and what it cannot see: a control drawn past the edge of its card. A card does not cut
//! what it holds, so nothing is clipped there and the audit passes (`docs/prism-upstream.md`, 17).

use gpui_kit::test::ElementSnapshot;
use gpui_kit::{Role, px};
use prism_visual::Stage;

/// What marks a card's edges: `ui::CARD_EDGE`.
const CARD_EDGE: &str = "card-edge";

/// The suite of every screen, with that check added to each capture.
pub struct Suite {
    prism: prism_visual::Suite,
    escaped: usize,
    /// Controls found inside a card: none would mean that the marks are gone and nothing was checked.
    checked: usize,
}

impl Suite {
    pub fn new(name: &str) -> Self {
        Suite { prism: prism_visual::Suite::new(name), escaped: 0, checked: 0 }
    }

    pub fn check_stage(&mut self, view: &str, stage: &mut Stage) {
        self.prism.check_stage(view, stage);
        let shot = stage.shot().expect("just captured");
        let (checked, escaping) = escaping(&shot.elements);
        self.checked += checked;
        for why in escaping {
            self.escaped += 1;
            println!("{view}-{}: {why}", stage.scene().name());
        }
    }

    pub fn finish(self) {
        self.prism.finish();
        assert!(!prism_visual::supported() || self.checked > 0, "no control was found inside a card: are the edges marked?");
        if self.escaped > 0 {
            println!("forjen-desktop: {} controls past the edge of their card", self.escaped);
            std::process::exit(1);
        }
    }
}

fn is_control(e: &ElementSnapshot) -> bool {
    use Role::{Button, CheckBox, ComboBox, Link, RadioButton, Switch, Tab, TextInput};
    e.visible() && matches!(e.role(), Some(Button | CheckBox | ComboBox | Link | RadioButton | Switch | Tab | TextInput))
}

/// How many controls are in a card, and each one drawn past the sides of the innermost card that holds it.
fn escaping(elements: &[ElementSnapshot]) -> (usize, Vec<String>) {
    let edges: Vec<&ElementSnapshot> = elements.iter().filter(|e| e.path().last().is_some_and(|id| *id == CARD_EDGE.into())).collect();
    let card_of = |control: &ElementSnapshot| {
        let holds = |edge: &&&ElementSnapshot| edge.path().split_last().is_some_and(|(_, card)| control.path().starts_with(card));
        edges.iter().filter(holds).max_by_key(|edge| edge.path().len()).copied()
    };
    let inside: Vec<_> = elements.iter().filter(|e| is_control(e)).filter_map(|e| Some((e, card_of(e)?.bounds()))).collect();
    let past = |(control, card): &(&ElementSnapshot, gpui_kit::Bounds<gpui_kit::Pixels>)| {
        let b = control.bounds();
        // Less than a point is rounding.
        (b.left() < card.left() - px(1.) || b.right() > card.right() + px(1.))
            .then(|| format!("“{}” is drawn past the edge of its card: {b:?} in {card:?}", control.label().unwrap_or_default()))
    };
    (inside.len(), inside.iter().filter_map(past).collect())
}
