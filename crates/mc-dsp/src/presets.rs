//! Preset identifiers and effect/category names.

use serde::{Deserialize, Serialize};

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
