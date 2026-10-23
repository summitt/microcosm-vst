//! Pure gesture state machines that turn on-screen mouse presses into pedal
//! actions. No UI types; time comes in as `now_ms`.

use mc_dsp::{Actions, ControlState, HoldStyle, PresetId, PRESET_COUNT};

/// Hold threshold for footswitch and selector hold gestures.
pub const HOLD_MS: u64 = 800;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToggleTarget {
    Bypass,
    Hold,
    Reverse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetOpKind {
    Copy,
    Save,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiOutput {
    Actions(Actions),
    Toggle(ToggleTarget, bool),
    PresetOp(PresetOpKind),
}

fn action(a: Actions) -> Option<UiOutput> {
    let mut x = Actions::empty();
    x.insert(a);
    Some(UiOutput::Actions(x))
}

/// What a held footswitch will do once `HOLD_MS` elapses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HoldKind {
    None,
    Undo,
    Erase,
    /// Left in burst mode: Up releases the burst.
    Burst,
    /// Right in momentary hold style: Up releases hold.
    Momentary,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    since: u64,
    kind: HoldKind,
    fired: bool,
}

impl Held {
    fn due(&mut self, now_ms: u64, kind: HoldKind) -> bool {
        if !self.fired && self.kind == kind && now_ms.saturating_sub(self.since) >= HOLD_MS {
            self.fired = true;
            return true;
        }
        false
    }
}

#[derive(Debug, Default)]
pub struct Footswitches {
    left: Option<Held>,
    right: Option<Held>,
}

impl Footswitches {
    pub fn left(&mut self, g: Gesture, now_ms: u64, c: &ControlState) -> Option<UiOutput> {
        match g {
            Gesture::Down => {
                let (kind, out) = if !c.looper_on {
                    (HoldKind::None, action(Actions::TAP))
                } else if c.looper_burst {
                    (HoldKind::Burst, action(Actions::BURST_PRESS))
                } else {
                    (HoldKind::Undo, action(Actions::REC_PLAY_DUB))
                };
                self.left = Some(Held { since: now_ms, kind, fired: false });
                out
            }
            Gesture::Up => match self.left.take() {
                Some(Held { kind: HoldKind::Burst, .. }) => action(Actions::BURST_RELEASE),
                _ => None,
            },
        }
    }

    pub fn middle(&mut self, g: Gesture, _now_ms: u64, bypass: bool) -> Option<UiOutput> {
        (g == Gesture::Down).then(|| UiOutput::Toggle(ToggleTarget::Bypass, !bypass))
    }

    pub fn right(&mut self, g: Gesture, now_ms: u64, c: &ControlState) -> Option<UiOutput> {
        match g {
            Gesture::Down => {
                let (kind, out) = if c.looper_on {
                    (HoldKind::Erase, action(Actions::STOP))
                } else if c.hold_style == HoldStyle::Momentary {
                    (HoldKind::Momentary, Some(UiOutput::Toggle(ToggleTarget::Hold, true)))
                } else {
                    (HoldKind::None, Some(UiOutput::Toggle(ToggleTarget::Hold, !c.hold)))
                };
                self.right = Some(Held { since: now_ms, kind, fired: false });
                out
            }
            Gesture::Up => match self.right.take() {
                Some(Held { kind: HoldKind::Momentary, .. }) => {
                    Some(UiOutput::Toggle(ToggleTarget::Hold, false))
                }
                _ => None,
            },
        }
    }

    /// Fires hold actions while a switch is still held. If both switches
    /// become due on the same tick, the right one fires on the next call.
    pub fn tick(&mut self, now_ms: u64, _c: &ControlState) -> Option<UiOutput> {
        if let Some(h) = self.left.as_mut() {
            if h.due(now_ms, HoldKind::Undo) {
                return action(Actions::UNDO);
            }
        }
        if let Some(h) = self.right.as_mut() {
            if h.due(now_ms, HoldKind::Erase) {
                return action(Actions::ERASE);
            }
        }
        None
    }
}

#[derive(Debug, Default)]
pub struct Selector {
    down: Option<(u64, bool)>, // (since, hold already fired)
}

fn hold_op(current: PresetId, copy_pending: bool) -> UiOutput {
    if copy_pending && current.is_user() {
        UiOutput::PresetOp(PresetOpKind::Save)
    } else {
        UiOutput::PresetOp(PresetOpKind::Copy)
    }
}

impl Selector {
    pub fn press(
        &mut self,
        g: Gesture,
        now_ms: u64,
        current: PresetId,
        copy_pending: bool,
        reverse: bool,
    ) -> Option<UiOutput> {
        match g {
            Gesture::Down => {
                self.down = Some((now_ms, false));
                None
            }
            Gesture::Up => {
                let (since, fired) = self.down.take()?;
                if fired {
                    None
                } else if now_ms.saturating_sub(since) >= HOLD_MS {
                    // Released after the threshold without a tick: still a hold.
                    Some(hold_op(current, copy_pending))
                } else {
                    Some(UiOutput::Toggle(ToggleTarget::Reverse, !reverse))
                }
            }
        }
    }

    pub fn tick(&mut self, now_ms: u64, current: PresetId, copy_pending: bool) -> Option<UiOutput> {
        let (since, fired) = self.down.as_mut().map(|(s, f)| (*s, f))?;
        if !*fired && now_ms.saturating_sub(since) >= HOLD_MS {
            *fired = true;
            return Some(hold_op(current, copy_pending));
        }
        None
    }

    /// Clockwise = increasing program-change order, wrapping over all presets.
    pub fn rotate(&mut self, current: PresetId, detents: i32) -> PresetId {
        let n = PRESET_COUNT as i32;
        PresetId((current.0 as i32 + detents).rem_euclid(n) as u8)
    }
}

#[derive(Debug, Default)]
pub struct Shift {
    held: bool,
}

impl Shift {
    /// Tapping SELECT does nothing beyond the held flag (no tempo mode).
    pub fn button(&mut self, g: Gesture, _now_ms: u64) {
        self.held = g == Gesture::Down;
    }

    pub fn active(&self, keyboard_shift: bool) -> bool {
        self.held || keyboard_shift
    }
}
