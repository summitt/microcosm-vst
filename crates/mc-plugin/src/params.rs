//! Host-visible parameters mirroring the pedal's MIDI CC list. IDs are permanent.

use crate::editor;
use crate::user_presets::{PresetOps, SessionCell, UserPresets};
use mc_dsp::{
    looper_speed_ratio, Actions, ControlState, FadeShape, HoldStyle, LoopOrder, PresetId,
    ReverbMode, Subdivision, PRESET_COUNT,
};
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

macro_rules! mirror_enum {
    ($name:ident => $dsp:ty { $($var:ident = $label:literal),+ $(,)? }) => {
        #[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $(#[name = $label] $var),+ }
        impl From<$name> for $dsp {
            fn from(v: $name) -> $dsp { match v { $($name::$var => <$dsp>::$var),+ } }
        }
        impl From<$dsp> for $name {
            fn from(v: $dsp) -> $name { match v { $(<$dsp>::$var => $name::$var),+ } }
        }
    };
}

mirror_enum!(SubdivisionParam => Subdivision {
    Quarter = "1/4", Half = "1/2", Tap = "TAP", Double = "2X", Quad = "4X", Octuple = "8X",
});
mirror_enum!(ReverbModeParam => ReverbMode {
    BrightRoom = "Bright Room", DarkMedium = "Dark Medium", LargeHall = "Large Hall",
    Ambient = "Ambient",
});
mirror_enum!(FadeShapeParam => FadeShape { InOut = "In/Out", InOnly = "In", OutOnly = "Out" });
mirror_enum!(LoopOrderParam => LoopOrder {
    RecPlayDub = "Rec>Play>Dub", RecDubPlay = "Rec>Dub>Play",
});
mirror_enum!(HoldStyleParam => HoldStyle { Toggle = "Toggle", Momentary = "Momentary" });

fn knob(name: &'static str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

fn trigger(name: &'static str) -> BoolParam {
    BoolParam::new(name, false)
}

fn trim(name: &'static str) -> FloatParam {
    FloatParam::new(
        name,
        0.0,
        FloatRange::Linear {
            min: -24.0,
            max: 12.0,
        },
    )
    .with_unit(" dB")
    .with_value_to_string(formatters::v2s_f32_rounded(1))
}

#[derive(Params)]
pub struct MicrocosmParams {
    #[id = "preset"]
    pub preset: IntParam,
    #[id = "activity"]
    pub activity: FloatParam,
    #[id = "shape"]
    pub shape: FloatParam,
    #[id = "filter"]
    pub filter: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "subdivision"]
    pub subdivision: EnumParam<SubdivisionParam>,
    #[id = "repeats"]
    pub repeats: FloatParam,
    #[id = "space"]
    pub space: FloatParam,
    #[id = "loop_level"]
    pub loop_level: FloatParam,
    #[id = "mod_rate"]
    pub mod_rate: FloatParam,
    #[id = "resonance"]
    pub resonance: FloatParam,
    #[id = "fx_volume"]
    pub fx_volume: FloatParam,
    #[id = "looper_speed"]
    pub looper_speed: FloatParam,
    #[id = "looper_speed_stepped"]
    pub looper_speed_stepped: BoolParam,
    #[id = "mod_depth"]
    pub mod_depth: FloatParam,
    #[id = "reverb_mode"]
    pub reverb_mode: EnumParam<ReverbModeParam>,
    #[id = "loop_fade"]
    pub loop_fade: FloatParam,
    #[id = "looper_on"]
    pub looper_on: BoolParam,
    #[id = "looper_reverse"]
    pub looper_reverse: BoolParam,
    #[id = "looper_pre_fx"]
    pub looper_pre_fx: BoolParam,
    #[id = "looper_only"]
    pub looper_only: BoolParam,
    #[id = "looper_burst"]
    pub looper_burst: BoolParam,
    #[id = "looper_quantize"]
    pub looper_quantize: BoolParam,
    #[id = "trig_record"]
    pub trig_record: BoolParam,
    #[id = "trig_play"]
    pub trig_play: BoolParam,
    #[id = "trig_overdub"]
    pub trig_overdub: BoolParam,
    #[id = "trig_stop"]
    pub trig_stop: BoolParam,
    #[id = "trig_erase"]
    pub trig_erase: BoolParam,
    #[id = "trig_undo"]
    pub trig_undo: BoolParam,
    #[id = "trig_copy"]
    pub trig_copy: BoolParam,
    #[id = "trig_save"]
    pub trig_save: BoolParam,
    #[id = "reverse"]
    pub reverse: BoolParam,
    #[id = "hold"]
    pub hold: BoolParam,
    #[id = "trig_tap"]
    pub trig_tap: BoolParam,
    #[id = "bypass"]
    pub bypass: BoolParam,
    #[id = "fade_shape"]
    pub fade_shape: EnumParam<FadeShapeParam>,
    #[id = "loop_order"]
    pub loop_order: EnumParam<LoopOrderParam>,
    #[id = "hold_style"]
    pub hold_style: EnumParam<HoldStyleParam>,
    #[id = "input_trim"]
    pub input_trim: FloatParam,
    #[id = "output_trim"]
    pub output_trim: FloatParam,

    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,
    #[persist = "user-presets"]
    pub user_presets: Arc<Mutex<UserPresets>>,
    /// Loaded user preset, its knob overrides and the active effect (audio thread writes).
    #[persist = "preset-session"]
    pub preset_session: Arc<SessionCell>,
}

impl Default for MicrocosmParams {
    fn default() -> Self {
        Self::with_values(ControlState::default())
    }
}

impl MicrocosmParams {
    /// The params holding the control values `d`, as a host's state load leaves them before
    /// `initialize` (for tests, which cannot set params: nih-plug's setters are crate-private).
    /// `d` is also each param's default; `bypass` is off.
    #[doc(hidden)]
    pub fn with_values(d: ControlState) -> Self {
        // The looper-speed display depends on the stepped switch; share it by atomic.
        let stepped = Arc::new(AtomicBool::new(d.looper_speed_stepped));
        let stepped_cb = stepped.clone();
        let stepped_fmt = stepped.clone();
        let stepped_parse = stepped.clone();
        Self {
            preset: IntParam::new(
                "Preset",
                d.preset.0 as i32,
                IntRange::Linear {
                    min: 0,
                    max: PRESET_COUNT as i32 - 1,
                },
            )
            .with_value_to_string(Arc::new(|v| PresetId(v.clamp(0, 255) as u8).name()))
            .with_string_to_value(Arc::new(|s| {
                let s = s.trim();
                (0..PRESET_COUNT)
                    .find(|&i| PresetId(i).name().eq_ignore_ascii_case(s))
                    .map(|i| i as i32)
                    .or_else(|| s.parse::<i32>().ok())
            })),
            activity: knob("Activity", d.activity),
            shape: knob("Shape", d.shape)
                .with_value_to_string(Arc::new(|v| {
                    format!("Shape {}", ((v * 4.0) as usize).min(3) + 1)
                }))
                .with_string_to_value(Arc::new(|s| {
                    let n: f32 = s.trim().trim_start_matches("Shape").trim().parse().ok()?;
                    Some(((n - 1.0) / 4.0 + 0.125).clamp(0.0, 1.0))
                })),
            filter: knob("Filter", d.filter),
            mix: knob("Mix", d.mix),
            subdivision: EnumParam::new("Time", d.subdivision.into()),
            repeats: knob("Repeats", d.repeats),
            space: knob("Space", d.space),
            loop_level: knob("Loop Level", d.loop_level),
            mod_rate: knob("Mod Rate", d.mod_rate),
            resonance: knob("Resonance", d.resonance),
            fx_volume: knob("Effect Volume", d.fx_volume),
            looper_speed: knob("Looper Speed", d.looper_speed)
                .with_value_to_string(Arc::new(move |v| {
                    format!(
                        "{:.2}x",
                        looper_speed_ratio(v, stepped_fmt.load(Ordering::Relaxed))
                    )
                }))
                .with_string_to_value(Arc::new(move |s| {
                    let r = s.trim().trim_end_matches(['x', 'X']).trim().parse().ok()?;
                    looper_speed_knob(r, stepped_parse.load(Ordering::Relaxed))
                })),
            looper_speed_stepped: BoolParam::new("Looper Speed Stepped", d.looper_speed_stepped)
                .with_callback(Arc::new(move |v| stepped_cb.store(v, Ordering::Relaxed))),
            mod_depth: knob("Mod Depth", d.mod_depth),
            reverb_mode: EnumParam::new("Reverb Mode", d.reverb_mode.into()),
            loop_fade: knob("Loop Fade", d.loop_fade),
            looper_on: BoolParam::new("Phrase Looper", d.looper_on),
            looper_reverse: BoolParam::new("Looper Reverse", d.looper_reverse),
            looper_pre_fx: BoolParam::new("Looper Pre-FX", d.looper_pre_fx),
            looper_only: BoolParam::new("Looper Only", d.looper_only),
            looper_burst: BoolParam::new("Looper Burst", d.looper_burst),
            looper_quantize: BoolParam::new("Looper Quantize", d.looper_quantize),
            trig_record: trigger("Looper Record"),
            trig_play: trigger("Looper Play"),
            trig_overdub: trigger("Looper Overdub"),
            trig_stop: trigger("Looper Stop"),
            trig_erase: trigger("Looper Erase"),
            trig_undo: trigger("Looper Undo"),
            trig_copy: trigger("Copy Preset"),
            trig_save: trigger("Save Preset"),
            reverse: BoolParam::new("Reverse Effect", d.reverse),
            hold: BoolParam::new("Hold Sampler", d.hold),
            trig_tap: trigger("Tap"),
            bypass: BoolParam::new("Bypass", false).make_bypass(),
            fade_shape: EnumParam::new("Loop Fade Shape", d.fade_shape.into()).non_automatable(),
            loop_order: EnumParam::new("Looper Order", d.loop_order.into()).non_automatable(),
            hold_style: EnumParam::new("Hold Style", d.hold_style.into()).non_automatable(),
            input_trim: trim("Input Trim"),
            output_trim: trim("Output Trim"),
            editor_state: editor::default_state(),
            user_presets: Arc::new(Mutex::new(UserPresets::default())),
            preset_session: Arc::new(SessionCell::default()),
        }
    }
}

impl MicrocosmParams {
    /// Plain values of every control, as the engine consumes them (the raw knob state,
    /// before any user-preset resolution).
    pub fn controls(&self) -> ControlState {
        ControlState {
            activity: self.activity.value(),
            shape: self.shape.value(),
            filter: self.filter.value(),
            mix: self.mix.value(),
            repeats: self.repeats.value(),
            space: self.space.value(),
            loop_level: self.loop_level.value(),
            subdivision: self.subdivision.value().into(),
            mod_rate: self.mod_rate.value(),
            resonance: self.resonance.value(),
            fx_volume: self.fx_volume.value(),
            mod_depth: self.mod_depth.value(),
            loop_fade: self.loop_fade.value(),
            looper_speed: self.looper_speed.value(),
            looper_speed_stepped: self.looper_speed_stepped.value(),
            reverb_mode: self.reverb_mode.value().into(),
            looper_on: self.looper_on.value(),
            looper_reverse: self.looper_reverse.value(),
            looper_pre_fx: self.looper_pre_fx.value(),
            looper_only: self.looper_only.value(),
            looper_burst: self.looper_burst.value(),
            looper_quantize: self.looper_quantize.value(),
            reverse: self.reverse.value(),
            hold: self.hold.value(),
            fade_shape: self.fade_shape.value().into(),
            loop_order: self.loop_order.value().into(),
            hold_style: self.hold_style.value().into(),
            preset: PresetId(self.preset.value().clamp(0, PRESET_COUNT as i32 - 1) as u8),
        }
    }

    /// Linear (input, output) trim gains.
    pub fn trim_gains(&self) -> (f32, f32) {
        (
            util::db_to_gain(self.input_trim.value()),
            util::db_to_gain(self.output_trim.value()),
        )
    }
}

/// Knob value whose `looper_speed_ratio` equals `ratio` (clamped to 0.25..4; in stepped mode
/// the nearest step). `None` for non-positive or non-finite input.
pub fn looper_speed_knob(ratio: f32, stepped: bool) -> Option<f32> {
    if !(ratio.is_finite() && ratio > 0.0) {
        return None;
    }
    let r = ratio.clamp(0.25, 4.0);
    if stepped {
        // Steps 0.25, 0.5, 1, 2, 4 (doubling): nearest in log terms, centre of its zone.
        let i = (r.log2() + 2.0).round().clamp(0.0, 4.0);
        return Some((i + 0.5) / 5.0);
    }
    // Inverse of the continuous curve; 1.0 maps to the middle of its flat zone.
    Some(if r >= 4.0 {
        0.85
    } else if r < 1.0 {
        0.05 + (r - 0.25) * 0.45 / 0.75
    } else if r == 1.0 {
        0.575
    } else {
        0.65 + (r - 1.0) * 0.2 / 3.0
    })
}

/// Levels of the trigger params at one instant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TriggerLevels {
    pub record: bool,
    pub play: bool,
    pub overdub: bool,
    pub stop: bool,
    pub erase: bool,
    pub undo: bool,
    pub tap: bool,
    pub copy: bool,
    pub save: bool,
}

impl TriggerLevels {
    pub fn of(params: &MicrocosmParams) -> Self {
        Self {
            record: params.trig_record.value(),
            play: params.trig_play.value(),
            overdub: params.trig_overdub.value(),
            stop: params.trig_stop.value(),
            erase: params.trig_erase.value(),
            undo: params.trig_undo.value(),
            tap: params.trig_tap.value(),
            copy: params.trig_copy.value(),
            save: params.trig_save.value(),
        }
    }
}

/// Turns false-to-true transitions of the `trig_*` params into one-shot actions.
#[derive(Clone, Copy, Debug, Default)]
pub struct TriggerEdges {
    prev: TriggerLevels,
}

impl TriggerEdges {
    /// Plain-data core of `update`; usable without a params instance.
    pub fn step(&mut self, now: TriggerLevels) -> (Actions, PresetOps) {
        let p = self.prev;
        self.prev = now;
        let mut a = Actions::empty();
        for (rose, action) in [
            (now.record && !p.record, Actions::RECORD),
            (now.play && !p.play, Actions::PLAY),
            (now.overdub && !p.overdub, Actions::OVERDUB),
            (now.stop && !p.stop, Actions::STOP),
            (now.erase && !p.erase, Actions::ERASE),
            (now.undo && !p.undo, Actions::UNDO),
            (now.tap && !p.tap, Actions::TAP),
        ] {
            if rose {
                a.insert(action);
            }
        }
        (
            a,
            PresetOps {
                copy: now.copy && !p.copy,
                save: now.save && !p.save,
            },
        )
    }

    /// Take `now` as the previous levels without firing anything (a trigger left high in a
    /// recalled session must not fire).
    pub fn seed(&mut self, now: TriggerLevels) {
        self.prev = now;
    }

    pub fn seed_from(&mut self, params: &MicrocosmParams) {
        self.seed(TriggerLevels::of(params));
    }

    pub fn update(&mut self, params: &MicrocosmParams) -> (Actions, PresetOps) {
        self.step(TriggerLevels::of(params))
    }
}
