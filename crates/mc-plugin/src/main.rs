//! Standalone build, for development screenshots only (the shipped format is VST3).

use mc_plugin::Microcosm;
use nih_plug::prelude::*;

fn main() {
    nih_export_standalone::<Microcosm>();
}
