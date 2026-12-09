//! Mixer for the legacy `:v` arcade MP3 recordings (decoded to 22.05 kHz mono PCM) over WinMM.

use std::sync::{OnceLock, mpsc};
use windows::{
    Win32::Media::Audio::{
        HWAVEOUT, MIDI_WAVE_OPEN_TYPE, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE,
        waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader,
        waveOutWrite,
    },
    core::PSTR,
};

const RATE: u32 = 22_050;
const BUF_SAMPLES: usize = 1024;
const NUM_BUFS: usize = 3;
const HEADER_SIZE: u32 = std::mem::size_of::<WAVEHDR>() as u32;

const START_PCM: &[u8] = include_bytes!("v-audio/start.pcm");
const MUNCH_PCM: &[u8] = include_bytes!("v-audio/munch.pcm");
const SIREN_PCM: &[u8] = include_bytes!("v-audio/siren.pcm");
const POWER_PCM: &[u8] = include_bytes!("v-audio/power.pcm");
const GHOST_PCM: &[u8] = include_bytes!("v-audio/ghost.pcm");
const DEATH_PCM: &[u8] = include_bytes!("v-audio/death.pcm");
const LEVEL_PCM: &[u8] = include_bytes!("v-audio/level.pcm");

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum VSound {
    Start,
    Munch,
    Siren,
    Power,
    Ghost,
    Death,
    Level,
}

fn pcm_bytes(kind: VSound) -> &'static [u8] {
    match kind {
        VSound::Start => START_PCM,
        VSound::Munch => MUNCH_PCM,
        VSound::Siren => SIREN_PCM,
        VSound::Power => POWER_PCM,
        VSound::Ghost => GHOST_PCM,
        VSound::Death => DEATH_PCM,
        VSound::Level => LEVEL_PCM,
    }
}

#[inline]
fn sample_at(bytes: &[u8], idx: usize) -> f32 {
    let off = idx * 2;
    if off + 1 < bytes.len() {
        i16::from_le_bytes([bytes[off], bytes[off + 1]]) as f32
    } else {
        0.0
    }
}

#[inline]
fn sample_len(bytes: &[u8]) -> usize {
    bytes.len() / 2
}

enum Cmd {
    PlayOnce(VSound, u8),
    SyncLoops { siren: bool, power: bool, munch: bool, volume: u8 },
    StopAll,
}

struct LoopVoice {
    kind: VSound,
    pos: usize,
    gain: f32,
}

struct OnceVoice {
    kind: VSound,
    pos: usize,
    gain: f32,
}

struct MixerOut {
    output: HWAVEOUT,
    headers: [Box<WAVEHDR>; NUM_BUFS],
    buffers: [Vec<i16>; NUM_BUFS],
    prepared: [bool; NUM_BUFS],
}

impl MixerOut {
    fn open() -> Option<Self> {
        let mut output = HWAVEOUT::default();
        let format = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: 1,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let status = unsafe {
            waveOutOpen(Some(&mut output), WAVE_MAPPER, &format, None, None, MIDI_WAVE_OPEN_TYPE(0))
        };
        (status == 0).then(|| Self {
            output,
            headers: std::array::from_fn(|_| Box::default()),
            buffers: std::array::from_fn(|_| vec![0i16; BUF_SAMPLES]),
            prepared: [false; NUM_BUFS],
        })
    }

    fn next_free_slot(&mut self) -> Option<usize> {
        for i in 0..NUM_BUFS {
            if !self.prepared[i] {
                return Some(i);
            }
            if (self.headers[i].dwFlags & WHDR_DONE) != 0 {
                unsafe {
                    let _ = waveOutUnprepareHeader(self.output, &mut *self.headers[i], HEADER_SIZE);
                }
                self.prepared[i] = false;
                return Some(i);
            }
        }
        None
    }

    fn write_slot(&mut self, i: usize) {
        *self.headers[i] = WAVEHDR {
            lpData: PSTR(self.buffers[i].as_mut_ptr().cast()),
            dwBufferLength: (self.buffers[i].len() * 2) as u32,
            ..Default::default()
        };
        unsafe {
            if waveOutPrepareHeader(self.output, &mut *self.headers[i], HEADER_SIZE) == 0 {
                self.prepared[i] = true;
                let _ = waveOutWrite(self.output, &mut *self.headers[i], HEADER_SIZE);
            }
        }
    }

    fn reset(&mut self) {
        unsafe {
            let _ = waveOutReset(self.output);
            for i in 0..NUM_BUFS {
                if self.prepared[i] {
                    let _ = waveOutUnprepareHeader(self.output, &mut *self.headers[i], HEADER_SIZE);
                    self.prepared[i] = false;
                }
            }
        }
    }
}

impl Drop for MixerOut {
    fn drop(&mut self) {
        self.reset();
        unsafe {
            let _ = waveOutClose(self.output);
        }
    }
}

fn sender() -> &'static mpsc::Sender<Cmd> {
    static TX: OnceLock<mpsc::Sender<Cmd>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let _ = std::thread::Builder::new().name("v-game-audio".into()).spawn(move || {
            let mut out = MixerOut::open();
            let mut loops: Vec<LoopVoice> = Vec::new();
            let mut onces: Vec<OnceVoice> = Vec::new();
            let mut volume: u8 = 0;

            loop {
                if loops.is_empty() && onces.is_empty() {
                    let Ok(cmd) = rx.recv() else { break; };
                    handle_cmd(cmd, &mut loops, &mut onces, &mut volume, &mut out);
                    while let Ok(cmd) = rx.try_recv() {
                        handle_cmd(cmd, &mut loops, &mut onces, &mut volume, &mut out);
                    }
                    continue;
                }

                while let Ok(cmd) = rx.try_recv() {
                    handle_cmd(cmd, &mut loops, &mut onces, &mut volume, &mut out);
                }

                if loops.is_empty() && onces.is_empty() {
                    continue;
                }

                if out.is_none() {
                    out = MixerOut::open();
                }
                let Some(m) = out.as_mut() else {
                    loops.clear();
                    onces.clear();
                    continue;
                };

                if let Some(slot) = m.next_free_slot() {
                    let master = if volume == 0 { 0.0 } else { f32::from(volume) / 100.0 };
                    let buf = &mut m.buffers[slot];
                    for sample in buf.iter_mut() {
                        let mut acc = 0.0_f32;
                        for lv in loops.iter_mut() {
                            let bytes = pcm_bytes(lv.kind);
                            let len = sample_len(bytes);
                            if len > 0 {
                                acc += sample_at(bytes, lv.pos) * lv.gain;
                                lv.pos += 1;
                                if lv.pos >= len {
                                    lv.pos = 0;
                                }
                            }
                        }
                        for ov in onces.iter_mut() {
                            let bytes = pcm_bytes(ov.kind);
                            let len = sample_len(bytes);
                            if ov.pos < len {
                                acc += sample_at(bytes, ov.pos) * ov.gain;
                                ov.pos += 1;
                            }
                        }
                        *sample = (acc * master).clamp(i16::MIN as f32, i16::MAX as f32) as i16;
                    }
                    onces.retain(|ov| ov.pos < sample_len(pcm_bytes(ov.kind)));
                    m.write_slot(slot);
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
        });
        tx
    })
}

fn handle_cmd(
    cmd: Cmd,
    loops: &mut Vec<LoopVoice>,
    onces: &mut Vec<OnceVoice>,
    volume: &mut u8,
    out: &mut Option<MixerOut>,
) {
    match cmd {
        Cmd::PlayOnce(kind, vol) => {
            *volume = vol;
            if vol > 0 {
                onces.push(OnceVoice { kind, pos: 0, gain: 0.40 });
            }
        }
        Cmd::SyncLoops { siren, power, munch, volume: vol } => {
            *volume = vol;
            if vol == 0 {
                loops.clear();
                return;
            }
            let mut desired: Vec<(VSound, f32)> = Vec::with_capacity(2);
            if power {
                desired.push((VSound::Power, 0.12));
            } else if siren {
                desired.push((VSound::Siren, 0.12));
            }
            if munch {
                desired.push((VSound::Munch, 0.25));
            }
            loops.retain(|lv| desired.iter().any(|(k, _)| *k == lv.kind));
            for (k, gain) in desired {
                if !loops.iter().any(|lv| lv.kind == k) {
                    loops.push(LoopVoice { kind: k, pos: 0, gain });
                }
            }
        }
        Cmd::StopAll => {
            loops.clear();
            onces.clear();
            if let Some(m) = out.as_mut() {
                m.reset();
            }
        }
    }
}

pub(super) fn play_once(kind: VSound, volume: u8) {
    let _ = sender().send(Cmd::PlayOnce(kind, volume));
}

pub(super) fn sync_loops(siren: bool, power: bool, munch: bool, volume: u8) {
    let _ = sender().send(Cmd::SyncLoops { siren, power, munch, volume });
}

pub(super) fn stop_all() {
    let _ = sender().send(Cmd::StopAll);
}
