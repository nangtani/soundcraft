use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

/// The effects, by the delay each has in samples. A delay is fixed, so no host has to restart it.
pub const DELAYS: [usize; 6] = [0, 64, 4096, 48_000, 456_000, 1_440_000];

static NEXT: AtomicU64 = AtomicU64::new(1);

fn fault(name: &str) -> bool {
    std::env::var("AUDIO_HOST_TESTS_FAULT").is_ok_and(|f| f == name)
}

pub struct Core {
    id: u64,
    format: &'static str,
    pub delay: usize,
    pub gain: f64,
    ring: [Vec<f32>; 2],
    pos: usize,
    max_block: usize,
    active: bool,
    heard: bool,
    ended: bool,
}

impl Core {
    pub fn new(format: &'static str, variant: usize) -> Core {
        let core = Core {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            format,
            delay: DELAYS[variant],
            gain: 1.0,
            ring: [Vec::new(), Vec::new()],
            pos: 0,
            max_block: 0,
            active: false,
            heard: false,
            ended: false,
        };
        core.log("create", "");
        core
    }

    pub fn log(&self, what: &str, more: &str) {
        let Ok(path) = std::env::var("AUDIO_HOST_TESTS_LOG") else { return };
        let line = format!("{}.{} {} delay={} {what} {more}\n", std::process::id(), self.id, self.format, self.delay);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = f.write_all(line.as_bytes());
        }
    }

    pub fn activate(&mut self, rate: f64, max_block: usize) {
        let rate = if fault("wrong-rate") { rate + 1.0 } else { rate };
        self.max_block = max_block;
        self.active = true;
        self.reset();
        self.log("activate", &format!("rate={rate} max={max_block}"));
    }

    pub fn deactivate(&mut self) {
        self.active = false;
        self.log("deactivate", "");
    }

    pub fn reset(&mut self) {
        let len = self.delay + usize::from(fault("late"));
        for ring in &mut self.ring {
            *ring = vec![0.0; len];
        }
        self.pos = 0;
        self.heard = false;
        self.ended = false;
        self.log("reset", "");
    }

    pub fn latency(&self) -> u32 {
        if fault("unreported") {
            return 0;
        }
        self.delay as u32
    }

    pub fn set_gain(&mut self, value: f64) {
        self.log("set", &format!("gain={value}"));
        if !fault("deaf") {
            self.gain = value;
        }
    }

    /// Logs one call and what it got: the first and last samples that are not silence.
    pub fn called(&self, input: [&[f32]; 2]) {
        let loud = |i: usize| input[0][i] != 0.0 || input[1][i] != 0.0;
        let frames = input[0].len();
        let first = (0..frames).find(|&i| loud(i)).map_or(-1, |i| i as i64);
        let last = (0..frames).rev().find(|&i| loud(i)).map_or(-1, |i| i as i64);
        let finite = input.iter().all(|c| c.iter().all(|x| x.is_finite()));
        let ok = self.active && frames <= self.max_block && finite;
        self.log("process", &format!("frames={frames} first={first} last={last} ok={}", u8::from(ok)));
    }

    pub fn run(&mut self, input: [f32; 2]) -> [f32; 2] {
        let silent = input == [0.0, 0.0];
        self.heard |= !silent;
        self.ended |= self.heard && silent;
        // the gain goes with the sound it arrived with, through the delay: a host that lines a
        // setting up with the sound it gives the plug-in gets the change in the right place
        let mut out = input.map(|x| x * self.gain as f32);
        if !self.ring[0].is_empty() {
            for c in 0..2 {
                out[c] = std::mem::replace(&mut self.ring[c][self.pos], out[c]);
            }
            self.pos = (self.pos + 1) % self.ring[0].len();
        }
        let mut gain = if fault("lossy") { 0.999 } else { 1.0 };
        // as a host that stops feeding the plug-in at the clip's end would leave it
        if fault("cut-tail") && self.ended {
            gain = 0.0;
        }
        if fault("swap") {
            out.swap(0, 1);
        }
        [out[0] * gain, out[1] * gain]
    }
}
