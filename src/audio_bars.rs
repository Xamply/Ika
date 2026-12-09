//! WASAPI loopback on its own thread. The renderer only reads the latest bands.
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Media::Audio::{
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient,
            IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
            WAVEFORMATEXTENSIBLE, eMultimedia, eRender,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize,
            },
            Threading::{CreateEventW, WaitForSingleObject},
        },
    },
    core::{GUID, Result},
};
use winit::event_loop::EventLoopProxy;

const SPECTRUM_BANDS: usize = 32;
const BARS_PER_SIDE: usize = 35;
pub const VECTORS: usize = BARS_PER_SIDE.div_ceil(4);
const LEVEL_STEPS: f32 = 2048.0;
const LEVEL_LIMIT: f32 = 1.98;
const N: usize = 1024;
const BASS_CUTOFF_HZ: f32 = 220.0;
// Roughly 1% of the window height. Hold this much measurement noise in each
// band before it can move a tip, independent of its frequency or neighbors.
const BAND_HYSTERESIS: u16 = 42;
// Brief gaps in loopback delivery are not quiet audio. Fresh samples,
// including silent packets, still update the meter as soon as they arrive.
const STREAM_IDLE_AFTER: Duration = Duration::from_millis(70);
// 60 updates per second: the bars change too fast for 120 to be visible and
// each update redraws the whole window. Easing speed is calibrated per second
// (EASE_REFERENCE), so the bars rise and fall as fast as they did at 120.
const FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 60);
const EASE_REFERENCE: Duration = Duration::from_nanos(1_000_000_000 / 120);
type Levels = [u16; SPECTRUM_BANDS];
const SILENCE: Levels = [0; SPECTRUM_BANDS];
type DisplayLevels = [f32; SPECTRUM_BANDS];
const DISPLAY_SILENCE: DisplayLevels = [0.0; SPECTRUM_BANDS];

pub fn frame_interval(refresh_millihertz: Option<u32>) -> Duration {
    refresh_millihertz
        .filter(|&rate| rate >= 30_000)
        .map(|rate| {
            // Align to the display at rates close to 60 or a multiple of 60
            // (including fractional refresh rates such as 239.76 Hz).
            let refresh = Duration::from_nanos(1_000_000_000_000 / u64::from(rate));
            let multiple = (FRAME_INTERVAL.as_secs_f64() / refresh.as_secs_f64())
                .round()
                .max(1.0) as u32;
            let aligned = refresh * multiple;
            if refresh > FRAME_INTERVAL
                || aligned.abs_diff(FRAME_INTERVAL) < Duration::from_micros(100)
            {
                aligned
            } else {
                FRAME_INTERVAL
            }
        })
        .unwrap_or(FRAME_INTERVAL)
}

/// The tick after a bar frame drawn at NOW, or None while it is not due.
/// SYNCED (video frames drive the redraws) accepts a frame up to half an
/// interval early, so the bars ride the next video frame instead of asking
/// for a redraw of their own.
fn tick_after(due: Instant, now: Instant, interval: Duration, synced: bool) -> Option<Instant> {
    if synced {
        return (now + interval / 2 >= due).then(|| now + interval);
    }
    if due > now {
        return None;
    }
    // Keep the tick phase through small wake-up delays. After a stall
    // or silence, start a fresh period instead of replaying old ticks.
    Some(if now - due < interval / 2 { due + interval } else { now + interval })
}

fn columns(levels: DisplayLevels, height: f32) -> (f32, [[f32; 4]; VECTORS]) {
    let mut tip = [[height; 4]; VECTORS];
    let mut highest = height;
    for i in 0..BARS_PER_SIDE {
        // Each bank runs from bass at the outside to treble in the center.
        // Interpolate in that order without wrapping the bass into the middle.
        let span = BARS_PER_SIDE - 1;
        let slot = i * (SPECTRUM_BANDS - 1);
        let from = slot / span;
        let to = (from + 1).min(SPECTRUM_BANDS - 1);
        let t = (slot % span) as f32 / span as f32;
        let t = t * t * (3.0 - 2.0 * t);
        let level = (levels[from] * (1.0 - t) + levels[to] * t) / LEVEL_STEPS;
        // The height setting is 0..0.5 of a full-height plane. Like the
        // reference's mix(), allow levels above 1 to extend beyond halfway.
        let y = height * (1.0 - 0.5 * level);
        highest = highest.min(y);
        tip[i / 4][i % 4] = y;
    }
    (highest, tip)
}

struct Mailbox {
    visible: AtomicBool,
    levels: Mutex<Levels>,
}

#[derive(Clone, Copy)]
pub struct Frame {
    levels: DisplayLevels,
    painted_at: Instant,
    next_tick: Instant,
}

fn ease(from: f32, to: u16, elapsed: Duration, interval: Duration) -> f32 {
    let to = f32::from(to);
    let delta = to - from;
    // Keep quick attacks for distinct hits. Small fluctuations and direction
    // changes get a softer response instead of switching speed on every packet.
    let intensity = (delta.abs() / (0.45 * LEVEL_STEPS)).min(1.0);
    let (tau, max_step) = if to > from {
        (0.048 - 0.037 * intensity, 0.11)
    } else {
        (0.065 - 0.024 * intensity, 0.085)
    };
    // Use the newest level rather than replaying missed animation steps.
    // A normal kick should rise visibly on the first frame over the dock.
    let weight = 1.0 - (-elapsed.min(interval).as_secs_f32() / tau).exp();
    // max_step was tuned per 120 Hz frame; scale it to this frame's length.
    let frames = (interval.as_secs_f32() / EASE_REFERENCE.as_secs_f32()).max(1.0);
    let limit = max_step * (2.0 * LEVEL_STEPS) * frames;
    if delta.abs() <= 0.5 {
        to
    } else {
        from + (delta * weight).clamp(-limit, limit)
    }
}

pub struct AudioBars {
    mail: Arc<Mailbox>,
    worker: thread::JoinHandle<()>,
    displayed: Option<Frame>,
}

impl AudioBars {
    pub fn new(wake: EventLoopProxy<()>) -> Option<Self> {
        let mail = Arc::new(Mailbox {
            visible: AtomicBool::new(false),
            levels: Mutex::new(SILENCE),
        });
        let owned = mail.clone();
        let worker = thread::Builder::new()
            .name("ika-audio-bars".into())
            .spawn(move || capture(owned, wake))
            .ok()?;
        Some(Self {
            mail,
            worker,
            displayed: None,
        })
    }

    pub fn set_visible(&self, visible: bool) {
        if self.mail.visible.swap(visible, Relaxed) != visible {
            self.worker.thread().unpark();
        }
    }

    pub fn clear_displayed(&mut self) {
        self.displayed = None;
    }

    fn target(&self) -> Option<Levels> {
        let target = *self.mail.levels.try_lock().ok()?;
        let changing = self.displayed.map_or(target != SILENCE, |frame| {
            frame
                .levels
                .iter()
                .zip(target)
                .any(|(&a, b)| a != f32::from(b))
        });
        changing.then_some(target)
    }

    pub fn deadline(&self, now: Instant) -> Option<Instant> {
        self.target()?;
        Some(self.displayed.map_or(now, |frame| frame.next_tick))
    }

    pub fn snapshot(
        &self,
        screen: [f32; 4],
        now: Instant,
        interval: Duration,
        synced: bool,
    ) -> ([f32; 4], [[f32; 4]; VECTORS], Option<Frame>) {
        let next = self.target().and_then(|target| {
            let due = self.displayed.map_or(now, |frame| frame.next_tick);
            let next_tick = tick_after(due, now, interval, synced)?;
            let elapsed = self.displayed.map_or(interval, |frame| {
                now.saturating_duration_since(frame.painted_at)
                    .min(interval * 3)
            });
            let from = self.displayed.map_or(DISPLAY_SILENCE, |frame| frame.levels);
            let levels = std::array::from_fn(|i| ease(from[i], target[i], elapsed, interval));
            Some(Frame {
                levels,
                painted_at: now,
                next_tick,
            })
        });
        let levels = next
            .or(self.displayed)
            .map_or(DISPLAY_SILENCE, |frame| frame.levels);
        if levels == DISPLAY_SILENCE {
            return ([0.0; 4], [[0.0; 4]; VECTORS], next);
        }
        let pitch = screen[0] / (2 * BARS_PER_SIDE) as f32;
        let (highest, tips) = columns(levels, screen[1]);
        let tip_feather = (2.0 * screen[3]).clamp(1.6, 3.0);
        (
            [pitch, (highest - tip_feather).max(0.0), tip_feather, 0.0],
            tips,
            next,
        )
    }

    pub fn presented(&mut self, frame: Frame) {
        self.displayed = Some(frame);
    }
}

#[derive(Default)]
struct StreamActivity {
    expires_at: Option<Instant>,
}

impl StreamActivity {
    fn on_packet(&mut self, now: Instant, levels: Levels) {
        self.expires_at = (levels != SILENCE).then_some(now + STREAM_IDLE_AFTER);
    }

    fn timed_out(&mut self, now: Instant) -> bool {
        self.expires_at
            .take_if(|deadline| now >= *deadline)
            .is_some()
    }

    fn wait_millis(&self, now: Instant) -> u32 {
        self.expires_at.map_or(100, |deadline| {
            deadline.saturating_duration_since(now).as_millis().max(1) as u32
        })
    }
}

fn capture(mail: Arc<Mailbox>, wake: EventLoopProxy<()>) {
    // All COM objects and the capture event live and die on this thread.
    let Ok(_apartment) = Apartment::open() else {
        return;
    };
    let Ok(devices) = (unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)
    }) else {
        return;
    };
    let mut spectrum = Spectrum::new();
    let publish = |levels| {
        let mut current = mail.levels.lock().unwrap();
        if *current != levels {
            *current = levels;
            drop(current);
            let _ = wake.send_event(());
        }
    };
    while Arc::strong_count(&mail) > 1 {
        if !mail.visible.load(Relaxed) {
            publish(SILENCE);
            thread::park_timeout(Duration::from_millis(250));
            continue;
        }
        let open =
            default_output(&devices).and_then(|(device, id)| Ok((Loopback::open(device)?, id)));
        let opened = open.is_ok();
        if let Ok((input, id)) = open {
            spectrum.reset(input.format.rate);
            let started = Instant::now();
            let mut check_device = started + Duration::from_secs(2);
            let mut activity = StreamActivity::default();
            while mail.visible.load(Relaxed) && Arc::strong_count(&mail) > 1 {
                // The event wakes for packets; the timeout lets us publish
                // silence when Windows stops delivering them.
                unsafe { WaitForSingleObject(input.ready.0, activity.wait_millis(Instant::now())) };
                let now = Instant::now();
                match input.drain(&mut spectrum) {
                    Ok(true) => {
                        let levels = spectrum.target();
                        activity.on_packet(now, levels);
                        publish(levels);
                    }
                    Ok(false) if activity.timed_out(now) => {
                        spectrum.clear();
                        publish(SILENCE);
                    }
                    Ok(false) => {}
                    Err(_) => break,
                }
                if now >= check_device {
                    if default_output(&devices).is_ok_and(|(_, current)| current != id) {
                        break;
                    }
                    check_device = now + Duration::from_secs(2);
                }
            }
        }
        publish(SILENCE);
        if mail.visible.load(Relaxed) {
            thread::park_timeout(Duration::from_millis(if opened { 45 } else { 750 }));
        }
    }
}

struct Apartment;
impl Apartment {
    fn open() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

struct TaskMem<T>(*mut T);
impl<T> Drop for TaskMem<T> {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn default_output(devices: &IMMDeviceEnumerator) -> Result<(IMMDevice, String)> {
    unsafe {
        let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let id = device.GetId()?;
        let _allocation = TaskMem(id.0);
        Ok((device, id.to_string().unwrap_or_default()))
    }
}

#[derive(Clone, Copy)]
enum Sample {
    Float,
    I16,
    I24,
    I32,
}

impl Sample {
    fn decode(self, data: &[u8]) -> f32 {
        match self {
            Self::Float => {
                let f = f32::from_le_bytes(data[..4].try_into().unwrap());
                if f.is_finite() {
                    f.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            }
            Self::I16 => f32::from(i16::from_le_bytes(data[..2].try_into().unwrap())) / 32768.0,
            Self::I24 => i32::from_le_bytes([0, data[0], data[1], data[2]]) as f32 / 2147483648.0,
            Self::I32 => i32::from_le_bytes(data[..4].try_into().unwrap()) as f32 / 2147483648.0,
        }
    }
}

struct Format {
    sample: Sample,
    rate: u32,
    stride: usize,
    bytes: usize,
    channels: usize,
}
impl Format {
    // `GetMixFormat` owns at least WAVEFORMATEX + cbSize bytes.
    fn of(format: &TaskMem<WAVEFORMATEX>) -> Option<Self> {
        const PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
        const FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
        let base = unsafe { format.0.read_unaligned() };
        let subtype = match base.wFormatTag {
            1 => PCM,
            3 => FLOAT,
            0xfffe if base.cbSize >= 22 => unsafe {
                format
                    .0
                    .cast::<WAVEFORMATEXTENSIBLE>()
                    .read_unaligned()
                    .SubFormat
            },
            _ => return None,
        };
        let sample = match (subtype, base.wBitsPerSample) {
            (FLOAT, 32) => Sample::Float,
            (PCM, 16) => Sample::I16,
            (PCM, 24) => Sample::I24,
            (PCM, 32) => Sample::I32,
            _ => return None,
        };
        let channels = usize::from(base.nChannels);
        let bytes = usize::from(base.wBitsPerSample / 8);
        let stride = usize::from(base.nBlockAlign);
        (channels > 0 && channels * bytes <= stride && base.nSamplesPerSec >= 8000).then_some(
            Self {
                sample,
                rate: base.nSamplesPerSec,
                stride,
                bytes,
                channels,
            },
        )
    }

    fn stereo(&self, frame: &[u8]) -> [f32; 2] {
        let take = |ch: usize| self.sample.decode(&frame[ch * self.bytes..]);
        let left = take(0);
        if self.channels == 1 {
            return [left, left];
        }
        let right = take(1);
        let other = (2..self.channels).map(take).sum::<f32>() * 0.5 / (self.channels - 1) as f32;
        [
            (left + other).clamp(-1.0, 1.0),
            (right + other).clamp(-1.0, 1.0),
        ]
    }
}

struct Loopback {
    client: IAudioClient,
    input: IAudioCaptureClient,
    ready: Event,
    format: Format,
}

impl Loopback {
    fn open(device: IMMDevice) -> Result<Self> {
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_INPROC_SERVER, None)?;
            let format_ptr = TaskMem(client.GetMixFormat()?);
            let format = Format::of(&format_ptr).ok_or(windows::Win32::Foundation::E_NOTIMPL)?;
            let ready = Event(CreateEventW(None, false, false, None)?);
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                0,
                0,
                format_ptr.0,
                None,
            )?;
            client.SetEventHandle(ready.0)?;
            let input = client.GetService()?;
            client.Start()?;
            Ok(Self {
                client,
                input,
                ready,
                format,
            })
        }
    }

    fn drain(&self, spectrum: &mut Spectrum) -> Result<bool> {
        let mut fresh = false;
        // WASAPI owns the packet until ReleaseBuffer on this same thread.
        unsafe {
            while self.input.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.input
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 && !data.is_null() {
                    let count = frames as usize * self.format.stride;
                    for frame in
                        std::slice::from_raw_parts(data, count).chunks_exact(self.format.stride)
                    {
                        spectrum.push(self.format.stereo(frame));
                    }
                } else {
                    for _ in 0..frames {
                        spectrum.push([0.0; 2]);
                    }
                }
                self.input.ReleaseBuffer(frames)?;
                fresh |= frames > 0;
            }
        }
        Ok(fresh)
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

struct BassBand {
    b: f32,
    a: [f32; 2],
    delay: [[[f32; 2]; 2]; 2],
    power: f32,
    peaks: [f32; 4],
    peak_window: u32,
    peak_age: u32,
}

impl BassBand {
    fn new(hz: f32, rate: u32) -> Self {
        let (sin, cos) = (std::f32::consts::TAU * hz / rate as f32).sin_cos();
        let alpha = sin / (2.0 * 1.25);
        let a0 = 1.0 + alpha;
        Self {
            b: alpha / a0,
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
            delay: [[[0.0; 2]; 2]; 2],
            power: 0.0,
            peaks: [0.0; 4],
            // At 42 Hz, the two power crests of one bass cycle are 12 ms apart.
            // Bridge that tiny valley without waiting to show the first rise.
            peak_window: (rate as f32 / (6.0 * (hz * 0.8).max(40.0))).ceil() as u32,
            peak_age: 0,
        }
    }

    fn push(&mut self, mut frame: [f32; 2], rise: f32, fall: f32) {
        // A causal band-pass meter starts responding as the waveform arrives.
        // Two sections keep a kick from pushing up unrelated frequencies.
        for delay in &mut self.delay {
            for (x, [z1, z2]) in frame.iter_mut().zip(delay) {
                let v = self.b * *x + *z1;
                *z1 = *z2 - self.a[0] * v;
                *z2 = -self.b * *x - self.a[1] * v;
                *x = v;
            }
        }
        let power = (frame[0] * frame[0] + frame[1] * frame[1]) * 0.5;
        self.power += (power - self.power) * if power > self.power { rise } else { fall };
        // Keep the current block and three completed blocks. Let each block
        // expire on time, even when the next crest is slightly quieter.
        if self.peak_age == self.peak_window {
            self.peaks.rotate_right(1);
            self.peaks[0] = 0.0;
            self.peak_age = 0;
        }
        self.peaks[0] = self.peaks[0].max(self.power);
        self.peak_age += 1;
    }

    fn level_power(&self) -> f32 {
        self.peaks.into_iter().fold(0.0, f32::max)
    }

    fn clear(&mut self) {
        self.delay = [[[0.0; 2]; 2]; 2];
        self.power = 0.0;
        self.peaks = [0.0; 4];
        self.peak_age = 0;
    }
}

struct Spectrum {
    samples: Vec<[f32; 2]>,
    bins: Vec<[f32; 2]>,
    window: Vec<f32>,
    roots: Vec<[f32; 2]>,
    cursor: usize,
    nonzero: usize,
    ranges: [(f32, f32); SPECTRUM_BANDS],
    bass: Vec<BassBand>,
    bass_rise: f32,
    bass_fall: f32,
    stabilized: Levels,
}

impl Spectrum {
    fn new() -> Self {
        Self {
            samples: vec![[0.0; 2]; N],
            bins: vec![[0.0; 2]; N],
            window: (0..N)
                .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos())
                .collect(),
            roots: (0..N / 2)
                .map(|i| {
                    let (sin, cos) = (-std::f32::consts::TAU * i as f32 / N as f32).sin_cos();
                    [cos, sin]
                })
                .collect(),
            cursor: 0,
            nonzero: 0,
            ranges: [(0.5, 1.5); SPECTRUM_BANDS],
            bass: Vec::new(),
            bass_rise: 0.0,
            bass_fall: 0.0,
            stabilized: SILENCE,
        }
    }

    fn reset(&mut self, rate: u32) {
        let high = (rate as f32 * 0.46).min(15000.0);
        let edge_hz = |i| 42.0 * (high / 42.0).powf(i as f32 / SPECTRUM_BANDS as f32);
        self.bass = (0..SPECTRUM_BANDS)
            .take_while(|&i| edge_hz(i) < BASS_CUTOFF_HZ)
            .map(|i| BassBand::new((edge_hz(i) * edge_hz(i + 1)).sqrt(), rate))
            .collect();
        self.bass_rise = 1.0 - (-1.0 / (0.004 * rate as f32)).exp();
        self.bass_fall = 1.0 - (-1.0 / (0.011 * rate as f32)).exp();
        self.ranges = std::array::from_fn(|i| {
            let edge = |j| (edge_hz(j) * N as f32 / rate as f32).clamp(0.5, (N / 2) as f32 - 0.5);
            (edge(i), edge(i + 1))
        });
        self.clear();
    }

    fn clear(&mut self) {
        for band in &mut self.bass {
            band.clear();
        }
        self.samples.fill([0.0; 2]);
        self.cursor = 0;
        self.nonzero = 0;
        self.stabilized = SILENCE;
    }

    fn push(&mut self, frame: [f32; 2]) {
        let nonzero =
            |sample: [f32; 2]| usize::from(sample[0].abs().max(sample[1].abs()) > 0.00005);
        self.nonzero += nonzero(frame);
        self.nonzero -= nonzero(self.samples[self.cursor]);
        self.samples[self.cursor] = frame;
        self.cursor = (self.cursor + 1) % N;
        for band in &mut self.bass {
            band.push(frame, self.bass_rise, self.bass_fall);
        }
    }

    fn transform(&mut self) {
        // Pack left and right as real and imaginary, then combine the energy
        // of positive and negative bins. Opposite-phase stereo still shows up.
        let shift = usize::BITS - N.trailing_zeros();
        for i in 0..N {
            self.bins[i.reverse_bits() >> shift] =
                self.samples[(self.cursor + i) % N].map(|sample| sample * self.window[i]);
        }
        for stage in 1..=N.trailing_zeros() {
            let span = 1 << stage;
            for chunk in self.bins.chunks_exact_mut(span) {
                for j in 0..span / 2 {
                    let [a, b] = self.roots[j * N / span];
                    let [x, y] = chunk[j];
                    let [u, v] = chunk[j + span / 2];
                    let r = a * u - b * v;
                    let s = a * v + b * u;
                    chunk[j] = [x + r, y + s];
                    chunk[j + span / 2] = [x - r, y - s];
                }
            }
        }
    }

    fn band_power(&self, band: usize) -> f32 {
        let (low, high) = self.ranges[band];
        let first = (low + 0.5).floor() as usize;
        let end = ((high + 0.5).ceil() as usize).min(N / 2);
        let mut power = 0.0_f32;
        for i in first..end {
            // Integrate power over the band. Fractional edge bins are shared
            // by adjacent bands so a note near a boundary doesn't blink from
            // one to the other, and no single bin drives wide treble bands.
            let center = i as f32;
            let share = (high.min(center + 0.5) - low.max(center - 0.5)).max(0.0);
            let [a, b] = self.bins[i];
            let [c, d] = self.bins[N - i];
            let l = (a + c) * (a + c) + (b - d) * (b - d);
            let r = (b + d) * (b + d) + (c - a) * (c - a);
            power += (l + r) * 0.5 * share;
        }
        // A Hann-windowed sinusoid spreads across 1.5 bins of equivalent power.
        power * (4.0 / (1.5 * (N * N) as f32))
    }

    fn analyze(&mut self) -> [f32; SPECTRUM_BANDS] {
        // Mids and highs need only 21 ms of samples at 48 kHz. For bass,
        // use the meters that followed the waveform as each sample came in.
        self.transform();
        std::array::from_fn(|i| {
            let power = self
                .bass
                .get(i)
                .map_or_else(|| self.band_power(i), |band| 1.6 * band.level_power());
            let db = 10.0 * power.max(1e-12).log10();
            LEVEL_LIMIT * ((db + 57.0) / 54.0).clamp(0.0, 1.0).powf(1.30)
        })
    }

    fn target(&mut self) -> Levels {
        let measured = if self.nonzero > 0 {
            self.analyze().map(quantize)
        } else {
            SILENCE
        };
        self.stabilized = std::array::from_fn(|i| stable_level(self.stabilized[i], measured[i]));
        self.stabilized
    }
}

fn stable_level(previous: u16, measured: u16) -> u16 {
    if measured <= BAND_HYSTERESIS {
        return 0;
    }
    previous.clamp(
        measured.saturating_sub(BAND_HYSTERESIS),
        measured
            .saturating_add(BAND_HYSTERESIS)
            .min(quantize(LEVEL_LIMIT)),
    )
}

fn quantize(level: f32) -> u16 {
    (LEVEL_STEPS * level).round() as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_interpolate_without_repeating_bass_at_the_center() {
        let mut input = DISPLAY_SILENCE;
        input[0] = LEVEL_STEPS;
        let (top, columns_at_one) = columns(input, 1440.0);
        assert_eq!(top, 720.0);
        assert_eq!(columns_at_one[0][0], 720.0);
        assert!(columns_at_one[0][1] > 1400.0 && columns_at_one[0][1] < 1440.0);
        assert_eq!(columns_at_one[VECTORS - 1][(BARS_PER_SIDE - 1) % 4], 1440.0);
        let (top, _) = columns([1.9 * LEVEL_STEPS; SPECTRUM_BANDS], 1440.0);
        assert!((60.0..80.0).contains(&top));
    }

    #[test]
    fn spectrum_follows_tones_even_when_stereo_channels_have_opposite_phase() {
        for (rate, bin) in [(44100, 8), (48000, 23), (96000, 57)] {
            let mut s = Spectrum::new();
            s.reset(rate);
            for i in 0..N {
                let wave = 0.16 * (std::f32::consts::TAU * (bin * i) as f32 / N as f32).sin();
                s.push([wave, -wave]);
            }
            let spectrum = s.analyze();
            let (peak, strength) = spectrum
                .into_iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap();
            let (low, high) = s.ranges[peak];
            assert!(peak >= s.bass.len() && (low..high).contains(&(bin as f32)) && strength > 0.65);
            assert_ne!(s.target(), SILENCE);
            s.clear();
            assert_eq!(s.target(), SILENCE);
        }
    }

    #[test]
    fn bass_mids_and_treble_activate_distinct_parts_of_each_bank() {
        for (hz, expected) in [(65.0, 0..6), (750.0, 13..18), (7000.0, 25..31)] {
            let mut s = Spectrum::new();
            s.reset(48_000);
            for i in 0..(N * 6) {
                let wave = 0.14 * (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin();
                s.push([wave; 2]);
            }
            let levels = s.analyze();
            let peak = (0..SPECTRUM_BANDS)
                .max_by(|&a, &b| levels[a].total_cmp(&levels[b]))
                .unwrap();
            assert!(expected.contains(&peak) && levels[peak] > 1.0);
            assert!(
                levels
                    .iter()
                    .enumerate()
                    .all(|(i, &level)| i.abs_diff(peak) <= 5 || level < levels[peak] * 0.40)
            );
        }
    }

    #[test]
    fn animates_between_input_updates_at_60_hz() {
        let interval = frame_interval(Some(239_760));
        assert!(interval.abs_diff(FRAME_INTERVAL) < Duration::from_micros(30));
        assert_eq!(frame_interval(Some(144_000)), FRAME_INTERVAL);
        assert!(frame_interval(Some(120_000)).abs_diff(FRAME_INTERVAL) < Duration::from_micros(10));
        assert_eq!(
            frame_interval(Some(60_000)),
            Duration::from_nanos(16_666_666)
        );

        let peak = quantize(1.9);
        let first = ease(0.0, peak, interval, interval);
        let second = ease(first, peak, interval, interval);
        assert!(first > 0.0 && second > first && second < f32::from(peak));
        let released = ease(second, 0, interval, interval);
        assert!(released > 0.0 && released < second);
        let rise = ease(second, peak, interval, interval) - second;
        assert!(rise > second - released);
    }

    #[test]
    fn synced_bars_ride_a_video_frame_that_arrives_a_little_early() {
        let t = Instant::now();
        let i = FRAME_INTERVAL;
        let due = t + Duration::from_millis(3);
        assert_eq!(tick_after(due, t, i, false), None);
        assert_eq!(tick_after(due, t, i, true), Some(t + i));
        // A whole interval early is the previous video frame: wait.
        assert_eq!(tick_after(t + i, t, i, true), None);
        // On their own cadence the bars keep their phase through a small delay.
        assert_eq!(tick_after(t, t + Duration::from_millis(2), i, false), Some(t + i));
    }

    #[test]
    fn bars_move_as_fast_per_second_at_60_as_at_120() {
        let peak = quantize(LEVEL_LIMIT);
        let (mut fast, mut slow) = (0.0, 0.0);
        for _ in 0..12 {
            fast = ease(fast, peak, EASE_REFERENCE, EASE_REFERENCE);
        }
        for _ in 0..6 {
            slow = ease(slow, peak, FRAME_INTERVAL, FRAME_INTERVAL);
        }
        // 100 ms of attack either way: within 10% of the old height.
        assert!((slow - fast).abs() <= 0.1 * fast.max(1.0), "60 Hz {slow} vs 120 Hz {fast}");
    }

    #[test]
    fn large_peaks_move_in_short_steps_even_after_a_stall() {
        let height = 1440.0;
        let peak = quantize(LEVEL_LIMIT);
        let mut displayed = 0.0;
        let tip_at = |level: f32| {
            let mut bands = DISPLAY_SILENCE;
            bands[5] = level;
            columns(bands, height).0
        };
        // Per-step limits were measured at 120 Hz; 60 Hz steps cover twice the time.
        let missed = EASE_REFERENCE * 3;
        for (target, max_step_px) in [(peak, 159.0), (0, 123.0)] {
            for i in 0..240 {
                let elapsed = if i == 15 { missed } else { EASE_REFERENCE };
                let next = ease(displayed, target, elapsed, EASE_REFERENCE);
                assert!((tip_at(next) - tip_at(displayed)).abs() <= max_step_px);
                displayed = next;
            }
            assert_eq!(displayed, f32::from(target));
        }
    }

    #[test]
    fn a_short_gap_between_capture_packets_does_not_trigger_silence() {
        let start = Instant::now();
        let mut activity = StreamActivity::default();
        let levels = [quantize(0.6); SPECTRUM_BANDS];
        activity.on_packet(start, levels);
        let next_packet = start + Duration::from_millis(48);
        assert!(!activity.timed_out(next_packet));
        activity.on_packet(next_packet, levels);
        assert!(!activity.timed_out(start + Duration::from_millis(105)));
        let stopped = next_packet + STREAM_IDLE_AFTER;
        assert!(activity.timed_out(stopped));
        assert!(!activity.timed_out(stopped));
        activity.on_packet(stopped, SILENCE);
        assert!(!activity.timed_out(stopped + STREAM_IDLE_AFTER));
    }

    #[test]
    fn steady_tones_stay_still_across_the_bank() {
        for hz in [
            43.0, 71.0, 198.0, 250.0, 440.0, 750.0, 1500.0, 3100.0, 7100.0, 13900.0,
        ] {
            let mut s = Spectrum::new();
            s.reset(48_000);
            let mut min = [f32::MAX; BARS_PER_SIDE];
            let mut max = [0.0_f32; BARS_PER_SIDE];
            for sample in 0..24_000 {
                let time = sample as f32 / 48_000.0;
                let wave = 0.18 * (std::f32::consts::TAU * hz * time).sin();
                s.push([wave; 2]);
                if sample % 461 == 0 {
                    let (_, tips) = columns(s.target().map(f32::from), 1440.0);
                    if sample >= 12_000 {
                        for i in 0..BARS_PER_SIDE {
                            let tip = tips[i / 4][i % 4];
                            min[i] = min[i].min(tip);
                            max[i] = max[i].max(tip);
                        }
                    }
                }
            }
            assert!(max.into_iter().fold(1440.0, f32::min) < 900.0, "{hz} Hz");
            for i in 0..BARS_PER_SIDE {
                if min[i] < 1240.0 {
                    assert!(
                        max[i] - min[i] < 7.0,
                        "{hz} Hz, bar {i}: {} .. {}",
                        min[i],
                        max[i]
                    );
                }
            }
        }
    }

    #[test]
    fn rejects_small_reversals_without_holding_back_a_real_hit() {
        let mut steady = quantize(0.9);
        for measured in [0.92, 0.88, 0.901, 0.9, 0.88, 0.917] {
            steady = stable_level(steady, quantize(measured));
            assert_eq!(steady, quantize(0.9));
        }
        assert!(stable_level(steady, quantize(1.4)) > quantize(1.36));
        assert_eq!(stable_level(steady, 0), 0);
    }

    #[test]
    fn short_kicks_show_up_quickly_and_separately_over_a_held_bass_note() {
        let mut s = Spectrum::new();
        s.reset(48_000);
        let mut target = SILENCE;
        let mut shown = [0.0; SPECTRUM_BANDS];
        let mut heights = Vec::new();
        // A 48 Hz bass note under two 45 ms kick hits. Feed the same meter and
        // easing as the launcher, with 10 ms packets and 120 Hz presents.
        for sample in 0..(48 * 350) {
            let time = sample as f32 / 48_000.0;
            let bass = 0.04 * (std::f32::consts::TAU * 48.0 * time).sin();
            let kick = [100.0, 240.0]
                .into_iter()
                .map(|start_ms| {
                    let t = time - start_ms * 0.001;
                    if !(0.0..0.045).contains(&t) {
                        return 0.0;
                    }
                    let phase = 59.0 * t + 87.0 * 0.014 * (1.0 - (-t / 0.014).exp());
                    0.75 * (-t / 0.017).exp() * (std::f32::consts::TAU * phase).sin()
                })
                .sum::<f32>();
            s.push([bass + kick, -(bass + kick)]);
            if (sample + 1) % 480 == 0 {
                target = s.target();
            }
            if (sample + 1) % 400 == 0 {
                for (now, goal) in shown.iter_mut().zip(target) {
                    *now = ease(*now, goal, EASE_REFERENCE, EASE_REFERENCE);
                }
                // Follow the upper-sub/kick region, separate from the 48 Hz note.
                let gained =
                    shown[3..s.bass.len()].iter().copied().fold(0.0, f32::max) / LEVEL_STEPS;
                heights.push(((sample + 1) as f32 / 48.0, gained));
            }
        }
        let peak = |from, until| {
            heights
                .iter()
                .filter(|(ms, _)| (from..=until).contains(ms))
                .map(|(_, v)| *v)
                .fold(0.0_f32, f32::max)
        };
        let baseline = peak(70.0, 100.0);
        let between = peak(217.0, 237.0);
        assert!(peak(100.0, 133.4) > baseline + 0.4, "{heights:?}");
        assert!(peak(240.0, 273.4) > between + 0.4, "{heights:?}");
        assert!(between < peak(100.0, 158.0) - 0.35, "{heights:?}");
    }
}
