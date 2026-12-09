#pragma once
#include <windows.h>
#include <d3d11_4.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mftransform.h>
#include <strmif.h>
#include <codecapi.h>
#include <wrl/client.h>
#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <vector>
#include "native_video.h"

struct Mp4Sample {
    uint64_t offset{};
    LONGLONG pts_100ns{};
    uint32_t dur_ticks{};
    uint32_t size_and_kf{};

    uint32_t size() const { return size_and_kf & 0x7FFFFFFFu; }
    bool keyframe() const { return (size_and_kf & 0x80000000u) != 0; }
};

class MiniMp4 {
    HANDLE file_{INVALID_HANDLE_VALUE};

    static uint16_t be16(const uint8_t* p) {
        return static_cast<uint16_t>((static_cast<uint16_t>(p[0]) << 8) | p[1]);
    }
    static uint32_t be32(const uint8_t* p) {
        return (static_cast<uint32_t>(p[0]) << 24) |
               (static_cast<uint32_t>(p[1]) << 16) |
               (static_cast<uint32_t>(p[2]) << 8) |
               static_cast<uint32_t>(p[3]);
    }
    static int32_t be32s(const uint8_t* p) {
        return static_cast<int32_t>(be32(p));
    }
    static uint64_t be64(const uint8_t* p) {
        return (static_cast<uint64_t>(be32(p)) << 32) | be32(p + 4);
    }
    static uint32_t fourcc(const char s[4]) {
        return (static_cast<uint32_t>(static_cast<uint8_t>(s[0])) << 24) |
               (static_cast<uint32_t>(static_cast<uint8_t>(s[1])) << 16) |
               (static_cast<uint32_t>(static_cast<uint8_t>(s[2])) << 8) |
               static_cast<uint32_t>(static_cast<uint8_t>(s[3]));
    }

    bool read_at(uint64_t pos, void* dst, DWORD len) const {
        LARGE_INTEGER li{};
        li.QuadPart = static_cast<LONGLONG>(pos);
        if (!SetFilePointerEx(file_, li, nullptr, FILE_BEGIN)) return false;
        DWORD total = 0;
        while (total < len) {
            DWORD got = 0;
            if (!ReadFile(file_, static_cast<uint8_t*>(dst) + total, len - total, &got, nullptr) || got == 0) {
                return false;
            }
            total += got;
        }
        return true;
    }

    struct BoxView {
        uint32_t type{};
        const uint8_t* data{};
        size_t size{};
    };

    static bool next_box(const uint8_t*& cur, const uint8_t* end, BoxView& out) {
        if (static_cast<size_t>(end - cur) < 8) return false;
        uint64_t box_size = be32(cur);
        const uint32_t type = be32(cur + 4);
        size_t hdr = 8;
        if (box_size == 1) {
            if (static_cast<size_t>(end - cur) < 16) return false;
            box_size = be64(cur + 8);
            hdr = 16;
        } else if (box_size == 0) {
            box_size = static_cast<uint64_t>(end - cur);
        }
        if (box_size < hdr || box_size > static_cast<uint64_t>(end - cur)) return false;
        out.type = type;
        out.data = cur + hdr;
        out.size = static_cast<size_t>(box_size - hdr);
        cur += box_size;
        return true;
    }

    static bool parse_avcc(const uint8_t* d, size_t n, uint8_t& nal_len, std::vector<uint8_t>& extra) {
        if (n < 7 || d[0] != 1) return false;
        const uint8_t profile = d[1];
        if (profile == 110 || profile == 122 || profile == 244 || profile == 44) {
            return false; // High10 / 4:2:2 / 4:4:4 -> fallback
        }
        nal_len = static_cast<uint8_t>((d[4] & 0x03) + 1);
        size_t pos = 6;
        const uint8_t sps_count = static_cast<uint8_t>(d[5] & 0x1F);
        extra.clear();
        for (uint8_t i = 0; i < sps_count; ++i) {
            if (pos + 2 > n) return false;
            const uint16_t len = be16(d + pos);
            pos += 2;
            if (pos + len > n) return false;
            extra.insert(extra.end(), {0, 0, 0, 1});
            extra.insert(extra.end(), d + pos, d + pos + len);
            pos += len;
        }
        if (pos + 1 > n) return false;
        const uint8_t pps_count = d[pos++];
        for (uint8_t i = 0; i < pps_count; ++i) {
            if (pos + 2 > n) return false;
            const uint16_t len = be16(d + pos);
            pos += 2;
            if (pos + len > n) return false;
            extra.insert(extra.end(), {0, 0, 0, 1});
            extra.insert(extra.end(), d + pos, d + pos + len);
            pos += len;
        }
        return !extra.empty();
    }

    static bool parse_hvcc(const uint8_t* d, size_t n, uint8_t& nal_len, std::vector<uint8_t>& extra) {
        if (n < 23) return false;
        nal_len = static_cast<uint8_t>((d[21] & 0x03) + 1);
        const uint8_t num_arrays = d[22];
        size_t pos = 23;
        extra.clear();
        for (uint8_t a = 0; a < num_arrays; ++a) {
            if (pos + 3 > n) return false;
            const uint16_t count = be16(d + pos + 1);
            pos += 3;
            for (uint16_t i = 0; i < count; ++i) {
                if (pos + 2 > n) return false;
                const uint16_t len = be16(d + pos);
                pos += 2;
                if (pos + len > n) return false;
                extra.insert(extra.end(), {0, 0, 0, 1});
                extra.insert(extra.end(), d + pos, d + pos + len);
                pos += len;
            }
        }
        return !extra.empty();
    }

    bool parse_video_track(const uint8_t* trak_data, size_t trak_size) {
        const uint8_t* cur = trak_data;
        const uint8_t* end = trak_data + trak_size;
        BoxView box{};
        const uint8_t* mdia_d = nullptr;
        size_t mdia_s = 0;
        while (next_box(cur, end, box)) {
            if (box.type == fourcc("tkhd")) {
                if (box.size < 4) return false;
                const uint8_t ver = box.data[0];
                const size_t mat_off = (ver == 1) ? 52 : 40;
                if (box.size >= mat_off + 36) {
                    const uint32_t a = be32(box.data + mat_off);
                    const uint32_t b = be32(box.data + mat_off + 4);
                    const uint32_t c = be32(box.data + mat_off + 12);
                    const uint32_t d = be32(box.data + mat_off + 16);
                    if (a != 0x00010000u || d != 0x00010000u || b != 0 || c != 0) {
                        return false; // Rotated/flipped -> fallback
                    }
                }
            } else if (box.type == fourcc("mdia")) {
                mdia_d = box.data;
                mdia_s = box.size;
            }
        }
        if (!mdia_d) return false;

        uint32_t ts = 0;
        uint64_t track_dur = 0;
        uint32_t handler = 0;
        const uint8_t* minf_d = nullptr;
        size_t minf_s = 0;
        cur = mdia_d;
        end = mdia_d + mdia_s;
        while (next_box(cur, end, box)) {
            if (box.type == fourcc("mdhd")) {
                if (box.size < 24) return false;
                const uint8_t ver = box.data[0];
                if (ver == 0 && box.size >= 24) {
                    ts = be32(box.data + 12);
                    track_dur = be32(box.data + 16);
                } else if (ver == 1 && box.size >= 32) {
                    ts = be32(box.data + 20);
                    track_dur = be64(box.data + 24);
                }
            } else if (box.type == fourcc("hdlr")) {
                if (box.size >= 12) handler = be32(box.data + 8);
            } else if (box.type == fourcc("minf")) {
                minf_d = box.data;
                minf_s = box.size;
            }
        }
        if (handler == fourcc("soun")) {
            has_audio = true;
            return false;
        }
        if (handler != fourcc("vide") || !ts || !minf_d || !samples.empty()) {
            return false;
        }
        timescale = ts;

        const uint8_t* stbl_d = nullptr;
        size_t stbl_s = 0;
        cur = minf_d;
        end = minf_d + minf_s;
        while (next_box(cur, end, box)) {
            if (box.type == fourcc("stbl")) {
                stbl_d = box.data;
                stbl_s = box.size;
                break;
            }
        }
        if (!stbl_d) return false;

        const uint8_t *stsd_d = nullptr, *stts_d = nullptr, *ctts_d = nullptr;
        const uint8_t *stsz_d = nullptr, *stsc_d = nullptr, *stco_d = nullptr, *stss_d = nullptr;
        size_t stsd_s = 0, stts_s = 0, ctts_s = 0, stsz_s = 0, stsc_s = 0, stco_s = 0, stss_s = 0;
        bool co64 = false;

        cur = stbl_d;
        end = stbl_d + stbl_s;
        while (next_box(cur, end, box)) {
            if (box.type == fourcc("stsd")) { stsd_d = box.data; stsd_s = box.size; }
            else if (box.type == fourcc("stts")) { stts_d = box.data; stts_s = box.size; }
            else if (box.type == fourcc("ctts")) { ctts_d = box.data; ctts_s = box.size; }
            else if (box.type == fourcc("stsz")) { stsz_d = box.data; stsz_s = box.size; }
            else if (box.type == fourcc("stsc")) { stsc_d = box.data; stsc_s = box.size; }
            else if (box.type == fourcc("stco")) { stco_d = box.data; stco_s = box.size; co64 = false; }
            else if (box.type == fourcc("co64")) { stco_d = box.data; stco_s = box.size; co64 = true; }
            else if (box.type == fourcc("stss")) { stss_d = box.data; stss_s = box.size; }
        }
        if (!stsd_d || !stts_d || !stsz_d || !stsc_d || !stco_d) return false;

        if (stsd_s < 16) return false;
        const uint32_t entry_count = be32(stsd_d + 4);
        if (entry_count == 0) return false;
        const uint8_t* scur = stsd_d + 8;
        const uint8_t* send = stsd_d + stsd_s;
        BoxView sample_entry{};
        if (!next_box(scur, send, sample_entry) || sample_entry.size < 78) return false;
        const uint32_t codec = sample_entry.type;
        is_hevc = (codec == fourcc("hvc1") || codec == fourcc("hev1"));
        const bool is_h264 = (codec == fourcc("avc1") || codec == fourcc("avc3"));
        if (!is_h264 && !is_hevc) return false;

        width = be16(sample_entry.data + 24);
        height = be16(sample_entry.data + 26);
        if (!width || !height || width > 8192 || height > 8192) return false;

        bool got_config = false;
        const uint8_t* ecur = sample_entry.data + 78;
        const uint8_t* eend = sample_entry.data + sample_entry.size;
        BoxView sub{};
        while (next_box(ecur, eend, sub)) {
            if (!is_hevc && sub.type == fourcc("avcC")) {
                got_config = parse_avcc(sub.data, sub.size, nal_len_size, extradata);
                if (!got_config) return false;
            } else if (is_hevc && sub.type == fourcc("hvcC")) {
                got_config = parse_hvcc(sub.data, sub.size, nal_len_size, extradata);
                if (!got_config) return false;
            } else if (sub.type == fourcc("colr") && sub.size >= 10 && be32(sub.data) == fourcc("nclx")) {
                const uint16_t primaries = be16(sub.data + 4);
                const uint16_t transfer = be16(sub.data + 6);
                const uint16_t matrix = be16(sub.data + 8);
                if (transfer == 16 || transfer == 18 || primaries == 9) {
                    return false;
                }
                has_colr = true;
                bt709 = (matrix == 1);
                if (sub.size >= 11) full_range = (sub.data[10] & 0x80) != 0;
            } else if (sub.type == fourcc("pasp") && sub.size >= 8) {
                par_num = be32(sub.data);
                par_den = be32(sub.data + 4);
            }
        }
        if (!got_config) return false;

        if (stsz_s < 12) return false;
        const uint32_t fixed_size = be32(stsz_d + 4);
        const uint32_t sample_count = be32(stsz_d + 8);
        if (sample_count == 0 || sample_count > 2000000) return false;
        if (fixed_size == 0 && stsz_s < 12 + static_cast<size_t>(sample_count) * 4) return false;

        if (stco_s < 8) return false;
        const uint32_t chunk_count = be32(stco_d + 4);
        if (chunk_count == 0) return false;
        const size_t chunk_entry_sz = co64 ? 8 : 4;
        if (stco_s < 8 + static_cast<size_t>(chunk_count) * chunk_entry_sz) return false;
        std::vector<uint64_t> chunk_offsets(chunk_count);
        for (uint32_t i = 0; i < chunk_count; ++i) {
            const uint8_t* p = stco_d + 8 + static_cast<size_t>(i) * chunk_entry_sz;
            chunk_offsets[i] = co64 ? be64(p) : be32(p);
        }

        if (stsc_s < 8) return false;
        const uint32_t stsc_count = be32(stsc_d + 4);
        if (stsc_count == 0 || stsc_s < 8 + static_cast<size_t>(stsc_count) * 12) return false;
        struct StscEntry { uint32_t first_chunk; uint32_t samples_per_chunk; };
        std::vector<StscEntry> stsc(stsc_count);
        for (uint32_t i = 0; i < stsc_count; ++i) {
            const uint8_t* p = stsc_d + 8 + static_cast<size_t>(i) * 12;
            stsc[i].first_chunk = be32(p);
            stsc[i].samples_per_chunk = be32(p + 4);
        }

        samples.resize(sample_count);
        uint32_t sidx = 0;
        size_t stsc_idx = 0;
        for (uint32_t c = 0; c < chunk_count && sidx < sample_count; ++c) {
            const uint32_t chunk_num = c + 1;
            while (stsc_idx + 1 < stsc.size() && stsc[stsc_idx + 1].first_chunk <= chunk_num) {
                ++stsc_idx;
            }
            uint64_t off = chunk_offsets[c];
            const uint32_t spc = stsc[stsc_idx].samples_per_chunk;
            for (uint32_t k = 0; k < spc && sidx < sample_count; ++k) {
                const uint32_t sz = fixed_size ? fixed_size : be32(stsz_d + 12 + static_cast<size_t>(sidx) * 4);
                if (sz > 0x7FFFFFFFu) return false;
                samples[sidx].offset = off;
                samples[sidx].size_and_kf = sz;
                off += sz;
                ++sidx;
            }
        }
        if (sidx != sample_count) return false;

        if (stts_s < 8) return false;
        const uint32_t stts_count = be32(stts_d + 4);
        if (stts_s < 8 + static_cast<size_t>(stts_count) * 8) return false;
        std::vector<int64_t> pts(sample_count);
        int64_t cur_dts = 0;
        sidx = 0;
        for (uint32_t i = 0; i < stts_count && sidx < sample_count; ++i) {
            const uint8_t* p = stts_d + 8 + static_cast<size_t>(i) * 8;
            const uint32_t cnt = be32(p);
            const uint32_t delta = be32(p + 4);
            for (uint32_t k = 0; k < cnt && sidx < sample_count; ++k) {
                pts[sidx] = cur_dts;
                samples[sidx].dur_ticks = delta;
                cur_dts += delta;
                ++sidx;
            }
        }

        if (ctts_d && ctts_s >= 8) {
            const uint8_t ver = ctts_d[0];
            const uint32_t ctts_count = be32(ctts_d + 4);
            if (ctts_s >= 8 + static_cast<size_t>(ctts_count) * 8) {
                sidx = 0;
                for (uint32_t i = 0; i < ctts_count && sidx < sample_count; ++i) {
                    const uint8_t* p = ctts_d + 8 + static_cast<size_t>(i) * 8;
                    const uint32_t cnt = be32(p);
                    const int64_t comp = (ver == 0) ? static_cast<int64_t>(be32(p + 4))
                                                    : static_cast<int64_t>(be32s(p + 4));
                    for (uint32_t k = 0; k < cnt && sidx < sample_count; ++k) {
                        pts[sidx] += comp;
                        ++sidx;
                    }
                }
            }
        }
        // Decode order equals display order when no sample shows before the
        // previous one (no B-frames): low-latency output is then exact.
        reordered = false;
        for (uint32_t i = 1; i < sample_count; ++i) {
            if (pts[i] < pts[i - 1]) {
                reordered = true;
                break;
            }
        }
        const int64_t min_pts = *std::min_element(pts.begin(), pts.end());
        for (uint32_t i = 0; i < sample_count; ++i) {
            const int64_t shifted = pts[i] - min_pts;
            samples[i].pts_100ns = (shifted * 10'000'000LL) / timescale;
        }

        if (stss_d && stss_s >= 8) {
            const uint32_t kcount = be32(stss_d + 4);
            if (stss_s >= 8 + static_cast<size_t>(kcount) * 4) {
                for (uint32_t i = 0; i < kcount; ++i) {
                    const uint32_t num = be32(stss_d + 8 + static_cast<size_t>(i) * 4);
                    if (num >= 1 && num <= sample_count) {
                        samples[num - 1].size_and_kf |= 0x80000000u;
                    }
                }
            }
        } else {
            for (auto& s : samples) s.size_and_kf |= 0x80000000u;
        }

        if (track_dur > 0) {
            duration_sec = static_cast<double>(track_dur) / timescale;
        } else if (!samples.empty()) {
            duration_sec = static_cast<double>(cur_dts) / timescale;
        }
        fps_num = timescale;
        fps_den = samples.empty() || samples[0].dur_ticks == 0 ? (timescale / 30) : samples[0].dur_ticks;
        if (!fps_den) fps_den = 1;
        return !samples.empty();
    }

    bool read_annex_b_vec(size_t index, std::vector<uint8_t>& out) const {
        if (index >= samples.size()) return false;
        const auto& s = samples[index];
        const uint32_t sz = s.size();
        if (sz == 0 || sz > 32u * 1024u * 1024u) return false;
        if (annex_scratch_.size() < sz) annex_scratch_.resize(sz);
        if (!read_at(s.offset, annex_scratch_.data(), sz)) return false;

        out.clear();
        const bool prepend_extra = s.keyframe() || index == 0;
        out.reserve((prepend_extra ? extradata.size() : 0) + sz + 32);
        if (prepend_extra) {
            out.insert(out.end(), extradata.begin(), extradata.end());
        }
        size_t p = 0;
        while (p + nal_len_size <= sz) {
            uint32_t nalu_len = 0;
            for (uint8_t b = 0; b < nal_len_size; ++b) {
                nalu_len = (nalu_len << 8) | annex_scratch_[p + b];
            }
            p += nal_len_size;
            if (nalu_len == 0 || p + nalu_len > sz) break;
            out.insert(out.end(), {0, 0, 0, 1});
            out.insert(out.end(), annex_scratch_.data() + p, annex_scratch_.data() + p + nalu_len);
            p += nalu_len;
        }
        if (annex_scratch_.capacity() > 512u * 1024u && sz <= 128u * 1024u) {
            std::vector<uint8_t>().swap(annex_scratch_);
        }
        return !out.empty();
    }

public:
    bool is_hevc = false;
    bool has_audio = false;
    bool reordered = true;
    bool has_colr = false;
    bool bt709 = true;
    bool full_range = false;
    uint32_t width = 0;
    uint32_t height = 0;
    uint32_t par_num = 1;
    uint32_t par_den = 1;
    uint32_t timescale = 30;
    uint32_t fps_num = 30;
    uint32_t fps_den = 1;
    uint8_t nal_len_size = 4;
    double duration_sec = 0.0;
    std::vector<uint8_t> extradata;
    std::vector<Mp4Sample> samples;
    mutable std::vector<uint8_t> annex_scratch_;

    ~MiniMp4() { close(); }

    void close() {
        if (file_ != INVALID_HANDLE_VALUE) {
            CloseHandle(file_);
            file_ = INVALID_HANDLE_VALUE;
        }
        std::vector<Mp4Sample>().swap(samples);
        std::vector<uint8_t>().swap(extradata);
        std::vector<uint8_t>().swap(annex_scratch_);
    }

    LONGLONG dur_100ns(size_t index) const {
        if (index >= samples.size() || !timescale) return 0;
        return (static_cast<LONGLONG>(samples[index].dur_ticks) * 10'000'000LL) / timescale;
    }

    bool open(const wchar_t* path) {
        close();
        file_ = CreateFileW(path, GENERIC_READ,
                            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                            nullptr, OPEN_EXISTING, FILE_FLAG_SEQUENTIAL_SCAN, nullptr);
        if (file_ == INVALID_HANDLE_VALUE) return false;
        LARGE_INTEGER fsize{};
        if (!GetFileSizeEx(file_, &fsize) || fsize.QuadPart < 16) return false;
        const uint64_t total = static_cast<uint64_t>(fsize.QuadPart);

        uint64_t pos = 0;
        std::vector<uint8_t> moov_buf;
        bool saw_ftyp = false;
        while (pos + 8 <= total) {
            uint8_t hdr[16]{};
            if (!read_at(pos, hdr, 8)) return false;
            uint64_t box_size = be32(hdr);
            const uint32_t type = be32(hdr + 4);
            uint64_t hdr_sz = 8;
            if (box_size == 1) {
                if (pos + 16 > total || !read_at(pos + 8, hdr + 8, 8)) return false;
                box_size = be64(hdr + 8);
                hdr_sz = 16;
            } else if (box_size == 0) {
                box_size = total - pos;
            }
            if (box_size < hdr_sz || pos + box_size > total) return false;
            if (type == fourcc("ftyp")) saw_ftyp = true;
            if (type == fourcc("moof")) return false;
            if (type == fourcc("moov")) {
                if (box_size - hdr_sz > 32u * 1024u * 1024u) return false;
                moov_buf.resize(static_cast<size_t>(box_size - hdr_sz));
                if (!moov_buf.empty() && !read_at(pos + hdr_sz, moov_buf.data(), static_cast<DWORD>(moov_buf.size()))) {
                    return false;
                }
            }
            pos += box_size;
        }
        if (!saw_ftyp || moov_buf.empty()) return false;

        const uint8_t* cur = moov_buf.data();
        const uint8_t* end = cur + moov_buf.size();
        BoxView box{};
        bool ok_video = false;
        while (next_box(cur, end, box)) {
            if (box.type == fourcc("mvex")) return false;
            if (box.type == fourcc("trak")) {
                if (parse_video_track(box.data, box.size)) ok_video = true;
            }
        }
        return ok_video && !samples.empty();
    }

    size_t find_keyframe_before(LONGLONG pts_100ns) const {
        size_t best = 0;
        for (size_t i = 0; i < samples.size(); ++i) {
            if (samples[i].pts_100ns <= pts_100ns && samples[i].keyframe()) {
                best = i;
            }
            if (samples[i].pts_100ns > pts_100ns) break;
        }
        return best;
    }

    // Zero-copy in-place Annex-B read directly into a reusable IMFMediaBuffer.
    bool read_into_mf_buffer(
        size_t index,
        Microsoft::WRL::ComPtr<IMFMediaBuffer>& reusable_buf,
        Microsoft::WRL::ComPtr<IMFMediaBuffer>& out_buf) const {
        if (index >= samples.size()) return false;
        const auto& s = samples[index];
        const uint32_t sz = s.size();
        if (sz == 0 || sz > 32u * 1024u * 1024u) return false;

        if (nal_len_size != 4) {
            std::vector<uint8_t> vec;
            if (!read_annex_b_vec(index, vec)) return false;
            Microsoft::WRL::ComPtr<IMFMediaBuffer> buf;
            if (FAILED(MFCreateMemoryBuffer(static_cast<DWORD>(vec.size()), &buf))) return false;
            BYTE* ptr = nullptr;
            if (FAILED(buf->Lock(&ptr, nullptr, nullptr))) return false;
            std::memcpy(ptr, vec.data(), vec.size());
            buf->Unlock();
            if (FAILED(buf->SetCurrentLength(static_cast<DWORD>(vec.size())))) return false;
            out_buf = std::move(buf);
            return true;
        }

        const bool prepend_extra = s.keyframe() || index == 0;
        const DWORD extra_len = prepend_extra ? static_cast<DWORD>(extradata.size()) : 0;
        const DWORD needed = extra_len + sz;

        bool can_reuse = false;
        if (reusable_buf) {
            reusable_buf->AddRef();
            const ULONG rc = reusable_buf->Release();
            if (rc == 1) {
                DWORD max_len = 0;
                if (SUCCEEDED(reusable_buf->GetMaxLength(&max_len)) && max_len >= needed &&
                    !(max_len > 1024u * 1024u && needed <= 512u * 1024u)) {
                    can_reuse = true;
                }
            }
        }
        if (!can_reuse) {
            reusable_buf.Reset();
            if (FAILED(MFCreateMemoryBuffer(needed, &reusable_buf))) return false;
        }

        BYTE* ptr = nullptr;
        if (FAILED(reusable_buf->Lock(&ptr, nullptr, nullptr))) {
            reusable_buf.Reset();
            return false;
        }
        if (extra_len) {
            std::memcpy(ptr, extradata.data(), extra_len);
        }
        const bool ok_read = read_at(s.offset, ptr + extra_len, sz);
        if (ok_read) {
            size_t p = 0;
            BYTE* nalu_base = ptr + extra_len;
            while (p + 4 <= sz) {
                const uint32_t nalu_len = be32(nalu_base + p);
                nalu_base[p] = 0;
                nalu_base[p + 1] = 0;
                nalu_base[p + 2] = 0;
                nalu_base[p + 3] = 1;
                p += 4;
                if (nalu_len == 0 || p + nalu_len > sz) break;
                p += nalu_len;
            }
        }
        reusable_buf->Unlock();
        if (!ok_read) return false;
        if (FAILED(reusable_buf->SetCurrentLength(needed))) return false;
        out_buf = reusable_buf;
        return true;
    }
};

inline HRESULT negotiate_mft_output_nv12(IMFTransform* mft, Microsoft::WRL::ComPtr<IMFMediaType>& cur_type) {
    using Microsoft::WRL::ComPtr;
    for (const GUID& target : {MFVideoFormat_NV12, MFVideoFormat_P010}) {
        for (DWORD idx = 0;; ++idx) {
            ComPtr<IMFMediaType> avail;
            const HRESULT hr = mft->GetOutputAvailableType(0, idx, &avail);
            if (hr == MF_E_NO_MORE_TYPES || FAILED(hr)) break;
            GUID sub{};
            if (SUCCEEDED(avail->GetGUID(MF_MT_SUBTYPE, &sub)) && sub == target) {
                if (SUCCEEDED(mft->SetOutputType(0, avail.Get(), 0))) {
                    cur_type = avail;
                    return S_OK;
                }
            }
        }
    }
    return kNativeVideoFallback;
}

inline HRESULT play_mp4_mft_d3d11(const IkaVideoConfig& cfg) {
    using Microsoft::WRL::ComPtr;
    const wchar_t* file = cfg.file_path;
    HANDLE parent = cfg.stop_event;
    const DWORD max_width = cfg.max_width;

    MiniMp4 mp4;
    if (!mp4.open(file)) {
        return kNativeVideoFallback;
    }

    MfSession mf;
    TRY_CFG(cfg, mf.start());

    SharedD3d11Lease d3d_lease;
    const HRESULT d3d_hr = d3d_lease.acquire(true);
    if (d3d_hr == E_NOTIMPL) return kNativeVideoFallback;
    TRY_CFG(cfg, d3d_hr);
    auto& d3d = d3d_lease.get();
    ID3D11Device* device = d3d.device.Get();
    ID3D11Device5* dev5 = d3d.dev5.Get();
    ID3D11DeviceContext4* context = d3d.context.Get();
    ID3D11VideoDevice* vdev = d3d.vdev.Get();
    ID3D11VideoContext* vctx = d3d.vctx.Get();
    ID3D11VideoContext1* vctx1 = d3d.vctx1.Get();
    IMFDXGIDeviceManager* dxgi_manager = d3d.dxgi_manager.Get();

    const bool has_cover = cfg.has_cover && std::isfinite(cfg.cover_start) && std::isfinite(cfg.cover_end) &&
                           cfg.cover_end > cfg.cover_start && cfg.cover_start >= 0.0;
    const LONGLONG cover_start_100ns = has_cover ? static_cast<LONGLONG>(std::llround(cfg.cover_start * 10'000'000.0)) : 0;
    const LONGLONG cover_end_100ns = has_cover ? static_cast<LONGLONG>(std::llround(cfg.cover_end * 10'000'000.0)) : 0;

    ComPtr<IMFTransform> mft;
    ComPtr<IMFMediaType> cur_type;
    ComPtr<IMFMediaBuffer> reusable_buf;
    ComPtr<IMFSample> reusable_sample;
    NativeVpState vp;
    size_t loop_start_idx = 0;
    size_t sample_idx = 0;
    bool draining = false;
    bool loop_wrapped = false;
    bool just_looped = false;
    bool hibernated = false;

    const auto clear_vp_views = [&]() {
        std::lock_guard ctx_guard(d3d.ctx_lock);
        vp.cached_views.clear();
        vp.cached_tex = nullptr;
    };

    const auto apply_mp4_colr = [&](IMFMediaType* mt) {
        if (!mt || !mp4.has_colr) return;
        UINT32 existing = 0;
        if (FAILED(mt->GetUINT32(MF_MT_YUV_MATRIX, &existing))) {
            mt->SetUINT32(MF_MT_YUV_MATRIX,
                          mp4.bt709 ? MFVideoTransferMatrix_BT709 : MFVideoTransferMatrix_BT601);
        }
        if (FAILED(mt->GetUINT32(MF_MT_VIDEO_NOMINAL_RANGE, &existing))) {
            mt->SetUINT32(MF_MT_VIDEO_NOMINAL_RANGE,
                          mp4.full_range ? MFNominalRange_0_255 : MFNominalRange_16_235);
        }
    };

    const auto open_mft = [&]() -> HRESULT {
        mft.Reset();
        cur_type.Reset();
        if (!mp4.is_hevc) {
            static constexpr CLSID kMsH264DecoderMft = {
                0x62CE7E72, 0x4C71, 0x4D20, {0xB1, 0x5D, 0x45, 0x28, 0x31, 0xA8, 0x7D, 0x9D}
            };
            if (FAILED(CoCreateInstance(kMsH264DecoderMft, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&mft)))) {
                return kNativeVideoFallback;
            }
        } else {
            MFT_REGISTER_TYPE_INFO in_info{MFMediaType_Video, MFVideoFormat_HEVC};
            IMFActivate** activates = nullptr;
            UINT32 count = 0;
            const HRESULT ehr = MFTEnumEx(
                MFT_CATEGORY_VIDEO_DECODER,
                MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
                &in_info, nullptr, &activates, &count);
            if (FAILED(ehr) || count == 0) return kNativeVideoFallback;
            for (UINT32 i = 0; i < count; ++i) {
                if (!mft) activates[i]->ActivateObject(IID_PPV_ARGS(&mft));
                activates[i]->Release();
            }
            CoTaskMemFree(activates);
            if (!mft) return kNativeVideoFallback;
        }

        ComPtr<IMFAttributes> mft_attrs;
        if (FAILED(mft->GetAttributes(&mft_attrs)) || !mft_attrs) {
            return kNativeVideoFallback;
        }
        UINT32 d3d11_aware = 0, is_async = 0;
        mft_attrs->GetUINT32(MF_SA_D3D11_AWARE, &d3d11_aware);
        mft_attrs->GetUINT32(MF_TRANSFORM_ASYNC, &is_async);
        if (!d3d11_aware || is_async) {
            return kNativeVideoFallback;
        }
        if (FAILED(mft->ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER,
                                       reinterpret_cast<ULONG_PTR>(dxgi_manager)))) {
            return kNativeVideoFallback;
        }
        // Low-latency output keeps few decoded pictures queued instead of a
        // full reorder window: ~22 MB instead of ~64 MB for a 4K B-frame
        // video, same 60 fps and frame order (measured on 4K and 1440p clips,
        // with and without B-frames). IKA_LAB_NOLOWLAT=1 disables it.
        const bool low_latency = !lab_flag(L"IKA_LAB_NOLOWLAT");
        if (low_latency) {
            mft_attrs->SetUINT32(MF_LOW_LATENCY, TRUE);
        }
        log_status_to(cfg.log_path,
                      !low_latency ? L"MFT reorder output (IKA_LAB_NOLOWLAT)"
                      : mp4.reordered ? L"MFT low-latency output (B-frames)"
                                      : L"MFT low-latency output", S_OK);
        // Lab switch: the decoder's worker thread count.
        if (const DWORD threads = lab_number(L"IKA_LAB_THREADS")) {
            ComPtr<ICodecAPI> codec;
            if (SUCCEEDED(mft.As(&codec))) {
                VARIANT value{};
                value.vt = VT_UI4;
                value.ulVal = threads;
                codec->SetValue(&CODECAPI_AVDecNumWorkerThreads, &value);
            }
        }

        ComPtr<IMFMediaType> in_type;
        TRY(MFCreateMediaType(&in_type));
        TRY(in_type->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video));
        TRY(in_type->SetGUID(MF_MT_SUBTYPE, mp4.is_hevc ? MFVideoFormat_HEVC : MFVideoFormat_H264));
        TRY(MFSetAttributeSize(in_type.Get(), MF_MT_FRAME_SIZE, mp4.width, mp4.height));
        TRY(MFSetAttributeRatio(in_type.Get(), MF_MT_FRAME_RATE, mp4.fps_num, mp4.fps_den));
        TRY(in_type->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive));
        if (FAILED(mft->SetInputType(0, in_type.Get(), 0))) {
            return kNativeVideoFallback;
        }

        if (FAILED(negotiate_mft_output_nv12(mft.Get(), cur_type))) {
            return kNativeVideoFallback;
        }

        MFT_OUTPUT_STREAM_INFO out_stream_info{};
        if (FAILED(mft->GetOutputStreamInfo(0, &out_stream_info)) ||
            !(out_stream_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES)) {
            return kNativeVideoFallback;
        }

        TRY(mft->ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0));
        TRY(mft->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0));
        apply_mp4_colr(cur_type.Get());
        loop_start_idx = has_cover ? mp4.find_keyframe_before(cover_start_100ns) : 0;
        sample_idx = loop_start_idx;
        draining = false;
        loop_wrapped = false;
        return S_OK;
    };

    const HRESULT open_hr = open_mft();
    if (FAILED(open_hr)) return open_hr;

    const auto pull_mft_frame = [&](ComPtr<IMFSample>& out_sample, LONGLONG& out_pts,
                                    LONGLONG& out_dur, bool& type_changed) -> HRESULT {
        type_changed = false;
        for (int guard_steps = 0; guard_steps < 512; ++guard_steps) {
            if (WaitForSingleObject(parent, 0) == WAIT_OBJECT_0) return S_FALSE;
            MFT_OUTPUT_DATA_BUFFER obuf{};
            DWORD mft_status = 0;
            const HRESULT hr = mft->ProcessOutput(0, 1, &obuf, &mft_status);
            if (obuf.pEvents) obuf.pEvents->Release();
            if (SUCCEEDED(hr) && obuf.pSample) {
                out_sample.Attach(obuf.pSample);
                out_pts = 0;
                out_dur = 0;
                out_sample->GetSampleTime(&out_pts);
                out_sample->GetSampleDuration(&out_dur);
                return S_OK;
            }
            if (obuf.pSample) obuf.pSample->Release();
            if (hr == MF_E_TRANSFORM_STREAM_CHANGE) {
                if (FAILED(negotiate_mft_output_nv12(mft.Get(), cur_type))) {
                    return kNativeVideoFallback;
                }
                apply_mp4_colr(cur_type.Get());
                type_changed = true;
                continue;
            }
            if (hr != MF_E_TRANSFORM_NEED_MORE_INPUT) {
                return FAILED(hr) ? hr : kNativeVideoFallback;
            }

            if (draining) {
                clear_vp_views();
                mft->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
                draining = false;
                sample_idx = loop_start_idx;
                loop_wrapped = true;
                just_looped = true;
                return MF_E_END_OF_STREAM;
            }

            const bool at_end = (sample_idx >= mp4.samples.size()) ||
                                (has_cover && mp4.samples[sample_idx].pts_100ns >= cover_end_100ns);
            if (at_end) {
                draining = true;
                mft->ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0);
                continue;
            }

            ComPtr<IMFMediaBuffer> buf;
            if (!mp4.read_into_mf_buffer(sample_idx, reusable_buf, buf)) {
                ++sample_idx;
                continue;
            }
            const auto& s = mp4.samples[sample_idx];
            const LONGLONG dur = mp4.dur_100ns(sample_idx);
            ++sample_idx;

            ComPtr<IMFSample> in_sample;
            if (reusable_sample) {
                reusable_sample->AddRef();
                if (reusable_sample->Release() == 1 && SUCCEEDED(reusable_sample->RemoveAllBuffers())) {
                    in_sample = reusable_sample;
                } else {
                    reusable_sample.Reset();
                }
            }
            if (!in_sample) {
                TRY(MFCreateSample(&reusable_sample));
                in_sample = reusable_sample;
            }
            TRY(in_sample->AddBuffer(buf.Get()));
            TRY(in_sample->SetSampleTime(s.pts_100ns));
            if (dur > 0) TRY(in_sample->SetSampleDuration(dur));
            HRESULT ihr = mft->ProcessInput(0, in_sample.Get(), 0);
            if (FAILED(ihr) && just_looped) {
                just_looped = false;
                clear_vp_views();
                mft->ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
                mft->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
                ihr = mft->ProcessInput(0, in_sample.Get(), 0);
            } else {
                just_looped = false;
            }
            if (FAILED(ihr)) return ihr;
        }
        return kNativeVideoFallback;
    };

    ComPtr<IMFSample> first_sample;
    ComPtr<ID3D11Texture2D> first_tex;
    UINT first_subres = 0;
    LONGLONG first_pts = 0;
    LONGLONG last_dur_100ns = 333333;
    for (int tries = 0; tries < 120; ++tries) {
        ComPtr<IMFSample> sample;
        LONGLONG pts = 0, dur = 0;
        bool type_changed = false;
        const HRESULT hr = pull_mft_frame(sample, pts, dur, type_changed);
        if (hr == S_FALSE) return S_OK;
        if (hr == MF_E_END_OF_STREAM) return kNativeVideoFallback;
        if (FAILED(hr)) return kNativeVideoFallback;
        if (has_cover && dur > 0 && pts + dur <= cover_start_100ns) {
            continue;
        }
        const HRESULT dx_hr = extract_dxgi_sample(sample.Get(), first_tex, first_subres);
        if (dx_hr == kNativeVideoFallback) return kNativeVideoFallback;
        if (FAILED(dx_hr)) continue;
        first_sample = std::move(sample);
        first_pts = pts;
        if (dur > 0) last_dur_100ns = dur;
        break;
    }
    if (!first_tex) return kNativeVideoFallback;

    D3D11_TEXTURE2D_DESC first_desc{};
    first_tex->GetDesc(&first_desc);
    RECT src_rect{};
    UINT disp_w = 0, disp_h = 0;
    compute_video_rects(cur_type.Get(), first_desc.Width, first_desc.Height, src_rect, disp_w, disp_h);
    if (!disp_w || !disp_h || disp_w > 8192 || disp_h > 8192) return kNativeVideoFallback;

    if (mp4.par_num > 0 && mp4.par_den > 0 && mp4.par_num != mp4.par_den) {
        UINT32 mft_pn = 1, mft_pd = 1;
        if (FAILED(MFGetAttributeRatio(cur_type.Get(), MF_MT_PIXEL_ASPECT_RATIO, &mft_pn, &mft_pd)) ||
            mft_pn == mft_pd) {
            disp_w = (std::max)(UINT{2}, static_cast<UINT>(std::llround(
                static_cast<double>(src_rect.right - src_rect.left) * mp4.par_num / mp4.par_den)) & ~UINT{1});
        }
    }

    DWORD out_w = disp_w;
    DWORD out_h = disp_h;
    fit_video_output(max_width, out_w, out_h);

    D3D11_TEXTURE2D_DESC desc{};
    desc.Width = out_w;
    desc.Height = out_h;
    desc.MipLevels = desc.ArraySize = desc.SampleDesc.Count = 1;
    desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    desc.BindFlags = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
    desc.MiscFlags = D3D11_RESOURCE_MISC_SHARED;
    ComPtr<ID3D11Texture2D> shared;
    TRY(device->CreateTexture2D(&desc, nullptr, &shared));
    ComPtr<IDXGIResource> resource;
    HANDLE texture_handle{};
    TRY(shared.As(&resource));
    TRY(resource->GetSharedHandle(&texture_handle));

    ComPtr<ID3D11Fence> ready, used;
    Handle ready_handle, used_handle;
    TRY(dev5->CreateFence(0, D3D11_FENCE_FLAG_SHARED, IID_PPV_ARGS(&ready)));
    TRY(dev5->CreateFence(0, D3D11_FENCE_FLAG_SHARED, IID_PPV_ARGS(&used)));
    TRY(ready->CreateSharedHandle(nullptr, GENERIC_ALL, nullptr, &ready_handle.value));
    TRY(used->CreateSharedHandle(nullptr, GENERIC_ALL, nullptr, &used_handle.value));

    const bool loop_fade = cfg.loop_fade != 0;
    const double mp4_duration = mp4.duration_sec;
    const bool mp4_has_audio = mp4.has_audio;
    LoopFade loop;
    UINT64 serial = 1;
    {
        std::lock_guard ctx_guard(d3d.ctx_lock);
        TRY(setup_video_processor(vdev, vctx, vctx1, shared.Get(),
                                  cur_type.Get(), first_desc.Width, first_desc.Height,
                                  out_w, out_h, src_rect, vp));
        TRY(blit_native_frame(vdev, vctx, vp, first_tex.Get(), first_subres));
        first_tex.Reset();
        first_sample.Reset();
        if (loop_fade && mp4_duration > 4.0 &&
            FAILED(loop.capture(device, context, shared.Get(), desc))) {
            loop = {};
        }
        TRY_CFG(cfg, context->Signal(ready.Get(), serial));
        context->Flush();
        cache_first_frame_to(cfg.cache_frame_path, context, shared.Get());
        if (loop_fade && loop.head && FAILED(loop.prepare(device, shared.Get(), mp4_duration))) {
            loop = {};
        }
    }
    if (!publish_info_to(cfg.info_path, cfg.frame_event_name, desc, texture_handle, ready_handle.value, used_handle.value)) return E_FAIL;

    const bool warm = cfg.warm != 0;
    const auto hibernate_decoder = [&]() {
        if (hibernated) return;
        mft.Reset();
        cur_type.Reset();
        reusable_buf.Reset();
        reusable_sample.Reset();
        vp = {};
        mp4.close();
        hibernated = true;
        d3d.trim_gpu();
        SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
    };

    const auto wake_decoder = [&]() -> HRESULT {
        if (!hibernated) return S_OK;
        if (!mp4.open(file)) return E_FAIL;
        const HRESULT hr = open_mft();
        if (FAILED(hr)) return hr;
        hibernated = false;
        return S_OK;
    };

    if (warm) {
        hibernate_decoder();
    } else {
        SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
    }

    Handle consumed{CreateEventW(nullptr, FALSE, FALSE, nullptr)};
    if (!consumed.value) return HRESULT_FROM_WIN32(GetLastError());

    Handle wait_timer{CreateWaitableTimerExW(
        nullptr, nullptr, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS)};
    if (!wait_timer.value) {
        wait_timer.value = CreateWaitableTimerW(nullptr, FALSE, nullptr);
    }
    if (!wait_timer.value) return HRESULT_FROM_WIN32(GetLastError());

    Handle audio_event{(!has_cover && mp4_has_audio)
        ? open_named_event(cfg.audio_event_name, SYNCHRONIZE) : nullptr};
    Handle audio_wake{(!has_cover && mp4_has_audio)
        ? open_named_event(cfg.audio_wake_name, SYNCHRONIZE) : nullptr};
    NativeAudio audio_player;

    LARGE_INTEGER qpc_freq{};
    QueryPerformanceFrequency(&qpc_freq);

    const bool lab_notrim = lab_flag(L"IKA_LAB_NOTRIM");
    // Lab log (IKA_LAB_PTSLOG=1): frames shown before the previous one.
    const bool lab_ptslog = lab_flag(L"IKA_LAB_PTSLOG");
    unsigned long long lab_frames = 0, lab_backwards = 0;
    LONGLONG lab_last_pts = -1;
    const ULONGLONG lab_t0 = GetTickCount64();
    bool paused = warm;
    bool muted = true;
    bool clock_anchored = false;
    LONGLONG base_qpc = 0;
    LONGLONG base_pts_100ns = first_pts;
    LONGLONG last_present_qpc = 0;
    LONGLONG current_pts_100ns = first_pts;
    UINT64 armed = 0;
    UINT64 trim_at_serial = 0;
    loop_wrapped = false;

    const auto sync_audio_mute = [&]() {
        if (!audio_event.value || !audio_player.available()) return;
        const bool want_mute = WaitForSingleObject(audio_event.value, 0) != WAIT_OBJECT_0;
        if (want_mute != muted) {
            muted = want_mute;
            if (muted) {
                audio_player.stop();
            } else {
                audio_player.start(file, current_pts_100ns);
                audio_player.set_paused(paused);
            }
        }
    };

    sync_audio_mute();

    while (WaitForSingleObject(parent, 0) == WAIT_TIMEOUT) {
        sync_audio_mute();

        if (serial && used->GetCompletedValue() < serial) {
            if (armed != serial) {
                TRY(used->SetEventOnCompletion(serial, consumed.value));
                armed = serial;
            }
            HANDLE waits[3] = {parent, consumed.value, audio_wake.value};
            const DWORD count = audio_wake.value ? 3 : 2;
            const DWORD timeout_ms = !paused ? 80 : ((warm && !hibernated) ? 1500 : INFINITE);
            const DWORD res = WaitForMultipleObjects(count, waits, FALSE, timeout_ms);
            if (res == WAIT_OBJECT_0) break;
            if (res == WAIT_FAILED) return HRESULT_FROM_WIN32(GetLastError());
            if (res == WAIT_TIMEOUT) {
                if (!paused) {
                    paused = true;
                    audio_player.set_paused(true);
                    d3d.trim_gpu();
                    SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
                } else if (warm && !hibernated) {
                    hibernate_decoder();
                }
            } else if (audio_wake.value && res == WAIT_OBJECT_0 + 2) {
                sync_audio_mute();
            }
            continue;
        }

        if (hibernated) {
            TRY_CFG(cfg, wake_decoder());
        }
        if (paused) {
            paused = false;
            clock_anchored = false;
            audio_player.set_paused(false);
        }

        ComPtr<IMFSample> sample;
        LONGLONG pts = 0, sample_dur = 0;
        bool vp_dirty = false;
        const HRESULT hr = pull_mft_frame(sample, pts, sample_dur, vp_dirty);
        if (hr == S_FALSE) break;
        if (hr == MF_E_END_OF_STREAM) {
            lab_last_pts = -1;
            clock_anchored = false;
            trim_at_serial = serial + 2;
            audio_player.resync(has_cover ? cover_start_100ns : 0);
            continue;
        }
        if (FAILED(hr)) return hr;
        if (!sample) continue;

        if (has_cover && sample_dur > 0 && pts + sample_dur <= cover_start_100ns) {
            continue;
        }
        if (lab_ptslog) {
            ++lab_frames;
            if (lab_last_pts >= 0 && pts < lab_last_pts) ++lab_backwards;
            lab_last_pts = pts;
            if (lab_frames % 300 == 0) {
                wchar_t msg[160]{};
                swprintf_s(msg, L"Lab orden: %llu cuadros, %llu fuera de orden, %llu ms", lab_frames, lab_backwards,
                           static_cast<unsigned long long>(GetTickCount64() - lab_t0));
                log_status_to(cfg.log_path, msg, S_OK);
            }
        }

        ComPtr<ID3D11Texture2D> tex;
        UINT subres = 0;
        if (FAILED(extract_dxgi_sample(sample.Get(), tex, subres))) continue;

        D3D11_TEXTURE2D_DESC tex_desc{};
        tex->GetDesc(&tex_desc);
        const bool need_vp = vp_dirty || !vp.processor || tex_desc.Width != vp.tex_w || tex_desc.Height != vp.tex_h;
        RECT new_src{};
        if (need_vp) {
            UINT nw = 0, nh = 0;
            compute_video_rects(cur_type.Get(), tex_desc.Width, tex_desc.Height, new_src, nw, nh);
            trim_at_serial = serial + 2;
        }

        LARGE_INTEGER now_qpc{};
        QueryPerformanceCounter(&now_qpc);
        LONGLONG target_qpc = now_qpc.QuadPart;
        if (!clock_anchored) {
            if (loop_wrapped && last_present_qpc > 0 && last_dur_100ns > 0) {
                const LONGLONG step_qpc = (last_dur_100ns * qpc_freq.QuadPart) / 10'000'000LL;
                target_qpc = last_present_qpc + step_qpc;
                if (now_qpc.QuadPart > target_qpc + (qpc_freq.QuadPart / 4)) {
                    target_qpc = now_qpc.QuadPart;
                }
            }
            base_qpc = target_qpc;
            base_pts_100ns = pts;
            clock_anchored = true;
            loop_wrapped = false;
        } else {
            const LONGLONG delta_100ns = pts - base_pts_100ns;
            if (delta_100ns < 0) {
                base_qpc = now_qpc.QuadPart;
                base_pts_100ns = pts;
                target_qpc = now_qpc.QuadPart;
            } else {
                target_qpc = base_qpc + (delta_100ns * qpc_freq.QuadPart) / 10'000'000LL;
                if (now_qpc.QuadPart > target_qpc + (qpc_freq.QuadPart / 4)) {
                    base_qpc = now_qpc.QuadPart;
                    base_pts_100ns = pts;
                    target_qpc = now_qpc.QuadPart;
                }
            }
        }

        for (;;) {
            QueryPerformanceCounter(&now_qpc);
            const LONGLONG rem_qpc = target_qpc - now_qpc.QuadPart;
            if (rem_qpc <= 0) break;
            const LONGLONG rem_100ns = (rem_qpc * 10'000'000LL) / qpc_freq.QuadPart;
            if (rem_100ns <= 2000) break;
            LARGE_INTEGER due{};
            due.QuadPart = -(rem_100ns - 1000);
            SetWaitableTimer(wait_timer.value, &due, 0, nullptr, nullptr, FALSE);
            HANDLE waits[3] = {parent, wait_timer.value, audio_wake.value};
            const DWORD count = audio_wake.value ? 3 : 2;
            const DWORD w = WaitForMultipleObjects(count, waits, FALSE, INFINITE);
            if (w == WAIT_OBJECT_0) {
                audio_player.stop();
                return S_OK;
            }
            if (w == WAIT_FAILED) {
                audio_player.stop();
                return HRESULT_FROM_WIN32(GetLastError());
            }
            if (audio_wake.value && w == WAIT_OBJECT_0 + 2) {
                sync_audio_mute();
            }
        }

        QueryPerformanceCounter(&now_qpc);
        last_present_qpc = now_qpc.QuadPart;
        current_pts_100ns = pts;
        if (sample_dur > 0) last_dur_100ns = sample_dur;

        {
            std::lock_guard ctx_guard(d3d.ctx_lock);
            if (need_vp) {
                TRY(setup_video_processor(vdev, vctx, vctx1, shared.Get(),
                                          cur_type.Get(), tex_desc.Width, tex_desc.Height,
                                          out_w, out_h, new_src, vp));
            }
            TRY(blit_native_frame(vdev, vctx, vp, tex.Get(), subres));
            tex.Reset();
            sample.Reset();

            if (loop_fade && loop.duration > 0.0) {
                loop.apply(context, static_cast<double>(pts) / 10'000'000.0);
            }
            TRY(context->Signal(ready.Get(), ++serial));
            context->Flush();
        }

        if (!lab_notrim && (serial == 60 || serial == 180 || (trim_at_serial && serial >= trim_at_serial))) {
            trim_at_serial = 0;
            d3d.trim_gpu();
            SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
        }
    }

    audio_player.stop();
    return S_OK;
}
