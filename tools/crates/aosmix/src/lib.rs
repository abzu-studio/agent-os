//! aosmix's engine: a LADSPA plugin that PipeWire's filter-chain runs (see
//! `dotfiles/config/pipewire/aosmix.conf`); the shared state its front ends
//! (the window, aospad) steer it through; and the sound-server side they
//! share (devices, and which app plays into which strip).

mod dsp;
mod ladspa;
pub mod mix;
pub mod pa;
