#![allow(dead_code)]

use std::sync::Arc;

use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily,
    FontId, Frame, Id, Margin, Pos2, Rect, Response, Sense, Shadow, Shape, Stroke, StrokeKind,
    TextStyle, Ui, Vec2, Visuals,
    text::{LayoutJob, TextWrapping},
};
use ytfast_core::model::format_time;

// ---------------------------------------------------------------------------
// Color Tokens — Graphite-Zinc neutral ramp + single coral-red chrome accent
// ---------------------------------------------------------------------------

pub const BG_DEEP: Color32 = Color32::from_rgb(12, 12, 14);
pub const BG_BASE: Color32 = Color32::from_rgb(17, 17, 19);
pub const BG_SURFACE: Color32 = Color32::from_rgb(24, 24, 27);
pub const BG_RAISED: Color32 = Color32::from_rgb(34, 34, 38);
pub const BG_HOVER: Color32 = Color32::from_rgb(44, 44, 49);

pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(39, 39, 42);
pub const BORDER_HOVER: Color32 = Color32::from_rgb(63, 63, 70);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(244, 244, 245);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(161, 161, 170);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(113, 113, 122);

pub const ACCENT: Color32 = Color32::from_rgb(229, 72, 77);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(239, 90, 95);
pub const ACCENT_SUBTLE: Color32 = Color32::from_rgba_premultiplied(36, 12, 13, 255);

pub const PRIMARY_BTN_BG: Color32 = Color32::from_rgb(244, 244, 245);
pub const PRIMARY_BTN_BG_HOVER: Color32 = Color32::from_rgb(224, 224, 228);
pub const PRIMARY_BTN_FG: Color32 = Color32::from_rgb(9, 9, 11);

pub const SUCCESS: Color32 = Color32::from_rgb(48, 164, 108);
pub const WARNING: Color32 = Color32::from_rgb(229, 160, 13);
pub const DANGER: Color32 = Color32::from_rgb(229, 72, 77);
pub const DANGER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(50, 18, 19, 255);

/// Isolated hardware phosphor palette strictly for the Winamp-style mini-player
/// LED screen and live audio visualizer.
pub mod led {
    use egui::Color32;

    pub const CHASSIS: Color32 = Color32::from_rgb(20, 21, 25);
    pub const BG: Color32 = Color32::from_rgb(9, 13, 11);
    pub const SCREEN_WELL: Color32 = Color32::from_rgb(5, 9, 7);
    pub const BORDER: Color32 = Color32::from_rgb(29, 43, 35);
    pub const PHOSPHOR: Color32 = Color32::from_rgb(56, 217, 120);
    pub const PHOSPHOR_SOFT: Color32 = Color32::from_rgb(165, 232, 190);
    pub const DIM: Color32 = Color32::from_rgb(94, 143, 112);
    pub const PEAK_WARN: Color32 = Color32::from_rgb(229, 197, 72);
    pub const PEAK_CLIP: Color32 = Color32::from_rgb(229, 72, 77);
    pub const PEAK_CAP: Color32 = Color32::from_rgb(218, 246, 226);
}

// ---------------------------------------------------------------------------
// Spacing, Sizing & Radius Tokens (strict 4px grid)
// ---------------------------------------------------------------------------

pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_LG: f32 = 16.0;
pub const SPACE_XL: f32 = 24.0;

pub const MAIN_DEFAULT_SIZE: [f32; 2] = [1140.0, 680.0];
pub const MAIN_MIN_SIZE: [f32; 2] = [640.0, 480.0];

pub const MINI_WIDTH: f32 = 352.0;
pub const MINI_BASE_HEIGHT: f32 = 192.0;
pub const MINI_EQ_HEIGHT: f32 = 128.0;
pub const MINI_PL_HEIGHT: f32 = 148.0;
pub const MINI_SHADE_HEIGHT: f32 = 44.0;
pub const MINI_TITLE_BTN_SIZE: Vec2 = Vec2::new(26.0, 24.0);
pub const MINI_TITLE_BTN_GAP: f32 = SPACE_XS;

pub const BREAKPOINT_COMPACT: f32 = 860.0;
pub const BREAKPOINT_QUEUE_AUTO: f32 = 1040.0;
pub const BREAKPOINT_WIDE: f32 = 1300.0;
pub const COMPACT_HEIGHT_THRESHOLD: f32 = 580.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutTier {
    Compact,
    Standard,
    Wide,
}

impl LayoutTier {
    pub fn from_width(width: f32) -> Self {
        if width < BREAKPOINT_COMPACT {
            Self::Compact
        } else if width >= BREAKPOINT_WIDE {
            Self::Wide
        } else {
            Self::Standard
        }
    }
}

pub const ROW_HEIGHT: f32 = 34.0;
pub const SIDEBAR_DEFAULT_WIDTH: f32 = 248.0;
pub const SIDEBAR_MIN_WIDTH: f32 = 216.0;
pub const SIDEBAR_COMPACT_WIDTH: f32 = 212.0;
pub const SIDEBAR_MAX_WIDTH: f32 = 320.0;
pub const SIDEBAR_FOOTER_BTN_WIDTH: f32 = 68.0;

pub const QUEUE_DEFAULT_WIDTH: f32 = 276.0;
pub const QUEUE_MIN_WIDTH: f32 = 244.0;
pub const QUEUE_MAX_WIDTH: f32 = 360.0;

pub const TOPBAR_ICON_SIZE: f32 = 30.0;
pub const TOPBAR_WORDMARK_HEIGHT: f32 = 26.0;
pub const TOPBAR_WORDMARK_TEXTURE_HEIGHT: u32 = 52;
pub const TOPBAR_SEARCH_BTN_WIDTH: f32 = 72.0;
pub const SEARCH_INPUT_MIN_WIDTH: f32 = 140.0;

pub const CENTRAL_MAX_CONTENT_WIDTH: f32 = 1120.0;
pub const TRACK_ROW_COMPACT_WIDTH: f32 = 480.0;
pub const TRACK_DURATION_WIDTH: f32 = 46.0;

pub const PLAYER_BAR_HEIGHT: f32 = 56.0;
pub const PLAYER_COMPACT_WIDTH: f32 = 720.0;
pub const PLAYER_SIDE_MIN_WIDTH: f32 = 180.0;
pub const PLAYER_SIDE_MAX_WIDTH: f32 = 300.0;
pub const PLAYER_CENTER_MIN_WIDTH: f32 = 220.0;
pub const PLAYER_CENTER_MAX_WIDTH: f32 = 620.0;
pub const PLAYER_ICON_SIZE: f32 = 28.0;
pub const PLAYER_TIMECODE_WIDTH: f32 = 46.0;
pub const PLAYER_VOLUME_WIDTH: f32 = 96.0;
pub const PLAYER_VOLUME_WIDTH_COMPACT: f32 = 68.0;

pub const EQ_HEADER_WRAP_WIDTH: f32 = 460.0;
pub const EQ_PRESETS_MAX_HEIGHT: f32 = 64.0;
pub const EQ_FADER_HEIGHT: f32 = 92.0;
pub const EQ_FADER_HEIGHT_COMPACT: f32 = 68.0;
pub const EQ_SCALE_WIDTH: f32 = 28.0;
pub const EQ_DIVIDER_WIDTH: f32 = 12.0;
pub const EQ_COL_MIN_WIDTH: f32 = 32.0;
pub const EQ_COL_MAX_WIDTH: f32 = 64.0;

pub const RADIUS_SM: u8 = 4;
pub const RADIUS_MD: u8 = 8;
pub const RADIUS_LG: u8 = 12;
pub const RADIUS_PILL: u8 = 255;

pub const TYPE_HEADING: f32 = 20.0;
pub const TYPE_SUBHEADING: f32 = 15.0;
pub const TYPE_BODY: f32 = 13.5;
pub const TYPE_BUTTON: f32 = 13.0;
pub const TYPE_SMALL: f32 = 11.5;
pub const TYPE_MONO: f32 = 11.5;

// ---------------------------------------------------------------------------
// Initialization — Fonts, Typography, Spacing, Visuals
// ---------------------------------------------------------------------------

/// Applies typography, Windows system fonts (when available), spacing scale,
/// and dark graphite visuals to the egui context. Call once at app startup.
pub fn init(ctx: &egui::Context) {
    install_system_fonts(ctx);
    apply_visuals(ctx);
    apply_style(ctx);
}

fn install_system_fonts(ctx: &egui::Context) {
    #[cfg(target_os = "windows")]
    {
        let mut fonts = FontDefinitions::default();
        let fonts_dir = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
            .join("Fonts");

        // Geometric/humanist UI font with full Vietnamese diacritic support.
        if let Some(bytes) = read_first_font(&fonts_dir, &["segoeui.ttf"]) {
            fonts
                .font_data
                .insert("system_sans".to_owned(), Arc::new(FontData::from_owned(bytes)));
            if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
                family.insert(0, "system_sans".to_owned());
            }
        }

        // Crisp monospace font for timecodes, dB readouts, counts, and mini LED.
        if let Some(bytes) = read_first_font(
            &fonts_dir,
            &["CascadiaMono.ttf", "consola.ttf", "lucon.ttf"],
        ) {
            fonts
                .font_data
                .insert("system_mono".to_owned(), Arc::new(FontData::from_owned(bytes)));
            if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
                family.insert(0, "system_mono".to_owned());
            }
        }

        ctx.set_fonts(fonts);
    }

    #[cfg(not(target_os = "windows"))]
    let _ = ctx;
}

#[cfg(target_os = "windows")]
fn read_first_font(dir: &std::path::Path, candidates: &[&str]) -> Option<Vec<u8>> {
    for name in candidates {
        let path = dir.join(name);
        if let Ok(bytes) = std::fs::read(&path) {
            return Some(bytes);
        }
    }
    None
}

fn apply_visuals(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();

    visuals.panel_fill = BG_BASE;
    visuals.window_fill = BG_SURFACE;
    visuals.extreme_bg_color = BG_DEEP;
    visuals.faint_bg_color = BG_SURFACE;
    visuals.code_bg_color = BG_RAISED;

    visuals.selection.bg_fill = ACCENT_SUBTLE;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);

    visuals.window_corner_radius = CornerRadius::same(RADIUS_LG);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.window_shadow = Shadow {
        offset: [0, 8],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    visuals.menu_corner_radius = CornerRadius::same(RADIUS_MD);
    visuals.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(90),
    };
    visuals.slider_trailing_fill = true;

    let ctrl_radius = CornerRadius::same(RADIUS_MD);

    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = ctrl_radius;

    visuals.widgets.inactive.bg_fill = BG_RAISED;
    visuals.widgets.inactive.weak_bg_fill = BG_RAISED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = ctrl_radius;

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_HOVER);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = ctrl_radius;
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = BG_HOVER;
    visuals.widgets.active.weak_bg_fill = BG_HOVER;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.active.corner_radius = ctrl_radius;
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.bg_fill = BG_RAISED;
    visuals.widgets.open.weak_bg_fill = BG_RAISED;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, BORDER_HOVER);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = ctrl_radius;

    ctx.set_visuals(visuals);
}

fn apply_style(ctx: &egui::Context) {
    ctx.style_mut(|style| {
        style.animation_time = 0.14;

        style.spacing.item_spacing = Vec2::new(SPACE_SM, SPACE_SM);
        style.spacing.button_padding = Vec2::new(SPACE_MD, 6.0);
        style.spacing.window_margin = Margin::same(SPACE_LG as i8);
        style.spacing.indent = SPACE_LG;
        style.spacing.interact_size = Vec2::new(32.0, 28.0);

        style
            .text_styles
            .insert(TextStyle::Heading, FontId::proportional(TYPE_HEADING));
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(TYPE_BODY));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(TYPE_BUTTON));
        style
            .text_styles
            .insert(TextStyle::Small, FontId::proportional(TYPE_SMALL));
        style
            .text_styles
            .insert(TextStyle::Monospace, FontId::monospace(TYPE_MONO));
    });
}

// ---------------------------------------------------------------------------
// Color Utility
// ---------------------------------------------------------------------------

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 * inv + b.r() as f32 * t).round() as u8,
        (a.g() as f32 * inv + b.g() as f32 * t).round() as u8,
        (a.b() as f32 * inv + b.b() as f32 * t).round() as u8,
        (a.a() as f32 * inv + b.a() as f32 * t).round() as u8,
    )
}

// ---------------------------------------------------------------------------
// Frame Presets
// ---------------------------------------------------------------------------

/// Elevated surface container with 1px hairline border and 16px inner padding.
pub fn card_frame() -> Frame {
    Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(RADIUS_LG))
        .inner_margin(Margin::same(SPACE_LG as i8))
        .shadow(Shadow {
            offset: [0, 4],
            blur: 12,
            spread: 0,
            color: Color32::from_black_alpha(60),
        })
}

/// Clean borderless shell panel frame (sidebars, top/bottom chrome).
pub fn panel_frame(fill: Color32) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(Margin::symmetric(SPACE_MD as i8, SPACE_MD as i8))
}

/// Recessed dark well for inputs, EQ deck, or grouped controls.
pub fn recessed_frame() -> Frame {
    Frame::new()
        .fill(BG_DEEP)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(RADIUS_MD))
        .inner_margin(Margin::same(SPACE_SM as i8))
}

/// Hardware LED well strictly for the mini-player display / queue.
pub fn led_frame() -> Frame {
    Frame::new()
        .fill(led::BG)
        .stroke(Stroke::new(1.0_f32, led::BORDER))
        .corner_radius(CornerRadius::same(RADIUS_SM))
        .inner_margin(Margin::same(SPACE_SM as i8))
}

// ---------------------------------------------------------------------------
// Structural & Typography Helpers
// ---------------------------------------------------------------------------

/// Sentence-case muted section label (`Navigation`, `Playlists`, etc.).
pub fn section_header(ui: &mut Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .size(TYPE_SMALL)
            .color(TEXT_MUTED),
    );
}

/// Quiet monospace keycap badge for keyboard shortcuts.
pub fn keycap(ui: &mut Ui, label: &str) {
    Frame::new()
        .fill(BG_RAISED)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(RADIUS_SM))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(label)
                    .font(FontId::monospace(10.5))
                    .color(TEXT_SECONDARY),
            );
        });
}

/// Draws a small crisp circular status dot.
pub fn status_dot(ui: &mut Ui, color: Color32, diameter: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), diameter * 0.5, color);
}

/// Paints single-line text truncated cleanly with a trailing ellipsis (`…`) at `max_width`.
pub fn paint_truncated_text(
    painter: &egui::Painter,
    pos: Pos2,
    align_y: Align,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(max_width.max(1.0));
    let galley = painter.layout_job(job);
    let y = match align_y {
        Align::Min => pos.y,
        Align::Center => pos.y - galley.size().y * 0.5,
        Align::Max => pos.y - galley.size().y,
    };
    painter.galley(Pos2::new(pos.x, y), galley, color);
}

// ---------------------------------------------------------------------------
// Button Variants
// ---------------------------------------------------------------------------

/// Primary CTA button: off-white fill with high-contrast dark label.
pub fn primary_button(ui: &mut Ui, label: &str) -> Response {
    styled_text_button(
        ui,
        label,
        PRIMARY_BTN_BG,
        PRIMARY_BTN_BG_HOVER,
        Stroke::NONE,
        Stroke::NONE,
        PRIMARY_BTN_FG,
        PRIMARY_BTN_FG,
        28.0,
    )
}

/// Secondary button: raised neutral surface with 1px hairline border.
pub fn secondary_button(ui: &mut Ui, label: &str) -> Response {
    styled_text_button(
        ui,
        label,
        BG_RAISED,
        BG_HOVER,
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        Stroke::new(1.0_f32, BORDER_HOVER),
        TEXT_PRIMARY,
        TEXT_PRIMARY,
        28.0,
    )
}

/// Ghost toggle/toolbar button: transparent at rest, raised on hover, subtle
/// accent tint when active.
pub fn ghost_button(ui: &mut Ui, label: &str, active: bool) -> Response {
    let (bg_rest, bg_hov, stroke_rest, stroke_hov, fg_rest, fg_hov) = if active {
        (
            ACCENT_SUBTLE,
            ACCENT_SUBTLE,
            Stroke::new(1.0_f32, ACCENT.linear_multiply(0.5)),
            Stroke::new(1.0_f32, ACCENT),
            TEXT_PRIMARY,
            TEXT_PRIMARY,
        )
    } else {
        (
            Color32::TRANSPARENT,
            BG_HOVER,
            Stroke::NONE,
            Stroke::NONE,
            TEXT_SECONDARY,
            TEXT_PRIMARY,
        )
    };
    styled_text_button(
        ui,
        label,
        bg_rest,
        bg_hov,
        stroke_rest,
        stroke_hov,
        fg_rest,
        fg_hov,
        26.0,
    )
}

/// Compact pill button for EQ presets and inline toggles.
pub fn chip_button(ui: &mut Ui, label: &str, active: bool) -> Response {
    let (bg_rest, bg_hov, stroke_rest, stroke_hov, fg_rest, fg_hov) = if active {
        (
            BG_HOVER,
            BG_HOVER,
            Stroke::new(1.0_f32, ACCENT),
            Stroke::new(1.0_f32, ACCENT_HOVER),
            TEXT_PRIMARY,
            TEXT_PRIMARY,
        )
    } else {
        (
            BG_RAISED,
            BG_HOVER,
            Stroke::new(1.0_f32, BORDER_SUBTLE),
            Stroke::new(1.0_f32, BORDER_HOVER),
            TEXT_SECONDARY,
            TEXT_PRIMARY,
        )
    };
    styled_text_button(
        ui,
        label,
        bg_rest,
        bg_hov,
        stroke_rest,
        stroke_hov,
        fg_rest,
        fg_hov,
        24.0,
    )
}

#[allow(clippy::too_many_arguments)]
fn styled_text_button(
    ui: &mut Ui,
    label: &str,
    bg_rest: Color32,
    bg_hover: Color32,
    stroke_rest: Stroke,
    stroke_hover: Stroke,
    fg_rest: Color32,
    fg_hover: Color32,
    height: f32,
) -> Response {
    let font = FontId::proportional(TYPE_BUTTON);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, fg_rest);
    let desired = Vec2::new((galley.size().x + SPACE_MD * 2.0).max(32.0), height);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hover_t = ui.ctx().animate_bool(resp.id, resp.hovered() || resp.is_pointer_button_down_on());
        let bg = lerp_color(bg_rest, bg_hover, hover_t);
        let fg = lerp_color(fg_rest, fg_hover, hover_t);
        let stroke = if hover_t > 0.5 { stroke_hover } else { stroke_rest };

        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(RADIUS_MD), bg);
        if stroke.width > 0.0 {
            painter.rect_stroke(
                rect,
                CornerRadius::same(RADIUS_MD),
                stroke,
                StrokeKind::Inside,
            );
        }
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(TYPE_BUTTON),
            fg,
        );
    }
    resp
}

// ---------------------------------------------------------------------------
// Vector Icons (1.5px stroke geometric painter — zero ASCII, zero extra crates)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Stop,
    Prev,
    Next,
    Repeat,
    RepeatOne,
    Volume,
    VolumeMute,
    Heart,
    HeartFilled,
    Search,
    History,
    Playlist,
    Plus,
    Close,
    Sliders,
    Queue,
    Pin,
    MiniMode,
    Expand,
    Collapse,
    Sidebar,
    More,
    Radio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconBtnStyle {
    /// Circular off-white primary transport button (Play / Pause focal point).
    PrimaryCircle,
    /// Raised square button with 1px hairline.
    Secondary,
    /// Quiet transparent toolbar/row icon button.
    Ghost,
    /// Active accent-colored ghost icon (e.g. liked heart, active repeat/EQ).
    GhostAccent,
    /// Active phosphor-green icon strictly for mini-player LED controls.
    GhostLed,
}

/// Renders a square crisp vector icon button with smooth hover transition and pointer cursor.
pub fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    size: f32,
    style: IconBtnStyle,
    tooltip: &str,
) -> Response {
    icon_button_sized(ui, icon, Vec2::splat(size), style, tooltip)
}

/// Renders a rectangular crisp vector icon button with smooth hover transition and pointer cursor.
pub fn icon_button_sized(
    ui: &mut Ui,
    icon: Icon,
    size: Vec2,
    style: IconBtnStyle,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let mut resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if !tooltip.is_empty() {
        resp = resp.on_hover_text(tooltip);
    }

    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool(resp.id, resp.hovered() || resp.is_pointer_button_down_on());
        let painter = ui.painter();

        let (radius, bg, stroke, fg) = match style {
            IconBtnStyle::PrimaryCircle => (
                CornerRadius::same(RADIUS_PILL),
                lerp_color(PRIMARY_BTN_BG, PRIMARY_BTN_BG_HOVER, hover_t),
                Stroke::NONE,
                PRIMARY_BTN_FG,
            ),
            IconBtnStyle::Secondary => (
                CornerRadius::same(RADIUS_MD),
                lerp_color(BG_RAISED, BG_HOVER, hover_t),
                Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_HOVER, hover_t)),
                lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t),
            ),
            IconBtnStyle::Ghost => (
                CornerRadius::same(RADIUS_MD),
                lerp_color(Color32::TRANSPARENT, BG_HOVER, hover_t),
                Stroke::NONE,
                lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t),
            ),
            IconBtnStyle::GhostAccent => (
                CornerRadius::same(RADIUS_MD),
                lerp_color(Color32::TRANSPARENT, ACCENT_SUBTLE, hover_t),
                Stroke::NONE,
                lerp_color(ACCENT, ACCENT_HOVER, hover_t),
            ),
            IconBtnStyle::GhostLed => (
                CornerRadius::same(RADIUS_SM),
                lerp_color(Color32::TRANSPARENT, BG_HOVER, hover_t),
                Stroke::NONE,
                lerp_color(led::PHOSPHOR, led::PHOSPHOR_SOFT, hover_t),
            ),
        };

        if bg.a() > 0 {
            painter.rect_filled(rect, radius, bg);
        }
        if stroke.width > 0.0 {
            painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
        }

        let icon_side = (size.x.min(size.y) * 0.52).clamp(11.0, 18.0);
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(icon_side));
        paint_icon(painter, icon_rect, icon, fg);
    }

    resp
}

/// Paints a single crisp geometric vector icon inside `rect`.
pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let w = rect.width();
    let h = rect.height();
    let stroke = Stroke::new(1.5_f32, color);

    match icon {
        Icon::Play => {
            // Optically shifted slightly right so the triangle feels centered.
            let x0 = c.x - w * 0.28;
            let x1 = c.x + w * 0.42;
            let dy = h * 0.40;
            painter.add(Shape::convex_polygon(
                vec![
                    Pos2::new(x0, c.y - dy),
                    Pos2::new(x1, c.y),
                    Pos2::new(x0, c.y + dy),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Pause => {
            let bar_w = (w * 0.24).max(2.5);
            let bar_h = h * 0.76;
            let gap = w * 0.14;
            let left = Rect::from_center_size(
                Pos2::new(c.x - gap - bar_w * 0.5, c.y),
                Vec2::new(bar_w, bar_h),
            );
            let right = Rect::from_center_size(
                Pos2::new(c.x + gap + bar_w * 0.5, c.y),
                Vec2::new(bar_w, bar_h),
            );
            painter.rect_filled(left, 1.0, color);
            painter.rect_filled(right, 1.0, color);
        }
        Icon::Stop => {
            let side = w.min(h) * 0.64;
            painter.rect_filled(Rect::from_center_size(c, Vec2::splat(side)), 1.5, color);
        }
        Icon::Prev => {
            let bar_x = c.x - w * 0.34;
            let dy = h * 0.36;
            painter.line_segment(
                [Pos2::new(bar_x, c.y - dy), Pos2::new(bar_x, c.y + dy)],
                Stroke::new(1.75_f32, color),
            );
            painter.add(Shape::convex_polygon(
                vec![
                    Pos2::new(c.x + w * 0.36, c.y - dy),
                    Pos2::new(bar_x + 2.0, c.y),
                    Pos2::new(c.x + w * 0.36, c.y + dy),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Next => {
            let bar_x = c.x + w * 0.34;
            let dy = h * 0.36;
            painter.line_segment(
                [Pos2::new(bar_x, c.y - dy), Pos2::new(bar_x, c.y + dy)],
                Stroke::new(1.75_f32, color),
            );
            painter.add(Shape::convex_polygon(
                vec![
                    Pos2::new(c.x - w * 0.36, c.y - dy),
                    Pos2::new(bar_x - 2.0, c.y),
                    Pos2::new(c.x - w * 0.36, c.y + dy),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Repeat | Icon::RepeatOne => {
            let x0 = c.x - w * 0.38;
            let x1 = c.x + w * 0.38;
            let y0 = c.y - h * 0.24;
            let y1 = c.y + h * 0.24;
            let arrow = w * 0.16;
            // Top bar + right chevron
            painter.line_segment([Pos2::new(x0, y0), Pos2::new(x1, y0)], stroke);
            painter.line_segment([Pos2::new(x0, y0), Pos2::new(x0, c.y - h * 0.04)], stroke);
            painter.line_segment([Pos2::new(x1 - arrow, y0 - arrow), Pos2::new(x1, y0)], stroke);
            painter.line_segment([Pos2::new(x1 - arrow, y0 + arrow), Pos2::new(x1, y0)], stroke);
            // Bottom bar + left chevron
            painter.line_segment([Pos2::new(x1, y1), Pos2::new(x0, y1)], stroke);
            painter.line_segment([Pos2::new(x1, y1), Pos2::new(x1, c.y + h * 0.04)], stroke);
            painter.line_segment([Pos2::new(x0 + arrow, y1 - arrow), Pos2::new(x0, y1)], stroke);
            painter.line_segment([Pos2::new(x0 + arrow, y1 + arrow), Pos2::new(x0, y1)], stroke);
            if icon == Icon::RepeatOne {
                painter.text(
                    c,
                    Align2::CENTER_CENTER,
                    "1",
                    FontId::monospace((h * 0.45).max(8.0)),
                    color,
                );
            }
        }
        Icon::Volume | Icon::VolumeMute => {
            // Speaker cone
            let x0 = c.x - w * 0.42;
            let x1 = c.x - w * 0.18;
            let x2 = c.x + w * 0.04;
            painter.add(Shape::convex_polygon(
                vec![
                    Pos2::new(x0, c.y - h * 0.16),
                    Pos2::new(x1, c.y - h * 0.16),
                    Pos2::new(x2, c.y - h * 0.38),
                    Pos2::new(x2, c.y + h * 0.38),
                    Pos2::new(x1, c.y + h * 0.16),
                    Pos2::new(x0, c.y + h * 0.16),
                ],
                color,
                Stroke::NONE,
            ));
            if icon == Icon::VolumeMute {
                let mx0 = c.x + w * 0.16;
                let mx1 = c.x + w * 0.44;
                let my = h * 0.18;
                painter.line_segment([Pos2::new(mx0, c.y - my), Pos2::new(mx1, c.y + my)], stroke);
                painter.line_segment([Pos2::new(mx0, c.y + my), Pos2::new(mx1, c.y - my)], stroke);
            } else {
                let wx1 = c.x + w * 0.22;
                let wx2 = c.x + w * 0.38;
                painter.line_segment(
                    [Pos2::new(wx1, c.y - h * 0.18), Pos2::new(wx1, c.y + h * 0.18)],
                    stroke,
                );
                painter.line_segment(
                    [Pos2::new(wx2, c.y - h * 0.30), Pos2::new(wx2, c.y + h * 0.30)],
                    stroke,
                );
            }
        }
        Icon::Heart | Icon::HeartFilled => {
            let r = w * 0.22;
            let l_center = Pos2::new(c.x - r * 0.92, c.y - h * 0.12);
            let r_center = Pos2::new(c.x + r * 0.92, c.y - h * 0.12);
            let bottom = Pos2::new(c.x, c.y + h * 0.38);
            if icon == Icon::HeartFilled {
                painter.circle_filled(l_center, r, color);
                painter.circle_filled(r_center, r, color);
                painter.add(Shape::convex_polygon(
                    vec![
                        Pos2::new(l_center.x - r * 0.92, l_center.y + r * 0.35),
                        Pos2::new(r_center.x + r * 0.92, r_center.y + r * 0.35),
                        bottom,
                    ],
                    color,
                    Stroke::NONE,
                ));
            } else {
                let pts = vec![
                    Pos2::new(c.x, c.y - h * 0.12),
                    Pos2::new(c.x - w * 0.22, c.y - h * 0.34),
                    Pos2::new(c.x - w * 0.42, c.y - h * 0.12),
                    Pos2::new(c.x - w * 0.36, c.y + h * 0.10),
                    bottom,
                    Pos2::new(c.x + w * 0.36, c.y + h * 0.10),
                    Pos2::new(c.x + w * 0.42, c.y - h * 0.12),
                    Pos2::new(c.x + w * 0.22, c.y - h * 0.34),
                ];
                painter.add(Shape::closed_line(pts, stroke));
            }
        }
        Icon::Search => {
            let r = w * 0.29;
            let circle_c = Pos2::new(c.x - w * 0.08, c.y - h * 0.08);
            painter.circle_stroke(circle_c, r, stroke);
            let handle_start = Pos2::new(circle_c.x + r * 0.72, circle_c.y + r * 0.72);
            let handle_end = Pos2::new(c.x + w * 0.40, c.y + h * 0.40);
            painter.line_segment([handle_start, handle_end], stroke);
        }
        Icon::History => {
            let r = w.min(h) * 0.38;
            painter.circle_stroke(c, r, stroke);
            painter.line_segment([c, Pos2::new(c.x, c.y - r * 0.56)], stroke);
            painter.line_segment([c, Pos2::new(c.x + r * 0.48, c.y + r * 0.20)], stroke);
        }
        Icon::Playlist | Icon::Queue => {
            let x0 = c.x - w * 0.38;
            let x1 = c.x + w * 0.38;
            for offset in [-0.26_f32, 0.0, 0.26] {
                let y = c.y + h * offset;
                let end_x = if offset > 0.1 { c.x + w * 0.18 } else { x1 };
                painter.line_segment([Pos2::new(x0, y), Pos2::new(end_x, y)], stroke);
            }
        }
        Icon::Plus => {
            let d = w.min(h) * 0.36;
            painter.line_segment([Pos2::new(c.x - d, c.y), Pos2::new(c.x + d, c.y)], stroke);
            painter.line_segment([Pos2::new(c.x, c.y - d), Pos2::new(c.x, c.y + d)], stroke);
        }
        Icon::Close => {
            let d = w.min(h) * 0.30;
            painter.line_segment(
                [Pos2::new(c.x - d, c.y - d), Pos2::new(c.x + d, c.y + d)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x - d, c.y + d), Pos2::new(c.x + d, c.y - d)],
                stroke,
            );
        }
        Icon::Sliders => {
            for (dx, knob_y) in [(-0.28_f32, -0.12_f32), (0.0, 0.16), (0.28, -0.06)] {
                let x = c.x + w * dx;
                painter.line_segment(
                    [Pos2::new(x, c.y - h * 0.38), Pos2::new(x, c.y + h * 0.38)],
                    stroke,
                );
                painter.circle_filled(Pos2::new(x, c.y + h * knob_y), 2.2, color);
            }
        }
        Icon::Pin => {
            let head = Pos2::new(c.x, c.y - h * 0.20);
            painter.circle_stroke(head, w * 0.20, stroke);
            painter.line_segment(
                [Pos2::new(c.x, head.y + w * 0.20), Pos2::new(c.x, c.y + h * 0.40)],
                stroke,
            );
        }
        Icon::MiniMode => {
            let outer = Rect::from_center_size(c, Vec2::new(w * 0.80, h * 0.64));
            painter.rect_stroke(outer, 2.0, stroke, StrokeKind::Inside);
            let inner = Rect::from_min_max(
                Pos2::new(outer.center().x, outer.center().y),
                Pos2::new(outer.right() - 2.0, outer.bottom() - 2.0),
            );
            painter.rect_filled(inner, 1.0, color);
        }
        Icon::Expand => {
            let d = w.min(h) * 0.34;
            let arm = d * 0.65;
            // Top-right corner
            painter.line_segment([Pos2::new(c.x + d - arm, c.y - d), Pos2::new(c.x + d, c.y - d)], stroke);
            painter.line_segment([Pos2::new(c.x + d, c.y - d), Pos2::new(c.x + d, c.y - d + arm)], stroke);
            // Bottom-left corner
            painter.line_segment([Pos2::new(c.x - d + arm, c.y + d), Pos2::new(c.x - d, c.y + d)], stroke);
            painter.line_segment([Pos2::new(c.x - d, c.y + d), Pos2::new(c.x - d, c.y + d - arm)], stroke);
        }
        Icon::Collapse => {
            let d = w.min(h) * 0.34;
            painter.line_segment([Pos2::new(c.x - d, c.y), Pos2::new(c.x + d, c.y)], stroke);
        }
        Icon::Sidebar => {
            let outer = Rect::from_center_size(c, Vec2::new(w * 0.84, h * 0.72));
            painter.rect_stroke(outer, 2.0, stroke, StrokeKind::Inside);
            let div_x = outer.left() + outer.width() * 0.34;
            painter.line_segment(
                [Pos2::new(div_x, outer.top()), Pos2::new(div_x, outer.bottom())],
                stroke,
            );
        }
        Icon::More => {
            let r = (w.min(h) * 0.11).max(1.4);
            let dx = w * 0.28;
            for offset in [-dx, 0.0, dx] {
                painter.circle_filled(Pos2::new(c.x + offset, c.y), r, color);
            }
        }
        Icon::Radio => {
            let s = w.min(h);
            painter.circle_filled(c, (s * 0.11).max(1.5), color);
            for radius in [s * 0.27, s * 0.44] {
                for base_angle in [0.0_f32, std::f32::consts::PI] {
                    let span = std::f32::consts::FRAC_PI_4;
                    let steps = 6usize;
                    let pts: Vec<Pos2> = (0..=steps)
                        .map(|i| {
                            let t = i as f32 / steps as f32;
                            let a = base_angle - span + t * (2.0 * span);
                            Pos2::new(c.x + radius * a.cos(), c.y + radius * a.sin())
                        })
                        .collect();
                    painter.add(Shape::line(pts, stroke));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Sidebar Navigation Row
// ---------------------------------------------------------------------------

/// Full-width 34px navigation row with aligned icon column, active surface step,
/// subtle left accent bar, and right-aligned tabular mono count.
pub fn nav_row(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    count: Option<usize>,
    selected: bool,
) -> Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hover_t = ui.ctx().animate_bool(resp.id, resp.hovered());
        let painter = ui.painter();

        if selected {
            painter.rect_filled(rect, CornerRadius::same(RADIUS_MD), BG_RAISED);
            painter.rect_stroke(
                rect,
                CornerRadius::same(RADIUS_MD),
                Stroke::new(1.0_f32, BORDER_SUBTLE),
                StrokeKind::Inside,
            );
            // Subtle 2.5px vertical accent indicator on the leading edge
            let indicator = Rect::from_min_max(
                Pos2::new(rect.left() + 2.0, rect.top() + 8.0),
                Pos2::new(rect.left() + 4.5, rect.bottom() - 8.0),
            );
            painter.rect_filled(indicator, 2.0, ACCENT);
        } else if hover_t > 0.01 {
            let bg = lerp_color(Color32::TRANSPARENT, BG_HOVER, hover_t * 0.65);
            painter.rect_filled(rect, CornerRadius::same(RADIUS_MD), bg);
        }

        let icon_color = if selected {
            TEXT_PRIMARY
        } else {
            lerp_color(TEXT_MUTED, TEXT_SECONDARY, hover_t)
        };
        let label_color = if selected {
            TEXT_PRIMARY
        } else {
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t)
        };

        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + 18.0, rect.center().y),
            Vec2::splat(15.0),
        );
        paint_icon(painter, icon_rect, icon, icon_color);

        let count_width = if let Some(n) = count {
            let count_str = n.to_string();
            let galley = painter.layout_no_wrap(
                count_str.clone(),
                FontId::monospace(TYPE_MONO),
                TEXT_MUTED,
            );
            let w = galley.size().x;
            painter.text(
                Pos2::new(rect.right() - 10.0, rect.center().y),
                Align2::RIGHT_CENTER,
                count_str,
                FontId::monospace(TYPE_MONO),
                TEXT_MUTED,
            );
            w + 14.0
        } else {
            10.0
        };

        let text_left = rect.left() + 34.0;
        let max_text_w = (rect.right() - count_width - text_left).max(12.0);
        paint_truncated_text(
            painter,
            Pos2::new(text_left, rect.center().y),
            Align::Center,
            label,
            FontId::proportional(TYPE_BODY),
            label_color,
            max_text_w,
        );
    }

    resp
}

// ---------------------------------------------------------------------------
// Custom Audio Controls — Scrubber, Volume Slider, Bipolar EQ Fader
// ---------------------------------------------------------------------------

/// Sleek 4px playback scrubber with animated hover thumb and local drag preview
/// state (prevents snap-back to `current_secs` while dragging).
/// Returns `Some(target_secs)` when the user clicks or releases a drag.
pub fn scrubber(
    ui: &mut Ui,
    id: Id,
    current_secs: f64,
    total_secs: f64,
    width: f32,
) -> Option<f64> {
    let total = total_secs.max(1.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(40.0), 18.0), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let drag_key = id.with("scrubber_drag_val");
    let mut seek_out = None;

    let pointer_ratio = resp.interact_pointer_pos().map(|p| {
        ((p.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0) as f64
    });

    if resp.dragged() {
        if let Some(r) = pointer_ratio {
            ui.ctx().data_mut(|d| d.insert_temp(drag_key, r * total));
        }
    } else if resp.drag_stopped() {
        let preview = ui
            .ctx()
            .data_mut(|d| d.remove_temp::<f64>(drag_key))
            .or_else(|| pointer_ratio.map(|r| r * total));
        if let Some(target) = preview {
            seek_out = Some(target.clamp(0.0, total));
        }
    } else if resp.clicked() {
        if let Some(r) = pointer_ratio {
            seek_out = Some((r * total).clamp(0.0, total));
        }
    } else {
        ui.ctx().data_mut(|d| d.remove_temp::<f64>(drag_key));
    }

    let display_secs = ui
        .ctx()
        .data(|d| d.get_temp::<f64>(drag_key))
        .unwrap_or_else(|| current_secs.clamp(0.0, total));
    let frac = (display_secs / total).clamp(0.0, 1.0) as f32;

    if ui.is_rect_visible(rect) {
        let active_t = ui.ctx().animate_bool(id.with("hover"), resp.hovered() || resp.dragged());
        let painter = ui.painter();
        let rail_h = 4.0 + active_t * 1.0;
        let rail = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), rail_h));
        let fill_x = rail.left() + rail.width() * frac;

        painter.rect_filled(rail, CornerRadius::same(RADIUS_PILL), BG_RAISED);
        if frac > 0.001 {
            let filled = Rect::from_min_max(rail.min, Pos2::new(fill_x, rail.max.y));
            painter.rect_filled(filled, CornerRadius::same(RADIUS_PILL), ACCENT);
        }

        if active_t > 0.02 {
            let thumb_r = 5.5 * active_t;
            painter.circle_filled(Pos2::new(fill_x, rail.center().y), thumb_r, PRIMARY_BTN_BG);
        }
    }

    if resp.hovered() || resp.dragged() {
        let hover_secs = pointer_ratio.map(|r| r * total).unwrap_or(display_secs);
        resp.on_hover_text(format_time(hover_secs.max(0.0) as u64));
    }

    seek_out
}

/// Sleek 4px volume slider matching `scrubber` aesthetics with percentage tooltip.
/// Returns `true` if `value` changed.
pub fn volume_slider(ui: &mut Ui, id: Id, value: &mut f32, muted: bool, width: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(40.0), 18.0), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let mut changed = false;
    if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let next = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        if (next - *value).abs() > 0.001 {
            *value = next;
            changed = true;
        }
    }

    let frac = if muted { 0.0 } else { value.clamp(0.0, 1.0) };

    if ui.is_rect_visible(rect) {
        let active_t = ui.ctx().animate_bool(id.with("hover"), resp.hovered() || resp.dragged());
        let painter = ui.painter();
        let rail = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 4.0));
        let fill_x = rail.left() + rail.width() * frac;

        painter.rect_filled(rail, CornerRadius::same(RADIUS_PILL), BG_RAISED);
        if frac > 0.001 {
            let fill_color = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, active_t);
            let filled = Rect::from_min_max(rail.min, Pos2::new(fill_x, rail.max.y));
            painter.rect_filled(filled, CornerRadius::same(RADIUS_PILL), fill_color);
        }

        if active_t > 0.02 {
            painter.circle_filled(
                Pos2::new(fill_x, rail.center().y),
                5.0 * active_t,
                PRIMARY_BTN_BG,
            );
        }
    }

    let pct = (value.clamp(0.0, 1.0) * 100.0).round() as u32;
    resp.on_hover_text(if muted {
        format!("Muted ({pct}%)")
    } else {
        format!("Volume {pct}%")
    });

    changed
}

/// Vertical bipolar EQ fader centered at 0 dB. Double-click resets to 0.0 dB.
/// Uses `led::PHOSPHOR` in `compact` mini-player mode and `ACCENT` in the main deck.
pub fn eq_fader(
    ui: &mut Ui,
    id: Id,
    db: &mut f32,
    range_db: f32,
    enabled: bool,
    height: f32,
    compact: bool,
) -> bool {
    let hit_w = if compact { 20.0 } else { 28.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(hit_w, height), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let mut changed = false;
    if resp.double_clicked() {
        if db.abs() > 0.001 {
            *db = 0.0;
            changed = true;
        }
    } else if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let pad = 6.0;
        let track_h = (rect.height() - pad * 2.0).max(1.0);
        let t = 1.0 - ((pos.y - (rect.top() + pad)) / track_h).clamp(0.0, 1.0);
        let next = ((t * 2.0 - 1.0) * range_db).clamp(-range_db, range_db);
        // Soft snap near 0 dB for effortless flat resetting.
        let snapped = if next.abs() < 0.35 { 0.0 } else { next };
        if (snapped - *db).abs() > 0.01 {
            *db = snapped;
            changed = true;
        }
    }

    if ui.is_rect_visible(rect) {
        let active_t = ui.ctx().animate_bool(id.with("hover"), resp.hovered() || resp.dragged());
        let painter = ui.painter();
        let pad = 6.0;
        let track_top = rect.top() + pad;
        let track_bot = rect.bottom() - pad;
        let mid_y = (track_top + track_bot) * 0.5;
        let cx = rect.center().x;

        // 0 dB center reference tick
        let tick_half = if compact { 6.0 } else { 9.0 };
        painter.line_segment(
            [Pos2::new(cx - tick_half, mid_y), Pos2::new(cx + tick_half, mid_y)],
            Stroke::new(1.0_f32, BORDER_HOVER),
        );

        // Background rail
        let rail_w = if compact { 3.0 } else { 4.0 };
        let rail = Rect::from_min_max(
            Pos2::new(cx - rail_w * 0.5, track_top),
            Pos2::new(cx + rail_w * 0.5, track_bot),
        );
        painter.rect_filled(rail, CornerRadius::same(RADIUS_PILL), BG_RAISED);

        // Bipolar fill from 0 dB center to knob position
        let norm = (*db / range_db).clamp(-1.0, 1.0);
        let knob_y = mid_y - norm * (track_bot - track_top) * 0.5;
        let active_color = if !enabled {
            TEXT_MUTED
        } else if compact {
            led::PHOSPHOR
        } else {
            ACCENT
        };

        if (knob_y - mid_y).abs() > 0.5 {
            let fill_rect = Rect::from_min_max(
                Pos2::new(rail.left(), knob_y.min(mid_y)),
                Pos2::new(rail.right(), knob_y.max(mid_y)),
            );
            painter.rect_filled(fill_rect, CornerRadius::same(RADIUS_PILL), active_color);
        }

        // Thumb
        let thumb_w = if compact { 10.0 } else { 14.0 };
        let thumb_h = if compact { 6.0 } else { 8.0 };
        let thumb_rect = Rect::from_center_size(Pos2::new(cx, knob_y), Vec2::new(thumb_w, thumb_h));
        let thumb_fill = if enabled {
            lerp_color(TEXT_SECONDARY, PRIMARY_BTN_BG, active_t)
        } else {
            BG_HOVER
        };
        painter.rect_filled(thumb_rect, CornerRadius::same(RADIUS_SM), thumb_fill);
        painter.rect_stroke(
            thumb_rect,
            CornerRadius::same(RADIUS_SM),
            Stroke::new(1.0_f32, BORDER_HOVER),
            StrokeKind::Inside,
        );
    }

    resp.on_hover_text(format!("{:+.1} dB (double-click to reset)", *db));
    changed
}
