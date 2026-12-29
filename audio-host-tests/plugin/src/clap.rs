use std::ffi::{c_char, c_void, CStr};

use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::{clap_event_param_value, clap_input_events, CLAP_EVENT_PARAM_VALUE};
use clap_sys::ext::audio_ports::{clap_audio_port_info, clap_plugin_audio_ports, CLAP_AUDIO_PORT_IS_MAIN, CLAP_EXT_AUDIO_PORTS, CLAP_PORT_STEREO};
use clap_sys::ext::latency::{clap_plugin_latency, CLAP_EXT_LATENCY};
use clap_sys::ext::params::{clap_param_info, clap_plugin_params, CLAP_EXT_PARAMS, CLAP_PARAM_IS_AUTOMATABLE};
use clap_sys::ext::state::{clap_plugin_state, CLAP_EXT_STATE};
use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
use clap_sys::host::clap_host;
use clap_sys::plugin::{clap_plugin, clap_plugin_descriptor};
use clap_sys::process::{clap_process, clap_process_status, CLAP_PROCESS_CONTINUE, CLAP_PROCESS_ERROR};
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::CLAP_VERSION;

use crate::core::{Core, DELAYS};

struct Desc(clap_plugin_descriptor);
// SAFETY: only static strings.
unsafe impl Sync for Desc {}
struct Features([*const c_char; 3]);
// SAFETY: only static strings.
unsafe impl Sync for Features {}
static FEATURES: Features = Features([c"audio-effect".as_ptr(), c"stereo".as_ptr(), std::ptr::null()]);

macro_rules! desc {
    ($id:literal, $name:literal) => {
        Desc(clap_plugin_descriptor {
            clap_version: CLAP_VERSION,
            id: $id.as_ptr(),
            name: $name.as_ptr(),
            vendor: c"audio-host-tests".as_ptr(),
            url: c"".as_ptr(),
            manual_url: c"".as_ptr(),
            support_url: c"".as_ptr(),
            version: c"0.1.0".as_ptr(),
            description: c"Audio host test probe".as_ptr(),
            features: &FEATURES.0 as *const [*const c_char; 3] as *const *const c_char,
        })
    };
}

static DESCRIPTORS: [Desc; DELAYS.len()] = [
    desc!(c"aht.d0", c"AHT delay 0"),
    desc!(c"aht.d64", c"AHT delay 64"),
    desc!(c"aht.d4096", c"AHT delay 4096"),
    desc!(c"aht.d48000", c"AHT delay 48000"),
    desc!(c"aht.d456000", c"AHT delay 456000"),
    desc!(c"aht.d1440000", c"AHT delay 1440000"),
];

struct Probe {
    plugin: clap_plugin,
    core: Core,
}

unsafe fn core<'a>(p: *const clap_plugin) -> &'a mut Core {
    &mut (*((*p).plugin_data as *mut Probe)).core
}

unsafe extern "C" fn init(_: *const clap_plugin) -> bool {
    true
}
unsafe extern "C" fn destroy(p: *const clap_plugin) {
    core(p).log("destroy", "");
    drop(Box::from_raw((*p).plugin_data as *mut Probe));
}
unsafe extern "C" fn activate(p: *const clap_plugin, rate: f64, _min: u32, max: u32) -> bool {
    core(p).activate(rate, max as usize);
    true
}
unsafe extern "C" fn deactivate(p: *const clap_plugin) {
    core(p).deactivate();
}
unsafe extern "C" fn start(_: *const clap_plugin) -> bool {
    true
}
unsafe extern "C" fn stop(_: *const clap_plugin) {}
unsafe extern "C" fn reset(p: *const clap_plugin) {
    core(p).reset();
}
unsafe extern "C" fn on_main_thread(_: *const clap_plugin) {}

/// The gain events, as (sample offset, value).
unsafe fn events(list: *const clap_input_events) -> Vec<(u32, f64)> {
    let mut out = Vec::new();
    let Some(list_ref) = list.as_ref() else { return out };
    for i in 0..(list_ref.size.unwrap())(list) {
        let h = (list_ref.get.unwrap())(list, i);
        if (*h).type_ == CLAP_EVENT_PARAM_VALUE {
            let e = &*(h as *const clap_event_param_value);
            if e.param_id == 0 {
                out.push(((*h).time, e.value));
            }
        }
    }
    out
}

unsafe extern "C" fn process(p: *const clap_plugin, data: *const clap_process) -> clap_process_status {
    let core = core(p);
    let data = &*data;
    if data.audio_inputs_count < 1 || data.audio_outputs_count < 1 {
        return CLAP_PROCESS_ERROR;
    }
    let (i, o) = (&*data.audio_inputs, &*data.audio_outputs);
    if i.channel_count != 2 || o.channel_count != 2 || i.data32.is_null() || o.data32.is_null() {
        return CLAP_PROCESS_ERROR;
    }
    let frames = data.frames_count as usize;
    let l = std::slice::from_raw_parts(*i.data32, frames).to_vec();
    let r = std::slice::from_raw_parts(*i.data32.add(1), frames).to_vec();
    core.called([&l, &r]);
    let changes = events(data.in_events);
    let mut next = 0;
    for n in 0..frames {
        while next < changes.len() && changes[next].0 as usize <= n {
            core.set_gain(changes[next].1);
            next += 1;
        }
        let out = core.run([l[n], r[n]]);
        *(*o.data32).add(n) = out[0];
        *(*o.data32.add(1)).add(n) = out[1];
    }
    CLAP_PROCESS_CONTINUE
}

unsafe extern "C" fn ports_count(_: *const clap_plugin, _input: bool) -> u32 {
    1
}
unsafe extern "C" fn ports_get(_: *const clap_plugin, index: u32, _input: bool, info: *mut clap_audio_port_info) -> bool {
    if index != 0 {
        return false;
    }
    let info = &mut *info;
    info.id = 0;
    info.flags = CLAP_AUDIO_PORT_IS_MAIN;
    info.channel_count = 2;
    info.port_type = CLAP_PORT_STEREO.as_ptr();
    info.in_place_pair = u32::MAX;
    true
}
static PORTS: clap_plugin_audio_ports = clap_plugin_audio_ports { count: Some(ports_count), get: Some(ports_get) };

unsafe extern "C" fn params_count(_: *const clap_plugin) -> u32 {
    1
}
unsafe extern "C" fn params_info(_: *const clap_plugin, index: u32, info: *mut clap_param_info) -> bool {
    if index != 0 {
        return false;
    }
    let info = &mut *info;
    info.id = 0;
    info.flags = CLAP_PARAM_IS_AUTOMATABLE;
    for (d, s) in info.name.iter_mut().zip(b"Gain\0") {
        *d = *s as c_char;
    }
    info.min_value = 0.0;
    info.max_value = 1.0;
    info.default_value = 1.0;
    true
}
unsafe extern "C" fn params_value(p: *const clap_plugin, id: u32, out: *mut f64) -> bool {
    if id != 0 {
        return false;
    }
    *out = core(p).gain;
    true
}
unsafe extern "C" fn params_flush(p: *const clap_plugin, input: *const clap_input_events, _: *const clap_sys::events::clap_output_events) {
    for (_, value) in events(input) {
        core(p).set_gain(value);
    }
}
static PARAMS: clap_plugin_params = clap_plugin_params {
    count: Some(params_count),
    get_info: Some(params_info),
    get_value: Some(params_value),
    value_to_text: None,
    text_to_value: None,
    flush: Some(params_flush),
};

unsafe extern "C" fn latency(p: *const clap_plugin) -> u32 {
    core(p).latency()
}
static LATENCY: clap_plugin_latency = clap_plugin_latency { get: Some(latency) };

unsafe extern "C" fn save(p: *const clap_plugin, stream: *const clap_ostream) -> bool {
    let bytes = core(p).gain.to_le_bytes();
    let write = (*stream).write.unwrap();
    let mut at = 0;
    while at < bytes.len() {
        let n = write(stream, bytes[at..].as_ptr() as *const c_void, (bytes.len() - at) as u64);
        if n <= 0 {
            return false;
        }
        at += n as usize;
    }
    true
}
unsafe extern "C" fn load(p: *const clap_plugin, stream: *const clap_istream) -> bool {
    let mut bytes = [0u8; 8];
    let read = (*stream).read.unwrap();
    let mut at = 0;
    while at < bytes.len() {
        let n = read(stream, bytes[at..].as_mut_ptr() as *mut c_void, (bytes.len() - at) as u64);
        if n <= 0 {
            return false;
        }
        at += n as usize;
    }
    core(p).set_gain(f64::from_le_bytes(bytes));
    true
}
static STATE: clap_plugin_state = clap_plugin_state { save: Some(save), load: Some(load) };

unsafe extern "C" fn extension(_: *const clap_plugin, id: *const c_char) -> *const c_void {
    let id = CStr::from_ptr(id);
    if id == CLAP_EXT_AUDIO_PORTS {
        &PORTS as *const _ as *const c_void
    } else if id == CLAP_EXT_PARAMS {
        &PARAMS as *const _ as *const c_void
    } else if id == CLAP_EXT_LATENCY {
        &LATENCY as *const _ as *const c_void
    } else if id == CLAP_EXT_STATE {
        &STATE as *const _ as *const c_void
    } else {
        std::ptr::null()
    }
}

unsafe extern "C" fn count(_: *const clap_plugin_factory) -> u32 {
    DELAYS.len() as u32
}
unsafe extern "C" fn descriptor(_: *const clap_plugin_factory, index: u32) -> *const clap_plugin_descriptor {
    DESCRIPTORS.get(index as usize).map_or(std::ptr::null(), |d| &d.0)
}
unsafe extern "C" fn create(_: *const clap_plugin_factory, _: *const clap_host, id: *const c_char) -> *const clap_plugin {
    let id = CStr::from_ptr(id);
    let Some(variant) = DESCRIPTORS.iter().position(|d| CStr::from_ptr(d.0.id) == id) else { return std::ptr::null() };
    let probe = Box::into_raw(Box::new(Probe {
        plugin: clap_plugin {
            desc: &DESCRIPTORS[variant].0,
            plugin_data: std::ptr::null_mut(),
            init: Some(init),
            destroy: Some(destroy),
            activate: Some(activate),
            deactivate: Some(deactivate),
            start_processing: Some(start),
            stop_processing: Some(stop),
            reset: Some(reset),
            process: Some(process),
            get_extension: Some(extension),
            on_main_thread: Some(on_main_thread),
        },
        core: Core::new("clap", variant),
    }));
    (*probe).plugin.plugin_data = probe as *mut c_void;
    &(*probe).plugin
}
static FACTORY: clap_plugin_factory = clap_plugin_factory { get_plugin_count: Some(count), get_plugin_descriptor: Some(descriptor), create_plugin: Some(create) };

unsafe extern "C" fn entry_init(_: *const c_char) -> bool {
    true
}
unsafe extern "C" fn entry_deinit() {}
unsafe extern "C" fn get_factory(id: *const c_char) -> *const c_void {
    if CStr::from_ptr(id) == CLAP_PLUGIN_FACTORY_ID {
        &FACTORY as *const _ as *const c_void
    } else {
        std::ptr::null()
    }
}
pub const ENTRY: clap_plugin_entry = clap_plugin_entry { clap_version: CLAP_VERSION, init: Some(entry_init), deinit: Some(entry_deinit), get_factory: Some(get_factory) };
