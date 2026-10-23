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
        (g == Gesture::Down).then_some(UiOutput::Toggle(ToggleTarget::Bypass, !bypass))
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

/// Pointer travel during a selector press beyond which the press counts as turning the
/// knob: it then neither fires the hold (copy/save) nor toggles FWD/REV on release.
pub const SELECTOR_MOVE_PX: f32 = 3.0;

/// Euclidean distance in px between the press origin and the pointer now.
pub fn press_travel(origin: (f32, f32), now: (f32, f32)) -> f32 {
    (now.0 - origin.0).hypot(now.1 - origin.1)
}

#[derive(Clone, Copy, Debug)]
struct SelectorPress {
    since: u64,
    /// The hold already fired.
    fired: bool,
    /// Total pointer travel in px since the press.
    travel: f32,
    /// Moved or scrolled: this press is a rotation, not a click or hold.
    rotated: bool,
}

#[derive(Debug, Default)]
pub struct Selector {
    down: Option<SelectorPress>,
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
                self.down = Some(SelectorPress {
                    since: now_ms,
                    fired: false,
                    travel: 0.0,
                    rotated: false,
                });
                None
            }
            Gesture::Up => {
                let p = self.down.take()?;
                if p.fired || p.rotated {
                    None
                } else if now_ms.saturating_sub(p.since) >= HOLD_MS {
                    // Released after the threshold without a tick: still a hold.
                    Some(hold_op(current, copy_pending))
                } else {
                    Some(UiOutput::Toggle(ToggleTarget::Reverse, !reverse))
                }
            }
        }
    }

    /// Pointer movement during a press: `drag_px` is this frame's travel (any direction),
    /// `scrolled` any non-zero wheel input. Once the total travel exceeds
    /// [`SELECTOR_MOVE_PX`] or any scroll arrives, the press is a rotation: the pending hold
    /// is cancelled and the release is not a click. Ignored when no press is in progress.
    pub fn motion(&mut self, drag_px: f32, scrolled: bool) {
        if let Some(p) = self.down.as_mut() {
            p.travel += drag_px.abs();
            if scrolled || p.travel > SELECTOR_MOVE_PX {
                p.rotated = true;
            }
        }
    }

    /// The current press has turned into a rotation.
    pub fn rotating(&self) -> bool {
        self.down.is_some_and(|p| p.rotated)
    }

    pub fn tick(&mut self, now_ms: u64, current: PresetId, copy_pending: bool) -> Option<UiOutput> {
        let p = self.down.as_mut()?;
        if !p.fired && !p.rotated && now_ms.saturating_sub(p.since) >= HOLD_MS {
            p.fired = true;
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
    latched: bool,
}

impl Shift {
    /// Each press of the on-screen SELECT/SHIFT button toggles the Shift layer
    /// (user's choice; there is no tempo mode to select).
    pub fn button(&mut self, g: Gesture, _now_ms: u64) {
        if g == Gesture::Down {
            self.latched = !self.latched;
        }
    }

    /// Whether the on-screen button has the Shift layer latched on.
    pub fn latched(&self) -> bool {
        self.latched
    }

    /// The keyboard Shift key works while held, on top of the latch.
    pub fn active(&self, keyboard_shift: bool) -> bool {
        self.latched || keyboard_shift
    }
}
