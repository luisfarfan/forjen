# PRISM UI: what FORJEN Desktop needs from it

FORJEN Desktop draws everything with PRISM UI 0.5.0 and keeps no design system of its own. Where PRISM has no
component or option for something the desktop needs, the desktop composes PRISM's tokens and components, or keeps
a GPUI Kit widget that PRISM themes, and the gap is written here, to be added to PRISM and then adopted from a
release. Nothing here is a fork or a restyled copy. Numbers are kept: other documents refer to them.

## Closed by PRISM 0.4.0

| # | What was missing | In 0.4.0, and how the desktop uses it |
|---|---|---|
| 1 | Tooltips on `Button`/`IconButton` | `tooltip`, `shortcut`; `ui::tip` is gone |
| 2 | `IconButton::loading` | `loading` |
| 3 | A collapsed sidebar, room for the window controls | `Sidebar::collapsed` (not used: ⌘B still hides it), `Toolbar::reserve_window_controls`, used |
| 5 | `Stat` with a caption and a tone | `Stat::caption`/`tone`. `ui::stat` stays: its figures are a row on the page, without a card |
| 6 | Persistable slugs | `slug()`/`from_slug()` for every setting. The desktop keeps its own enums: its settings file already has their names |
| 7 | A clickable alert | `Banner::on_click`. Overview lists its alerts as rows of one card instead |
| 9 | A key cap that draws ⌘ | `Kbd`, through `Button::show_shortcut` |
| 10 | The colour gate in the adoption guide | Corrected |
| 11 | A `ProgressBar` that does not animate | `ProgressBar::animate(false)`; `ui::meter` is that bar |
| 12 | Icons outside the bundle draw nothing | A debug build logs the icon that is missing |
| 14 | `Picker` for what is global context | `Picker`: the organization, whose runs, the machine, the grouping of this machine's runs |
| 15 | A dense, read-only table | `Table`; `ui::table` is that table in a card |

## Still open

| # | Missing in PRISM | Meanwhile in FORJEN Desktop | Proposed for PRISM |
|---|---|---|---|
| 4 | **`LogView` over plain lines.** 0.4.0 reads from a function (`LogView::from_fn`) and follows the tail; its rows still have a time, a level and a source. `LogView` takes `Rc<Vec<LogLine>>` with time/level/source per line; a live log appended to every second would be copied whole per append, and stdout/stderr lines have no level. | The run log stays a `uniform_list` that reads the hub's buffer by index (no copy per frame), drawn with PRISM's mono font, code background and danger text. | `LogView::from_fn(id, count, row: Fn(usize) -> LogRow)` with a `LogRow::Plain { text, stream }` variant, and follow-tail scrolling. |
| 8 | **Guidance on brand seeds near status hues.** An orange seed made the table selection read as red ("failed") in a tool full of failure states. | The seed is indigo (`#5E5CE6`). | Derive `selection` away from status hues (or warn in debug when the brand's hue is within N° of `danger`/`warning`), and document it in the theming guide. |
| 13 | **Content macOS accessibility can read.** Measured on FORJEN Desktop 0.6.0 (macOS 27.2, gpui-pre): the window exposes its controls with names and values (each sidebar screen as a tab with its selected state, toolbar buttons, toggles), so automation and VoiceOver can move between screens and act; text, tables, cards and stat tiles are not exposed, so a screen's content cannot be read. | Every figure has a visible label; ⌘K finds any screen, project, run, pack or machine; each list row's controls carry their own names. | Expose GPUI Kit's text roles (static text, table, row, cell) through `NSAccessibility`, or document what is exposed in PRISM's accessibility guide. |
| 16 | **A bar of several parts.** `ProgressBar` and `Meter` draw one value; how a day's checks ended (passed, failed, stopped) needs its parts side by side. | `ui::segments` composes it from PRISM's colours and radius; the words beside it say what each part is. | `SegmentedBar::new(id).part(count, Status, label)`, with the parts named for accessibility. |
| 17 | **The audit does not see a control drawn past the edge of its card.** `prism-visual` reports a control cut by a clip or by the window; a `Card` does not clip, so what runs past its side is neither cut nor overlapping and the suite passes. | `ui::card` marks its edges for tests, and the visual suite fails on a control past them (`tests/visual/cards.rs`). | Record each card's bounds in `probe`, as controls' are, and a defect `OutsideCard` for a control or a text past the sides of the innermost card that holds it. |

Adopted as they are, with nothing to add: `AppShell`, `Sidebar`/`SidebarSection`/`SidebarItem` (no
badges: a screen a FORJEN version cannot feed says so itself), `Toolbar`/`ToolbarGroup` (glass capsule), `StatusBar`,
`Card`, `Badge`, `Banner`, `EmptyState`, `ProgressBar`, `Spinner`, `SegmentedControl`, `Picker` (the organization), `Table`, `Field`,
`Checkbox`, `Button`, `IconButton`, `Text` roles and tones, `Icon`, and through `prism_ui::components::kit`
GPUI Kit's `Command` (the palette), `DataTable` (the run table), `Input`, `Dialog` and `Tooltip`, all
themed by PRISM.

Not proposed yet: the track of steps of the live board (`views/live/track.rs`, `live-board.md`), a row of marks joined
by a line. It has one user today. A second one would be the reason to move it.
