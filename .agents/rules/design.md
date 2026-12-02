---
trigger: glob
globs:
  - "crates/ytfast-app/src/ui/**/*.rs"
  - "crates/ytfast-app/src/app.rs"
description: Modern egui + glow UI/UX design system and refactoring guidelines.
---

# UI/UX Design Skill: Modern Web-Grade Interfaces in Rust (`egui` + `glow`)

## Role & Aesthetic Goal
You are an expert UI/UX Engineer specializing in Rust `egui` and `glow`. Your goal is to eliminate the default "debug tool" look of `egui` and craft interfaces that match modern web frameworks (Tailwind CSS, Shadcn UI, Linear, Vercel).

**Core Principles:**
- **Generous Whitespace:** Never cram widgets together. Prioritize breathing room over information density.
- **Layered Depth:** Use subtle background elevation and 1px hairline borders instead of heavy drop shadows or harsh outlines.
- **Clear Hierarchy:** Separate headings, body text, and muted metadata using deliberate font sizes, weights, and contrast.
- **Smooth Feedback:** Every interactive element must have distinct hover, active, and focus states, preferably interpolated with animations.

---

## 1. Typography & Font Setup
Never rely on `egui`'s default proportional font for production UIs.

- **Font Family:** Load modern geometric sans-serif fonts with full Unicode/Vietnamese support (e.g., `Inter`, `Plus Jakarta Sans`, or `Geist`) via `egui::FontDefinitions`. Include a monospace font (`JetBrains Mono` or `Geist Mono`) for code/numbers.
- **Type Scale (`ctx.style_mut`):**
  - `Heading`: `20.0–24.0 px` (Page/Section titles)
  - `Body`: `14.0 px` (Primary content, crisp readability)
  - `Button`: `13.5–14.0 px`
  - `Small`: `12.0 px` (Labels, captions, secondary metadata)
- **Text Color Hierarchy:**
  - Primary text: `#FAFAFA` (Dark mode) / `#09090B` (Light mode)
  - Muted/Secondary text: `#A1A1AA` (Dark mode) / `#71717A` (Light mode) — never use pure white for secondary labels.

---

## 2. Color System & `Visuals` (Zinc/Slate Palette)
Always override `egui::Visuals::dark()` (or `light()`) at startup. Do not hardcode random RGB values inside widget render loops; centralize tokens in a `theme.rs` module.

**Recommended Dark Mode Tokens:**
- **Canvas / Panel Fill:** `#09090B` (`Color32::from_rgb(9, 9, 11)`)
- **Surface / Card Fill:** `#18181B` (`Color32::from_rgb(24, 24, 27)`)
- **Elevated / Hover Fill:** `#27272A` (`Color32::from_rgb(39, 39, 42)`)
- **Subtle Border (1px):** `#27272A` (default) / `#3F3F46` (hovered)
- **Primary Accent:** `#3B82F6` (Blue) or `#6366F1` (Indigo)
- **Semantic Colors:** Success `#22C55E`, Warning `#F59E0B`, Destructive `#EF4444`

**Corner Radius:**
- Buttons & Inputs: `6.0`
- Cards & Modals: `10.0–12.0`
- Badges / Pills: `999.0` (or half of height)
*(Note: Check `Cargo.toml` for `egui` version—use `corner_radius` for `>= 0.31` and `rounding` for `< 0.31`.)*

---

## 3. Spacing & Layout Architecture
- **Global Spacing Defaults (`style.spacing`):**
  - `item_spacing`: `vec2(12.0, 10.0)`
  - `button_padding`: `vec2(14.0, 8.0)`
  - `window_margin`: `Margin::same(16)`
  - `indent`: `18.0`
- **Section Separation:** Use `ui.add_space(16.0)` or `24.0` between logical sections rather than relying on `ui.separator()` everywhere.
- **Complex Layouts:**
  - For simple rows/columns, use `ui.horizontal`, `ui.vertical`, and `egui::Grid`.
  - For responsive grids, centering, or Flexbox-like alignment, prefer `egui_taffy` or `egui_flex` instead of fragile manual `allocate_space` math.

---

## 4. Reusable Component Patterns
Extract styled widgets into dedicated helper functions or a `components/` module instead of repeating `Frame` setups inline.

### Card Container
Wrap grouped content in a custom `egui::Frame`:
- Fill: Surface color (`#18181B`)
- Stroke: `1.0px` Subtle Border (`#27272A`)
- Corner Radius: `10.0`
- Inner Margin: `16.0`
- Shadow: Subtle dark blur (`offset: [0, 4], blur: 12, color: from_black_alpha(60)`)

### Button Variants
Differentiate actions clearly:
1. **Primary:** Solid accent fill, white text, bold/medium weight. Use for the main CTA only.
2. **Secondary:** Elevated fill (`#27272A`), 1px border, light text.
3. **Ghost:** Transparent background, subtle fill only on hover. Ideal for toolbar/icon buttons.
4. **Destructive:** Red tint or solid `#EF4444` for irreversible actions.

---

## 5. Micro-Interactions, Icons & `glow` Effects
- **Smooth Transitions:** Use `ctx.animate_bool(id, condition)` or `ctx.animate_value_with_time()` to interpolate hover colors, sidebar widths, and toggle states. Avoid abrupt state snaps.
- **Crisp Icons:**
  - Never use raw emoji or ASCII characters (`[x]`, `->`) for UI controls.
  - Use `egui_extras` (with `svg` feature) for Lucide/Heroicons SVGs, or embed a dedicated icon font (e.g., Phosphor Icons) for lightweight, crisp scaling.
- **Custom `glow` Shaders (`PaintCallback`):**
  - Use `egui::PaintCallback` with `glow` only for effects impossible in pure `egui` (e.g., animated mesh gradients, blur/glassmorphism backdrops, custom data visualizations).
  - Always clean up GL state (blend modes, VAO, shaders) inside the callback so `egui`'s subsequent draw calls are not corrupted.

---

## 6. Agent Execution Rules & Anti-Patterns

### DO:
- Inspect `Cargo.toml` first to verify exact `egui` / `eframe` / `glow` versions before writing API calls.
- Centralize all colors, spacing, and typography in a `theme.rs` file.
- Build reusable UI primitives (`card`, `primary_button`, `badge`, `section_header`) before refactoring screens.
- Ensure cursor changes to `CursorIcon::PointingHand` on custom clickable areas.

### DO NOT:
- Leave default `egui` grey/blue visuals untouched.
- Use `egui::Window` for static layout panels (use `SidePanel`, `TopBottomPanel`, `CentralPanel`, and `Frame` cards instead).
- Nest multiple heavy borders inside each other (creates visual clutter).
- Hardcode pixel widths that break when the window is resized; use `ui.available_width()` and proportional sizing.
