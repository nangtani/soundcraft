//! The probe: one library that is both a CLAP and a VST3, holding several effects whose output is
//! known exactly: `out[n] = gain[n - delay] * in[n - delay]`, each channel on its own. Nothing depends on how
//! the host cuts the audio into blocks. What the host does is written to `AUDIO_HOST_TESTS_LOG`.
//! `AUDIO_HOST_TESTS_FAULT` breaks it on purpose, to show that a rule notices.

mod clap;
mod core;
mod vst;

use std::ffi::c_void;

#[no_mangle]
#[allow(non_upper_case_globals)]
pub static clap_entry: clap_sys::entry::clap_plugin_entry = clap::ENTRY;

#[no_mangle]
extern "system" fn InitDll() -> bool {
    true
}
#[no_mangle]
extern "system" fn ExitDll() -> bool {
    true
}
#[no_mangle]
extern "system" fn ModuleEntry(_: *mut c_void) -> bool {
    true
}
#[no_mangle]
extern "system" fn ModuleExit() -> bool {
    true
}
#[no_mangle]
extern "system" fn GetPluginFactory() -> *mut vst3::Steinberg::IPluginFactory {
    vst::factory()
}
