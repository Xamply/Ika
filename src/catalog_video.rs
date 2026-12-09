//! Catalog clips as H.264, decoded by the GPU's video engine on wgpu's own
//! D3D12 device. Each clip (about 0.5 MB) is read once when its card becomes
//! visible and kept compressed in RAM while it stays visible; playback never
//! touches the disk. One decoder serves every card: each decode passes only
//! the clip's previous picture as reference, which keeps cards independent.
//! A copy queue then moves each new frame into plain R8 (luma) and RG8
//! (chroma) arrays the panel shader samples; nothing goes through the CPU.
//! The copy exists because NVIDIA drivers return wrong texels when a shader
//! indexes any array layer other than 0 of an NV12 view, while copies are
//! exact (checked against FFmpeg in `scratch/clipbench`).
//!
//! Clips must be `ref=1` without B-frames (see `bridge/catalog.py`), so frames
//! come out in order: three decode surfaces per card (reference, target and
//! one being copied) and two display layers (shown and being written).
mod h264;

use crate::wallpapers::{PosterKey, ROWS};
use h264::{Clip, PicParams, Poc, ShortSlice};
use std::{
    collections::HashMap,
    mem::{ManuallyDrop, size_of},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Graphics::{
            Direct3D12::*,
            Dxgi::Common::{
                DXGI_FORMAT_NV12, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM, DXGI_RATIONAL,
                DXGI_SAMPLE_DESC,
            },
        },
        Media::MediaFoundation::*,
        System::Threading::{CreateEventW, INFINITE, WaitForSingleObject},
    },
    core::Interface,
};

/// Written by `bridge/catalog.py` (`encode_clip`): raw H.264 Annex B.
pub const EXTENSION: &str = "h264";
const WIDTH: u32 = 512;
const HEIGHT: u32 = 352;
const SURFACES: u32 = 3;
const LAYERS: u32 = ROWS as u32 * SURFACES;
/// Display layers per card: one shown while the next one is copied.
const DISPLAY: u32 = 2;
/// Decode submissions in flight.
const RING: usize = 2;
/// Decode at most one tick ahead of the panel.
const AHEAD: u64 = 1;
const MISSING_RETRY: Duration = Duration::from_secs(1);
const INVALID_RETRY: Duration = Duration::from_secs(30);
const NONE: u8 = u8::MAX;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy)]
struct Batch {
    tick: u64,
    keys: [PosterKey; ROWS],
    /// Display layer for each key, or `NONE`.
    layers: [u8; ROWS],
    /// Sequence number: copy fence value once these layers are written.
    fence: u64,
}

struct Mailbox {
    stopped: bool,
    keys: [PosterKey; ROWS],
    tick: u64,
    defer_new: bool,
    batches: Vec<Batch>,
    /// Highest fence value of a decoded batch discarded before display; must
    /// still be signaled on `retired` so `copy_queue` never deadlocks.
    discarded_fence: u64,
    /// Visible keys without a playable H.264 clip.
    absent: Vec<PosterKey>,
}

type Mail = Arc<(Mutex<Mailbox>, Condvar)>;

struct Upload {
    buffer: ID3D12Resource,
    data: *mut u8,
    size: u64,
}

struct Card {
    clip: Clip,
    slot: u32,
    poc: Poc,
    decoded: u32,
}

struct WorkItem {
    target: u32,
    params: PicParams,
    slice_range: (usize, usize),
    refs: [u32; 2],
    ref_count: usize,
    offset: u64,
    size: u64,
}

/// D3D12 objects used by the decode thread.
struct Decoder {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    list: ID3D12VideoDecodeCommandList,
    allocators: Vec<ID3D12CommandAllocator>,
    uploads: Vec<Option<Upload>>,
    in_flight: [u64; RING],
    decoder: ID3D12VideoDecoder,
    heap: ID3D12VideoDecoderHeap,
    surfaces: ID3D12Resource,
    fence: ID3D12Fence,
    value: u64,
    copy_queue: ID3D12CommandQueue,
    copy_list: ID3D12GraphicsCommandList,
    copy_allocators: Vec<ID3D12CommandAllocator>,
    copied: ID3D12Fence,
    luma: ID3D12Resource,
    chroma: ID3D12Resource,
    /// Render queue: batch values the panel no longer draws.
    retired: ID3D12Fence,
    event: HANDLE,
    status: u32,
    submits: usize,
    before: Vec<D3D12_RESOURCE_BARRIER>,
    after: Vec<D3D12_RESOURCE_BARRIER>,
    slices_scratch: Vec<ShortSlice>,
    frame_slices: Vec<ShortSlice>,
    work: Vec<WorkItem>,
}

// SAFETY: D3D12 objects are free-threaded; the mapped upload pointers are
// only used by the thread that owns this decoder.
unsafe impl Send for Decoder {}

fn configuration() -> D3D12_VIDEO_DECODE_CONFIGURATION {
    D3D12_VIDEO_DECODE_CONFIGURATION {
        DecodeProfile: D3D12_VIDEO_DECODE_PROFILE_H264,
        BitstreamEncryption: D3D12_BITSTREAM_ENCRYPTION_TYPE_NONE,
        InterlaceType: D3D12_VIDEO_FRAME_CODED_INTERLACE_TYPE_NONE,
    }
}

fn transition(
    resource: &ID3D12Resource,
    subresource: u32,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // Borrowed: the barrier never releases it.
                pResource: unsafe { std::mem::transmute_copy(resource) },
                Subresource: subresource,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

fn borrowed(resource: &ID3D12Resource) -> ManuallyDrop<Option<ID3D12Resource>> {
    unsafe { std::mem::transmute_copy(resource) }
}

impl Decoder {
    fn new(
        device: ID3D12Device,
        surfaces: ID3D12Resource,
        [luma, chroma]: [ID3D12Resource; 2],
        retired: ID3D12Fence,
    ) -> Result<Self> {
        unsafe {
            let video: ID3D12VideoDevice = device.cast()?;
            let config = configuration();
            let mut support = D3D12_FEATURE_DATA_VIDEO_DECODE_SUPPORT {
                Configuration: config,
                Width: WIDTH,
                Height: HEIGHT,
                DecodeFormat: DXGI_FORMAT_NV12,
                FrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
                ..Default::default()
            };
            video.CheckFeatureSupport(
                D3D12_FEATURE_VIDEO_DECODE_SUPPORT,
                (&raw mut support).cast(),
                size_of::<D3D12_FEATURE_DATA_VIDEO_DECODE_SUPPORT>() as u32,
            )?;
            if !support.SupportFlags.contains(D3D12_VIDEO_DECODE_SUPPORT_FLAG_SUPPORTED) {
                return Err("La GPU no decodifica H.264 con D3D12".into());
            }
            if support
                .ConfigurationFlags
                .contains(D3D12_VIDEO_DECODE_CONFIGURATION_FLAG_REFERENCE_ONLY_ALLOCATIONS_REQUIRED)
            {
                return Err("La GPU requiere superficies de referencia aparte".into());
            }
            let decoder: ID3D12VideoDecoder =
                video.CreateVideoDecoder(&D3D12_VIDEO_DECODER_DESC { NodeMask: 0, Configuration: config })?;
            // Each decode lists only the reference and the target picture.
            let heap: ID3D12VideoDecoderHeap = video.CreateVideoDecoderHeap(&D3D12_VIDEO_DECODER_HEAP_DESC {
                NodeMask: 0,
                Configuration: config,
                DecodeWidth: WIDTH,
                DecodeHeight: HEIGHT,
                Format: DXGI_FORMAT_NV12,
                FrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
                BitRate: 0,
                MaxDecodePictureBufferCount: SURFACES,
            })?;
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_VIDEO_DECODE,
                ..Default::default()
            })?;
            let allocators = (0..RING)
                .map(|_| device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_VIDEO_DECODE))
                .collect::<windows::core::Result<Vec<ID3D12CommandAllocator>>>()?;
            let list: ID3D12VideoDecodeCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_VIDEO_DECODE, &allocators[0], None)?;
            list.Close()?;
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            let copy_queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_COPY,
                ..Default::default()
            })?;
            let copy_allocators = (0..RING)
                .map(|_| device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY))
                .collect::<windows::core::Result<Vec<ID3D12CommandAllocator>>>()?;
            let copy_list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &copy_allocators[0], None)?;
            copy_list.Close()?;
            let copied: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            Ok(Self {
                device,
                queue,
                list,
                allocators,
                uploads: (0..RING).map(|_| None).collect(),
                in_flight: [0; RING],
                decoder,
                heap,
                surfaces,
                fence,
                value: 0,
                copy_queue,
                copy_list,
                copy_allocators,
                copied,
                luma,
                chroma,
                retired,
                event: CreateEventW(None, false, false, None)?,
                status: 0,
                submits: 0,
                before: Vec::with_capacity(ROWS * 4),
                after: Vec::with_capacity(ROWS * 4),
                slices_scratch: Vec::with_capacity(4),
                frame_slices: Vec::with_capacity(ROWS * 2),
                work: Vec::with_capacity(ROWS),
            })
        }
    }

    fn wait(&self, value: u64) {
        unsafe {
            if self.copied.GetCompletedValue() < value
                && self.copied.SetEventOnCompletion(value, self.event).is_ok()
            {
                WaitForSingleObject(self.event, INFINITE);
            }
        }
    }

    fn upload(&mut self, slot: usize, size: u64) -> Result<*mut u8> {
        if let Some(upload) = &self.uploads[slot]
            && upload.size >= size
        {
            return Ok(upload.data);
        }
        let size = size.next_power_of_two().max(256 << 10);
        let mut buffer: Option<ID3D12Resource> = None;
        unsafe {
            self.device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: size,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_GENERIC_READ,
                None,
                &mut buffer,
            )?;
            let buffer = buffer.ok_or("Sin búfer de subida")?;
            let mut data = std::ptr::null_mut();
            buffer.Map(0, Some(&D3D12_RANGE::default()), Some(&mut data))?;
            let data = data.cast::<u8>();
            self.uploads[slot] = Some(Upload { buffer, data, size });
            Ok(data)
        }
    }

    /// Decodes one frame of every card and copies it to display layer
    /// `slot * DISPLAY + value % DISPLAY`. Returns the batch value.
    fn decode(&mut self, cards: &mut [&mut Card]) -> Result<u64> {
        let slot = self.submits % RING;
        self.submits += 1;
        self.wait(self.in_flight[slot]);
        let needed: u64 = cards
            .iter()
            .map(|card| {
                let len = card.clip.frame_len(card.poc.next) as u64;
                (len + 128).next_multiple_of(256)
            })
            .sum();
        let data = self.upload(slot, needed)?;
        let buffer = self.uploads[slot].as_ref().expect("upload buffer").buffer.clone();
        unsafe {
            self.allocators[slot].Reset()?;
            self.list.Reset(&self.allocators[slot])?;
            let surfaces = &self.surfaces;
            self.before.clear();
            self.after.clear();
            self.frame_slices.clear();
            self.work.clear();
            let mut offset = 0u64;
            for card in cards.iter_mut() {
                let target = card.slot * SURFACES + card.decoded % SURFACES;
                let reference = card.poc.reference.map(|(layer, ..)| u32::from(layer));
                self.status = self.status.wrapping_add(1).max(1);
                let (mut params, poc) = card.poc.pic_params(&card.clip, target as u8, self.status);
                let (written, _pad) = card.clip.write_frame(
                    card.poc.next,
                    data.add(offset as usize),
                    &mut self.slices_scratch,
                );
                let slice_start = self.frame_slices.len();
                self.frame_slices.extend_from_slice(&self.slices_scratch);
                let slice_end = self.frame_slices.len();
                let size = written as u64;
                // Reference list: [reference, target]; DXVA indices point into it.
                let mut refs = [0u32; 2];
                let mut ref_count = 0usize;
                if let Some(reference) = reference {
                    refs[ref_count] = reference;
                    ref_count += 1;
                    params.ref_frame_list[0] = 0;
                }
                refs[ref_count] = target;
                ref_count += 1;
                params.curr_pic = (ref_count - 1) as u8;
                for plane in 0..2 {
                    let sub = |layer: u32| layer + plane * LAYERS;
                    self.before.push(transition(surfaces, sub(target), D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_VIDEO_DECODE_WRITE));
                    self.after.push(transition(surfaces, sub(target), D3D12_RESOURCE_STATE_VIDEO_DECODE_WRITE, D3D12_RESOURCE_STATE_COMMON));
                    if let Some(reference) = reference {
                        self.before.push(transition(surfaces, sub(reference), D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_VIDEO_DECODE_READ));
                        self.after.push(transition(surfaces, sub(reference), D3D12_RESOURCE_STATE_VIDEO_DECODE_READ, D3D12_RESOURCE_STATE_COMMON));
                    }
                }
                self.work.push(WorkItem {
                    target,
                    params,
                    slice_range: (slice_start, slice_end),
                    refs,
                    ref_count,
                    offset,
                    size,
                });
                card.poc.done(&card.clip, target as u8, poc);
                card.decoded = card.decoded.wrapping_add(1);
                offset += size.next_multiple_of(256);
            }
            self.list.ResourceBarrier(&self.before);
            let mut textures: [Option<ID3D12Resource>; 2] = [Some(surfaces.clone()), Some(surfaces.clone())];
            let mut heaps: [Option<ID3D12VideoDecoderHeap>; 2] = [None, None];
            for item in &mut self.work {
                let slices = &self.frame_slices[item.slice_range.0..item.slice_range.1];
                let mut input = D3D12_VIDEO_DECODE_INPUT_STREAM_ARGUMENTS::default();
                let arguments = [
                    (D3D12_VIDEO_DECODE_ARGUMENT_TYPE_PICTURE_PARAMETERS, h264::bytes_of(&item.params)),
                    (D3D12_VIDEO_DECODE_ARGUMENT_TYPE_INVERSE_QUANTIZATION_MATRIX, &h264::QMATRIX[..]),
                    (D3D12_VIDEO_DECODE_ARGUMENT_TYPE_SLICE_CONTROL, h264::slice_bytes(slices)),
                ];
                input.NumFrameArguments = arguments.len() as u32;
                for (i, (kind, bytes)) in arguments.iter().enumerate() {
                    input.FrameArguments[i] = D3D12_VIDEO_DECODE_FRAME_ARGUMENT {
                        Type: *kind,
                        Size: bytes.len() as u32,
                        pData: bytes.as_ptr() as *mut _,
                    };
                }
                input.ReferenceFrames = D3D12_VIDEO_DECODE_REFERENCE_FRAMES {
                    NumTexture2Ds: item.ref_count as u32,
                    ppTexture2Ds: textures.as_mut_ptr(),
                    pSubresources: item.refs.as_mut_ptr(),
                    ppHeaps: heaps.as_mut_ptr(),
                };
                input.CompressedBitstream = D3D12_VIDEO_DECODE_COMPRESSED_BITSTREAM {
                    pBuffer: borrowed(&buffer),
                    Offset: item.offset,
                    Size: item.size,
                };
                input.pHeap = std::mem::transmute_copy(&self.heap);
                let output = D3D12_VIDEO_DECODE_OUTPUT_STREAM_ARGUMENTS {
                    pOutputTexture2D: borrowed(surfaces),
                    OutputSubresource: item.target,
                    ..Default::default()
                };
                self.list.DecodeFrame(&self.decoder, &output, &input);
            }
            self.list.ResourceBarrier(&self.after);
            self.list.Close()?;
            let value = self.value + 1;
            // A decode surface is rewritten three batches later; its copy
            // (two batches earlier at most) must be finished.
            if value > 2 {
                self.queue.Wait(&self.copied, value - 2)?;
            }
            self.queue.ExecuteCommandLists(&[Some(self.list.cast()?)]);
            self.queue.Signal(&self.fence, value)?;

            self.copy_allocators[slot].Reset()?;
            self.copy_list.Reset(&self.copy_allocators[slot], None)?;
            let layer = |card: &Card| card.slot * DISPLAY + (value % u64::from(DISPLAY)) as u32;
            for card in cards.iter() {
                let Some((surface, ..)) = card.poc.reference else { continue };
                for (plane, target) in [(0, &self.luma), (1, &self.chroma)] {
                    let location = |resource: &ID3D12Resource, index| D3D12_TEXTURE_COPY_LOCATION {
                        pResource: borrowed(resource),
                        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: index },
                    };
                    self.copy_list.CopyTextureRegion(
                        &location(target, layer(card)),
                        0,
                        0,
                        0,
                        &location(&self.surfaces, u32::from(surface) + plane * LAYERS),
                        None,
                    );
                }
            }
            self.copy_list.Close()?;
            self.copy_queue.Wait(&self.fence, value)?;
            // The panel stopped drawing the batch that used these layers.
            if value > u64::from(DISPLAY) {
                self.copy_queue.Wait(&self.retired, value - u64::from(DISPLAY))?;
            }
            self.copy_queue.ExecuteCommandLists(&[Some(self.copy_list.cast()?)]);
            self.copy_queue.Signal(&self.copied, value)?;
            self.value = value;
        }
        self.in_flight[slot] = self.value;
        Ok(self.value)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        self.wait(self.value);
        unsafe {
            let _ = CloseHandle(self.event);
        }
    }
}

fn load(path: &std::path::Path) -> std::result::Result<Clip, bool> {
    h264::open_mapped(path, WIDTH, HEIGHT)
}

fn stream(folder: PathBuf, mail: Mail, mut decoder: Decoder) {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
    };
    // Low I/O priority while reading clips on a cold cache.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
    let (lock, wake) = &*mail;
    let mut cards = HashMap::<PosterKey, Card>::new();
    let mut retry = HashMap::<PosterKey, Instant>::new();
    let mut last_keys = [PosterKey::EMPTY; ROWS];
    let mut last_defer = false;
    let mut last_tick: Option<u64> = None;
    loop {
        let (keys, tick, defer_new) = {
            let mut state = lock.lock().unwrap();
            loop {
                if state.stopped {
                    return;
                }
                let changed = state.keys != last_keys || (last_defer && !state.defer_new);
                let next = if changed {
                    state.tick
                } else {
                    last_tick.map_or(state.tick, |tick| state.tick.max(tick + 1))
                };
                if next <= state.tick + AHEAD && state.keys.iter().any(|&key| key != PosterKey::EMPTY) {
                    break (state.keys, next, state.defer_new);
                }
                if changed {
                    // Every card left: release the clips now.
                    cards.clear();
                    cards.shrink_to_fit();
                    last_keys = state.keys;
                    last_defer = state.defer_new;
                    last_tick = None;
                }
                state = wake.wait(state).unwrap();
            }
        };
        let now = Instant::now();
        cards.retain(|key, _| keys.contains(key));
        retry.retain(|key, _| keys.contains(key));
        let mut used_slots = cards.values().fold(0u32, |mask, card| mask | (1u32 << card.slot));
        let mut absent = Vec::new();
        for &key in &keys {
            let Some(id) = key.as_str() else { continue };
            if cards.contains_key(&key) {
                continue;
            }
            if retry.get(&key).is_some_and(|&at| now < at) {
                absent.push(key);
                continue;
            }
            if defer_new {
                continue;
            }
            match load(&folder.join(format!("{id}.{EXTENSION}"))) {
                Ok(clip) => {
                    let slot = (0..ROWS as u32)
                        .find(|&slot| used_slots & (1u32 << slot) == 0)
                        .expect("free slot");
                    used_slots |= 1u32 << slot;
                    retry.remove(&key);
                    // A newly visible card starts at its first frame.
                    cards.insert(key, Card { clip, slot, poc: Poc::default(), decoded: 0 });
                }
                Err(invalid) => {
                    retry.insert(key, now + if invalid { INVALID_RETRY } else { MISSING_RETRY });
                    absent.push(key);
                }
            }
        }
        let mut layers = [NONE; ROWS];
        let mut fence = 0;
        if !cards.is_empty() {
            let mut playing: Vec<&mut Card> = cards.values_mut().collect();
            match decoder.decode(&mut playing) {
                Ok(value) => fence = value,
                Err(error) => {
                    eprintln!("Clips del catálogo: {error}");
                    lock.lock().unwrap().stopped = true;
                    return;
                }
            }
            for (i, key) in keys.iter().enumerate() {
                if let Some(card) = cards.get(key) {
                    layers[i] = (card.slot * DISPLAY + (fence % u64::from(DISPLAY)) as u32) as u8;
                }
            }
        }
        last_keys = keys;
        last_defer = defer_new;
        last_tick = Some(tick);
        let mut state = lock.lock().unwrap();
        state.absent = absent;
        if state.keys == keys {
            if state.batches.len() > AHEAD as usize + 1 {
                let evicted = state.batches.remove(0);
                state.discarded_fence = state.discarded_fence.max(evicted.fence);
            }
            state.batches.push(Batch { tick, keys, layers, fence });
        } else if fence > 0 {
            state.discarded_fence = state.discarded_fence.max(fence);
        }
    }
}

pub struct VideoClips {
    _textures: [wgpu::Texture; 2],
    pub luma: wgpu::TextureView,
    pub chroma: wgpu::TextureView,
    mail: Mail,
    queue: ID3D12CommandQueue,
    retired: ID3D12Fence,
    copied: ID3D12Fence,
    shown: Option<Batch>,
    last_retired: u64,
    keys: [PosterKey; ROWS],
    tick: u64,
    absent: Vec<PosterKey>,
}

impl VideoClips {
    pub fn open(device: &wgpu::Device, folder: PathBuf) -> Result<Self> {
        let (raw, queue) = unsafe {
            let hal = device.as_hal::<wgpu::hal::api::Dx12>().ok_or("La GPU no es DX12")?;
            (hal.raw_device().clone(), hal.raw_queue().clone())
        };
        // Simultaneous access: these decay to COMMON after each queue, so the
        // video, copy and render queues share them without state tracking.
        let texture = |format, width: u32, height: u32, layers: u32| -> Result<ID3D12Resource> {
            let mut resource: Option<ID3D12Resource> = None;
            unsafe {
                raw.CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &D3D12_RESOURCE_DESC {
                        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                        Width: u64::from(width),
                        Height: height,
                        DepthOrArraySize: layers as u16,
                        MipLevels: 1,
                        Format: format,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
                        Flags: D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
                        ..Default::default()
                    },
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                    &mut resource,
                )?;
            }
            Ok(resource.ok_or("Sin textura de vídeo")?)
        };
        let display = ROWS as u32 * DISPLAY;
        let surfaces = texture(DXGI_FORMAT_NV12, WIDTH, HEIGHT, LAYERS)?;
        let luma = texture(DXGI_FORMAT_R8_UNORM, WIDTH, HEIGHT, display)?;
        let chroma = texture(DXGI_FORMAT_R8G8_UNORM, WIDTH / 2, HEIGHT / 2, display)?;
        let retired: ID3D12Fence = unsafe { raw.CreateFence(0, D3D12_FENCE_FLAG_NONE)? };
        let decoder = Decoder::new(raw, surfaces, [luma.clone(), chroma.clone()], retired.clone())?;
        let copied = decoder.copied.clone();
        let import = |resource: ID3D12Resource, format, width, height| {
            let size = wgpu::Extent3d { width, height, depth_or_array_layers: display };
            let texture = unsafe {
                let hal = wgpu::hal::dx12::Device::texture_from_raw(
                    resource,
                    format,
                    wgpu::TextureDimension::D2,
                    size,
                    1,
                    1,
                );
                device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
                    hal,
                    &wgpu::TextureDescriptor {
                        label: Some("Catalog clips decoded by the GPU"),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                )
            };
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });
            (texture, view)
        };
        let (luma_texture, luma) = import(luma, wgpu::TextureFormat::R8Unorm, WIDTH, HEIGHT);
        let (chroma_texture, chroma) = import(chroma, wgpu::TextureFormat::Rg8Unorm, WIDTH / 2, HEIGHT / 2);
        let mail = Arc::new((
            Mutex::new(Mailbox {
                stopped: false,
                keys: [PosterKey::EMPTY; ROWS],
                tick: 0,
                defer_new: false,
                batches: Vec::new(),
                discarded_fence: 0,
                absent: Vec::new(),
            }),
            Condvar::new(),
        ));
        let worker = mail.clone();
        std::thread::Builder::new()
            .name("ika-catalog-video".into())
            .stack_size(4 * 1024 * 1024)
            .spawn(move || stream(folder, worker, decoder))?;
        Ok(Self {
            _textures: [luma_texture, chroma_texture],
            luma,
            chroma,
            mail,
            queue,
            retired,
            copied,
            shown: None,
            last_retired: 0,
            keys: [PosterKey::EMPTY; ROWS],
            tick: u64::MAX,
            absent: Vec::new(),
        })
    }

    /// Call before drawing a frame. Requests `tick` for `keys` and shows the
    /// newest decoded frame that isn't ahead of it.
    pub fn upload(&mut self, keys: &[PosterKey; ROWS], tick: u64, defer_new: bool) -> bool {
        let (lock, wake) = &*self.mail;
        let Ok(mut state) = lock.try_lock() else {
            return true;
        };
        if state.stopped {
            return false;
        }
        let settled = state.defer_new && !defer_new;
        state.defer_new = defer_new;
        if settled || state.keys != *keys || state.tick != tick || self.keys != *keys || self.tick != tick {
            if state.keys != *keys {
                let mut discarded = state.discarded_fence;
                for batch in state.batches.drain(..) {
                    discarded = discarded.max(batch.fence);
                }
                state.discarded_fence = discarded;
                state.keys = *keys;
            }
            state.tick = tick;
            self.keys = *keys;
            self.tick = tick;
            wake.notify_one();
        }
        self.absent.clone_from(&state.absent);
        let mut retire_to = state.discarded_fence;
        let picked = state.batches.iter().rposition(|batch| batch.tick <= tick).map(|i| {
            let batch = state.batches[i];
            for skipped in state.batches.drain(..i) {
                retire_to = retire_to.max(skipped.fence);
            }
            state.batches.remove(0);
            batch
        });
        drop(state);
        if let Some(batch) = picked
            && self.shown.is_none_or(|shown| shown.fence < batch.fence)
        {
            if batch.fence > 0 {
                retire_to = retire_to.max(batch.fence - 1);
                if retire_to > self.last_retired {
                    unsafe {
                        // Frames submitted so far drew older batches; their
                        // layers may be rewritten.
                        let _ = self.queue.Signal(&self.retired, retire_to);
                    }
                    self.last_retired = retire_to;
                }
                unsafe {
                    // This frame waits on the GPU for the copy; the CPU never does.
                    let _ = self.queue.Wait(&self.copied, batch.fence);
                }
            } else if retire_to > self.last_retired {
                unsafe {
                    let _ = self.queue.Signal(&self.retired, retire_to);
                }
                self.last_retired = retire_to;
            }
            self.shown = Some(batch);
        } else if retire_to > self.last_retired {
            unsafe {
                let _ = self.queue.Signal(&self.retired, retire_to);
            }
            self.last_retired = retire_to;
        }
        // A card that stays visible after a scroll keeps its slot, so the
        // previous batch still shows it until the new one is copied.
        true
    }

    pub fn layer(&self, key: PosterKey) -> Option<u32> {
        let shown = self.shown.as_ref()?;
        let i = shown.keys.iter().position(|&candidate| candidate == key)?;
        (key != PosterKey::EMPTY && shown.layers[i] != NONE).then(|| u32::from(shown.layers[i]))
    }

    /// The card has no playable H.264 clip (yet).
    pub fn absent(&self, key: PosterKey) -> bool {
        self.absent.contains(&key)
    }

    pub fn frame(&self) -> Option<u64> {
        self.shown.map(|shown| shown.tick)
    }

    /// True once at least one GPU decode batch has finished (so one-time driver
    /// init pages can be trimmed without hurting subsequent playback).
    pub fn warmed(&self) -> bool {
        self.shown.is_some_and(|shown| shown.fence > 0)
    }
}

impl Drop for VideoClips {
    fn drop(&mut self) {
        let (lock, wake) = &*self.mail;
        lock.lock().unwrap().stopped = true;
        wake.notify_one();
        // Release copies still waiting for the panel, so the decoder thread
        // can finish its work and exit.
        let _ = unsafe { self.queue.Signal(&self.retired, u64::MAX) };
    }
}

#[cfg(test)]
mod gpu_tests {
    use super::*;
    use crate::catalog_clips::CatalogClips;
    use windows::Win32::System::{
        ProcessStatus::{EmptyWorkingSet, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
        Threading::GetCurrentProcess,
    };

    fn priv_ws_mib() -> f64 {
        let mut c = PROCESS_MEMORY_COUNTERS_EX2::default();
        c.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        unsafe {
            let _ = K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&mut c as *mut PROCESS_MEMORY_COUNTERS_EX2).cast(),
                c.cb,
            );
        }
        c.PrivateWorkingSetSize as f64 / 1048576.0
    }

    fn scan_clips(dir: &std::path::Path, wanted_ext: &str) -> Vec<PosterKey> {
        let mut keys = Vec::new();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return keys;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let Some(ext) = path.extension().and_then(|s| s.to_str()) else { continue };
            if ext == wanted_ext && stem.len() == 24 && stem.bytes().all(|b| b.is_ascii_hexdigit()) {
                let mut arr = [0u8; 24];
                arr.copy_from_slice(stem.as_bytes());
                // SAFETY: `PosterKey` is `#[repr(transparent)]` or single-field `[u8; 24]` hex.
                let key = unsafe { std::mem::transmute::<[u8; 24], PosterKey>(arr) };
                keys.push(key);
            }
        }
        keys
    }

    #[test]
    #[ignore]
    fn gpu_scroll_advances_frames_and_bounds_ram() {
        let local = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap());
        let clips_dir = local.join("IkaNative\\wallpapers\\clips-hd-v1");
        let h264_keys = scan_clips(&clips_dir, "h264");
        let ikc_keys = scan_clips(&clips_dir, "ikc");
        assert!(h264_keys.len() >= 25, "expected local h264 clips");

        let mut opts = wgpu::InstanceDescriptor::new_without_display_handle();
        opts.backends = wgpu::Backends::DX12;
        let instance = wgpu::Instance::new(opts);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .unwrap();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: wgpu::Features::TEXTURE_COMPRESSION_BC
                | (adapter.features() & wgpu::Features::TEXTURE_FORMAT_NV12),
            memory_hints: wgpu::MemoryHints::Manual {
                suballocated_device_memory_block_size: (8 * 1024 * 1024)..(8 * 1024 * 1024),
            },
            ..Default::default()
        }))
        .unwrap();

        // 1. Verify H.264 playback advances monotonically across rapid key changes (no retired fence deadlock)
        let mut video = VideoClips::open(&device, clips_dir.clone()).unwrap();
        let mut tick = 0u64;
        let mut last_frame = 0u64;
        let mut advances = 0u32;
        let mut saw_layer = false;
        let mut warmed = false;
        for step in 0..120u64 {
            let offset = ((step / 4) as usize * 5) % h264_keys.len();
            let mut keys = [PosterKey::EMPTY; ROWS];
            for (i, k) in h264_keys.iter().cycle().skip(offset).take(25).enumerate() {
                keys[i] = *k;
            }
            assert!(video.upload(&keys, tick, false));
            queue.submit([]);
            std::thread::sleep(Duration::from_millis(10));
            if let Some(f) = video.frame() {
                assert!(f >= last_frame, "frame regressed: {f} < {last_frame}");
                if f > last_frame {
                    advances += 1;
                    last_frame = f;
                }
            }
            if video.layer(keys[0]).is_some() {
                saw_layer = true;
            }
            if !warmed && video.warmed() {
                warmed = true;
                unsafe {
                    let _ = EmptyWorkingSet(GetCurrentProcess());
                }
            }
            tick += 1;
        }
        assert!(warmed, "VideoClips never warmed up");
        assert!(saw_layer, "VideoClips never produced a display layer");
        assert!(advances >= 50, "expected >= 50 H.264 frame advances across rapid scroll, got {advances}");
        let ws_after_h264 = priv_ws_mib();
        println!(
            "H.264 scroll ok: advances={advances}, last_frame={last_frame}, PrivWS={ws_after_h264:.1} MiB"
        );
        drop(video);
        std::thread::sleep(Duration::from_millis(100));

        // 2. Verify legacy .ikc GPU window cache playback advances frames
        if !ikc_keys.is_empty() {
            let mut legacy = CatalogClips::open(&device, clips_dir.clone()).unwrap();
            let mut keys = [PosterKey::EMPTY; ROWS];
            for (i, k) in ikc_keys.iter().take(15).enumerate() {
                keys[i] = *k;
            }
            let mut ikc_last = 0u64;
            let mut ikc_advances = 0u32;
            let mut ikc_layer = false;
            for _ in 0..60 {
                let _ = legacy.upload(&device, &queue, &keys, tick, false);
                queue.submit([]);
                std::thread::sleep(Duration::from_millis(16));
                if let Some(f) = legacy.frame() {
                    if f > ikc_last {
                        ikc_advances += 1;
                        ikc_last = f;
                    }
                }
                if legacy.layer(keys[0]).is_some() {
                    ikc_layer = true;
                }
                tick += 1;
            }
            assert!(ikc_layer, "CatalogClips never produced a display layer");
            assert!(ikc_advances >= 10, "expected >= 10 .ikc frame advances, got {ikc_advances}");
            let ws_after_ikc = priv_ws_mib();
            println!(
                "Legacy .ikc ok: advances={ikc_advances}, last_frame={ikc_last}, PrivWS={ws_after_ikc:.1} MiB"
            );
            drop(legacy);
        }
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(1)),
        });
        println!("After cleanup PrivWS={:.1} MiB", priv_ws_mib());
    }
}
