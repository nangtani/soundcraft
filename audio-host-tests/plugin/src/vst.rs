// The VST3 side. Its structure and string helpers come from the `gain` example of the vst3 crate
// (https://github.com/coupler-rs/vst3-rs; MIT OR Apache-2.0, Copyright (c) Micah Johnston),
// by way of FilmCraft's test plug-in. See ATTRIBUTION.md.

use std::ffi::{c_char, c_void, CString};
use std::sync::Mutex;
use std::{ptr, slice};

use vst3::{uid, Class, ComRef, ComWrapper, Steinberg::Vst::*, Steinberg::*};

use crate::core::{Core, DELAYS};

fn copy_cstring(src: &str, dst: &mut [c_char]) {
    let c_string = CString::new(src).unwrap_or_else(|_| CString::default());
    let bytes = c_string.as_bytes_with_nul();

    for (src, dst) in bytes.iter().zip(dst.iter_mut()) {
        *dst = *src as c_char;
    }

    if bytes.len() > dst.len() {
        if let Some(last) = dst.last_mut() {
            *last = 0;
        }
    }
}

fn copy_wstring(src: &str, dst: &mut [TChar]) {
    let mut len = 0;
    for (src, dst) in src.encode_utf16().zip(dst.iter_mut()) {
        *dst = src as TChar;
        len += 1;
    }

    if len < dst.len() {
        dst[len] = 0;
    } else if let Some(last) = dst.last_mut() {
        *last = 0;
    }
}

unsafe fn len_wstring(string: *const TChar) -> usize {
    let mut len = 0;

    while *string.offset(len) != 0 {
        len += 1;
    }

    len as usize
}


const CATEGORY: u32 = 0x4148_5450;

fn processor_id(variant: usize) -> TUID {
    uid(0x4148_5453, CATEGORY, variant as u32, 1)
}
fn controller_id(variant: usize) -> TUID {
    uid(0x4148_5453, CATEGORY, variant as u32, 2)
}

unsafe fn read_gain(stream: *mut IBStream) -> Option<f64> {
    let stream = ComRef::from_raw(stream)?;
    let mut bytes = [0u8; 8];
    let mut got = 0;
    let result = stream.read(bytes.as_mut_ptr() as *mut c_void, 8, &mut got);
    (result == kResultOk && got == 8).then(|| f64::from_le_bytes(bytes))
}
unsafe fn write_gain(stream: *mut IBStream, gain: f64) -> tresult {
    let Some(stream) = ComRef::from_raw(stream) else { return kInvalidArgument };
    let mut bytes = gain.to_le_bytes();
    let mut put = 0;
    stream.write(bytes.as_mut_ptr() as *mut c_void, 8, &mut put)
}

struct Processor {
    variant: usize,
    core: Mutex<Core>,
    setup: Mutex<(f64, usize)>,
}

impl Processor {
    fn core(&self) -> std::sync::MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Class for Processor {
    type Interfaces = (IComponent, IAudioProcessor, IProcessContextRequirements);
}

impl IPluginBaseTrait for Processor {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        self.core().log("destroy", "");
        kResultOk
    }
}

impl IComponentTrait for Processor {
    unsafe fn getControllerClassId(&self, class_id: *mut TUID) -> tresult {
        *class_id = controller_id(self.variant);
        kResultOk
    }
    unsafe fn setIoMode(&self, _: IoMode) -> tresult {
        kResultOk
    }
    unsafe fn getBusCount(&self, media: MediaType, _: BusDirection) -> i32 {
        i32::from(media as MediaTypes == MediaTypes_::kAudio)
    }
    unsafe fn getBusInfo(&self, media: MediaType, dir: BusDirection, index: i32, bus: *mut BusInfo) -> tresult {
        if media as MediaTypes != MediaTypes_::kAudio || index != 0 {
            return kInvalidArgument;
        }
        let bus = &mut *bus;
        bus.mediaType = media;
        bus.direction = dir;
        bus.channelCount = 2;
        copy_wstring("Main", &mut bus.name);
        bus.busType = BusTypes_::kMain as BusType;
        bus.flags = BusInfo_::BusFlags_::kDefaultActive as u32;
        kResultOk
    }
    unsafe fn getRoutingInfo(&self, _: *mut RoutingInfo, _: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }
    unsafe fn activateBus(&self, _: MediaType, _: BusDirection, _: i32, _: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setActive(&self, state: TBool) -> tresult {
        let (rate, max) = *self.setup.lock().unwrap_or_else(|e| e.into_inner());
        if state != 0 {
            self.core().activate(rate, max);
        } else {
            self.core().deactivate();
        }
        kResultOk
    }
    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        match read_gain(state) {
            Some(gain) => {
                self.core().set_gain(gain);
                kResultOk
            }
            None => kResultFalse,
        }
    }
    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        write_gain(state, self.core().gain)
    }
}

impl IAudioProcessorTrait for Processor {
    unsafe fn setBusArrangements(&self, inputs: *mut SpeakerArrangement, num_ins: i32, outputs: *mut SpeakerArrangement, num_outs: i32) -> tresult {
        if num_ins == 1 && num_outs == 1 && *inputs == SpeakerArr::kStereo && *outputs == SpeakerArr::kStereo {
            kResultTrue
        } else {
            kResultFalse
        }
    }
    unsafe fn getBusArrangement(&self, _: BusDirection, index: i32, arr: *mut SpeakerArrangement) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        *arr = SpeakerArr::kStereo;
        kResultOk
    }
    unsafe fn canProcessSampleSize(&self, size: i32) -> tresult {
        if size as SymbolicSampleSizes == SymbolicSampleSizes_::kSample32 {
            kResultOk
        } else {
            kResultFalse
        }
    }
    unsafe fn getLatencySamples(&self) -> u32 {
        self.core().latency()
    }
    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        *self.setup.lock().unwrap_or_else(|e| e.into_inner()) = ((*setup).sampleRate, (*setup).maxSamplesPerBlock as usize);
        kResultOk
    }
    unsafe fn setProcessing(&self, _: TBool) -> tresult {
        kResultOk
    }
    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let data = &*data;
        let mut changes: Vec<(i32, f64)> = Vec::new();
        if let Some(all) = ComRef::from_raw(data.inputParameterChanges) {
            for i in 0..all.getParameterCount() {
                let Some(queue) = ComRef::from_raw(all.getParameterData(i)) else { continue };
                if queue.getParameterId() != 0 {
                    continue;
                }
                for point in 0..queue.getPointCount() {
                    let (mut offset, mut value) = (0, 0.0);
                    if queue.getPoint(point, &mut offset, &mut value) == kResultTrue {
                        changes.push((offset, value));
                    }
                }
            }
        }
        let mut core = self.core();
        let frames = data.numSamples.max(0) as usize;
        // a call without audio only carries parameter values
        if frames == 0 || data.numInputs < 1 || data.numOutputs < 1 {
            for (_, value) in changes {
                core.set_gain(value);
            }
            return kResultOk;
        }
        let (input, output) = (&*data.inputs, &*data.outputs);
        if input.numChannels != 2 || output.numChannels != 2 {
            return kResultFalse;
        }
        let inputs = slice::from_raw_parts(input.__field0.channelBuffers32, 2);
        let outputs = slice::from_raw_parts(output.__field0.channelBuffers32, 2);
        let l = slice::from_raw_parts(inputs[0], frames).to_vec();
        let r = slice::from_raw_parts(inputs[1], frames).to_vec();
        core.called([&l, &r]);
        let mut next = 0;
        for n in 0..frames {
            while next < changes.len() && changes[next].0 as usize <= n {
                core.set_gain(changes[next].1);
                next += 1;
            }
            let out = core.run([l[n], r[n]]);
            *outputs[0].add(n) = out[0];
            *outputs[1].add(n) = out[1];
        }
        kResultOk
    }
    unsafe fn getTailSamples(&self) -> u32 {
        self.core().latency()
    }
}

impl IProcessContextRequirementsTrait for Processor {
    unsafe fn getProcessContextRequirements(&self) -> u32 {
        0
    }
}

struct Controller {
    gain: Mutex<f64>,
}

impl Controller {
    fn put(&self, value: f64) {
        *self.gain.lock().unwrap_or_else(|e| e.into_inner()) = value;
    }
    fn get(&self) -> f64 {
        *self.gain.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Class for Controller {
    type Interfaces = (IEditController,);
}

impl IPluginBaseTrait for Controller {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IEditControllerTrait for Controller {
    unsafe fn setComponentState(&self, state: *mut IBStream) -> tresult {
        match read_gain(state) {
            Some(gain) => {
                self.put(gain);
                kResultOk
            }
            None => kResultFalse,
        }
    }
    unsafe fn setState(&self, _: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, _: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getParameterCount(&self) -> i32 {
        1
    }
    unsafe fn getParameterInfo(&self, index: i32, info: *mut ParameterInfo) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        let info = &mut *info;
        info.id = 0;
        copy_wstring("Gain", &mut info.title);
        copy_wstring("Gain", &mut info.shortTitle);
        copy_wstring("", &mut info.units);
        info.stepCount = 0;
        info.defaultNormalizedValue = 1.0;
        info.unitId = 0;
        info.flags = ParameterInfo_::ParameterFlags_::kCanAutomate as i32;
        kResultOk
    }
    unsafe fn getParamStringByValue(&self, _: u32, value: f64, string: *mut String128) -> tresult {
        copy_wstring(&format!("{value:.4}"), &mut *string);
        kResultOk
    }
    unsafe fn getParamValueByString(&self, _: u32, string: *mut TChar, value: *mut f64) -> tresult {
        let text = slice::from_raw_parts(string as *const u16, len_wstring(string));
        match String::from_utf16_lossy(text).trim().parse() {
            Ok(v) => {
                *value = v;
                kResultOk
            }
            Err(_) => kInvalidArgument,
        }
    }
    unsafe fn normalizedParamToPlain(&self, _: u32, value: f64) -> f64 {
        value
    }
    unsafe fn plainParamToNormalized(&self, _: u32, value: f64) -> f64 {
        value
    }
    unsafe fn getParamNormalized(&self, _: u32) -> f64 {
        self.get()
    }
    unsafe fn setParamNormalized(&self, _: u32, value: f64) -> tresult {
        self.put(value);
        kResultOk
    }
    unsafe fn setComponentHandler(&self, _: *mut IComponentHandler) -> tresult {
        kResultOk
    }
    unsafe fn createView(&self, _: *const c_char) -> *mut IPlugView {
        ptr::null_mut()
    }
}

struct Factory;

impl Class for Factory {
    type Interfaces = (IPluginFactory,);
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        let info = &mut *info;
        copy_cstring("audio-host-tests", &mut info.vendor);
        copy_cstring("", &mut info.url);
        copy_cstring("", &mut info.email);
        info.flags = PFactoryInfo_::FactoryFlags_::kUnicode as int32;
        kResultOk
    }
    unsafe fn countClasses(&self) -> i32 {
        DELAYS.len() as i32 * 2
    }
    unsafe fn getClassInfo(&self, index: i32, info: *mut PClassInfo) -> tresult {
        let index = index as usize;
        if index >= DELAYS.len() * 2 {
            return kInvalidArgument;
        }
        let (variant, controller) = (index / 2, index % 2 == 1);
        let info = &mut *info;
        info.cid = if controller { controller_id(variant) } else { processor_id(variant) };
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstring(if controller { "Component Controller Class" } else { "Audio Module Class" }, &mut info.category);
        copy_cstring(&format!("AHT delay {}", DELAYS[variant]), &mut info.name);
        kResultOk
    }
    unsafe fn createInstance(&self, cid: FIDString, iid: FIDString, obj: *mut *mut c_void) -> tresult {
        let cid = *(cid as *const TUID);
        let instance = (0..DELAYS.len()).find_map(|variant| {
            if cid == processor_id(variant) {
                let core = Mutex::new(Core::new("vst3", variant));
                ComWrapper::new(Processor { variant, core, setup: Mutex::new((0.0, 0)) }).to_com_ptr::<FUnknown>()
            } else if cid == controller_id(variant) {
                ComWrapper::new(Controller { gain: Mutex::new(1.0) }).to_com_ptr::<FUnknown>()
            } else {
                None
            }
        });
        let Some(instance) = instance else { return kInvalidArgument };
        let ptr = instance.as_ptr();
        ((*(*ptr).vtbl).queryInterface)(ptr, iid as *mut TUID, obj)
    }
}

pub fn factory() -> *mut IPluginFactory {
    ComWrapper::new(Factory).to_com_ptr::<IPluginFactory>().unwrap().into_raw()
}
