//! CAVA-inspired output-monitor visualizer.
//!
//! The band math is an original log-spaced magnitude average. It does not copy
//! CAVA. Capture uses `pactl` + `parec` and accepts only `*.monitor` sources.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

pub(crate) const MIN_BARS: u32 = 24;
pub(crate) const MAX_BARS: u32 = 48;
pub(crate) const DEFAULT_BARS: u32 = 32;
pub(crate) const MIN_HEIGHT: f32 = 28.0;
pub(crate) const MAX_HEIGHT: f32 = 120.0;
pub(crate) const DEFAULT_HEIGHT: f32 = 52.0;
const SAMPLE_RATE: f32 = 44_100.0;
const FRAME: usize = 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum VisualizerStyle {
    #[default]
    Bars,
    Wave,
    Filled,
}

impl VisualizerStyle {
    pub(crate) const ALL: [Self; 3] = [Self::Bars, Self::Wave, Self::Filled];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Bars => "Bars",
            Self::Wave => "Wave",
            Self::Filled => "Filled",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum VisualizerColorMode {
    #[default]
    Accent,
    Custom,
    /// Left-to-right gradient. Also accepts the legacy wire name `gradient`.
    #[serde(alias = "gradient")]
    GradientHorizontal,
    /// Top-to-bottom gradient.
    GradientVertical,
}

impl VisualizerColorMode {
    pub(crate) const ALL: [Self; 4] = [
        Self::Accent,
        Self::Custom,
        Self::GradientHorizontal,
        Self::GradientVertical,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Accent => "Theme accent",
            Self::Custom => "Custom",
            Self::GradientHorizontal => "Horizontal gradient",
            Self::GradientVertical => "Vertical gradient",
        }
    }

    pub(crate) const fn description(self) -> &'static str {
        match self {
            Self::Accent => "Uses the active theme accent color.",
            Self::Custom => "One fixed color for the whole visualizer.",
            Self::GradientHorizontal => {
                "Blends the Start color on the left into the End color on the right."
            }
            Self::GradientVertical => {
                "Blends the Start color at the top into the End color at the bottom."
            }
        }
    }

    pub(crate) const fn is_gradient(self) -> bool {
        matches!(self, Self::GradientHorizontal | Self::GradientVertical)
    }

    pub(crate) const fn gradient_start_label(self) -> &'static str {
        match self {
            Self::GradientHorizontal => "Start (left):",
            Self::GradientVertical => "Start (top):",
            _ => "Color:",
        }
    }

    pub(crate) const fn gradient_end_label(self) -> &'static str {
        match self {
            Self::GradientHorizontal => "End (right):",
            Self::GradientVertical => "End (bottom):",
            Self::Custom => "End:",
            Self::Accent => "End:",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct VisualizerSettings {
    pub(crate) enabled: bool,
    pub(crate) bars: u32,
    pub(crate) height: f32,
    pub(crate) sensitivity: f32,
    pub(crate) smoothing: f32,
    pub(crate) color_mode: VisualizerColorMode,
    pub(crate) custom_color: [u8; 3],
    pub(crate) gradient_end: [u8; 3],
    pub(crate) mirror: bool,
    pub(crate) background: f32,
    pub(crate) style: VisualizerStyle,
}

impl Default for VisualizerSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            bars: DEFAULT_BARS,
            height: DEFAULT_HEIGHT,
            sensitivity: 1.0,
            smoothing: 0.72,
            color_mode: VisualizerColorMode::Accent,
            custom_color: [232, 160, 176],
            gradient_end: [120, 170, 220],
            mirror: false,
            background: 0.55,
            style: VisualizerStyle::Bars,
        }
    }
}

impl VisualizerSettings {
    pub(crate) fn sanitized(mut self) -> Self {
        let defaults = Self::default();
        if !self.sensitivity.is_finite() {
            self.sensitivity = defaults.sensitivity;
        }
        if !self.smoothing.is_finite() {
            self.smoothing = defaults.smoothing;
        }
        if !self.height.is_finite() {
            self.height = defaults.height;
        }
        if !self.background.is_finite() {
            self.background = defaults.background;
        }
        self.bars = self.bars.clamp(MIN_BARS, MAX_BARS);
        self.height = self.height.clamp(MIN_HEIGHT, MAX_HEIGHT);
        self.sensitivity = self.sensitivity.clamp(0.2, 4.0);
        self.smoothing = self.smoothing.clamp(0.0, 0.95);
        self.background = self.background.clamp(0.0, 1.0);
        self
    }

    pub(crate) fn strip_height(&self) -> f32 {
        if self.enabled {
            self.sanitized().height
        } else {
            0.0
        }
    }
}

pub(crate) fn default_visualizer() -> VisualizerSettings {
    VisualizerSettings::default()
}

/// Log-spaced edges from 40 Hz to just under Nyquist. Length is `bars + 1`.
pub(crate) fn log_band_edges(bars: usize, sample_rate: f32) -> Vec<f32> {
    let bars = bars.max(1);
    let low = 40.0_f32;
    let high = (sample_rate * 0.45).max(low + 1.0);
    let step = (high / low).ln() / bars as f32;
    (0..=bars)
        .map(|index| low * (step * index as f32).exp())
        .collect()
}

fn direct_magnitudes(samples: &[f32]) -> Vec<f32> {
    let n = samples.len();
    (0..=n / 2)
        .map(|bin| {
            let angle = -std::f32::consts::TAU * bin as f32 / n as f32;
            let (mut re, mut im) = (0.0_f32, 0.0_f32);
            for (index, sample) in samples.iter().enumerate() {
                let phase = angle * index as f32;
                re += sample * phase.cos();
                im += sample * phase.sin();
            }
            (re * re + im * im).sqrt() / n as f32
        })
        .collect()
}

fn fft_magnitudes(samples: &[f32]) -> Vec<f32> {
    let n = samples.len();
    if !n.is_power_of_two() {
        return direct_magnitudes(samples);
    }
    let mut re = samples.to_vec();
    let mut im = vec![0.0_f32; n];
    let mut reversed = 0usize;
    for index in 1..n {
        let mut bit = n >> 1;
        while reversed & bit != 0 {
            reversed ^= bit;
            bit >>= 1;
        }
        reversed ^= bit;
        if index < reversed {
            re.swap(index, reversed);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -std::f32::consts::TAU / len as f32;
        let (step_sin, step_cos) = angle.sin_cos();
        for start in (0..n).step_by(len) {
            let (mut wr, mut wi) = (1.0_f32, 0.0_f32);
            for offset in 0..len / 2 {
                let even = start + offset;
                let odd = even + len / 2;
                let tr = re[odd] * wr - im[odd] * wi;
                let ti = re[odd] * wi + im[odd] * wr;
                re[odd] = re[even] - tr;
                im[odd] = im[even] - ti;
                re[even] += tr;
                im[even] += ti;
                (wr, wi) = (wr * step_cos - wi * step_sin, wr * step_sin + wi * step_cos);
            }
        }
        len *= 2;
    }
    (0..=n / 2)
        .map(|bin| (re[bin] * re[bin] + im[bin] * im[bin]).sqrt() / n as f32)
        .collect()
}

/// Average windowed magnitudes into log bands. Empty or tiny input is silence.
pub(crate) fn spectrum_bands(samples: &[f32], bars: usize, sample_rate: f32) -> Vec<f32> {
    let bars = bars.clamp(1, MAX_BARS as usize);
    if samples.len() < 32 || sample_rate <= 0.0 {
        return vec![0.0; bars];
    }
    let n = samples.len().min(FRAME);
    let start = samples.len() - n;
    let windowed: Vec<f32> = samples[start..]
        .iter()
        .enumerate()
        .map(|(index, sample)| {
            let hann = 0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / n as f32).cos();
            sample * hann
        })
        .collect();
    let edges = log_band_edges(bars, sample_rate);
    let mut bands = vec![0.0_f32; bars];
    let magnitudes = fft_magnitudes(&windowed);
    for band in 0..bars {
        let lo = edges[band];
        let hi = edges[band + 1];
        let first = ((lo / sample_rate) * n as f32).floor() as usize;
        let last = ((hi / sample_rate) * n as f32).ceil() as usize;
        let first = first.clamp(1, n / 2);
        let last = last.clamp(first, n / 2);
        let mut sum = 0.0_f32;
        let mut count = 0_u32;
        for bin in first..=last {
            sum += magnitudes[bin];
            count += 1;
        }
        bands[band] = if count == 0 { 0.0 } else { sum / count as f32 };
    }
    bands
}

/// Fast attack, slow decay. A louder frame replaces the previous value.
pub(crate) fn smooth_bands(previous: &[f32], input: &[f32], smoothing: f32) -> Vec<f32> {
    let decay = if smoothing.is_finite() {
        smoothing.clamp(0.0, 0.95)
    } else {
        0.72
    };
    let len = input.len().max(previous.len());
    (0..len)
        .map(|index| {
            let prev = previous.get(index).copied().unwrap_or(0.0);
            let next = input.get(index).copied().unwrap_or(0.0);
            if next >= prev {
                next
            } else {
                decay * prev + (1.0 - decay) * next
            }
        })
        .collect()
}

pub(crate) fn scaled_level(band: f32, sensitivity: f32) -> f32 {
    let gain = if sensitivity.is_finite() {
        sensitivity.clamp(0.2, 4.0)
    } else {
        1.0
    };
    (band * gain * 8.0).clamp(0.0, 1.0)
}

/// Pick a Pulse/PipeWire output monitor. Microphone sources are rejected.
pub(crate) fn select_monitor(default_sink: &str, source_lines: &str) -> Result<String, String> {
    let sink = default_sink.trim();
    if sink.is_empty() {
        return Err("No default output sink.".to_owned());
    }
    let wanted = format!("{sink}.monitor");
    let mut monitors = Vec::new();
    for line in source_lines.lines() {
        let mut parts = line.split('\t');
        let _id = parts.next();
        let Some(name) = parts.next() else {
            continue;
        };
        let name = name.trim();
        if name.ends_with(".monitor") {
            monitors.push(name.to_owned());
        }
    }
    if let Some(exact) = monitors.iter().find(|name| *name == &wanted) {
        return Ok(exact.clone());
    }
    if let Some(partial) = monitors.iter().find(|name| name.contains(sink)) {
        return Ok(partial.clone());
    }
    if monitors.len() == 1 {
        return Ok(monitors[0].clone());
    }
    Err("No output monitor found. Microphone sources are not used.".to_owned())
}

pub(crate) fn parec_args(device: &str) -> Result<Vec<String>, String> {
    if !device.ends_with(".monitor") {
        return Err("Refusing a non-monitor source.".to_owned());
    }
    Ok(vec![
        "--device".to_owned(),
        device.to_owned(),
        "--format".to_owned(),
        "s16le".to_owned(),
        "--rate".to_owned(),
        "44100".to_owned(),
        "--channels".to_owned(),
        "1".to_owned(),
        "--latency-msec".to_owned(),
        "40".to_owned(),
    ])
}

fn command_output(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| format!("{program} not found. Install PulseAudio or PipeWire tools."))?;
    if !output.status.success() {
        return Err(format!("{program} failed."));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(crate) fn probe_monitor() -> Result<String, String> {
    let sink = command_output("pactl", &["get-default-sink"])?;
    let sources = command_output("pactl", &["list", "short", "sources"])?;
    select_monitor(&sink, &sources)
}

pub(crate) struct AudioSession {
    running: bool,
    device: Option<String>,
    error: Option<String>,
    stop: Option<Arc<AtomicBool>>,
    child: Option<Child>,
    join: Option<JoinHandle<()>>,
    bands: Arc<Mutex<Vec<f32>>>,
    next_try: Option<Instant>,
    capture_bars: usize,
    probe: Option<JoinHandle<Result<String, String>>>,
    /// Periodic default-sink check while capture is running. If the user
    /// switches from e.g. speakers to Bluetooth after startup, parec must be
    /// restarted on the new default monitor.
    device_check: Option<JoinHandle<Result<String, String>>>,
    last_device_check: Option<Instant>,
}

impl Default for AudioSession {
    fn default() -> Self {
        Self::idle()
    }
}

impl AudioSession {
    pub(crate) fn idle() -> Self {
        Self {
            running: false,
            device: None,
            error: None,
            stop: None,
            child: None,
            join: None,
            bands: Arc::new(Mutex::new(Vec::new())),
            next_try: None,
            capture_bars: 0,
            probe: None,
            device_check: None,
            last_device_check: None,
        }
    }

    pub(crate) fn is_running(&self) -> bool {
        self.running
    }

    pub(crate) fn device(&self) -> Option<&str> {
        self.device.as_deref()
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn raw_bands(&self) -> Vec<f32> {
        self.bands
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    pub(crate) fn stop(&mut self) {
        if let Some(flag) = &self.stop {
            flag.store(true, Ordering::Relaxed);
        }
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        self.child = None;
        self.stop = None;
        self.running = false;
        self.device = None;
        self.capture_bars = 0;
        self.probe = None;
        self.device_check = None;
        self.last_device_check = None;
        self.next_try = None;
        self.error = None;
    }

    /// Start only when enabled. A failed probe is remembered for two seconds.
    pub(crate) fn sync(&mut self, enabled: bool, bars: usize) {
        if !enabled {
            if self.running {
                self.stop();
            }
            self.error = None;
            return;
        }
        if self.running && self.capture_bars != bars {
            self.stop();
        }
        if self.running {
            // A background probe checks whether the default sink/monitor
            // changed since capture started. This is common when a Bluetooth
            // headset connects a moment after vkpaint starts.
            if self
                .device_check
                .as_ref()
                .is_some_and(|handle| handle.is_finished())
            {
                let handle = self.device_check.take().expect("finished check");
                if let Ok(Ok(device)) = handle.join()
                    && self.device.as_deref() != Some(device.as_str())
                {
                    self.stop();
                }
            }
            if self.running {
                let exited = self
                    .child
                    .as_mut()
                    .and_then(|child| child.try_wait().ok())
                    .flatten()
                    .is_some();
                if exited {
                    self.stop();
                    self.error = Some("parec exited.".to_owned());
                    self.next_try = Some(Instant::now() + Duration::from_secs(2));
                } else {
                    let should_check = self.device_check.is_none()
                        && self
                            .last_device_check
                            .is_none_or(|last| last.elapsed() >= Duration::from_secs(3));
                    if should_check {
                        self.last_device_check = Some(Instant::now());
                        self.device_check = Some(std::thread::spawn(probe_monitor));
                    }
                    return;
                }
            }
        }
        if let Some(handle) = self.probe.take() {
            if handle.is_finished() {
                match handle.join() {
                    Ok(Ok(device)) => match self.spawn(&device, bars) {
                        Ok(()) => {
                            self.error = None;
                            self.next_try = None;
                        }
                        Err(message) => {
                            self.error = Some(message);
                            self.next_try = Some(Instant::now() + Duration::from_secs(2));
                        }
                    },
                    Ok(Err(message)) => {
                        self.error = Some(message);
                        self.next_try = Some(Instant::now() + Duration::from_secs(2));
                    }
                    Err(_) => {
                        self.error = Some("Audio monitor probe failed.".to_owned());
                        self.next_try = Some(Instant::now() + Duration::from_secs(2));
                    }
                }
            } else {
                self.probe = Some(handle);
            }
            return;
        }
        if let Some(next) = self.next_try
            && next > Instant::now()
        {
            return;
        }
        self.probe = Some(std::thread::spawn(probe_monitor));
    }

    pub(crate) fn retry_now(&mut self) {
        self.next_try = None;
        self.error = None;
    }

    fn spawn(&mut self, device: &str, bars: usize) -> Result<(), String> {
        let args = parec_args(device)?;
        let mut child = Command::new("parec")
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "parec not found. Install PulseAudio or PipeWire tools.".to_owned())?;
        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            return Err("parec produced no audio stream.".to_owned());
        };
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let slot = Arc::clone(&self.bands);
        let join = match std::thread::Builder::new()
            .name("vpaint-visualizer".to_owned())
            .spawn(move || read_parec(stdout.by_ref(), &flag, &slot, bars))
        {
            Ok(join) => join,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Could not start the audio thread.".to_owned());
            }
        };
        self.child = Some(child);
        self.stop = Some(stop);
        self.join = Some(join);
        self.device = Some(device.to_owned());
        self.capture_bars = bars;
        self.running = true;
        Ok(())
    }
}

impl Drop for AudioSession {
    fn drop(&mut self) {
        self.stop();
    }
}

fn read_parec(stdout: &mut dyn Read, stop: &AtomicBool, slot: &Mutex<Vec<f32>>, bars: usize) {
    let mut pending = Vec::new();
    let mut buf = [0_u8; 4096];
    while !stop.load(Ordering::Relaxed) {
        match stdout.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                pending.extend_from_slice(&buf[..read]);
                let frame_bytes = FRAME * 2;
                if pending.len() >= frame_bytes {
                    let bytes: Vec<u8> = pending.drain(..frame_bytes).collect();
                    let samples: Vec<f32> = bytes
                        .chunks_exact(2)
                        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]) as f32 / 32768.0)
                        .collect();
                    let bands = spectrum_bands(&samples, bars, SAMPLE_RATE);
                    *slot.lock().unwrap_or_else(|poison| poison.into_inner()) = bands;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_edges_rise_and_stay_below_nyquist() {
        let edges = log_band_edges(32, 44_100.0);
        assert_eq!(edges.len(), 33);
        assert!(edges[0] >= 40.0 - f32::EPSILON);
        assert!(edges[32] < 22_050.0);
        for pair in edges.windows(2) {
            assert!(pair[1] > pair[0]);
        }
    }

    #[test]
    fn silence_and_a_tone_produce_finite_bands() {
        let silence = spectrum_bands(&[0.0; 256], 24, 44_100.0);
        assert_eq!(silence.len(), 24);
        assert!(silence.iter().all(|value| *value == 0.0));
        let tone: Vec<f32> = (0..1024).map(|index| (index as f32 * 0.2).sin()).collect();
        let bands = spectrum_bands(&tone, 24, 44_100.0);
        assert_eq!(bands.len(), 24);
        assert!(bands.iter().any(|value| *value > 0.0));
        assert!(bands.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn fft_matches_direct_dft_for_power_two_and_fallback_lengths() {
        for n in [32, 100, 256, 1024] {
            let samples: Vec<f32> = (0..n)
                .map(|index| (index as f32 * 0.037).sin() + 0.2 * (index as f32 * 0.131).cos())
                .collect();
            let fast = fft_magnitudes(&samples);
            let reference = direct_magnitudes(&samples);
            for (bin, (actual, expected)) in fast.iter().zip(reference).enumerate() {
                assert!(
                    (actual - expected).abs() < 1e-4,
                    "n={n} bin={bin}: {actual} vs {expected}"
                );
            }
        }
    }

    #[test]
    fn smoothing_attacks_immediately_and_decays() {
        let up = smooth_bands(&[0.1, 0.1], &[0.8, 0.0], 0.8);
        assert_eq!(up[0], 0.8);
        assert!(up[1] < 0.1 && up[1] > 0.0);
        let flat = smooth_bands(&[0.4], &[0.4], 0.5);
        assert!((flat[0] - 0.4).abs() < 1e-6);
    }

    #[test]
    fn settings_default_on_and_clamp() {
        let defaults = VisualizerSettings::default().sanitized();
        assert!(defaults.enabled);
        assert_eq!(defaults.bars, 32);
        assert_eq!(defaults.strip_height(), DEFAULT_HEIGHT);
        let wild = VisualizerSettings {
            enabled: true,
            bars: 1,
            height: f32::NAN,
            sensitivity: 99.0,
            smoothing: -4.0,
            background: 8.0,
            ..VisualizerSettings::default()
        }
        .sanitized();
        assert_eq!(wild.bars, MIN_BARS);
        assert_eq!(wild.height, DEFAULT_HEIGHT);
        assert_eq!(wild.sensitivity, 4.0);
        assert_eq!(wild.smoothing, 0.0);
        assert_eq!(wild.background, 1.0);
        assert_eq!(wild.strip_height(), DEFAULT_HEIGHT);
    }

    #[test]
    fn monitor_selection_never_returns_a_microphone() {
        let sources = "\
0\talsa_output.pci.analog-stereo.monitor\tmodule\ts16le 2ch 44100Hz\tIDLE
1\talsa_input.pci.analog-stereo\tmodule\ts16le 2ch 44100Hz\tSUSPENDED
";
        let device = select_monitor("alsa_output.pci.analog-stereo", sources).expect("monitor");
        assert!(device.ends_with(".monitor"));
        assert!(select_monitor("", sources).is_err());
        let only_mic = "2\talsa_input.usb-mic\tmodule\ts16le 1ch 48000Hz\tRUNNING\n";
        assert!(select_monitor("alsa_output.pci.analog-stereo", only_mic).is_err());
        assert!(parec_args("alsa_input.usb-mic").is_err());
        assert!(parec_args(&device).is_ok());
    }

    #[test]
    fn stop_clears_pending_retry_and_error_state() {
        let mut session = AudioSession::idle();
        session.error = Some("default sink not ready".to_owned());
        session.next_try = Some(Instant::now() + Duration::from_secs(30));
        session.stop();
        assert!(session.error().is_none());
        assert!(session.next_try.is_none());
        session.error = Some("temporary".to_owned());
        session.next_try = Some(Instant::now() + Duration::from_secs(30));
        session.retry_now();
        assert!(session.error().is_none());
        assert!(session.next_try.is_none());
    }

    #[test]
    fn enable_failure_does_not_leave_a_running_session() {
        let mut session = AudioSession::idle();
        session.error = Some("parec not found".to_owned());
        session.next_try = Some(Instant::now() + Duration::from_secs(30));
        session.sync(true, 32);
        assert!(!session.is_running());
        session.sync(false, 32);
        assert!(session.error().is_none());
        assert!(!session.is_running());
    }

    #[test]
    fn filled_style_roundtrips() {
        let settings = VisualizerSettings {
            style: VisualizerStyle::Filled,
            ..VisualizerSettings::default()
        };
        let json = serde_json::to_string(&settings).expect("json");
        let loaded: VisualizerSettings = serde_json::from_str(&json).expect("parse");
        assert_eq!(loaded.style, VisualizerStyle::Filled);
        assert!(
            VisualizerStyle::ALL
                .iter()
                .any(|style| *style == VisualizerStyle::Filled)
        );
    }

    #[test]
    fn horizontal_vertical_gradients_and_legacy_alias() {
        assert_eq!(VisualizerColorMode::ALL.len(), 4);
        assert!(VisualizerColorMode::GradientHorizontal.is_gradient());
        assert!(VisualizerColorMode::GradientVertical.is_gradient());
        assert!(
            VisualizerColorMode::GradientHorizontal
                .description()
                .contains("left")
        );
        assert!(
            VisualizerColorMode::GradientVertical
                .description()
                .contains("top")
        );
        let legacy: VisualizerSettings =
            serde_json::from_str(r#"{"color_mode":"gradient"}"#).expect("legacy gradient");
        assert_eq!(legacy.color_mode, VisualizerColorMode::GradientHorizontal);
        let vertical = VisualizerSettings {
            color_mode: VisualizerColorMode::GradientVertical,
            ..VisualizerSettings::default()
        };
        let json = serde_json::to_string(&vertical).expect("json");
        let loaded: VisualizerSettings = serde_json::from_str(&json).expect("parse");
        assert_eq!(loaded.color_mode, VisualizerColorMode::GradientVertical);
    }

    #[test]
    fn settings_roundtrip() {
        let settings = VisualizerSettings {
            enabled: true,
            bars: 40,
            mirror: true,
            style: VisualizerStyle::Wave,
            color_mode: VisualizerColorMode::GradientHorizontal,
            ..VisualizerSettings::default()
        }
        .sanitized();
        let json = serde_json::to_string(&settings).expect("json");
        let loaded: VisualizerSettings = serde_json::from_str(&json).expect("parse");
        assert_eq!(loaded.sanitized(), settings);
        let missing: VisualizerSettings = serde_json::from_str("{}").expect("defaults");
        assert!(missing.enabled);
        assert_eq!(missing.bars, DEFAULT_BARS);
    }
}
