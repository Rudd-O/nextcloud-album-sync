//! Material Design 3 dark theme for the Android build.
//!
//! The egui default reads as gray text on a gray background; this maps the
//! M3 dark baseline palette (source color #6750A4) onto egui's `Visuals`:
//! tonal dark surfaces, bright on-surface text, the purple primary for
//! selection and progress, and pill-rounded filled buttons. Desktop keeps
//! the egui default until its own polish pass.

use egui::style::WidgetVisuals;
use egui::{Color32, CornerRadius, Stroke, Visuals};

/// M3 dark: surface — background and panels.
pub const SURFACE: Color32 = Color32::from_rgb(0x1C, 0x1B, 0x1F);
/// M3 dark: surface container — grouped frames (the error box).
pub const SURFACE_CONTAINER: Color32 = Color32::from_rgb(0x2B, 0x29, 0x30);
/// M3 dark: on-surface — normal text.
pub const ON_SURFACE: Color32 = Color32::from_rgb(0xE6, 0xE1, 0xE5);
/// M3 dark: on-surface-variant — weak text.
pub const ON_SURFACE_VARIANT: Color32 = Color32::from_rgb(0xCA, 0xC4, 0xD0);
/// M3 dark: primary — hyperlinks and accents.
pub const PRIMARY: Color32 = Color32::from_rgb(0xD0, 0xBC, 0xFF);
/// M3 dark: primary container — selection and the progress-bar fill.
pub const PRIMARY_CONTAINER: Color32 = Color32::from_rgb(0x4F, 0x37, 0x8B);
/// M3 dark: error — error messages.
pub const ERROR: Color32 = Color32::from_rgb(0xF2, 0xB8, 0xB5);

/// Highest surface container — text-field backgrounds.
const SURFACE_HIGHEST: Color32 = Color32::from_rgb(0x36, 0x34, 0x3B);
/// Outline variant — separators.
const OUTLINE_VARIANT: Color32 = Color32::from_rgb(0x49, 0x45, 0x4F);
/// On-primary — the filled-button label.
const ON_PRIMARY: Color32 = Color32::from_rgb(0x38, 0x1E, 0x72);
/// Disabled-button text (M3: ~38% on-surface).
const DISABLED_FG: Color32 = Color32::from_rgb(0x6F, 0x6B, 0x77);

/// The M3 dark theme, mapped onto egui's `Visuals`.
pub fn m3_dark() -> Visuals {
    let mut v = Visuals::dark();

    // Tonal dark surfaces instead of the default neutral grays.
    v.window_fill = SURFACE;
    v.panel_fill = SURFACE;
    v.faint_bg_color = SURFACE_CONTAINER;
    // The progress-bar track.
    v.extreme_bg_color = Color32::from_rgb(0x14, 0x12, 0x18);
    // Text fields have their own background knob (separate from buttons).
    v.text_edit_bg_color = Some(SURFACE_HIGHEST);

    // Bright on-surface text instead of the default gray; M3 accents.
    v.override_text_color = Some(ON_SURFACE);
    v.weak_text_color = Some(ON_SURFACE_VARIANT);
    v.hyperlink_color = PRIMARY;
    v.error_fg_color = ERROR;

    // Selection doubles as the progress-bar fill: the primary-container
    // purple keeps the bar text readable on top of it.
    v.selection.bg_fill = PRIMARY_CONTAINER;
    v.selection.stroke = Stroke::new(1.0, PRIMARY);

    // Buttons: M3 filled, pill-rounded. An enabled button's resting state
    // is `inactive` (egui's naming); disabled buttons go flat and dim.
    v.widgets.inactive = WidgetVisuals {
        bg_fill: PRIMARY,
        weak_bg_fill: PRIMARY,
        bg_stroke: Stroke::NONE,
        corner_radius: CornerRadius::same(12),
        fg_stroke: Stroke::new(1.0, ON_PRIMARY),
        expansion: 0.0,
    };
    v.widgets.hovered = WidgetVisuals {
        // Primary plus the 8% hover state layer.
        bg_fill: Color32::from_rgb(0xDB, 0xCE, 0xFF),
        ..v.widgets.inactive
    };
    v.widgets.active = WidgetVisuals {
        // Pressed: the deeper state layer.
        bg_fill: Color32::from_rgb(0xC7, 0xB6, 0xF2),
        ..v.widgets.inactive
    };
    v.widgets.noninteractive = WidgetVisuals {
        bg_fill: SURFACE_CONTAINER,
        weak_bg_fill: SURFACE_CONTAINER,
        // Separators and indentation lines.
        bg_stroke: Stroke::new(1.0, OUTLINE_VARIANT),
        corner_radius: CornerRadius::same(4),
        fg_stroke: Stroke::new(1.0, DISABLED_FG),
        expansion: 0.0,
    };

    v
}
