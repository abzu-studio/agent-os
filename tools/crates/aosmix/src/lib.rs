//! aosmix's engine: a LADSPA plugin that PipeWire's filter-chain runs (see
//! `dotfiles/config/pipewire/aosmix.conf`), and the shared state the window
//! steers it through.

mod dsp;
mod ladspa;
pub mod mix;
