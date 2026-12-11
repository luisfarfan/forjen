# FORJEN brand

<p><img src="logo/forjen-horizontal.svg" alt="FORJEN" height="56"></p>

An **F whose arms are the teeth of a ratchet**: the mechanism that only turns one way. FORJEN's ratchet lets existing debt stand and refuses any change that makes the code worse. The indigo is the colour of tempered steel at about 300 °C, and the accent FORJEN Desktop already seeds PRISM UI with.

This folder is the single source of FORJEN's identity. Use these files as they are; do not redraw, re-space or
recolour them. Full guidelines: [guidelines.pdf](guidelines.pdf).

## Logo and app icon

The **logo** (`logo/`) is a flat vector: one or two flat colours, no effects. It must hold at 16 px and in one colour.
The **app icon** (`app-icon/`) is a separate artwork for the Dock, the taskbar and launchers. It may use depth, light and
glass. Never use the app icon as a logo, and never add the app icon's effects to the logo.

| Use | File |
|---|---|
| Light background | `logo/forjen-horizontal.svg` · `png/forjen-horizontal-1200.png` |
| Dark background | `logo/forjen-horizontal-dark.svg` · `png/forjen-horizontal-dark-1200.png` |
| One colour | `logo/forjen-horizontal-black.svg` · `logo/forjen-horizontal-white.svg` |
| Stacked | `logo/forjen-vertical.svg` · `logo/forjen-vertical-dark.svg` |
| Symbol only | `logo/forjen-symbol.svg` (and `-dark`, `-black`, `-white`) |
| 16–24 px | `logo/forjen-symbol-small.svg` · `logo/forjen-symbol-small-dark.svg` · `web/favicon.svg` (adapts to dark mode) |
| Wordmark only | `logo/forjen-wordmark.svg` · `logo/forjen-wordmark-white.svg` |
| macOS | `app-icon/AppIcon.icns` |
| Windows | `app-icon/forjen.ico` |
| Linux | `app-icon/linux/<size>/apps/forjen.png` (hicolor) · `app-icon/linux/scalable/apps/forjen.svg` |
| Web | `web/favicon.svg` · `web/favicon.ico` · `web/apple-touch-icon.png` · `web/icon-192.png` · `web/icon-512.png` |
| Social | `social/github-social-preview.png` (1280×640) · `social/og-image.png` (1200×630) |

## Clear space and minimum size

- Clear space on every side: **one cap height** of the wordmark.
- Smallest horizontal logo: **24 px** tall on screen, **8 mm** in print. Below that, use the symbol.
- Smallest symbol: **16 px**, using `forjen-symbol-small.svg` where it exists.

## Colour

| Role | HEX | RGB | Use |
|---|---|---|---|
| Temper indigo | `#5E5CE6` | 94, 92, 230 | The symbol on light grounds; the Desktop brand seed. |
| Indigo, on dark | `#8B89FF` | 139, 137, 255 | The symbol on dark grounds. |
| Forged graphite | `#15161C` | 21, 22, 28 | Wordmark and text on light grounds. |
| Paper | `#F4F4F8` | 244, 244, 248 | Wordmark on dark grounds. |

In FORJEN Desktop the brand colour stays the PRISM seed `#5E5CE6`; PRISM derives every accent from it.

## Typography

The wordmark is **Archivo** (wdth 125 · wght 640 · tracking +60), outlined into paths. Archivo is licensed under the
[SIL Open Font License 1.1](https://openfontlicense.org/), which allows its use in a logo. Use Archivo (text cut, width 100)
for brand documents. Product interfaces use the system font through PRISM UI.

## Do not

- Do not mirror the F: the teeth face forward, like the ratchet.
- Do not round the teeth or add a stroke, gradient or shadow to the logo.
- Do not recolour the symbol in a status colour (green, amber, red).
- Do not stretch, rotate, outline or add effects to the logo, or place it on a ground with less than 3:1 contrast.

## Ecosystem

FORJEN is one of four products that share a construction: one 100-unit grid, angles of 0/30/45/90°, solid shapes
with no strokes, Archivo wordmarks and one app-icon material. FORJEN, MOTIVE, AEGIS and PRISM UI each keep their
identity in their own repository.
