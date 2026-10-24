//! Control state shared by the plugin shell and engines.

use crate::presets::PresetId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Subdivision {
    Quarter,
    Half,
    Tap,
    Double,
    Quad,
    Octuple,
}

impl Subdivision {
    pub fn label(self) -> &'static str {
        match self {
            Subdivision::Quarter => "1/4",
            Subdivision::Half => "1/2",
            Subdivision::Tap => "TAP",
            Subdivision::Double => "2X",
            Subdivision::Quad => "4X",
            Subdivision::Octuple => "8X",
        }
    }

    /// Multiplier on the quarter-note beat.
    pub fn rate(self) -> f64 {
        match self {
            Subdivision::Quarter => 0.25,
            Subdivision::Half => 0.5,
            Subdivision::Tap => 1.0,
            Subdivision::Double => 2.0,
            Subdivision::Quad => 4.0,
            Subdivision::Octuple => 8.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReverbMode {
    BrightRoom,
    DarkMedium,
    LargeHall,
    Ambient,
}

impl ReverbMode {
    pub fn label(self) -> &'static str {
        match self {
            ReverbMode::BrightRoom => "Bright Room",
            ReverbMode::DarkMedium => "Dark Medium",
            ReverbMode::LargeHall => "Large Hall",
            ReverbMode::Ambient => "Ambient",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FadeShape {
    InOut,
    InOnly,
    OutOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoopOrder {
    RecPlayDub,
    RecDubPlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HoldStyle {
    Toggle,
    Momentary,
}

/// Serialised in saved user presets. Missing fields take their default (older saves) and
/// unknown fields are ignored (newer saves); enum variant names are part of the format.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControlState {
    // knobs: the firmware has no constant; each takes the pot position at its first scan.
    // The defaults are the plugin's own (a fresh instance is audible and open).
    /// Pot (no firmware constant).
    pub activity: f32,
    /// Pot (no firmware constant).
    pub shape: f32,
    /// Pot (no firmware constant).
    pub filter: f32,
    /// Pot (no firmware constant).
    pub mix: f32,
    /// Pot (no firmware constant).
    pub repeats: f32,
    /// Pot (no firmware constant).
    pub space: f32,
    /// Pot (no firmware constant).
    pub loop_level: f32,
    /// Pot: the Time knob (no firmware constant).
    pub subdivision: Subdivision,
    // shift layer
    /// Firmware power-on 0.0 (app+0x4B28, application constructor FUN_080DB666).
    pub mod_rate: f32,
    pub resonance: f32,
    /// Firmware power-on 1.0 (app+0x4B34, FUN_080DB666).
    pub fx_volume: f32,
    pub mod_depth: f32,
    pub loop_fade: f32,
    pub looper_speed: f32,
    pub looper_speed_stepped: bool,
    /// Firmware power-on: request 2, Large Hall (app+0x4B1C, FUN_080DB666).
    pub reverb_mode: ReverbMode,
    // toggles
    // The looper toggles: saved. The firmware reads them from the looper config (7 bytes at
    // app+0x234, FUN_080D7D40); all zero in the emulator, so the looper is off (Plan 6).
    pub looper_on: bool,
    pub looper_reverse: bool,
    pub looper_pre_fx: bool,
    pub looper_only: bool,
    pub looper_burst: bool,
    pub looper_quantize: bool,
    pub reverse: bool,
    pub hold: bool,
    // global config
    pub fade_shape: FadeShape,
    pub loop_order: LoopOrder,
    /// Saved: config word app+0x704 via FUN_080DBFB4 (config.d); the constructor's default
    /// block has 0 (toggle) there.
    pub hold_style: HoldStyle,
    pub preset: PresetId,
}

impl Default for ControlState {
    fn default() -> Self {
        ControlState {
            activity: 0.5,
            shape: 0.5,
            filter: 1.0,
            mix: 0.5,
            repeats: 0.5,
            space: 0.3,
            loop_level: 0.75,
            subdivision: Subdivision::Tap,
            mod_rate: 0.0,
            resonance: 0.0,
            fx_volume: 1.0,
            mod_depth: 0.0,
            loop_fade: 0.0,
            looper_speed: 0.575,
            looper_speed_stepped: true,
            reverb_mode: ReverbMode::LargeHall,
            looper_on: false,
            looper_reverse: false,
            looper_pre_fx: false,
            looper_only: false,
            looper_burst: false,
            looper_quantize: false,
            reverse: false,
            hold: false,
            fade_shape: FadeShape::InOut,
            loop_order: LoopOrder::RecPlayDub,
            hold_style: HoldStyle::Toggle,
            preset: PresetId::DEFAULT,
        }
    }
}

/// Looper speed ratio for a normalised control value `x` (0..1).
///
/// Continuous mode is a deliberately continuous simplification of the CC17 curve.
/// Stepped mode (`[0.25, 0.5, 1, 2, 4, 4][floor(x*5)]`) is an inference about the
/// pedal's stepped behaviour, not a verified table.
pub fn looper_speed_ratio(x: f32, stepped: bool) -> f32 {
    if stepped {
        const T: [f32; 6] = [0.25, 0.5, 1.0, 2.0, 4.0, 4.0];
        let i = ((x * 5.0).floor().max(0.0) as usize).min(5);
        return T[i];
    }
    if x < 0.05 {
        0.25
    } else if x < 0.5 {
        0.25 + (x - 0.05) * 0.75 / 0.45
    } else if x <= 0.65 {
        1.0
    } else if x < 0.85 {
        1.0 + (x - 0.65) * 3.0 / 0.2
    } else {
        4.0
    }
}
