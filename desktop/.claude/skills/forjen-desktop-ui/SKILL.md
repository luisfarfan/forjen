---
name: forjen-desktop-ui
description: Change how FORJEN Desktop looks or add a screen, card, control or dialog to it, with PRISM UI (its design system). Use for any visual or layout work under desktop/, theming, Liquid Glass/materials, or when a needed control seems missing.
---

# Visual work in FORJEN Desktop

FORJEN Desktop (`desktop/`) is drawn only with PRISM UI `=0.4.0` on GPUI Kit `=0.13.0`.

1. **Read first**: `desktop/AGENTS.md`, `desktop/crates/forjen-desktop/src/ui.rs` (the screens' vocabulary), `desktop/crates/forjen-desktop/src/appearance.rs`
   (settings → `PrismSettings`), and PRISM's
   [skill](https://github.com/luisfarfan/prism-ui/blob/v0.4.0/skills/prism-ui/SKILL.md),
   [design skill](https://github.com/luisfarfan/prism-ui/blob/v0.4.0/skills/prism-design/SKILL.md) and
   [guide for Kit apps](https://github.com/luisfarfan/prism-ui/blob/v0.4.0/docs/guides/adopting-in-kit-apps.md).
2. **Compose, don't draw**: a screen root is `ui::screen(cx)`, blocks are `ui::card(id, cx)` (a PRISM
   `Card`), figures `ui::figures` of `ui::stat`, pairs `ui::kv`, tables
   `ui::table`, one of a few values `ui::choose`, states `ui::source`/`ui::problem`/`ui::empty`, labels `ui::pill`/
   `ui::status` (PRISM `Badge`). Controls are PRISM's `Button`, `IconButton`, `SegmentedControl`,
   `Switch`, `Checkbox`, `Field`; behaviour-heavy widgets (`Input`, `DataTable`, `Command`, `Dialog`,
   `Tooltip`) come from `prism_ui::components::kit`.
3. **Read tokens, never constants**: `cx.prism().colors()` / `.tokens()` for colour, spacing, radius,
   typography. No `rgb(`, `hsla(`, `Rgba::hex(` except `appearance::BRAND`.
4. **Ids**: every card or surface built per item takes an id from the item
   (`SharedString::from(format!("pack-{}", p.name))`).
5. **Materials**: glass belongs to chrome. Leave cards on their default material; never request
   `Material::Glass` for rows, tables, logs or repeated content.
6. **Missing in PRISM?** Compose meanwhile from PRISM's tokens and components, add a row to
   `desktop/docs/prism-upstream.md` (what, meanwhile, proposal) and raise it in PRISM. Never copy and
   restyle a component in the desktop.
7. **Keep behaviour**: confirmations, risk acknowledgement, the audit record and what is sent stay as
   they are; the headless UI tests (`desktop/crates/forjen-desktop/src/ui_tests.rs`) prove it.
8. **Verify**, heavy commands through `forjen run`:
   `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, the same with
   `-p forjen-desktop --no-default-features --features gpui-fast`, `cargo test --workspace` (its `visual` test draws and checks every
   screen: look at the captures in `desktop/target/prism-visual/forjen-desktop/`); then run
   the app (`FORJEN_DESKTOP_HOME=$(mktemp -d) cargo run --release -p forjen-desktop`) and look at the
   screen in each look (Settings → Appearance), light and dark. Finally `forjen verify` from the
   repository root; exit 0 is the only "done".
