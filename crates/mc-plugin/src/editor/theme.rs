//! Colours and window metrics, taken from the approved UI mockup.

use nih_plug_egui::egui::Color32;

pub const WINDOW_W: f32 = 900.0;
pub const WINDOW_H: f32 = 660.0;
pub const STRIP_H: f32 = 36.0;

/// Panel gradient, top-left to bottom-right.
pub const PANEL_TOP: Color32 = Color32::from_rgb(0xe9, 0xed, 0xf2);
pub const PANEL_BOTTOM: Color32 = Color32::from_rgb(0xcf, 0xd6, 0xdf);
pub const INK: Color32 = Color32::from_rgb(0x1b, 0x24, 0x40);
pub const INK_SECONDARY: Color32 = Color32::from_rgb(0x5d, 0x67, 0x80);
pub const BANK_OUTLINE: Color32 = Color32::from_rgb(0x2b, 0x3a, 0x7a);
pub const LED_OFF: Color32 = Color32::from_rgb(0x2b, 0x2f, 0x6e);
pub const LED_AMBER: Color32 = Color32::from_rgb(0xff, 0xd2, 0x3d);
pub const BAR_WHITE: Color32 = Color32::from_rgb(0xf4, 0xf6, 0xfa);
pub const BAR_GLOW: Color32 = Color32::from_rgb(0x9f, 0xc4, 0xff);
pub const BAR_ACTIVE: Color32 = Color32::from_rgb(0xff, 0xb3, 0x47);
pub const STRIP_BG: Color32 = Color32::from_rgb(0x14, 0x1a, 0x2c);
pub const STRIP_TEXT: Color32 = Color32::from_rgb(0xcf, 0xe0, 0xff);
pub const PROGRESS_GREEN: Color32 = Color32::from_rgb(0x4f, 0xd1, 0x8b);
/// Dark plate behind the logos (their lettering is cream, made for a dark background).
pub const LOGO_PLATE: Color32 = Color32::from_rgb(0x00, 0x00, 0x16);
