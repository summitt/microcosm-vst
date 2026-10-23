//! User presets (16 slots), copy/save semantics and the saved-vs-knob control resolver.
//!
//! Plain Rust: no nih-plug types. Everything here is fixed-size `Copy` data and never
//! allocates, so the audio thread can call it (the only allocation-capable entry points are
//! the JSON helpers, which run on the host's state thread).
//!
//! Intended use from the audio callback (Task 6):
//! 1. On a preset-param change to a USER slot: `presets.saved_controls(id)`; if `Some(saved)`,
//!    `resolver.load(&saved, &knobs)` and remember `saved.preset` as the active factory effect.
//!    If `None` (empty slot) keep the previous factory effect. On a factory preset: `resolver.clear()`.
//! 2. Every block: `let c = resolver.resolve(&knobs)`; `c.preset` is always a factory id (< 44).
//! 3. On `PresetOps.copy`: `clipboard.copy(active_factory_effect, &resolved_controls)`.
//!    On `PresetOps.save`: `clipboard.save(selected_preset, &mut presets)`.

use mc_dsp::{ControlState, PresetId, FACTORY_COUNT, USER_SLOTS};
use serde::{Deserialize, Deserializer, Serialize};
use std::sync::{Mutex, MutexGuard, TryLockError};

/// Edge requests produced by the copy/save trigger params.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresetOps {
    pub copy: bool,
    pub save: bool,
}

/// A saved user preset: the factory effect that was active plus the control values.
/// Missing fields take their default and unknown fields are ignored, so older and newer
/// saves still load.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserPreset {
    /// Factory preset (< 44) that was active when copied.
    pub effect_preset: PresetId,
    pub controls: ControlState,
}

impl Default for UserPreset {
    fn default() -> Self {
        Self {
            effect_preset: PresetId::DEFAULT,
            controls: ControlState::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct UserPresets {
    pub slots: [Option<UserPreset>; USER_SLOTS as usize],
    pub version: u32,
}

fn unit(v: f32, default: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        default
    }
}

/// Clamp knob values into range and force `preset` to the effect. Returns `None` if the
/// effect id is not a factory preset.
fn sanitize(p: UserPreset) -> Option<UserPreset> {
    if p.effect_preset.0 >= FACTORY_COUNT {
        return None;
    }
    let d = ControlState::default();
    let mut c = p.controls;
    c.activity = unit(c.activity, d.activity);
    c.shape = unit(c.shape, d.shape);
    c.filter = unit(c.filter, d.filter);
    c.mix = unit(c.mix, d.mix);
    c.repeats = unit(c.repeats, d.repeats);
    c.space = unit(c.space, d.space);
    c.loop_level = unit(c.loop_level, d.loop_level);
    c.mod_rate = unit(c.mod_rate, d.mod_rate);
    c.resonance = unit(c.resonance, d.resonance);
    c.fx_volume = unit(c.fx_volume, d.fx_volume);
    c.mod_depth = unit(c.mod_depth, d.mod_depth);
    c.loop_fade = unit(c.loop_fade, d.loop_fade);
    c.looper_speed = unit(c.looper_speed, d.looper_speed);
    c.preset = p.effect_preset;
    Some(UserPreset {
        effect_preset: p.effect_preset,
        controls: c,
    })
}

impl UserPresets {
    fn from_value(v: serde_json::Value) -> Self {
        let mut out = UserPresets::default();
        let Some(slots) = v.get("slots").and_then(|s| s.as_array()) else {
            return out;
        };
        for (dst, src) in out.slots.iter_mut().zip(slots) {
            *dst = serde_json::from_value::<UserPreset>(src.clone())
                .ok()
                .and_then(sanitize);
        }
        out.version = v
            .get("version")
            .and_then(|x| x.as_u64())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;
        out
    }

    /// Lenient parse: any unparseable input gives the default; invalid slots become empty.
    pub fn from_json(s: &str) -> Self {
        serde_json::from_str::<serde_json::Value>(s)
            .map(Self::from_value)
            .unwrap_or_default()
    }

    /// The stored preset for a USER `PresetId`, or `None` for factory ids and empty slots.
    pub fn get(&self, id: PresetId) -> Option<&UserPreset> {
        self.slots.get(id.user_slot()? as usize)?.as_ref()
    }

    /// Saved controls for loading a USER slot, with `preset` set to the factory effect.
    pub fn saved_controls(&self, id: PresetId) -> Option<ControlState> {
        self.get(id).map(|p| ControlState {
            preset: p.effect_preset,
            ..p.controls
        })
    }
}

// Never fails on content, so a damaged blob in saved plugin state degrades to defaults.
impl<'de> Deserialize<'de> for UserPresets {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::from_value(serde_json::Value::deserialize(d)?))
    }
}

/// Pending copy, not persisted.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PresetClipboard {
    pending: Option<UserPreset>,
}

impl PresetClipboard {
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Snapshot `{effect, controls}`. `effect` must be a factory preset; returns false
    /// (and keeps any previous copy) otherwise.
    pub fn copy(&mut self, effect: PresetId, controls: &ControlState) -> bool {
        match sanitize(UserPreset {
            effect_preset: effect,
            controls: *controls,
        }) {
            Some(p) => {
                self.pending = Some(p);
                true
            }
            None => false,
        }
    }

    /// Write the pending copy into `current` if it is a USER slot, then clear it.
    pub fn save(&mut self, current: PresetId, presets: &mut UserPresets) -> bool {
        let (Some(slot), Some(p)) = (current.user_slot(), self.pending) else {
            return false;
        };
        presets.slots[slot as usize] = Some(p);
        self.pending = None;
        true
    }
}

const KNOB_BITS: u32 = 15;
const TOGGLE_BASE: u32 = KNOB_BITS;

/// Reproduces "knob position does not necessarily reflect the actual settings when using
/// saved presets": every field holds its saved value until the knob differs from the value
/// captured at `load`, then follows the knob for good (until the next `load`/`clear`).
///
/// Toggles and global config (everything that is not one of the 15 knob / shift-layer
/// fields) use the same rule so they stay controllable, but are not part of `overridden_mask`.
#[derive(Clone, Copy, Debug, Default)]
pub struct ControlResolver {
    saved: Option<ControlState>,
    captured: ControlState,
    /// Bit set = field follows the knob.
    free: u32,
}

impl ControlResolver {
    pub fn load(&mut self, saved: &ControlState, knobs: &ControlState) {
        self.saved = Some(*saved);
        self.captured = *knobs;
        self.free = 0;
    }

    pub fn clear(&mut self) {
        self.saved = None;
        self.free = 0;
    }

    /// Bit per field still on its saved value; bit order = `ControlState` field order of
    /// activity, shape, filter, mix, repeats, space, loop_level, subdivision, mod_rate,
    /// resonance, fx_volume, mod_depth, loop_fade, looper_speed, reverb_mode.
    pub fn overridden_mask(&self) -> u32 {
        if self.saved.is_some() {
            !self.free & ((1 << KNOB_BITS) - 1)
        } else {
            0
        }
    }

    fn pick<T: PartialEq + Copy>(&mut self, bit: u32, saved: T, captured: T, knob: T) -> T {
        if self.free >> bit & 1 == 1 {
            knob
        } else if knob != captured {
            self.free |= 1 << bit;
            knob
        } else {
            saved
        }
    }

    pub fn resolve(&mut self, knobs: &ControlState) -> ControlState {
        let Some(s) = self.saved else {
            return *knobs;
        };
        let c = self.captured;
        let k = knobs;
        ControlState {
            activity: self.pick(0, s.activity, c.activity, k.activity),
            shape: self.pick(1, s.shape, c.shape, k.shape),
            filter: self.pick(2, s.filter, c.filter, k.filter),
            mix: self.pick(3, s.mix, c.mix, k.mix),
            repeats: self.pick(4, s.repeats, c.repeats, k.repeats),
            space: self.pick(5, s.space, c.space, k.space),
            loop_level: self.pick(6, s.loop_level, c.loop_level, k.loop_level),
            subdivision: self.pick(7, s.subdivision, c.subdivision, k.subdivision),
            mod_rate: self.pick(8, s.mod_rate, c.mod_rate, k.mod_rate),
            resonance: self.pick(9, s.resonance, c.resonance, k.resonance),
            fx_volume: self.pick(10, s.fx_volume, c.fx_volume, k.fx_volume),
            mod_depth: self.pick(11, s.mod_depth, c.mod_depth, k.mod_depth),
            loop_fade: self.pick(12, s.loop_fade, c.loop_fade, k.loop_fade),
            looper_speed: self.pick(13, s.looper_speed, c.looper_speed, k.looper_speed),
            reverb_mode: self.pick(14, s.reverb_mode, c.reverb_mode, k.reverb_mode),
            looper_speed_stepped: self.pick(
                TOGGLE_BASE,
                s.looper_speed_stepped,
                c.looper_speed_stepped,
                k.looper_speed_stepped,
            ),
            looper_on: self.pick(TOGGLE_BASE + 1, s.looper_on, c.looper_on, k.looper_on),
            looper_reverse: self.pick(
                TOGGLE_BASE + 2,
                s.looper_reverse,
                c.looper_reverse,
                k.looper_reverse,
            ),
            looper_pre_fx: self.pick(
                TOGGLE_BASE + 3,
                s.looper_pre_fx,
                c.looper_pre_fx,
                k.looper_pre_fx,
            ),
            looper_only: self.pick(TOGGLE_BASE + 4, s.looper_only, c.looper_only, k.looper_only),
            looper_burst: self.pick(
                TOGGLE_BASE + 5,
                s.looper_burst,
                c.looper_burst,
                k.looper_burst,
            ),
            looper_quantize: self.pick(
                TOGGLE_BASE + 6,
                s.looper_quantize,
                c.looper_quantize,
                k.looper_quantize,
            ),
            reverse: self.pick(TOGGLE_BASE + 7, s.reverse, c.reverse, k.reverse),
            hold: self.pick(TOGGLE_BASE + 8, s.hold, c.hold, k.hold),
            fade_shape: self.pick(TOGGLE_BASE + 9, s.fade_shape, c.fade_shape, k.fade_shape),
            loop_order: self.pick(TOGGLE_BASE + 10, s.loop_order, c.loop_order, k.loop_order),
            hold_style: self.pick(TOGGLE_BASE + 11, s.hold_style, c.hold_style, k.hold_style),
            // The engine always receives the factory effect of the loaded user preset.
            preset: s.preset,
        }
    }
}

/// Non-blocking lock of the user presets; `None` means "busy, retry next buffer". A poisoned
/// lock is recovered (the data is plain values).
fn try_lock(presets: &Mutex<UserPresets>) -> Option<MutexGuard<'_, UserPresets>> {
    match presets.try_lock() {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Audio-thread user-preset state: which preset is loaded, the resolver, the clipboard and
/// a save waiting for the lock. Real-time safe: only `Mutex::try_lock`, retried next buffer.
#[derive(Clone, Copy, Debug)]
pub struct PresetSession {
    resolver: ControlResolver,
    clipboard: PresetClipboard,
    /// Preset-param value whose load has been applied; `None` forces a (re)load.
    applied: Option<PresetId>,
    /// Factory effect the engine runs (the effect of the loaded user preset, if any).
    active_effect: PresetId,
    save_pending: bool,
}

impl PresetSession {
    pub fn new(effect: PresetId) -> Self {
        Self {
            resolver: ControlResolver::default(),
            clipboard: PresetClipboard::default(),
            applied: None,
            active_effect: effect,
            save_pending: false,
        }
    }

    /// After (re)initialisation, e.g. a state recall: load the selected preset afresh.
    pub fn force_reload(&mut self) {
        self.applied = None;
        self.save_pending = false;
    }

    /// On a host reset: drop a waiting save but keep the loaded preset and the knob
    /// overrides (hosts reset on every processing restart).
    pub fn reset(&mut self) {
        self.save_pending = false;
    }

    pub fn active_effect(&self) -> PresetId {
        self.active_effect
    }

    pub fn overridden_mask(&self) -> u32 {
        self.resolver.overridden_mask()
    }

    pub fn copy_pending(&self) -> bool {
        self.clipboard.has_pending()
    }

    fn load_slot(&mut self, id: PresetId, presets: &UserPresets, knobs: &ControlState) {
        match presets.saved_controls(id) {
            Some(saved) => {
                self.resolver.load(&saved, knobs);
                self.active_effect = saved.preset;
            }
            // Empty slot: keep running the previous factory effect.
            None => self.resolver.clear(),
        }
    }

    fn resolve(&mut self, knobs: &ControlState) -> ControlState {
        let mut c = self.resolver.resolve(knobs);
        c.preset = self.active_effect;
        c
    }

    /// One buffer: apply a preset change, resolve the controls, then copy/save. The returned
    /// controls always carry a factory `preset`.
    pub fn step(
        &mut self,
        knobs: &ControlState,
        ops: PresetOps,
        presets: &Mutex<UserPresets>,
    ) -> ControlState {
        self.save_pending |= ops.save;
        let selected = knobs.preset;
        if self.applied != Some(selected) {
            if selected.is_user() {
                if let Some(p) = try_lock(presets) {
                    self.load_slot(selected, &p, knobs);
                    self.applied = Some(selected);
                }
            } else {
                self.resolver.clear();
                self.active_effect = selected;
                self.applied = Some(selected);
            }
        }

        let mut controls = self.resolve(knobs);
        if ops.copy {
            self.clipboard.copy(self.active_effect, &controls);
        }
        if self.save_pending {
            if let Some(mut p) = try_lock(presets) {
                if self.clipboard.save(selected, &mut p) {
                    // The slot now holds the copied preset (possibly another effect): load it.
                    self.load_slot(selected, &p, knobs);
                    controls = self.resolve(knobs);
                }
                self.save_pending = false;
            }
        }
        controls
    }
}
