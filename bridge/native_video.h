#pragma once
#include <windows.h>
#include <d3d11_4.h>
#include <dxgi.h>
#include <dxgi1_3.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <audioclient.h>
#include <mmdeviceapi.h>
#include <wrl/client.h>
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <malloc.h>
#include <mutex>
#include <string>
#include <thread>
#include <vector>
#include "audio_sessions.h"
#include "frame_cache.h"
#include "video_api.h"

#define TRY_CFG(cfg_ref, expression) do { const HRESULT status_ = (expression); if (FAILED(status_)) { \
    log_status_to((cfg_ref).log_path, WIDEN(#expression), status_); return status_; } } while (false)

// Returned before publish_info when the file needs the libmpv fallback
// (unsupported container/codec, software decode, HDR PQ/HLG, or rotation).
inline constexpr HRESULT kNativeVideoFallback = E_NOTIMPL;
inline constexpr DWORD kFirstVideoStream = static_cast<DWORD>(MF_SOURCE_READER_FIRST_VIDEO_STREAM);
inline constexpr DWORD kFirstAudioStream = static_cast<DWORD>(MF_SOURCE_READER_FIRST_AUDIO_STREAM);
inline constexpr DWORD kAllStreams = static_cast<DWORD>(MF_SOURCE_READER_ALL_STREAMS);
inline constexpr DWORD kMediaSource = static_cast<DWORD>(MF_SOURCE_READER_MEDIASOURCE);

struct MfSession {
    bool active = false;
    HRESULT start() {
        HRESULT hr = MFStartup(MF_VERSION, MFSTARTUP_LITE);
        if (FAILED(hr)) {
            hr = MFStartup(MF_VERSION);
        }
        active = SUCCEEDED(hr);
        return hr;
    }
    ~MfSession() {
        if (active) MFShutdown();
    }
};

// One shared ID3D11Device + IMFDXGIDeviceManager across all in-process video
// and image threads. Refcounted so zero D3D11 memory remains when idle.
// Lab switches for memory measurements (IKA_LAB_*); unset in normal use.
inline DWORD lab_number(const wchar_t* name) {
    wchar_t buf[16]{};
    const DWORD n = GetEnvironmentVariableW(name, buf, ARRAYSIZE(buf));
    if (!n || n >= ARRAYSIZE(buf)) return 0;
    return static_cast<DWORD>(wcstoul(buf, nullptr, 10));
}
inline bool lab_flag(const wchar_t* name) { return lab_number(name) != 0; }

// Output size for a decoded video: never above the primary screen in cover
// fit (the launcher never shows more pixels than that), never above 4K or the
// screen box (hardware overlay limits) and never upscaled. MAX_WIDTH, when set
// (dock previews), keeps its old square bound.
inline void fit_video_output(DWORD max_width, DWORD& w, DWORD& h) {
    if (!w || !h) return;
    const DWORD screen_w = static_cast<DWORD>((std::max)(0, GetSystemMetrics(SM_CXSCREEN)));
    const DWORD screen_h = static_cast<DWORD>((std::max)(0, GetSystemMetrics(SM_CYSCREEN)));
    const double fw = static_cast<double>(w), fh = static_cast<double>(h);
    double scale = 1.0;
    if (max_width) {
        scale = (std::min)(scale, (std::min)(max_width / fw, max_width / fh));
    } else {
        const double hard_w = (std::max)(DWORD{3840}, screen_w);
        const double hard_h = (std::max)(DWORD{2160}, screen_h);
        scale = (std::min)(scale, (std::min)(hard_w / fw, hard_h / fh));
        if (screen_w && screen_h) {
            scale = (std::min)(scale, (std::max)(screen_w / fw, screen_h / fh));
        }
    }
    if (scale < 1.0) {
        w = (std::max)(DWORD{2}, static_cast<DWORD>(std::llround(fw * scale)) & ~DWORD{1});
        h = (std::max)(DWORD{2}, static_cast<DWORD>(std::llround(fh * scale)) & ~DWORD{1});
    }
}

struct SharedD3d11 {
    std::mutex init_lock;
    std::mutex ctx_lock;
    size_t refs = 0;
    Microsoft::WRL::ComPtr<ID3D11Device> device;
    Microsoft::WRL::ComPtr<ID3D11DeviceContext> immediate;
    Microsoft::WRL::ComPtr<ID3D11Device5> dev5;
    Microsoft::WRL::ComPtr<ID3D11DeviceContext4> context;
    Microsoft::WRL::ComPtr<ID3D11VideoDevice> vdev;
    Microsoft::WRL::ComPtr<ID3D11VideoContext> vctx;
    Microsoft::WRL::ComPtr<ID3D11VideoContext1> vctx1;
    Microsoft::WRL::ComPtr<IMFDXGIDeviceManager> dxgi_manager;
    Microsoft::WRL::ComPtr<IDXGIDevice3> dxgi3;

    static SharedD3d11& instance() {
        static SharedD3d11 s;
        return s;
    }

    HRESULT acquire(bool need_video) {
        using Microsoft::WRL::ComPtr;
        std::lock_guard guard(init_lock);
        if (refs == 0) {
            ComPtr<ID3D11Device> dev;
            ComPtr<ID3D11DeviceContext> imm;
            HRESULT hr = D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, nullptr, 0,
                D3D11_SDK_VERSION, &dev, nullptr, &imm);
            if (FAILED(hr)) return hr;
            ComPtr<ID3D11Multithread> mt;
            if (FAILED(hr = dev.As(&mt))) return hr;
            mt->SetMultithreadProtected(TRUE);
            ComPtr<ID3D11Device5> d5;
            ComPtr<ID3D11DeviceContext4> c4;
            if (FAILED(hr = dev.As(&d5)) || FAILED(hr = imm.As(&c4))) return hr;
            ComPtr<ID3D11VideoDevice> vd;
            ComPtr<ID3D11VideoContext> vc;
            ComPtr<ID3D11VideoContext1> vc1;
            dev.As(&vd);
            imm.As(&vc);
            imm.As(&vc1);
            UINT token = 0;
            ComPtr<IMFDXGIDeviceManager> mgr;
            if (FAILED(hr = MFCreateDXGIDeviceManager(&token, &mgr))) return hr;
            if (FAILED(hr = mgr->ResetDevice(dev.Get(), token))) return hr;
            ComPtr<IDXGIDevice3> d3;
            dev.As(&d3);
            device = std::move(dev);
            immediate = std::move(imm);
            dev5 = std::move(d5);
            context = std::move(c4);
            vdev = std::move(vd);
            vctx = std::move(vc);
            vctx1 = std::move(vc1);
            dxgi_manager = std::move(mgr);
            dxgi3 = std::move(d3);
        }
        if (need_video && (!vdev || !vctx)) {
            return E_NOTIMPL;
        }
        ++refs;
        return S_OK;
    }

    void release() {
        std::lock_guard guard(init_lock);
        if (refs > 0 && --refs == 0) {
            dxgi3.Reset();
            dxgi_manager.Reset();
            vctx1.Reset();
            vctx.Reset();
            vdev.Reset();
            context.Reset();
            dev5.Reset();
            immediate.Reset();
            device.Reset();
        }
    }

    void trim_gpu() {
        Microsoft::WRL::ComPtr<IDXGIDevice3> d3;
        {
            std::lock_guard guard(init_lock);
            d3 = dxgi3;
        }
        if (d3) {
            std::lock_guard ctx_guard(ctx_lock);
            d3->Trim();
        }
        _heapmin();
        HeapCompact(GetProcessHeap(), 0);
    }
};

struct SharedD3d11Lease {
    bool held = false;
    HRESULT acquire(bool need_video) {
        const HRESULT hr = SharedD3d11::instance().acquire(need_video);
        held = SUCCEEDED(hr);
        return hr;
    }
    ~SharedD3d11Lease() {
        if (held) SharedD3d11::instance().release();
    }
    SharedD3d11& get() const { return SharedD3d11::instance(); }
};

inline HRESULT create_native_reader(const wchar_t* file, IMFAttributes* attrs, IMFSourceReader** out) {
    using Microsoft::WRL::ComPtr;
    ComPtr<IMFByteStream> stream;
    HRESULT hr = MFCreateFile(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST,
                              MF_FILEFLAGS_NONE, file, &stream);
    if (SUCCEEDED(hr) && stream) {
        ComPtr<IMFAttributes> stream_attrs;
        if (SUCCEEDED(stream.As(&stream_attrs))) {
            stream_attrs->SetString(MF_BYTESTREAM_ORIGIN_NAME, file);
        }
        hr = MFCreateSourceReaderFromByteStream(stream.Get(), attrs, out);
        if (SUCCEEDED(hr)) return hr;
    }
    return MFCreateSourceReaderFromURL(file, attrs, out);
}

// Lazy WASAPI audio pump: 0 threads, 0 COM/WASAPI objects, and 0 audio decoder
// RAM while muted (default for wallpapers, dock previews, and profile covers).
class NativeAudio {
    std::atomic<bool> unavailable_{false};
    std::atomic<bool> running_{false};
    HANDLE stop_event_{};
    HANDLE wake_event_{};
    std::mutex lock_;
    bool paused_req_ = false;
    bool resync_req_ = false;
    LONGLONG resync_pts_ = 0;
    std::wstring file_;
    std::thread thread_;

    static void fill_float_type(IMFMediaType* type, UINT32 channels, UINT32 rate) {
        const UINT32 block_align = channels * 4;
        type->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Audio);
        type->SetGUID(MF_MT_SUBTYPE, MFAudioFormat_Float);
        type->SetUINT32(MF_MT_AUDIO_NUM_CHANNELS, channels);
        type->SetUINT32(MF_MT_AUDIO_SAMPLES_PER_SECOND, rate);
        type->SetUINT32(MF_MT_AUDIO_BITS_PER_SAMPLE, 32);
        type->SetUINT32(MF_MT_AUDIO_BLOCK_ALIGNMENT, block_align);
        type->SetUINT32(MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * block_align);
    }

    static HRESULT seek_reader(IMFSourceReader* reader, LONGLONG pts_100ns) {
        PROPVARIANT var{};
        var.vt = VT_I8;
        var.hVal.QuadPart = pts_100ns > 0 ? pts_100ns : 0;
        return reader->SetCurrentPosition(GUID_NULL, var);
    }

    void run(LONGLONG initial_pts_100ns) {
        using Microsoft::WRL::ComPtr;
        if (FAILED(CoInitializeEx(nullptr, COINIT_MULTITHREADED))) {
            unavailable_.store(true);
            return;
        }
        struct ComGuard { ~ComGuard() { CoUninitialize(); } } com_guard;

        ComPtr<IMFSourceReader> reader;
        if (FAILED(create_native_reader(file_.c_str(), nullptr, &reader))) {
            unavailable_.store(true);
            return;
        }
        if (FAILED(reader->SetStreamSelection(kAllStreams, FALSE)) ||
            FAILED(reader->SetStreamSelection(kFirstAudioStream, TRUE))) {
            unavailable_.store(true);
            return;
        }

        ComPtr<IMMDeviceEnumerator> enumerator;
        ComPtr<IMMDevice> endpoint;
        ComPtr<IAudioClient> client;
        if (FAILED(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_INPROC_SERVER,
                                    IID_PPV_ARGS(&enumerator))) ||
            FAILED(enumerator->GetDefaultAudioEndpoint(eRender, eMultimedia, &endpoint)) ||
            FAILED(endpoint->Activate(__uuidof(IAudioClient), CLSCTX_ALL, nullptr,
                                      reinterpret_cast<void**>(client.GetAddressOf())))) {
            return;
        }

        WAVEFORMATEX* raw_mix{};
        if (FAILED(client->GetMixFormat(&raw_mix)) || !raw_mix) return;
        struct MixGuard {
            WAVEFORMATEX* p{};
            ~MixGuard() { if (p) CoTaskMemFree(p); }
        } mix_guard{raw_mix};

        bool autoconvert = false;
        ComPtr<IMFMediaType> req_type;
        if (FAILED(MFCreateMediaType(&req_type))) return;
        fill_float_type(req_type.Get(), raw_mix->nChannels, raw_mix->nSamplesPerSec);
        if (FAILED(reader->SetCurrentMediaType(kFirstAudioStream, nullptr, req_type.Get()))) {
            ComPtr<IMFMediaType> fallback_type;
            if (FAILED(MFCreateMediaType(&fallback_type))) return;
            fallback_type->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Audio);
            fallback_type->SetGUID(MF_MT_SUBTYPE, MFAudioFormat_Float);
            if (FAILED(reader->SetCurrentMediaType(kFirstAudioStream, nullptr, fallback_type.Get()))) {
                return;
            }
            autoconvert = true;
        }

        ComPtr<IMFMediaType> cur_type;
        if (FAILED(reader->GetCurrentMediaType(kFirstAudioStream, &cur_type))) return;
        UINT32 channels = raw_mix->nChannels;
        UINT32 rate = raw_mix->nSamplesPerSec;
        UINT32 bits = 32;
        cur_type->GetUINT32(MF_MT_AUDIO_NUM_CHANNELS, &channels);
        cur_type->GetUINT32(MF_MT_AUDIO_SAMPLES_PER_SECOND, &rate);
        cur_type->GetUINT32(MF_MT_AUDIO_BITS_PER_SAMPLE, &bits);
        UINT32 block_align = channels * (bits / 8);
        cur_type->GetUINT32(MF_MT_AUDIO_BLOCK_ALIGNMENT, &block_align);
        if (!channels || !rate || !block_align) return;

        WAVEFORMATEX pcm_fmt{};
        const WAVEFORMATEX* init_fmt = raw_mix;
        DWORD stream_flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
        if (autoconvert) {
            pcm_fmt.wFormatTag = WAVE_FORMAT_IEEE_FLOAT;
            pcm_fmt.nChannels = static_cast<WORD>(channels);
            pcm_fmt.nSamplesPerSec = rate;
            pcm_fmt.wBitsPerSample = static_cast<WORD>(bits);
            pcm_fmt.nBlockAlign = static_cast<WORD>(block_align);
            pcm_fmt.nAvgBytesPerSec = rate * block_align;
            init_fmt = &pcm_fmt;
            stream_flags |= AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        }

        if (FAILED(client->Initialize(AUDCLNT_SHAREMODE_SHARED, stream_flags, 600000, 0, init_fmt, nullptr))) {
            return;
        }
        Handle wasapi_event{CreateEventW(nullptr, FALSE, FALSE, nullptr)};
        if (!wasapi_event.value || FAILED(client->SetEventHandle(wasapi_event.value))) return;
        UINT32 buffer_frames = 0;
        if (FAILED(client->GetBufferSize(&buffer_frames)) || !buffer_frames) return;
        ComPtr<IAudioRenderClient> render;
        if (FAILED(client->GetService(IID_PPV_ARGS(&render)))) return;

        LONGLONG skip_before = initial_pts_100ns;
        if (initial_pts_100ns > 0) {
            seek_reader(reader.Get(), initial_pts_100ns);
        }

        std::vector<BYTE> residual;
        size_t residual_off = 0;
        bool is_paused = false;
        if (FAILED(client->Start())) return;

        const HANDLE waits[] = {stop_event_, wake_event_, wasapi_event.value};
        int eof_streak = 0;
        for (;;) {
            {
                std::lock_guard guard(lock_);
                if (resync_req_) {
                    resync_req_ = false;
                    const LONGLONG target = resync_pts_;
                    client->Stop();
                    client->Reset();
                    residual.clear();
                    residual_off = 0;
                    skip_before = target;
                    seek_reader(reader.Get(), target);
                    eof_streak = 0;
                    if (!paused_req_) client->Start();
                    is_paused = paused_req_;
                } else if (paused_req_ != is_paused) {
                    is_paused = paused_req_;
                    if (is_paused) client->Stop();
                    else client->Start();
                }
            }

            if (!is_paused) {
                UINT32 padding = 0;
                if (FAILED(client->GetCurrentPadding(&padding))) break;
                UINT32 avail = buffer_frames > padding ? (buffer_frames - padding) : 0;
                while (avail > 0) {
                    if (residual_off >= residual.size()) {
                        residual.clear();
                        residual_off = 0;
                        DWORD flags = 0;
                        LONGLONG pts = 0;
                        ComPtr<IMFSample> sample;
                        const HRESULT hr = reader->ReadSample(
                            kFirstAudioStream, 0, nullptr, &flags, &pts, &sample);
                        if (FAILED(hr)) {
                            avail = 0;
                            break;
                        }
                        if (flags & MF_SOURCE_READERF_ENDOFSTREAM) {
                            if (++eof_streak > 2) {
                                BYTE* dst = nullptr;
                                if (SUCCEEDED(render->GetBuffer(avail, &dst))) {
                                    render->ReleaseBuffer(avail, AUDCLNT_BUFFERFLAGS_SILENT);
                                }
                                avail = 0;
                                break;
                            }
                            skip_before = 0;
                            seek_reader(reader.Get(), 0);
                            continue;
                        }
                        eof_streak = 0;
                        if (!sample) continue;
                        LONGLONG dur = 0;
                        sample->GetSampleDuration(&dur);
                        if (skip_before > 0 && dur > 0 && pts + dur <= skip_before) {
                            continue;
                        }
                        skip_before = 0;
                        ComPtr<IMFMediaBuffer> buf;
                        if (FAILED(sample->ConvertToContiguousBuffer(&buf))) continue;
                        BYTE* ptr = nullptr;
                        DWORD len = 0;
                        if (SUCCEEDED(buf->Lock(&ptr, nullptr, &len)) && len > 0) {
                            residual.assign(ptr, ptr + len);
                            buf->Unlock();
                        }
                        continue;
                    }
                    const UINT32 res_frames = static_cast<UINT32>((residual.size() - residual_off) / block_align);
                    if (res_frames == 0) {
                        residual_off = residual.size();
                        continue;
                    }
                    const UINT32 chunk = (std::min)(avail, res_frames);
                    BYTE* dst = nullptr;
                    if (FAILED(render->GetBuffer(chunk, &dst))) break;
                    std::memcpy(dst, residual.data() + residual_off, static_cast<size_t>(chunk) * block_align);
                    render->ReleaseBuffer(chunk, 0);
                    residual_off += static_cast<size_t>(chunk) * block_align;
                    avail -= chunk;
                }
            }

            const DWORD w = WaitForMultipleObjects(3, waits, FALSE, is_paused ? INFINITE : 50);
            if (w == WAIT_OBJECT_0 || w == WAIT_FAILED) break;
        }
        client->Stop();
    }

public:
    bool available() const { return !unavailable_.load(); }
    bool active() const { return running_.load(); }

    void start(const wchar_t* file, LONGLONG initial_pts_100ns) {
        if (unavailable_.load() || running_.load()) return;
        stop_event_ = CreateEventW(nullptr, TRUE, FALSE, nullptr);
        wake_event_ = CreateEventW(nullptr, FALSE, FALSE, nullptr);
        if (!stop_event_ || !wake_event_) {
            if (stop_event_) { CloseHandle(stop_event_); stop_event_ = nullptr; }
            if (wake_event_) { CloseHandle(wake_event_); wake_event_ = nullptr; }
            return;
        }
        {
            std::lock_guard guard(lock_);
            paused_req_ = false;
            resync_req_ = false;
            resync_pts_ = initial_pts_100ns;
        }
        file_ = file;
        running_.store(true);
        thread_ = std::thread([this, initial_pts_100ns]() { run(initial_pts_100ns); });
    }

    void set_paused(bool paused) {
        if (!running_.load()) return;
        {
            std::lock_guard guard(lock_);
            if (paused_req_ == paused) return;
            paused_req_ = paused;
        }
        if (wake_event_) SetEvent(wake_event_);
    }

    void resync(LONGLONG pts_100ns) {
        if (!running_.load()) return;
        {
            std::lock_guard guard(lock_);
            resync_req_ = true;
            resync_pts_ = pts_100ns;
        }
        if (wake_event_) SetEvent(wake_event_);
    }

    void stop() {
        if (stop_event_) SetEvent(stop_event_);
        if (thread_.joinable()) thread_.join();
        if (stop_event_) { CloseHandle(stop_event_); stop_event_ = nullptr; }
        if (wake_event_) { CloseHandle(wake_event_); wake_event_ = nullptr; }
        running_.store(false);
    }

    ~NativeAudio() { stop(); }
};

struct NativeVpState {
    Microsoft::WRL::ComPtr<ID3D11VideoProcessorEnumerator> enumerator;
    Microsoft::WRL::ComPtr<ID3D11VideoProcessor> processor;
    Microsoft::WRL::ComPtr<ID3D11VideoProcessorOutputView> out_view;
    ID3D11Texture2D* cached_tex{};
    std::vector<Microsoft::WRL::ComPtr<ID3D11VideoProcessorInputView>> cached_views;
    UINT tex_w = 0;
    UINT tex_h = 0;
    RECT src_rect{};
    RECT dst_rect{};
};

inline bool is_hdr_media_type(IMFMediaType* mt) {
    UINT32 trans = 0;
    if (SUCCEEDED(mt->GetUINT32(MF_MT_TRANSFER_FUNCTION, &trans))) {
        if (trans == MFVideoTransFunc_2084 || trans == MFVideoTransFunc_HLG) return true;
    }
    UINT32 primaries = 0;
    if (SUCCEEDED(mt->GetUINT32(MF_MT_VIDEO_PRIMARIES, &primaries))) {
        if (primaries == MFVideoPrimaries_BT2020) return true;
    }
    return false;
}

inline void compute_video_rects(IMFMediaType* mt, UINT tex_w, UINT tex_h,
                                RECT& out_src, UINT& out_disp_w, UINT& out_disp_h) {
    UINT32 frame_w = tex_w, frame_h = tex_h;
    MFGetAttributeSize(mt, MF_MT_FRAME_SIZE, &frame_w, &frame_h);

    MFVideoArea area{};
    bool has_area = SUCCEEDED(mt->GetBlob(MF_MT_MINIMUM_DISPLAY_APERTURE,
                                          reinterpret_cast<UINT8*>(&area), sizeof(area), nullptr));
    if (!has_area) {
        has_area = SUCCEEDED(mt->GetBlob(MF_MT_GEOMETRIC_APERTURE,
                                         reinterpret_cast<UINT8*>(&area), sizeof(area), nullptr));
    }

    LONG sx = 0, sy = 0;
    LONG sw = static_cast<LONG>((std::min)(frame_w, tex_w));
    LONG sh = static_cast<LONG>((std::min)(frame_h, tex_h));
    if (has_area && area.Area.cx > 0 && area.Area.cy > 0) {
        sx = (std::max)(LONG{0}, static_cast<LONG>(area.OffsetX.value));
        sy = (std::max)(LONG{0}, static_cast<LONG>(area.OffsetY.value));
        sw = (std::min)(static_cast<LONG>(area.Area.cx), static_cast<LONG>(tex_w) - sx);
        sh = (std::min)(static_cast<LONG>(area.Area.cy), static_cast<LONG>(tex_h) - sy);
    }
    if (sw <= 0 || sh <= 0) {
        sx = 0;
        sy = 0;
        sw = static_cast<LONG>(tex_w);
        sh = static_cast<LONG>(tex_h);
    }
    out_src = {sx, sy, sx + sw, sy + sh};

    UINT32 par_num = 1, par_den = 1;
    UINT disp_w = static_cast<UINT>(sw);
    const UINT disp_h = static_cast<UINT>(sh);
    if (SUCCEEDED(MFGetAttributeRatio(mt, MF_MT_PIXEL_ASPECT_RATIO, &par_num, &par_den)) &&
        par_num > 0 && par_den > 0 && par_num != par_den) {
        disp_w = (std::max)(UINT{2}, static_cast<UINT>(std::llround(
            static_cast<double>(sw) * par_num / par_den)) & ~UINT{1});
    }
    out_disp_w = disp_w;
    out_disp_h = disp_h;
}

inline HRESULT setup_video_processor(
    ID3D11VideoDevice* vdev, ID3D11VideoContext* vctx, ID3D11VideoContext1* vctx1,
    ID3D11Texture2D* shared, IMFMediaType* mt, UINT tex_w, UINT tex_h,
    UINT out_w, UINT out_h, const RECT& src_rect, NativeVpState& vp) {
    vp = {};
    vp.tex_w = tex_w;
    vp.tex_h = tex_h;
    vp.src_rect = src_rect;
    vp.dst_rect = {0, 0, static_cast<LONG>(out_w), static_cast<LONG>(out_h)};

    D3D11_VIDEO_PROCESSOR_CONTENT_DESC cdesc{};
    cdesc.InputFrameFormat = D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
    cdesc.InputWidth = tex_w;
    cdesc.InputHeight = tex_h;
    cdesc.OutputWidth = out_w;
    cdesc.OutputHeight = out_h;
    cdesc.Usage = D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;
    TRY(vdev->CreateVideoProcessorEnumerator(&cdesc, &vp.enumerator));
    TRY(vdev->CreateVideoProcessor(vp.enumerator.Get(), 0, &vp.processor));

    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC ov_desc{};
    ov_desc.ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2D;
    ov_desc.Texture2D.MipSlice = 0;
    TRY(vdev->CreateVideoProcessorOutputView(shared, vp.enumerator.Get(), &ov_desc, &vp.out_view));

    UINT32 yuv_matrix = MFVideoTransferMatrix_Unknown;
    mt->GetUINT32(MF_MT_YUV_MATRIX, &yuv_matrix);
    const bool bt709 = (yuv_matrix == MFVideoTransferMatrix_BT709) ||
                       (yuv_matrix == MFVideoTransferMatrix_Unknown &&
                        ((src_rect.right - src_rect.left) >= 1280 || (src_rect.bottom - src_rect.top) >= 720));

    UINT32 nominal = MFNominalRange_16_235;
    mt->GetUINT32(MF_MT_VIDEO_NOMINAL_RANGE, &nominal);
    const bool full_range = (nominal == MFNominalRange_0_255);

    if (vctx1) {
        const DXGI_COLOR_SPACE_TYPE in_cs = bt709
            ? (full_range ? DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709 : DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709)
            : (full_range ? DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601 : DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601);
        vctx1->VideoProcessorSetStreamColorSpace1(vp.processor.Get(), 0, in_cs);
        vctx1->VideoProcessorSetOutputColorSpace1(vp.processor.Get(), DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
    } else {
        D3D11_VIDEO_PROCESSOR_COLOR_SPACE in_cs{};
        in_cs.Usage = 0;
        in_cs.RGB_Range = 0;
        in_cs.YCbCr_Matrix = bt709 ? 1 : 0;
        in_cs.YCbCr_xvYCC = 0;
        in_cs.Nominal_Range = full_range ? 2 : 1;
        vctx->VideoProcessorSetStreamColorSpace(vp.processor.Get(), 0, &in_cs);
        D3D11_VIDEO_PROCESSOR_COLOR_SPACE out_cs{};
        out_cs.Usage = 0;
        out_cs.RGB_Range = 0;
        vctx->VideoProcessorSetOutputColorSpace(vp.processor.Get(), &out_cs);
    }

    vctx->VideoProcessorSetStreamFrameFormat(vp.processor.Get(), 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
    vctx->VideoProcessorSetStreamAutoProcessingMode(vp.processor.Get(), 0, FALSE);
    vctx->VideoProcessorSetStreamSourceRect(vp.processor.Get(), 0, TRUE, &vp.src_rect);
    vctx->VideoProcessorSetStreamDestRect(vp.processor.Get(), 0, TRUE, &vp.dst_rect);
    vctx->VideoProcessorSetOutputTargetRect(vp.processor.Get(), TRUE, &vp.dst_rect);
    return S_OK;
}

inline HRESULT blit_native_frame(
    ID3D11VideoDevice* vdev, ID3D11VideoContext* vctx, NativeVpState& vp,
    ID3D11Texture2D* decoded_tex, UINT subresource_index) {
    D3D11_TEXTURE2D_DESC tdesc{};
    decoded_tex->GetDesc(&tdesc);
    ID3D11VideoProcessorInputView* active_view = nullptr;
    Microsoft::WRL::ComPtr<ID3D11VideoProcessorInputView> ephemeral_view;
    if (tdesc.ArraySize > 1 && subresource_index < tdesc.ArraySize) {
        if (vp.cached_tex != decoded_tex || vp.cached_views.size() != tdesc.ArraySize) {
            vp.cached_views.clear();
            vp.cached_views.resize(tdesc.ArraySize);
            vp.cached_tex = decoded_tex;
        }
        if (!vp.cached_views[subresource_index]) {
            D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC iv_desc{};
            iv_desc.ViewDimension = D3D11_VPIV_DIMENSION_TEXTURE2D;
            iv_desc.Texture2D.ArraySlice = subresource_index;
            TRY(vdev->CreateVideoProcessorInputView(
                decoded_tex, vp.enumerator.Get(), &iv_desc, &vp.cached_views[subresource_index]));
        }
        active_view = vp.cached_views[subresource_index].Get();
    } else {
        D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC iv_desc{};
        iv_desc.ViewDimension = D3D11_VPIV_DIMENSION_TEXTURE2D;
        iv_desc.Texture2D.ArraySlice = subresource_index;
        TRY(vdev->CreateVideoProcessorInputView(decoded_tex, vp.enumerator.Get(), &iv_desc, &ephemeral_view));
        active_view = ephemeral_view.Get();
    }
    D3D11_VIDEO_PROCESSOR_STREAM stream{};
    stream.Enable = TRUE;
    stream.pInputSurface = active_view;
    TRY(vctx->VideoProcessorBlt(vp.processor.Get(), vp.out_view.Get(), 0, 1, &stream));
    return S_OK;
}

inline HRESULT extract_dxgi_sample(
    IMFSample* sample, Microsoft::WRL::ComPtr<ID3D11Texture2D>& tex, UINT& subresource_index) {
    Microsoft::WRL::ComPtr<IMFMediaBuffer> buffer;
    if (FAILED(sample->GetBufferByIndex(0, &buffer)) || !buffer) return E_FAIL;
    Microsoft::WRL::ComPtr<IMFDXGIBuffer> dxgi_buf;
    if (FAILED(buffer.As(&dxgi_buf)) || !dxgi_buf) return kNativeVideoFallback;
    if (FAILED(dxgi_buf->GetResource(IID_PPV_ARGS(&tex))) || !tex) return kNativeVideoFallback;
    if (FAILED(dxgi_buf->GetSubresourceIndex(&subresource_index))) subresource_index = 0;
    return S_OK;
}

inline HRESULT play_native_d3d11(const IkaVideoConfig& cfg) {
    using Microsoft::WRL::ComPtr;
    const wchar_t* file = cfg.file_path;
    HANDLE parent = cfg.stop_event;
    const DWORD max_width = cfg.max_width;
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

    ComPtr<IMFAttributes> reader_attrs;
    TRY(MFCreateAttributes(&reader_attrs, 4));
    TRY(reader_attrs->SetUnknown(MF_SOURCE_READER_D3D_MANAGER, dxgi_manager));
    TRY(reader_attrs->SetUINT32(MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, TRUE));
    TRY(reader_attrs->SetUINT32(MF_SOURCE_READER_DISABLE_DXVA, FALSE));
    TRY(reader_attrs->SetUINT32(MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, FALSE));

    ComPtr<IMFSourceReader> reader;
    if (FAILED(create_native_reader(file, reader_attrs.Get(), &reader))) {
        return kNativeVideoFallback;
    }

    ComPtr<IMFMediaType> native_type;
    if (FAILED(reader->GetNativeMediaType(kFirstVideoStream, 0, &native_type))) {
        return kNativeVideoFallback;
    }
    UINT32 rotation = 0;
    if (SUCCEEDED(native_type->GetUINT32(MF_MT_VIDEO_ROTATION, &rotation)) && rotation != 0) {
        return kNativeVideoFallback;
    }
    if (is_hdr_media_type(native_type.Get())) {
        return kNativeVideoFallback;
    }

    TRY(reader->SetStreamSelection(kAllStreams, FALSE));
    if (FAILED(reader->SetStreamSelection(kFirstVideoStream, TRUE))) {
        return kNativeVideoFallback;
    }

    ComPtr<IMFMediaType> audio_probe;
    const bool has_audio_stream = SUCCEEDED(
        reader->GetNativeMediaType(kFirstAudioStream, 0, &audio_probe));
    audio_probe.Reset();

    ComPtr<IMFMediaType> dec_req;
    TRY(MFCreateMediaType(&dec_req));
    TRY(dec_req->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video));
    TRY(dec_req->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_NV12));
    if (FAILED(reader->SetCurrentMediaType(kFirstVideoStream, nullptr, dec_req.Get()))) {
        TRY(dec_req->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_P010));
        if (FAILED(reader->SetCurrentMediaType(kFirstVideoStream, nullptr, dec_req.Get()))) {
            return kNativeVideoFallback;
        }
    }

    ComPtr<IMFMediaType> cur_type;
    TRY(reader->GetCurrentMediaType(kFirstVideoStream, &cur_type));
    if (is_hdr_media_type(cur_type.Get())) {
        return kNativeVideoFallback;
    }

    const bool has_cover = cfg.has_cover && std::isfinite(cfg.cover_start) && std::isfinite(cfg.cover_end) &&
                           cfg.cover_end > cfg.cover_start && cfg.cover_start >= 0.0;
    const LONGLONG cover_start_100ns = has_cover ? static_cast<LONGLONG>(std::llround(cfg.cover_start * 10'000'000.0)) : 0;
    const LONGLONG cover_end_100ns = has_cover ? static_cast<LONGLONG>(std::llround(cfg.cover_end * 10'000'000.0)) : 0;
    if (has_cover) {
        PROPVARIANT seek_var{};
        seek_var.vt = VT_I8;
        seek_var.hVal.QuadPart = cover_start_100ns;
        reader->SetCurrentPosition(GUID_NULL, seek_var);
    }

    double duration = 0.0;
    {
        PROPVARIANT dur_var{};
        if (SUCCEEDED(reader->GetPresentationAttribute(kMediaSource, MF_PD_DURATION, &dur_var))) {
            if (dur_var.vt == VT_UI8) {
                duration = static_cast<double>(dur_var.uhVal.QuadPart) / 10'000'000.0;
            }
            PropVariantClear(&dur_var);
        }
    }

    // Decode the first real frame BEFORE creating the shared texture so we know
    // whether D3D11VA hardware zero-copy (IMFDXGIBuffer) is active.
    ComPtr<IMFSample> first_sample;
    ComPtr<ID3D11Texture2D> first_tex;
    UINT first_subres = 0;
    LONGLONG first_pts = 0;
    LONGLONG last_dur_100ns = 333333;
    for (int tries = 0; tries < 240; ++tries) {
        if (WaitForSingleObject(parent, 0) == WAIT_OBJECT_0) return S_OK;
        DWORD flags = 0;
        LONGLONG pts = 0;
        ComPtr<IMFSample> sample;
        const HRESULT hr = reader->ReadSample(
            kFirstVideoStream, 0, nullptr, &flags, &pts, &sample);
        if (FAILED(hr)) return kNativeVideoFallback;
        if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
            ComPtr<IMFMediaType> updated;
            if (SUCCEEDED(reader->GetCurrentMediaType(kFirstVideoStream, &updated))) {
                cur_type = updated;
                if (is_hdr_media_type(cur_type.Get())) return kNativeVideoFallback;
            }
        }
        if (flags & MF_SOURCE_READERF_ENDOFSTREAM) {
            return kNativeVideoFallback;
        }
        if (!sample) continue;
        LONGLONG dur = 0;
        sample->GetSampleDuration(&dur);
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

    NativeVpState vp;
    const bool loop_fade = cfg.loop_fade != 0;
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
        if (loop_fade && duration > 4.0 && FAILED(loop.capture(device, context, shared.Get(), desc))) {
            loop = {};
        }
        TRY_CFG(cfg, context->Signal(ready.Get(), serial));
        context->Flush();
        cache_first_frame_to(cfg.cache_frame_path, context, shared.Get());
        if (loop_fade && loop.head && FAILED(loop.prepare(device, shared.Get(), duration))) {
            loop = {};
        }
    }
    if (!publish_info_to(cfg.info_path, cfg.frame_event_name, desc, texture_handle, ready_handle.value, used_handle.value)) return E_FAIL;

    const bool warm = cfg.warm != 0;
    SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);

    Handle consumed{CreateEventW(nullptr, FALSE, FALSE, nullptr)};
    if (!consumed.value) return HRESULT_FROM_WIN32(GetLastError());

    Handle wait_timer{CreateWaitableTimerExW(
        nullptr, nullptr, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS)};
    if (!wait_timer.value) {
        wait_timer.value = CreateWaitableTimerW(nullptr, FALSE, nullptr);
    }
    if (!wait_timer.value) return HRESULT_FROM_WIN32(GetLastError());

    Handle audio_event{(!has_cover && has_audio_stream)
        ? open_named_event(cfg.audio_event_name, SYNCHRONIZE) : nullptr};
    Handle audio_wake{(!has_cover && has_audio_stream)
        ? open_named_event(cfg.audio_wake_name, SYNCHRONIZE) : nullptr};
    NativeAudio audio_player;

    LARGE_INTEGER qpc_freq{};
    QueryPerformanceFrequency(&qpc_freq);

    bool paused = warm;
    bool muted = true;
    bool clock_anchored = false;
    bool loop_wrapped = false;
    LONGLONG base_qpc = 0;
    LONGLONG base_pts_100ns = first_pts;
    LONGLONG last_present_qpc = 0;
    LONGLONG current_pts_100ns = first_pts;
    UINT64 armed = 0;
    UINT64 trim_at_serial = 0;
    int eof_streak = 0;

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

    bool warm_trimmed = !warm;
    while (WaitForSingleObject(parent, 0) == WAIT_TIMEOUT) {
        sync_audio_mute();

        if (serial && used->GetCompletedValue() < serial) {
            if (armed != serial) {
                TRY(used->SetEventOnCompletion(serial, consumed.value));
                armed = serial;
            }
            HANDLE waits[3] = {parent, consumed.value, audio_wake.value};
            const DWORD count = audio_wake.value ? 3 : 2;
            const DWORD timeout_ms = paused ? (warm_trimmed ? INFINITE : 200) : 80;
            const DWORD res = WaitForMultipleObjects(count, waits, FALSE, timeout_ms);
            if (res == WAIT_OBJECT_0) break;
            if (res == WAIT_FAILED) return HRESULT_FROM_WIN32(GetLastError());
            if (res == WAIT_TIMEOUT) {
                if (!paused) {
                    paused = true;
                    audio_player.set_paused(true);
                    d3d.trim_gpu();
                    SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
                } else if (!warm_trimmed) {
                    warm_trimmed = true;
                    SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
                }
            } else if (audio_wake.value && res == WAIT_OBJECT_0 + 2) {
                sync_audio_mute();
            }
            continue;
        }

        if (paused) {
            paused = false;
            clock_anchored = false;
            audio_player.set_paused(false);
        }

        DWORD flags = 0;
        LONGLONG pts = 0;
        ComPtr<IMFSample> sample;
        const HRESULT hr = reader->ReadSample(
            kFirstVideoStream, 0, nullptr, &flags, &pts, &sample);
        if (FAILED(hr)) return hr;

        bool vp_dirty = false;
        if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
            ComPtr<IMFMediaType> updated;
            if (SUCCEEDED(reader->GetCurrentMediaType(kFirstVideoStream, &updated))) {
                cur_type = updated;
                vp_dirty = true;
            }
        }

        if ((flags & MF_SOURCE_READERF_ENDOFSTREAM) || (has_cover && pts >= cover_end_100ns)) {
            if (++eof_streak > 2) {
                return E_FAIL;
            }
            {
                std::lock_guard ctx_guard(d3d.ctx_lock);
                vp.cached_views.clear();
                vp.cached_tex = nullptr;
            }
            const LONGLONG loop_start = has_cover ? cover_start_100ns : 0;
            PROPVARIANT seek_var{};
            seek_var.vt = VT_I8;
            seek_var.hVal.QuadPart = loop_start;
            TRY(reader->SetCurrentPosition(GUID_NULL, seek_var));
            clock_anchored = false;
            loop_wrapped = true;
            trim_at_serial = serial + 2;
            audio_player.resync(loop_start);
            continue;
        }

        if (!sample) continue;
        eof_streak = 0;

        LONGLONG sample_dur = 0;
        sample->GetSampleDuration(&sample_dur);
        if (has_cover && sample_dur > 0 && pts + sample_dur <= cover_start_100ns) {
            continue;
        }

        ComPtr<ID3D11Texture2D> tex;
        UINT subres = 0;
        if (FAILED(extract_dxgi_sample(sample.Get(), tex, subres))) continue;

        D3D11_TEXTURE2D_DESC tex_desc{};
        tex->GetDesc(&tex_desc);
        const bool need_vp = vp_dirty || tex_desc.Width != vp.tex_w || tex_desc.Height != vp.tex_h;
        RECT new_src{};
        if (need_vp) {
            UINT nw = 0, nh = 0;
            compute_video_rects(cur_type.Get(), tex_desc.Width, tex_desc.Height, new_src, nw, nh);
        }

        // Pace presentation to native video PTS using high-resolution QPC timer.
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
                    // Re-anchor after system sleep/hitch so playback never fast-forwards.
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
            if (rem_100ns <= 2000) break; // < 0.2 ms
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

        if (serial == 60 || (trim_at_serial && serial >= trim_at_serial)) {
            trim_at_serial = 0;
            d3d.trim_gpu();
            SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
        }
    }

    audio_player.stop();
    return S_OK;
}
