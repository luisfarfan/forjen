## FORJEN Desktop: visual work goes through PRISM UI

FORJEN Desktop is drawn with [PRISM UI](https://github.com/luisfarfan/prism-ui) `=0.5.0`, the only
visual source of this workspace. The repository's rules (`../AGENTS.md`: `forjen verify`, `forjen run`)
apply here too.

- Colours, type, spacing, radii, elevation, materials and motion come from PRISM: `cx.prism().colors()`,
  `.tokens()`, `Text` roles and tones, `Status`. The only colour named in the code is the brand seed in
  `crates/forjen-desktop/src/appearance.rs`. CI refuses any other (`no hard-coded colours` in `.github/workflows/desktop.yml`).
- Screens use the vocabulary in `crates/forjen-desktop/src/ui.rs` (tones, `card`, `figures`/`stat`, `choose`, `kv`, `table`, `source`, `problem`, `screen`, …),
  which is drawn with PRISM components. Add to it by composing PRISM; never draw a look-alike control.
- A control or option PRISM lacks is written in `docs/prism-upstream.md` and added to PRISM, then
  adopted from a release. No second design system here, no fork, no AppKit calls for materials.
- Native glass only on chrome (sidebar, toolbar, floating surfaces); never on tables, logs, cards or
  rows. The person picks the policy in Settings → Appearance → Effects (PRISM's performance policies).
- Every surface in a list needs an id of its own (`format!("machine-{}", name)`): PRISM keys native
  surfaces by id across the window.
- The appearance (look, light/dark/system, effects, density) is the desktop's setting
  (`forjen-desktop-core::settings`), applied only through `appearance::apply`/`change`.
- One GPUI backend: `gpui-pre` by default; `--no-default-features --features gpui-fast` builds the
  other. Never both. The choice is measured (`docs/evidence.md`).
- Confirmations, risk acknowledgements and the record of operations (`crates/forjen-desktop/src/confirm.rs`, `ops`) are
  behaviour, not looks: a restyle never changes what is sent or when.

- `cargo test -p forjen-desktop --test visual` draws every screen with made-up data in each look, light and
  dark, wide and narrow, and fails on clipped or overlapping text, cut controls, controls without a name and
  text without contrast. Its captures are in `target/prism-visual/forjen-desktop/`: look at the ones you changed.
  A screen's data is in `crates/forjen-desktop/tests/visual/demo.rs`; nothing real goes in it.
- Say a screen's name once (the toolbar's). What needs a person comes first, as one list; figures are a row
  (`ui::figures`), not a card each; one of a few values is `ui::choose`, many are a `Picker`; a good state is
  quiet and only what asks for something has colour.

Skill with the steps: `.claude/skills/forjen-desktop-ui/SKILL.md`.
