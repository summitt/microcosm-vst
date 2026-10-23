use mc_plugin::editor::layout::{all_controls, hit, rect, Control, KnobId};
use mc_plugin::editor::theme::{WINDOW_H, WINDOW_W};

#[test]
fn all_controls_inside_window() {
    for c in all_controls() {
        let r = rect(c);
        assert!(r.min.x >= 0.0 && r.min.y >= 0.0, "{c:?} {r:?}");
        assert!(r.max.x <= WINDOW_W && r.max.y <= WINDOW_H, "{c:?} {r:?}");
    }
}

#[test]
fn no_overlaps() {
    let cs: Vec<_> = all_controls().into_iter().filter(|c| *c != Control::Strip).collect();
    for (i, a) in cs.iter().enumerate() {
        for b in &cs[i + 1..] {
            assert!(!rect(*a).intersects(rect(*b)), "{a:?} overlaps {b:?}");
        }
    }
}

#[test]
fn hit_returns_control_at_centre() {
    for c in all_controls() {
        assert_eq!(hit(rect(c).center()), Some(c), "{c:?}");
    }
}

#[test]
fn knob_order_matches_pedal() {
    let knobs: Vec<_> = all_controls()
        .into_iter()
        .filter_map(|c| if let Control::Knob(k) = c { Some(k) } else { None })
        .collect();
    assert_eq!(knobs.len(), 8);
    let tl = knobs.iter().min_by(|a, b| {
        let (a, b) = (rect(Control::Knob(**a)).min, rect(Control::Knob(**b)).min);
        (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap()
    });
    let br = knobs.iter().max_by(|a, b| {
        let (a, b) = (rect(Control::Knob(**a)).min, rect(Control::Knob(**b)).min);
        (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap()
    });
    assert_eq!(tl, Some(&KnobId::Activity));
    assert_eq!(br, Some(&KnobId::LoopLevel));
}
