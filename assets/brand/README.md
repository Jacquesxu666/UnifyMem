# UnifyMem Brand & Icon System

> **Obsidian Geometric Elephant** — *"An elephant never forgets."*

## Concept & Symbolism

UnifyMem manages Apple Silicon unified memory across local AI runtimes (Ollama, LM Studio, `llama-server`, MLX, ComfyUI, and custom workers). The **Elephant** is a timeless, immediately recognizable symbol of enduring, coherent memory.

- **Head & Proud Upturned Trunk**: Represents unified intelligence, calm power, and fluid routing across resident models.
- **Layered Ear Shield**: Echoes the stacked planes of unified memory pools, separated from the head by a precision negative-space channel that stays crisp down to **16px–18px** macOS menu bar sizes.
- **Iridescent Ear Memory Arc**: A slender cyan-to-indigo accent representing high-bandwidth memory lanes.
- **Sculpted Tusk & Cyan Eye Node**: Clean directional focus and live telemetry awareness.
- **Obsidian Squircle Container**: Machined anodized-obsidian geometry following the macOS App Icon Grid (`824×824` squircle centered on a `1024×1024` canvas with soft Dock drop shadow and subtle bevel lighting).

## Color Palette

| Role | Name | Hex | Usage |
| --- | --- | --- | --- |
| Background | Obsidian Core | `#090B10` | Squircle base, dark console chrome |
| Surface | Graphite Elevation | `#111622` | Elevated panels & inner ambient depth |
| Mid-tone | Midnight Slate | `#1B2335` | Bevel edge & hover surfaces |
| Primary Metal | Platinum Highlight | `#F8FAFC` | Top-edge specular catchlight |
| Primary Metal | Brushed Titanium | `#CBD5E1` | Head & trunk primary fill |
| Secondary Metal | Gunmetal Titanium | `#94A3B8` / `#475569` | Ear shield depth separation |
| Accent Primary | Memory Cyan | `#38BDF8` / `#22D3EE` | Eye node, rim highlight, ear arc start |
| Accent Secondary | Neural Indigo | `#6366F1` / `#818CF8` | Ear arc tail, ambient glow |

## Assets Inventory

### `assets/brand/`
- `unifymem-logo.svg` — Full scalable vector logo mark on obsidian macOS squircle (`1024×1024` viewBox).
- `unifymem-mark.svg` — Transparent foreground geometric elephant silhouette for dark/light UI headers (`512×420` viewBox).
- `unifymem-tray-template.svg` — Monochrome `#000000` silhouette source for macOS menu bar template icon.
- `unifymem-icon-1024.png` — High-resolution master PNG (`1024×1024` RGBA, supersampled brushed titanium & iridescent lighting).
- `unifymem-preview.png` — Visual brand preview sheet (hero icon, 128/64/32 scale check, dark/light UI header marks, dark/light tray templates, palette swatches).

### `apps/desktop/src-tauri/icons/`
- `icon.icns` — Complete macOS iconset (`16`, `32`, `128`, `256`, `512`, `1024` @1x/@2x via `iconutil`).
- `icon.ico` — Multi-resolution Windows icon (`16`, `32`, `48`, `64`, `128`, `256`).
- `icon.png` — `512×512` RGBA.
- `128x128@2x.png` — `256×256` RGBA.
- `128x128.png` — `128×128` RGBA.
- `32x32.png` — `32×32` RGBA.
- `trayTemplate.png` — `18×18` RGBA monochrome template icon for macOS menu bar (`icon_as_template(true)`).
- `trayTemplate@2x.png` — `36×36` RGBA Retina monochrome template icon for macOS menu bar.

## Usage Rules

1. **Clear Space**: Maintain padding equal to at least 20% of the mark's height around `unifymem-mark.svg`.
2. **macOS Menu Bar Tray**: Always use `trayTemplate.png` / `trayTemplate@2x.png` with Tauri's `icon_as_template(true)` so macOS automatically adapts the silhouette to light, dark, and vibrancy menu bars.
3. **Do Not Distort**: Never stretch, skew, rotate, or recolor the obsidian eye cutout or negative-space ear channel.
4. **UI Embedding**:
   - Header brand mark: embed `assets/brand/unifymem-mark.svg` (typically `24px–28px` height beside the `UnifyMem` wordmark).
   - App bundle / Dock icon: configured via `apps/desktop/src-tauri/tauri.conf.json` referencing `icons/32x32.png`, `icons/128x128.png`, `icons/128x128@2x.png`, `icons/icon.icns`, and `icons/icon.ico`.
