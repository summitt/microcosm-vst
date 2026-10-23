# Patched baseview

Copy of RustAudio/baseview at rev `9a0b42c` (the rev nih_plug_egui pins), taken
from `~/Desktop/lemondrop-rs/vendor/baseview` (which carries changes 1-3). Licence: MIT / Apache-2.0 (see the LICENSE files).

Three changes in `src/macos/view.rs` fix a crash on macOS when the editor view gains
focus before it is attached to a window:

1. `become_first_responder` (the first-responder hook): return `YES` early when the view's
   `window` is `nil` instead of messaging a nil window.
2. `handle_notification` (the key-window notification handler): return early when the view's
   `window` is `nil`.
3. `handle_notification`: send the `Focused`/`Unfocused` event with
   `trigger_deferrable_event` instead of `trigger_event`, so a key-window notification that
   arrives while the window handler is already borrowed (e.g. a modal panel opened from a
   frame callback) is deferred rather than panicking.

A fourth change is build hygiene only: `Cargo.toml` gains `[lints.rust] unexpected_cfgs = "allow"`
(baseview's old `cfg(feature = "cargo-clippy")` checks warn 96 times; as a path dependency its
lints are not capped).

Wired in through `[patch."https://github.com/RustAudio/baseview.git"]` in the workspace
`Cargo.toml`.
