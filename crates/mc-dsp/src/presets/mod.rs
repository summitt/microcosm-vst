//! Preset identifiers and effect/category names, and the preset programs: the firmware's
//! per-preset apply and per-tick callbacks ([`PresetProgram`], MOSAIC A–D in [`mosaic`]), run by
//! the program layer ([`ProgramLayer`]) at their places in the control tick.

pub mod control;
pub mod layer;
pub mod mosaic;

use serde::{Deserialize, Serialize};

use crate::chain::gains::Gains;
use crate::control::knobs::KnobTargets;
use crate::control::tick::{Clock, Governor, LooperFlags};
use crate::voice::GrainEngine;

pub use control::PresetControl;
pub use layer::ProgramLayer;
pub use mosaic::Mosaic;

/// What a preset program reads and writes during one callback.
pub struct ProgramCtx<'a> {
    pub engine: &'a mut GrainEngine,
    /// The clock: sample clock, tempo (period, scaled period) and step.
    pub clock: &'a Clock,
    /// The applies write the maximum voice index.
    pub governor: &'a mut Governor,
    /// Hold is engaged (app+0x58).
    pub hold: bool,
    pub looper: &'a LooperFlags,
    /// Activity, Repeats, Shape.
    pub knobs: &'a KnobTargets,
    /// The Mix law input and the Space law input.
    pub gains: &'a Gains,
    /// The application-object state the callbacks share (onset detector, step counter, ...).
    pub control: &'a mut PresetControl,
}

/// A preset's firmware program: its descriptor's step count, its apply callback (descriptor
/// +8, run once on the tick after a preset load) and the per-tick callback the apply registers
/// (app+0xB8C, run by FUN_080D6C96 every 1 ms tick with that tick's onset trigger; it derives
/// its own step). One program serves an effect's four variants, which share the firmware's
/// state; `apply` selects the variant.
pub trait PresetProgram: Send {
    /// The step count of the variant last applied.
    fn steps(&self) -> u32;
    /// The apply callback of `preset`.
    fn apply(&mut self, preset: PresetId, ctx: &mut ProgramCtx<'_>);
    /// The registered per-tick callback; `trigger` is FUN_080D6C96's onset trigger.
    fn control_tick(&mut self, trigger: bool, ctx: &mut ProgramCtx<'_>);
    /// The program as `Any`, to reach its state (tests, presets saving state).
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

/// The program of a factory preset, for the presets ported so far: MOSAIC A–D (20–23).
pub fn program_for(preset: PresetId) -> Option<Box<dyn PresetProgram>> {
    match preset.0 {
        20..=23 => Some(Box::new(Mosaic::new(preset.variant()))),
        _ => None,
    }
}

/// Every factory preset's step count (its descriptor's +0xC; re/findings/presets.md).
pub const DESCRIPTOR_STEPS: [u8; FACTORY_COUNT as usize] = [
    16, 8, 8, 8, // ARP
    16, 4, 16, 8, // INTERRUPT
    16, 16, 16, 16, // BLOCKS
    2, 2, 2, 2, // GLIDE
    4, 4, 4, 4, // SEQ
    8, 8, 8, 2, // MOSAIC
    16, 16, 16, 16, // HAZE
    16, 16, 4, 16, // TUNNEL
    16, 16, 16, 4, // STRUM
    16, 16, 16, 16, // PATTERN
    16, 16, 16, 16, // WARP
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect { Arp, Interrupt, Blocks, Glide, Seq, Mosaic, Haze, Tunnel, Strum, Pattern, Warp }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category { MicroLoop, Granules, Glitch, Multidelay }

impl Category {
    pub fn name(self) -> &'static str {
        match self {
            Category::MicroLoop => "MICRO LOOP",
            Category::Granules => "GRANULES",
            Category::Glitch => "GLITCH",
            Category::Multidelay => "MULTIDELAY",
        }
    }
}

impl Effect {
    /// All effects in PC order.
    pub const ALL: [Effect; 11] = [
        Effect::Arp, Effect::Interrupt, Effect::Blocks, Effect::Glide, Effect::Seq,
        Effect::Mosaic, Effect::Haze, Effect::Tunnel, Effect::Strum, Effect::Pattern,
        Effect::Warp,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Effect::Arp => "ARP",
            Effect::Interrupt => "INTERRUPT",
            Effect::Blocks => "BLOCKS",
            Effect::Glide => "GLIDE",
            Effect::Seq => "SEQ",
            Effect::Mosaic => "MOSAIC",
            Effect::Haze => "HAZE",
            Effect::Tunnel => "TUNNEL",
            Effect::Strum => "STRUM",
            Effect::Pattern => "PATTERN",
            Effect::Warp => "WARP",
        }
    }

    pub fn category(self) -> Category {
        match self {
            Effect::Mosaic | Effect::Seq | Effect::Glide => Category::MicroLoop,
            Effect::Haze | Effect::Tunnel | Effect::Strum => Category::Granules,
            Effect::Blocks | Effect::Interrupt | Effect::Arp => Category::Glitch,
            Effect::Pattern | Effect::Warp => Category::Multidelay,
        }
    }
}

pub const FACTORY_COUNT: u8 = 44;
pub const USER_SLOTS: u8 = 16;
pub const PRESET_COUNT: u8 = 60;

/// Preset index 0..=59: 44 factory (effect*4 + variant) then 16 user slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PresetId(pub u8);

impl PresetId {
    /// MOSAIC A, the firmware's power-up preset.
    pub const DEFAULT: PresetId = PresetId(20);

    pub fn effect(self) -> Option<Effect> {
        (self.0 < FACTORY_COUNT).then(|| Effect::ALL[(self.0 / 4) as usize])
    }

    /// 0 = A .. 3 = D.
    pub fn variant(self) -> u8 {
        self.0 % 4
    }

    pub fn is_user(self) -> bool {
        self.0 >= FACTORY_COUNT && self.0 < PRESET_COUNT
    }

    pub fn user_slot(self) -> Option<u8> {
        self.is_user().then(|| self.0 - FACTORY_COUNT)
    }

    pub fn name(self) -> String {
        let letter = (b'A' + self.variant()) as char;
        match (self.effect(), self.user_slot()) {
            (Some(e), _) => format!("{} {}", e.name(), letter),
            (None, Some(s)) => format!("USER {}-{}", s / 4 + 1, (b'A' + s % 4) as char),
            _ => format!("INVALID {}", self.0),
        }
    }
}
