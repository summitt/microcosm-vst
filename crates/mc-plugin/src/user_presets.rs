//! User presets (16 slots), copy/save semantics and the saved-vs-knob control resolver.
//!
//! Plain Rust: no nih-plug types. Everything here is fixed-size `Copy` data and never
//! allocates, so the audio thread can call it (the only allocation-capable entry points are
//! the JSON helpers, which run on the host's state thread).
//!
//! The audio callback drives everything through one [`PresetSession`] per plugin instance:
//! `session.step(&knobs, ops, &user_presets)` once per buffer.
//! - Selecting a USER slot loads it (`try_lock`; retried next buffer if busy): its 15 knob /
//!   shift fields go into the [`ControlResolver`] and its factory effect becomes the active
//!   effect. An empty USER slot keeps the previous effect; a factory preset clears the
//!   resolver and becomes the effect.
//! - The returned controls are the knobs with the resolver applied (ruling R13: knob/shift
//!   fields only) and `preset` set to the active factory effect (always < 44).
//! - `ops.copy` snapshots `{active effect, resolved controls}` into the clipboard; `ops.save`
//!   writes it into the selected USER slot (retried until the lock is free) and loads it.
//! - [`SessionState`] (applied preset, follow-knob mask, active effect) is published every
//!   buffer into a persisted, lock-free cell and restored by `initialize` (which nih-plug runs
//!   after every state recall and re-activation), so knob overrides on a loaded user preset
//!   survive instead of the slot being reloaded.

use mc_dsp::{ControlState, PresetId, FACTORY_COUNT, USER_SLOTS};
use crossbeam_utils::atomic::AtomicCell;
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

/// Reproduces "knob position does not necessarily reflect the actual settings when using
/// saved presets": each of the 15 knob / shift-layer fields holds its saved value until the
/// knob differs from the value captured at `load`, then follows the knob for good (until the
/// next `load`/`clear`).
///
/// Ruling R13: only those 15 fields and the effect are applied from a saved preset. Toggles
/// (looper on/reverse/pre-FX/only/burst/quantize, reverse, hold, looper_speed_stepped) and
/// global config (fade shape, loop order, hold style) always follow their params; saved data
/// may still carry them (format compatibility) but they are ignored.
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

    /// Bits of the knob fields that follow their knob (same bit order as `overridden_mask`).
    pub fn free_mask(&self) -> u32 {
        self.free & ((1 << KNOB_BITS) - 1)
    }

    /// Restores which knob fields follow their knob after a `load`.
    pub fn set_free_mask(&mut self, free: u32) {
        self.free = free & ((1 << KNOB_BITS) - 1);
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
            // The engine always receives the factory effect of the loaded user preset.
            preset: s.preset,
            // R13: toggles (incl. looper_speed_stepped) and global config follow the params.
            ..*k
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

/// The part of [`PresetSession`] saved with the plugin state. Exactly 8 bytes, 8-aligned, so
/// `AtomicCell<SessionState>` is a plain lock-free 64-bit atomic the audio thread can store to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[repr(C, align(8))]
pub struct SessionState {
    /// Preset-param value whose load was applied; `None` = nothing applied yet.
    pub applied: Option<PresetId>,
    /// Factory effect the engine runs.
    pub active_effect: PresetId,
    /// `ControlResolver::free_mask` of the loaded user preset.
    pub free: u32,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            applied: None,
            active_effect: PresetId::DEFAULT,
            free: 0,
        }
    }
}

/// Persisted cell the audio thread publishes [`SessionState`] into.
pub type SessionCell = AtomicCell<SessionState>;

/// `AtomicCell<SessionState>` never falls back to crossbeam's internal lock.
pub fn session_state_is_lock_free() -> bool {
    SessionCell::is_lock_free()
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

    /// The persistable part of the session.
    pub fn state(&self) -> SessionState {
        SessionState {
            applied: self.applied,
            active_effect: self.active_effect,
            free: self.resolver.free_mask(),
        }
    }

    /// After (re)initialisation (state recall or re-activation): continue from `state`. If
    /// the preset param (`knobs.preset`) is still the preset `state` applied, the loaded
    /// user preset is restored with its knob overrides and no reload happens; otherwise the
    /// selected preset loads afresh on the next `step`. Not real-time (takes the store).
    pub fn restore(&mut self, state: SessionState, knobs: &ControlState, presets: &UserPresets) {
        self.save_pending = false;
        if state.active_effect.0 < FACTORY_COUNT {
            self.active_effect = state.active_effect;
        }
        let selected = knobs.preset;
        if state.applied != Some(selected) {
            self.applied = None;
            return;
        }
        self.applied = Some(selected);
        if !selected.is_user() {
            self.resolver.clear();
            self.active_effect = selected;
            return;
        }
        match presets.saved_controls(selected) {
            Some(saved) => {
                // Fields not yet overridden still equal their knobs, so capturing the
                // recalled knobs reproduces the resolver exactly.
                self.resolver.load(&saved, knobs);
                self.resolver.set_free_mask(state.free);
                self.active_effect = saved.preset;
            }
            // Empty slot: keep the recalled previous effect.
            None => self.resolver.clear(),
        }
    }

    /// Forget the applied preset so the selected one loads afresh on the next `step`.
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
