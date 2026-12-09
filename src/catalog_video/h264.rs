//! Just enough H.264 to drive a DXVA decoder for catalog clips: Annex B NAL
//! units, SPS/PPS fields the picture parameters need, and frame order for
//! streams with one reference frame and no B-frames (`pic_order_cnt_type` 2).
//! The driver parses slice headers itself (DXVA "short" slices).
use std::{mem::size_of, path::Path};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::Memory::{
        CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
        PAGE_READONLY, UnmapViewOfFile,
    },
};

const FLAG_IDR: u8 = 1;
const FLAG_INTRA: u8 = 2;

pub struct MappedFile {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

// SAFETY: Read-only view of an immutable file mapping; safe to read or unmap on another thread.
unsafe impl Send for MappedFile {}
unsafe impl Sync for MappedFile {}

impl MappedFile {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        let file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x7) // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
            .open(path)?;
        let len = usize::try_from(file.metadata()?.len())
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
        let mapping = unsafe {
            CreateFileMappingW(
                HANDLE(file.as_raw_handle()),
                None,
                PAGE_READONLY,
                0,
                0,
                None,
            )
        }
        .map_err(std::io::Error::other)?;
        let view = unsafe { MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0) };
        unsafe {
            let _ = CloseHandle(mapping);
        }
        if view.Value.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self { view, len })
    }

    fn as_slice(&self) -> &[u8] {
        // SAFETY: `view` points to `self.len` valid read-only mapped bytes until Drop.
        unsafe { std::slice::from_raw_parts(self.view.Value.cast::<u8>(), self.len) }
    }
}

impl Drop for MappedFile {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
        }
    }
}

enum Backing {
    Mapped(MappedFile),
    #[cfg(test)]
    Owned(Box<[u8]>),
}

impl Backing {
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Mapped(mapped) => mapped.as_slice(),
            #[cfg(test)]
            Self::Owned(bytes) => bytes,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Frame {
    /// Single-slice (`slice_count == 1`): byte offset of `00 00 01 + nal` in `backing`.
    /// Multi-slice (`slice_count > 1`): start index into `Clip::extra_slices`.
    offset: u32,
    len: u32,
    frame_num: u16,
    slice_count: u8,
    flags: u8,
}

impl Frame {
    fn idr(self) -> bool {
        self.flags & FLAG_IDR != 0
    }

    fn intra(self) -> bool {
        self.flags & FLAG_INTRA != 0
    }
}

#[derive(Clone, Copy)]
struct Sps {
    chroma: u8,
    log2_frame_num: u8,
    num_ref: u8,
    width_mbs: u16,
    height_mbs: u16,
    direct_8x8: u8,
    level: u8,
}

#[derive(Clone, Copy)]
struct Pps {
    entropy: u8,
    bottom_field_poc: u8,
    l0: u8,
    l1: u8,
    weighted_pred: u8,
    weighted_bipred: u8,
    qp: i8,
    qs: i8,
    chroma_qp: i8,
    chroma_qp2: i8,
    deblocking: u8,
    constrained_intra: u8,
    redundant: u8,
    transform_8x8: u8,
}

pub struct Clip {
    sps: Sps,
    pps: Pps,
    backing: Backing,
    /// Only populated for rare multi-slice pictures (`(file_offset, len)`).
    extra_slices: Box<[(u32, u32)]>,
    pub frames: Box<[Frame]>,
}

impl Clip {
    pub fn frame_len(&self, index: usize) -> usize {
        self.frames[index].len as usize
    }

    /// Copies the picture's slice NALs + 128-byte zero padding directly into `dst`
    /// and writes DXVA short slice control into `out`. Returns `(total_bytes, pad)`.
    ///
    /// # Safety
    /// `dst` must be valid for writing `(self.frame_len(index) + 128)` bytes.
    pub unsafe fn write_frame(
        &self,
        index: usize,
        dst: *mut u8,
        out: &mut Vec<ShortSlice>,
    ) -> (usize, usize) {
        out.clear();
        let frame = self.frames[index];
        let bytes = self.backing.as_slice();
        let len = frame.len as usize;
        let pad = (128 - len % 128) % 128;
        if frame.slice_count == 1 {
            let start = frame.offset as usize;
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr().add(start), dst, len);
                std::ptr::write_bytes(dst.add(len), 0, pad);
            }
            out.push(ShortSlice { offset: 0, size: (len + pad) as u32, chopping: 0 });
        } else {
            let start = frame.offset as usize;
            let end = start + usize::from(frame.slice_count);
            let mut rel = 0usize;
            for &(file_off, slen) in &self.extra_slices[start..end] {
                let slen_usize = slen as usize;
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        bytes.as_ptr().add(file_off as usize),
                        dst.add(rel),
                        slen_usize,
                    );
                }
                out.push(ShortSlice { offset: rel as u32, size: slen, chopping: 0 });
                rel += slen_usize;
            }
            unsafe {
                std::ptr::write_bytes(dst.add(rel), 0, pad);
            }
            if let Some(last) = out.last_mut() {
                last.size += pad as u32;
            }
        }
        (len + pad, pad)
    }
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn u(&mut self, n: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..n {
            let byte = *self.data.get(self.at / 8)?;
            value = value << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(value)
    }

    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.u(1)? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some(((1u64 << zeros) - 1 + u64::from(self.u(zeros)?)) as u32)
    }

    fn se(&mut self) -> Option<i32> {
        let k = self.ue()? as i64;
        Some(if k & 1 == 1 { (k + 1) / 2 } else { -(k / 2) } as i32)
    }

    fn more_data(&self) -> bool {
        let Some(last) = self.data.iter().rposition(|&b| b != 0) else {
            return false;
        };
        self.at < last * 8 + 7 - self.data[last].trailing_zeros() as usize
    }
}

/// Removes emulation prevention bytes into a stack buffer.
fn rbsp_into(nal: &[u8], out: &mut [u8]) -> usize {
    let mut len = 0;
    let mut zeros = 0;
    for &byte in nal {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        if len < out.len() {
            out[len] = byte;
            len += 1;
        }
    }
    len
}

/// Removes emulation prevention bytes.
fn rbsp(nal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &byte in nal {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

fn find_start_code(bytes: &[u8], mut i: usize) -> Option<usize> {
    while i + 3 <= bytes.len() {
        if bytes[i] == 0 && bytes[i + 1] == 0 && bytes[i + 2] == 1 {
            return Some(i + 3);
        }
        i += 1;
    }
    None
}

fn parse_sps(r: &[u8]) -> Option<Sps> {
    let mut b = Bits { data: r, at: 8 };
    let profile = b.u(8)?;
    b.u(8)?;
    let level = b.u(8)? as u8;
    b.ue()?;
    let mut chroma = 1;
    if [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135].contains(&profile) {
        chroma = b.ue()?;
        if chroma == 3 {
            b.u(1)?;
        }
        // 8-bit only, without scaling matrices.
        if b.ue()? != 0 || b.ue()? != 0 {
            return None;
        }
        b.u(1)?;
        if b.u(1)? != 0 {
            return None;
        }
    }
    let log2_frame_num = b.ue()? + 4;
    if b.ue()? != 2 || log2_frame_num > 16 {
        return None; // POC type 2: output order equals decode order.
    }
    let num_ref = b.ue()?;
    b.u(1)?;
    let width_mbs = b.ue()? + 1;
    let height_mbs = b.ue()? + 1;
    if b.u(1)? != 1 {
        return None; // Progressive frames only.
    }
    let direct_8x8 = b.u(1)? as u8;
    (chroma == 1 && num_ref <= 1).then_some(Sps {
        chroma: chroma as u8,
        log2_frame_num: log2_frame_num as u8,
        num_ref: num_ref as u8,
        width_mbs: width_mbs as u16,
        height_mbs: height_mbs as u16,
        direct_8x8,
        level,
    })
}

fn parse_pps(r: &[u8]) -> Option<Pps> {
    let mut b = Bits { data: r, at: 8 };
    b.ue()?;
    b.ue()?;
    let entropy = b.u(1)? as u8;
    let bottom_field_poc = b.u(1)? as u8;
    if b.ue()? != 0 {
        return None; // Slice groups.
    }
    let l0 = b.ue()? as u8;
    let l1 = b.ue()? as u8;
    let weighted_pred = b.u(1)? as u8;
    let weighted_bipred = b.u(2)? as u8;
    let qp = b.se()? as i8;
    let qs = b.se()? as i8;
    let chroma_qp = b.se()? as i8;
    let deblocking = b.u(1)? as u8;
    let constrained_intra = b.u(1)? as u8;
    let redundant = b.u(1)? as u8;
    let (mut transform_8x8, mut chroma_qp2) = (0, chroma_qp);
    if b.more_data() {
        transform_8x8 = b.u(1)? as u8;
        if b.u(1)? != 0 {
            return None;
        }
        chroma_qp2 = b.se()? as i8;
    }
    Some(Pps {
        entropy,
        bottom_field_poc,
        l0,
        l1,
        weighted_pred,
        weighted_bipred,
        qp,
        qs,
        chroma_qp,
        chroma_qp2,
        deblocking,
        constrained_intra,
        redundant,
        transform_8x8,
    })
}

/// Memory-maps an Annex B `.h264` file read-only (zero private RAM copy of the
/// compressed bitstream) and indexes its frames in place.
pub fn open_mapped(path: &Path, width: u32, height: u32) -> std::result::Result<Clip, bool> {
    let mapped = MappedFile::open(path).map_err(|_| false)?;
    parse_backing(Backing::Mapped(mapped), width, height).ok_or(true)
}

#[cfg(test)]
pub fn parse(bytes: &[u8], width: u32, height: u32) -> Option<Clip> {
    parse_backing(Backing::Owned(bytes.to_vec().into_boxed_slice()), width, height)
}

/// Parses an Annex B stream in-place. Rejects streams this decoder can't play:
/// more than one reference frame, non-reference frames, B-frames or a
/// missing leading IDR.
fn parse_backing(backing: Backing, width: u32, height: u32) -> Option<Clip> {
    let bytes = backing.as_slice();
    let (mut sps, mut pps) = (None, None);
    let mut extra_slices: Vec<(u32, u32)> = Vec::new();
    let mut frames: Vec<Frame> = Vec::with_capacity(600);
    let mut next_start = find_start_code(bytes, 0);
    while let Some(start) = next_start {
        next_start = find_start_code(bytes, start);
        let mut end = next_start.map_or(bytes.len(), |next| next - 3);
        while end > start && bytes[end - 1] == 0 {
            end -= 1;
        }
        let nal = &bytes[start..end];
        let Some(&head) = nal.first() else { continue };
        match head & 31 {
            7 => sps = Some(parse_sps(&rbsp(nal))?),
            8 => pps = Some(parse_pps(&rbsp(nal))?),
            kind @ (1 | 5) => {
                let sps = sps?;
                let mut header = [0u8; 32];
                let hlen = rbsp_into(&nal[..nal.len().min(header.len())], &mut header);
                let mut b = Bits { data: &header[..hlen], at: 8 };
                let first_mb = b.ue()?;
                let slice_type = b.ue()? % 5;
                b.ue()?;
                let frame_num = b.u(u32::from(sps.log2_frame_num))? as u16;
                // Every picture must be a reference (nal_ref_idc != 0) and
                // P or I: the decoder keeps exactly one previous picture.
                if head >> 5 == 0 || !matches!(slice_type, 0 | 2 | 3 | 4) {
                    return None;
                }
                let slice_file_off = u32::try_from(start - 3).ok()?;
                let slice_len = u32::try_from(end - (start - 3)).ok()?;
                let intra_slice = slice_type == 2 || slice_type == 4;
                if first_mb == 0 {
                    frames.push(Frame {
                        offset: slice_file_off,
                        len: slice_len,
                        frame_num,
                        slice_count: 1,
                        flags: (if intra_slice { FLAG_INTRA } else { 0 })
                            | (if kind == 5 { FLAG_IDR } else { 0 }),
                    });
                } else {
                    let frame = frames.last_mut()?;
                    if !intra_slice {
                        frame.flags &= !FLAG_INTRA;
                    }
                    if frame.slice_count == 1 {
                        let first_idx = u32::try_from(extra_slices.len()).ok()?;
                        extra_slices.push((frame.offset, frame.len));
                        frame.offset = first_idx;
                    }
                    extra_slices.push((slice_file_off, slice_len));
                    frame.len = frame.len.checked_add(slice_len)?;
                    frame.slice_count = frame.slice_count.checked_add(1)?;
                }
            }
            _ => {}
        }
    }
    let (sps, pps) = (sps?, pps?);
    if u32::from(sps.width_mbs) * 16 != width
        || u32::from(sps.height_mbs) * 16 != height
        || !frames.first()?.idr()
    {
        return None;
    }
    Some(Clip {
        sps,
        pps,
        backing,
        extra_slices: extra_slices.into_boxed_slice(),
        frames: frames.into_boxed_slice(),
    })
}

// DXVA structures (dxva.h, 1-byte packing).
#[repr(C, packed)]
pub struct PicParams {
    w_mbs_minus1: u16,
    h_mbs_minus1: u16,
    pub curr_pic: u8,
    num_ref_frames: u8,
    flags: u16,
    bit_depth_luma_minus8: u8,
    bit_depth_chroma_minus8: u8,
    reserved16: u16,
    status_feedback: u32,
    pub ref_frame_list: [u8; 16],
    curr_poc: [i32; 2],
    poc_list: [[i32; 2]; 16],
    qs: i8,
    chroma_qp: i8,
    chroma_qp2: i8,
    continuation: u8,
    qp: i8,
    l0: u8,
    l1: u8,
    reserved8a: u8,
    frame_num_list: [u16; 16],
    used_for_reference: u32,
    non_existing: u16,
    frame_num: u16,
    log2_frame_num_minus4: u8,
    poc_type: u8,
    log2_poc_lsb_minus4: u8,
    delta_poc_zero: u8,
    direct_8x8: u8,
    entropy: u8,
    pic_order_present: u8,
    slice_groups_minus1: u8,
    slice_group_map_type: u8,
    deblocking: u8,
    redundant: u8,
    reserved8b: u8,
    slice_group_change_rate: u16,
    slice_group_map: [u8; 810],
}
const _: () = assert!(size_of::<PicParams>() == 1040);

#[derive(Clone, Copy)]
#[repr(C, packed)]
pub struct ShortSlice {
    offset: u32,
    size: u32,
    chopping: u16,
}

/// Flat scaling lists: these streams carry no scaling matrix.
pub const QMATRIX: [u8; 6 * 16 + 2 * 64] = [16; 6 * 16 + 2 * 64];

/// Playback position and reference picture of one card.
#[derive(Default)]
pub struct Poc {
    frame_num_offset: i32,
    previous_frame_num: u16,
    /// Surface, frame_num and POC of the reference picture.
    pub reference: Option<(u8, u16, i32)>,
    pub next: usize,
}

impl Poc {
    /// Picture parameters for the next frame, decoded into `surface`.
    pub fn pic_params(&mut self, clip: &Clip, surface: u8, status: u32) -> (PicParams, i32) {
        let frame = clip.frames[self.next];
        let (s, q) = (&clip.sps, &clip.pps);
        if frame.idr() {
            self.reference = None;
            self.frame_num_offset = 0;
            self.previous_frame_num = 0;
        } else if self.previous_frame_num > frame.frame_num {
            self.frame_num_offset += 1 << s.log2_frame_num;
        }
        self.previous_frame_num = frame.frame_num;
        let poc = 2 * (self.frame_num_offset + i32::from(frame.frame_num));
        // SAFETY: plain integer fields; zero is valid for all of them.
        let mut pp: PicParams = unsafe { std::mem::zeroed() };
        pp.w_mbs_minus1 = s.width_mbs - 1;
        pp.h_mbs_minus1 = s.height_mbs - 1;
        pp.curr_pic = surface;
        pp.num_ref_frames = s.num_ref;
        pp.flags = u16::from(s.chroma) << 4
            | 1 << 6 // RefPicFlag
            | u16::from(q.constrained_intra) << 7
            | u16::from(q.weighted_pred) << 8
            | u16::from(q.weighted_bipred) << 9
            | 1 << 11 // MbsConsecutiveFlag
            | 1 << 12 // frame_mbs_only_flag
            | u16::from(q.transform_8x8) << 13
            | u16::from(s.level >= 31) << 14 // MinLumaBipredSize8x8Flag
            | u16::from(frame.intra()) << 15;
        pp.reserved16 = 3;
        pp.status_feedback = status;
        pp.ref_frame_list = [0xff; 16];
        pp.curr_poc = [poc, poc];
        if let Some((surface, frame_num, ref_poc)) = self.reference {
            pp.ref_frame_list[0] = surface;
            pp.poc_list[0] = [ref_poc, ref_poc];
            pp.frame_num_list[0] = frame_num;
            pp.used_for_reference = 3;
        }
        pp.qs = q.qs;
        pp.chroma_qp = q.chroma_qp;
        pp.chroma_qp2 = q.chroma_qp2;
        pp.continuation = 1;
        pp.qp = q.qp;
        pp.l0 = q.l0;
        pp.l1 = q.l1;
        pp.frame_num = frame.frame_num;
        pp.log2_frame_num_minus4 = s.log2_frame_num - 4;
        pp.poc_type = 2;
        pp.direct_8x8 = s.direct_8x8;
        pp.entropy = q.entropy;
        pp.pic_order_present = q.bottom_field_poc;
        pp.deblocking = q.deblocking;
        pp.redundant = q.redundant;
        (pp, poc)
    }

    /// The frame just decoded into `surface` becomes the reference.
    pub fn done(&mut self, clip: &Clip, surface: u8, poc: i32) {
        self.reference = Some((surface, clip.frames[self.next].frame_num, poc));
        self.next = (self.next + 1) % clip.frames.len();
    }
}

pub fn bytes_of<T>(value: &T) -> &[u8] {
    // SAFETY: T is a packed plain-data DXVA struct.
    unsafe { std::slice::from_raw_parts((value as *const T).cast(), size_of::<T>()) }
}

pub fn slice_bytes<T>(values: &[T]) -> &[u8] {
    // SAFETY: as above.
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), size_of_val(values)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_golomb_codes() {
        // 1 | 010 | 011 | 00100 | 00101  ->  ue 0, 1, 2, 3 ; se of 4 = -2
        let data = [0b1010_0110, 0b0100_0010, 0b1000_0000];
        let mut b = Bits { data: &data, at: 0 };
        assert_eq!(b.ue(), Some(0));
        assert_eq!(b.ue(), Some(1));
        assert_eq!(b.ue(), Some(2));
        assert_eq!(b.ue(), Some(3));
        assert_eq!(b.se(), Some(-2));
        assert_eq!(Bits { data: &[0, 0], at: 0 }.ue(), None);
    }

    #[test]
    fn emulation_prevention_is_removed() {
        assert_eq!(rbsp(&[0x65, 0, 0, 3, 1, 0, 0, 3, 0]), [0x65, 0, 0, 1, 0, 0, 0]);
        let mut buf = [0u8; 32];
        let len = rbsp_into(&[0x65, 0, 0, 3, 1, 0, 0, 3, 0], &mut buf);
        assert_eq!(&buf[..len], &[0x65, 0, 0, 1, 0, 0, 0]);
    }

    #[test]
    fn garbage_and_empty_streams_are_rejected() {
        assert!(parse(&[], 512, 352).is_none());
        assert!(parse(&[0, 0, 1, 0x65, 0x88, 0x84], 512, 352).is_none());
        assert!(parse(&[7; 4096], 512, 352).is_none());
    }

    #[test]
    fn frame_num_wraps_into_increasing_poc() {
        let sps = Sps { chroma: 1, log2_frame_num: 4, num_ref: 1, width_mbs: 32, height_mbs: 22, direct_8x8: 1, level: 31 };
        let pps = Pps { entropy: 1, bottom_field_poc: 0, l0: 0, l1: 0, weighted_pred: 1, weighted_bipred: 0, qp: 0, qs: 0,
            chroma_qp: -2, chroma_qp2: -2, deblocking: 1, constrained_intra: 0, redundant: 0, transform_8x8: 1 };
        let mut bitstream = Vec::new();
        let mut frames = Vec::new();
        for i in 0..40u16 {
            let offset = bitstream.len() as u32;
            bitstream.extend_from_slice(&[0, 0, 1, 0x41]);
            frames.push(Frame {
                offset,
                len: 4,
                frame_num: i % 16,
                slice_count: 1,
                flags: if i == 0 { FLAG_IDR | FLAG_INTRA } else { 0 },
            });
        }
        let clip = Clip {
            sps,
            pps,
            backing: Backing::Owned(bitstream.into_boxed_slice()),
            extra_slices: Box::new([]),
            frames: frames.into_boxed_slice(),
        };
        let mut poc = Poc::default();
        let mut last = -1;
        let mut slice_buf = Vec::new();
        let mut out = [0u8; 256];
        for i in 0..40 {
            let (pp, value) = poc.pic_params(&clip, (i % 2) as u8, i as u32 + 1);
            assert_eq!(value, 2 * i as i32);
            assert!(value > last);
            assert_eq!(pp.ref_frame_list[0], if i == 0 { 0xff } else { ((i + 1) % 2) as u8 });
            let (total, pad) = unsafe { clip.write_frame(poc.next, out.as_mut_ptr(), &mut slice_buf) };
            assert_eq!((total, pad), (128, 124));
            assert_eq!(&out[..4], &[0, 0, 1, 0x41]);
            assert_eq!(slice_buf.len(), 1);
            let sz = slice_buf[0].size;
            assert_eq!(sz, 128);
            last = value;
            poc.done(&clip, (i % 2) as u8, value);
        }
        // Looping back to the IDR restarts the order and drops the reference.
        let (pp, value) = poc.pic_params(&clip, 0, 41);
        assert_eq!((value, pp.ref_frame_list[0]), (0, 0xff));
    }
}
