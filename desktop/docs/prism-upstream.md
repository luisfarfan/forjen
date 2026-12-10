# PRISM UI: what FORJEN Desktop needed and PRISM 0.3.0 lacks

FORJEN Desktop draws everything with PRISM UI 0.3.0 and keeps no design system of its own. Where PRISM
had no component or option for something the desktop needs, the desktop composes PRISM's tokens and
components, or keeps a GPUI Kit widget that PRISM themes, and the gap is written here, to be added to
PRISM and then adopted from a release. Nothing here is a fork or a restyled copy.

Each entry: what is missing, what the desktop does meanwhile, and the change proposed for PRISM.

| # | Missing in PRISM 0.3.0 | Meanwhile in FORJEN Desktop | Proposed for PRISM |
|---|---|---|---|
| 1 | **Tooltips on `Button` / `IconButton`.** GPUI Kit's button had `.tooltip(text)`; PRISM's has none, so an icon-only toolbar button cannot say its shortcut on hover. | `ui::tip` wraps the button in a stateful `div` with GPUI Kit's `Tooltip` (re-exported and themed by PRISM). | `Button::tooltip(text)` and `IconButton::tooltip(text)`, drawn with the language's tooltip material, keyboard shortcut optional (`.tooltip_with_key(text, "⌘R")`). |
| 2 | **`IconButton::loading`**, and `Button::icon_only` is private. An icon-only "compare again" cannot show it is working. | The icon button is disabled while the comparison runs. | `IconButton::loading(bool)` (spinner in place of the icon), or make `Button::icon_only` public. |
| 3 | **A collapsed sidebar.** `Sidebar` has no icon-rail mode; ⌘B can only hide it (GPUI Kit's sidebar kept a row of icons). | ⌘B hides the sidebar; the toolbar reserves the traffic lights' width (64 pt) itself; the machines' states stay in the status bar, and every screen is a key (⌘1…⌘9, ⌘,) or the palette away. | `Sidebar::collapsed(bool)`: icons only, labels in tooltips, animated width with the language's motion; and a `Toolbar::reserve_window_controls(bool)` so apps do not hard-code the inset. |
| 4 | **`LogView` over an append-only source of plain lines.** `LogView` takes `Rc<Vec<LogLine>>` with time/level/source per line; a live log appended to every second would be copied whole per append, and stdout/stderr lines have no level. | The run log stays a `uniform_list` that reads the hub's buffer by index (no copy per frame), drawn with PRISM's mono font, code background and danger text. | `LogView::from_fn(id, count, row: Fn(usize) -> LogRow)` with a `LogRow::Plain { text, stream }` variant, and follow-tail scrolling. |
| 5 | **`Stat` with a caption and a semantic value colour.** `Stat` has a label, value, delta (success/danger only) and spark; FORJEN's figures need a context line ("of 48 GB", "class code or test") and a value coloured by meaning (warning for "over the limit"). | `ui::stat` composes `Card` + `Text` roles (`Footnote`, `Title2` with a `Tone`, caption). | `Stat::caption(text)` and `Stat::tone(Tone)` (or `status(Status)`). |
| 6 | **Persistable slugs for every setting.** `VisualLanguage` has `slug()/from_slug()`; `PerformancePolicy`, `Density` and `ColorMode` do not, so each app writes its own enum and mapping to persist them. | The desktop's settings keep their own kebab-case enums (`Look`, `Effects`, `Density`) and `appearance.rs` maps them. | `slug()/from_slug()` (and optional `serde` behind a feature) for `PerformancePolicy`, `Density`, `ColorMode`, `ContrastLevel`. |
| 7 | **A clickable, status-tinted row** (an alert that opens what it is about). `Banner` is not interactive and has no id. | Overview's alerts compose a stateful `div` with the status's `subtle` fill and `base` border. | `Banner::on_click` (with focus ring and hover), or a `ListRow` with `status`. |
| 8 | **Guidance on brand seeds near status hues.** An orange seed made the table selection read as red ("failed") in a tool full of failure states. | The seed is indigo (`#5E5CE6`). | Derive `selection` away from status hues (or warn in debug when the brand's hue is within N° of `danger`/`warning`), and document it in the theming guide. |
| 9 | **A key cap that renders symbols.** `Kbd` uses the mono font, which lacks `⌘`, so `⌘K` shows a substitute glyph. | The toolbar shows `⌘K` as a caption in the UI font. | `Kbd` in the UI font (or symbol fallback for `⌘⌥⇧⌃`). |
| 10 | **The "no hard-coded colours" gate** in the adoption guide matches PRISM's own `.hsla()` conversion. | FORJEN's CI uses `(^\|[^.a-z_])(rgb\|rgba\|hsla)\(\|Rgba::hexa?\(` and excludes only the brand seed. | Fix the pattern in `docs/guides/adopting-in-kit-apps.md` §7. |
| 11 | **A `ProgressBar` that does not animate.** `ProgressBar` animates every change of value (`animated_value`). A live figure (memory in use, refreshed every 3 s) moves a little on every snapshot, so the window redraws for each animation; measured on the Overview with native glass on screen, idle CPU went from 0.08 s to 0.33 s per 20 s. | `ui::meter` draws the bar from PRISM's tokens (`control_pressed` track, status colour, spacing), with no animation. | `ProgressBar::animate(bool)`, or animate only changes above a threshold, or not when the value comes from a periodic refresh. |

Adopted as they are, with nothing to add: `AppShell`, `Sidebar`/`SidebarSection`/`SidebarItem` (with
badges for screens a FORJEN version cannot feed), `Toolbar`/`ToolbarGroup` (glass capsule), `StatusBar`,
`Card`, `Badge`, `Banner`, `EmptyState`, `ProgressBar`, `Spinner`, `SegmentedControl`, `Field`,
`Checkbox`, `Button`, `IconButton`, `Text` roles and tones, `Icon`, and through `prism_ui::components::kit`
GPUI Kit's `Command` (the palette), `DataTable` (the run table), `Input`, `Dialog` and `Tooltip`, all
themed by PRISM.
