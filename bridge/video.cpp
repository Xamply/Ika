#include <windows.h>
#include <d3d11_4.h>
#include <dxgi.h>
#include <dxgi1_3.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfmediaengine.h>
#include <oleauto.h>
#include <wrl.h>
#include <wrl/implements.h>
#include <wincodec.h>
#include "mpv/client.h"
#include "mpv/render.h"
#include "mpv/render_d3d11.h"
#include <algorithm>
#include <atomic>
#include <cmath>
#include <initializer_list>
#include <string>
#include <utility>
#include <vector>
#include <chrono>
#include <timeapi.h>
#include "audio_sessions.h"
#include "frame_cache.h"

using Microsoft::WRL::ComPtr;
using Microsoft::WRL::Make;
using Microsoft::WRL::RuntimeClass;
using Microsoft::WRL::RuntimeClassFlags;
using Microsoft::WRL::ClassicCom;

class Events final : public RuntimeClass<RuntimeClassFlags<ClassicCom>, IMFMediaEngineNotify> {
public:
    std::atomic<HRESULT> failure{S_OK};
    IFACEMETHODIMP EventNotify(DWORD event, DWORD_PTR, DWORD param) override {
        if (event == MF_MEDIA_ENGINE_EVENT_ERROR) {
            const auto hr = static_cast<HRESULT>(param);
            failure = FAILED(hr) ? hr : E_FAIL;
        }
        return S_OK;
    }
};

#define WIDEN_IMPL(s) L##s
#define WIDEN(s) WIDEN_IMPL(s)
#define TRY(expression) do { const HRESULT status = (expression); if (FAILED(status)) { \
    log_status(WIDEN(#expression), status); return status; } } while (false)

struct Handle {
    HANDLE value{};
    ~Handle() { if (value) CloseHandle(value); }
};
struct Player {
    ComPtr<IMFMediaEngine> engine;
    ~Player() { if (engine) engine->Shutdown(); }
};

// libmpv is loaded at runtime so the launcher can ship its selected mpv build
// beside video.exe without linking the GPL player into this small bridge.
struct MpvApi {
    HMODULE module{};
    decltype(&mpv_create) create{};
    decltype(&mpv_initialize) initialize{};
    decltype(&mpv_terminate_destroy) terminate_destroy{};
    decltype(&mpv_set_option_string) set_option_string{};
    decltype(&mpv_command) command{};
    decltype(&mpv_set_property_string) set_property_string{};
    decltype(&mpv_get_property) get_property{};
    decltype(&mpv_wait_event) wait_event{};
    decltype(&mpv_render_context_create) render_context_create{};
    decltype(&mpv_render_context_set_update_callback) render_context_set_update_callback{};
    decltype(&mpv_render_context_get_info) render_context_get_info{};
    decltype(&mpv_render_context_update) render_context_update{};
    decltype(&mpv_render_context_render) render_context_render{};
    decltype(&mpv_render_context_free) render_context_free{};

    ~MpvApi() { if (module) FreeLibrary(module); }

    bool load(const wchar_t* mpv_dll_dir = nullptr) {
        std::vector<std::wstring> candidates;
        if (mpv_dll_dir && *mpv_dll_dir) {
            std::wstring dir(mpv_dll_dir);
            if (dir.back() != L'\\' && dir.back() != L'/') dir.push_back(L'\\');
            candidates.push_back(dir + L"libmpv-2.dll");
            candidates.push_back(dir + L"mpv-2.dll");
        }
        wchar_t explicit_path[32768]{};
        const DWORD n = GetEnvironmentVariableW(L"IKA_MPV_DLL", explicit_path, ARRAYSIZE(explicit_path));
        if (n && n < ARRAYSIZE(explicit_path)) candidates.emplace_back(explicit_path);
        wchar_t executable[32768]{};
        const DWORD length = GetModuleFileNameW(nullptr, executable, ARRAYSIZE(executable));
        if (length && length < ARRAYSIZE(executable)) {
            std::wstring beside(executable, length);
            const auto slash = beside.find_last_of(L"\\/");
            if (slash != std::wstring::npos) {
                beside.resize(slash + 1);
                candidates.push_back(beside + L"libmpv-2.dll");
                candidates.push_back(beside + L"mpv-2.dll");
            }
        }
        candidates.emplace_back(L"libmpv-2.dll");
        candidates.emplace_back(L"mpv-2.dll");
        for (const auto& candidate : candidates) {
            module = LoadLibraryExW(candidate.c_str(), nullptr, LOAD_WITH_ALTERED_SEARCH_PATH);
            if (module) break;
        }
        if (!module) return false;
#define MPV_LOAD(member, symbol) member = reinterpret_cast<decltype(member)>(GetProcAddress(module, symbol)); if (!member) return false
        MPV_LOAD(create, "mpv_create");
        MPV_LOAD(initialize, "mpv_initialize");
        MPV_LOAD(terminate_destroy, "mpv_terminate_destroy");
        MPV_LOAD(set_option_string, "mpv_set_option_string");
        MPV_LOAD(command, "mpv_command");
        MPV_LOAD(set_property_string, "mpv_set_property_string");
        MPV_LOAD(get_property, "mpv_get_property");
        MPV_LOAD(wait_event, "mpv_wait_event");
        MPV_LOAD(render_context_create, "mpv_render_context_create");
        MPV_LOAD(render_context_set_update_callback, "mpv_render_context_set_update_callback");
        MPV_LOAD(render_context_get_info, "mpv_render_context_get_info");
        MPV_LOAD(render_context_update, "mpv_render_context_update");
        MPV_LOAD(render_context_render, "mpv_render_context_render");
        MPV_LOAD(render_context_free, "mpv_render_context_free");
#undef MPV_LOAD
        return true;
    }
};

struct MpvPlayer {
    MpvApi api;
    mpv_handle* handle{};
    mpv_render_context* render{};
    ~MpvPlayer() {
        if (render) api.render_context_free(render);
        if (handle) api.terminate_destroy(handle);
    }
};

// Keep one copy of the first decoded frame. Near the loop point, blend it
// over the live frame in place; no extra decoder or intermediate render target.
struct LoopFade {
    ComPtr<ID3D11Texture2D> head;
    ComPtr<ID3D11ShaderResourceView> picture;
    ComPtr<ID3D11RenderTargetView> target;
    ComPtr<ID3D11VertexShader> vs;
    ComPtr<ID3D11PixelShader> ps;
    ComPtr<ID3D11BlendState> blend;
    D3D11_VIEWPORT viewport{};
    double duration{};

    HRESULT capture(ID3D11Device* device, ID3D11DeviceContext* context,
                    ID3D11Texture2D* shared, D3D11_TEXTURE2D_DESC desc) {
        viewport = {0.f, 0.f, static_cast<float>(desc.Width), static_cast<float>(desc.Height), 0.f, 1.f};
        desc.MiscFlags = 0;
        desc.BindFlags = D3D11_BIND_SHADER_RESOURCE;
        TRY(device->CreateTexture2D(&desc, nullptr, &head));
        context->CopyResource(head.Get(), shared);
        return S_OK;
    }

    HRESULT prepare(ID3D11Device* device, ID3D11Texture2D* shared, double seconds) {
        static constexpr char shader[] = R"(
            float4 vertex(uint i : SV_VertexID) : SV_Position {
                return float4(i == 1 ? 3.0 : -1.0, i == 2 ? -3.0 : 1.0, 0.0, 1.0);
            }
            Texture2D<float4> head : register(t0);
            float4 pixel(float4 p : SV_Position) : SV_Target {
                return head.Load(int3(int2(p.xy), 0));
            }
        )";
        ComPtr<ID3DBlob> vertex, pixel;
        HMODULE compiler = LoadLibraryW(L"d3dcompiler_47.dll");
        if (!compiler) return HRESULT_FROM_WIN32(GetLastError());
        struct CompilerGuard {
            HMODULE m;
            ~CompilerGuard() { if (m) FreeLibrary(m); }
        } compiler_guard{compiler};
        using D3DCompileFn = HRESULT(WINAPI*)(
            LPCVOID, SIZE_T, LPCSTR, const D3D_SHADER_MACRO*, ID3DInclude*,
            LPCSTR, LPCSTR, UINT, UINT, ID3DBlob**, ID3DBlob**);
        const auto compile = reinterpret_cast<D3DCompileFn>(GetProcAddress(compiler, "D3DCompile"));
        if (!compile) return HRESULT_FROM_WIN32(GetLastError());
        {
            ComPtr<ID3DBlob> vblob, pblob;
            TRY(compile(shader, sizeof(shader) - 1, nullptr, nullptr, nullptr,
                        "vertex", "vs_4_0", 0, 0, &vblob, nullptr));
            TRY(compile(shader, sizeof(shader) - 1, nullptr, nullptr, nullptr,
                        "pixel", "ps_4_0", 0, 0, &pblob, nullptr));
            vertex = std::move(vblob);
            pixel = std::move(pblob);
            TRY(device->CreateVertexShader(vertex->GetBufferPointer(), vertex->GetBufferSize(), nullptr, &vs));
            TRY(device->CreatePixelShader(pixel->GetBufferPointer(), pixel->GetBufferSize(), nullptr, &ps));
            vertex.Reset();
            pixel.Reset();
        }
        D3D11_BLEND_DESC state{};
        auto& rt = state.RenderTarget[0];
        rt.BlendEnable = TRUE;
        rt.SrcBlend = D3D11_BLEND_BLEND_FACTOR;
        rt.DestBlend = D3D11_BLEND_INV_BLEND_FACTOR;
        rt.BlendOp = rt.BlendOpAlpha = D3D11_BLEND_OP_ADD;
        rt.SrcBlendAlpha = D3D11_BLEND_ONE;
        rt.DestBlendAlpha = D3D11_BLEND_ZERO;
        rt.RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_RED | D3D11_COLOR_WRITE_ENABLE_GREEN |
                                   D3D11_COLOR_WRITE_ENABLE_BLUE;
        TRY(device->CreateBlendState(&state, &blend));
        TRY(device->CreateRenderTargetView(shared, nullptr, &target));
        TRY(device->CreateShaderResourceView(head.Get(), nullptr, &picture));
        duration = seconds;
        return S_OK;
    }

    void apply(ID3D11DeviceContext* context, double position) const {
        if (duration == 0.0 || !std::isfinite(position)) return;
        const double span = (std::min)(0.65, duration * 0.12);
        const double left = duration - position;
        if (left >= span) return;
        const auto t = static_cast<float>(1.0 - (std::max)(0.0, left) / span);
        const auto w = t * t * (3.0f - 2.0f * t);
        const float factors[]{w, w, w, w};
        ID3D11RenderTargetView* rtv = target.Get();
        ID3D11ShaderResourceView* srv = picture.Get();
        context->IASetInputLayout(nullptr);
        context->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        context->VSSetShader(vs.Get(), nullptr, 0);
        context->GSSetShader(nullptr, nullptr, 0);
        context->PSSetShader(ps.Get(), nullptr, 0);
        context->PSSetShaderResources(0, 1, &srv);
        context->RSSetState(nullptr);
        context->RSSetViewports(1, &viewport);
        context->OMSetRenderTargets(1, &rtv, nullptr);
        context->OMSetBlendState(blend.Get(), factors, 0xffffffff);
        context->Draw(3, 0);
        context->OMSetRenderTargets(0, nullptr, nullptr);
        context->OMSetBlendState(nullptr, nullptr, 0xffffffff);
        srv = nullptr;
        context->PSSetShaderResources(0, 1, &srv);
    }
};

#include "native_video.h"
#include "mp4_mft_video.h"

static HRESULT still(const IkaVideoConfig& cfg) {
    const wchar_t* file = cfg.file_path;
    HANDLE parent = cfg.stop_event;
    SharedD3d11Lease d3d_lease;
    TRY_CFG(cfg, d3d_lease.acquire(false));
    auto& d3d = d3d_lease.get();
    ID3D11Device* device = d3d.device.Get();
    ID3D11Device5* dev5 = d3d.dev5.Get();
    ID3D11DeviceContext4* context = d3d.context.Get();
    D3D11_TEXTURE2D_DESC desc{};
    ComPtr<ID3D11Texture2D> shared;
    {
        ComPtr<IWICImagingFactory> factory;
        ComPtr<IWICBitmapDecoder> decoder;
        ComPtr<IWICBitmapFrameDecode> frame;
        ComPtr<IWICFormatConverter> convert;
        TRY(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&factory)));
        TRY(factory->CreateDecoderFromFilename(file, nullptr, GENERIC_READ, WICDecodeMetadataCacheOnDemand, &decoder));
        TRY(decoder->GetFrame(0, &frame));
        TRY(frame->GetSize(&desc.Width, &desc.Height));
        if (!desc.Width || !desc.Height || desc.Width > 8192 || desc.Height > 8192) return E_INVALIDARG;
        TRY(factory->CreateFormatConverter(&convert));
        TRY(convert->Initialize(frame.Get(), GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone,
                                nullptr, 0.0, WICBitmapPaletteTypeCustom));
        const UINT stride = desc.Width * 4;
        const UINT size = stride * desc.Height;
        std::vector<BYTE> pixels(size);
        TRY(convert->CopyPixels(nullptr, stride, size, pixels.data()));
        desc.MipLevels = desc.ArraySize = desc.SampleDesc.Count = 1;
        desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
        desc.BindFlags = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
        desc.MiscFlags = D3D11_RESOURCE_MISC_SHARED;
        const D3D11_SUBRESOURCE_DATA initial{pixels.data(), stride, size};
        TRY(device->CreateTexture2D(&desc, &initial, &shared));
    }
    ComPtr<IDXGIResource> resource;
    HANDLE texture{};
    TRY(shared.As(&resource));
    TRY(resource->GetSharedHandle(&texture));
    ComPtr<ID3D11Fence> ready, used;
    Handle ready_handle, used_handle;
    TRY(dev5->CreateFence(0, D3D11_FENCE_FLAG_SHARED, IID_PPV_ARGS(&ready)));
    TRY(dev5->CreateFence(0, D3D11_FENCE_FLAG_SHARED, IID_PPV_ARGS(&used)));
    TRY(ready->CreateSharedHandle(nullptr, GENERIC_ALL, nullptr, &ready_handle.value));
    TRY(used->CreateSharedHandle(nullptr, GENERIC_ALL, nullptr, &used_handle.value));
    {
        std::lock_guard ctx_guard(d3d.ctx_lock);
        TRY_CFG(cfg, context->Signal(ready.Get(), 1));
        context->Flush();
        cache_first_frame_to(cfg.cache_frame_path, context, shared.Get());
    }
    if (!publish_info_to(cfg.info_path, cfg.frame_event_name, desc, texture, ready_handle.value, used_handle.value)) return E_FAIL;
    SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
    // The image is immutable; keep its handles alive without submitting fake frames.
    return WaitForSingleObject(parent, INFINITE) == WAIT_OBJECT_0 ? S_OK : E_FAIL;
}

static std::string utf8_path(const wchar_t* path) {
    const int count = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, path, -1,
                                          nullptr, 0, nullptr, nullptr);
    if (count <= 1) return {};
    std::string result(static_cast<size_t>(count), '\0');
    if (!WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, path, -1,
                             result.data(), count, nullptr, nullptr)) return {};
    result.resize(static_cast<size_t>(count - 1));
    return result;
}

static HRESULT mpv_failure(const IkaVideoConfig& cfg, const wchar_t* message, int error = 0) {
    log_status_to(cfg.log_path, message, error < 0 ? E_FAIL : HRESULT_FROM_WIN32(ERROR_GEN_FAILURE));
    return E_FAIL;
}

// MPV's D3D11 render API lets its decoder write straight into the one shared
// texture consumed by the DX12 viewer. This removes Media Foundation's
// TransferVideoFrame compositor and its extra 3D pass while retaining the
// existing fence and first-frame contract.
static HRESULT play_mpv(const IkaVideoConfig& cfg) {
    const wchar_t* file = cfg.file_path;
    HANDLE parent = cfg.stop_event;
    const DWORD max_width = cfg.max_width;
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> immediate;
    TRY_CFG(cfg, D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, nullptr, 0,
        D3D11_SDK_VERSION, &device, nullptr, &immediate));
    ComPtr<ID3D11Multithread> guard;
    TRY_CFG(cfg, device.As(&guard));
    guard->SetMultithreadProtected(TRUE);
    ComPtr<ID3D11Device5> dev5;
    ComPtr<ID3D11DeviceContext4> context;
    TRY_CFG(cfg, device.As(&dev5));
    TRY_CFG(cfg, immediate.As(&context));

    Handle update{CreateEventW(nullptr, FALSE, FALSE, nullptr)};
    Handle consumed{CreateEventW(nullptr, FALSE, FALSE, nullptr)};
    if (!update.value || !consumed.value) return HRESULT_FROM_WIN32(GetLastError());
    // Destroy libmpv before closing the event its render callback can signal.
    MpvPlayer player;
    if (!player.api.load(cfg.mpv_dll_dir)) return HRESULT_FROM_WIN32(ERROR_MOD_NOT_FOUND);
    player.handle = player.api.create();
    if (!player.handle) return mpv_failure(cfg, L"mpv_create failed");
    const auto option = [&](const char* name, const char* value) {
        return player.api.set_option_string(player.handle, name, value);
    };
    const bool copy_decode = cfg.mpv_copy != 0;
    const bool software_decode = cfg.mpv_software != 0;
    // D3D11VA zero-copy and direct rendering are the key differences from the
    // old Media Foundation path. No OSD, scripts, subtitles or audio output
    // are needed for a wallpaper; the launcher controls mute separately.
    for (const auto [name, value] : std::initializer_list<std::pair<const char*, const char*>>{
        {"vo", "libmpv"}, {"profile", "fast"},
        {"hwdec", software_decode ? "no" : (copy_decode ? "d3d11va-copy" : "d3d11va")},
        {"d3d11va-zero-copy", software_decode || copy_decode ? "no" : "yes"},
        {"vd-lavc-dr", "yes"}, {"vd-lavc-threads", "2"},
        {"hwdec-extra-frames", (max_width && max_width <= 720) ? "2" : "3"}, {"loop-file", "inf"},
        {"keepaspect", "yes"},
        {"panscan", "1"}, {"osd-level", "0"}, {"osc", "no"}, {"sub", "no"},
        {"load-scripts", "no"}, {"audio-client-name", "Ika MPV"},
        // Never let mpv trade source frames for a lower GPU figure. Hardware
        // decode plus zero-copy presentation keeps the native cadence while
        // avoiding a second software/compositor copy.
        {"mute", "yes"}, {"volume", "0"},
        {"pause", "yes"},
        // Dropping decoded frames reduces GPU use but breaks source cadence.
        {"framedrop", "no"}, {"interpolation", "no"},
        {"video-timing-offset", "0"},
        {"demuxer-max-bytes", (max_width && max_width <= 720) ? "2MiB" : "6MiB"},
        {"demuxer-max-back-bytes", "0MiB"}, {"cache", "no"},
        {"cache-secs", "0"}, {"video-reversal-buffer", "0"},
        {"audio-reversal-buffer", "0"},
        {"scale", "bilinear"}, {"cscale", "bilinear"}, {"dscale", "bilinear"},
        {"dither-depth", "no"}, {"correct-downscaling", "no"}, {"sigmoid-upscaling", "no"},
        {"hdr-compute-peak", "no"},
    }) {
        if (option(name, value) < 0) return mpv_failure(cfg, L"mpv option rejected");
    }
    const bool want_audio = cfg.audio_event_name && *cfg.audio_event_name && !cfg.has_cover;
    if (!want_audio) {
        if (option("audio", "no") < 0) return mpv_failure(cfg, L"mpv audio disable rejected");
    }
    if (cfg.has_cover) {
        char cover_start[48]{}, cover_end[48]{};
        snprintf(cover_start, sizeof(cover_start), "%.6f", cfg.cover_start);
        snprintf(cover_end, sizeof(cover_end), "%.6f", cfg.cover_end);
        if (option("start", cover_start) < 0 || option("ab-loop-a", cover_start) < 0 ||
            option("ab-loop-b", cover_end) < 0)
            return mpv_failure(cfg, L"mpv profile cover options rejected");
    }
    if (player.api.initialize(player.handle) < 0) return mpv_failure(cfg, L"mpv_initialize failed");
    mpv_d3d11_init_params init{device.Get()};
    const char* api_type = MPV_RENDER_API_TYPE_D3D11;
    mpv_render_param render_init[] = {
        {MPV_RENDER_PARAM_API_TYPE, const_cast<char*>(api_type)},
        {MPV_RENDER_PARAM_D3D11_INIT_PARAMS, &init},
        {MPV_RENDER_PARAM_INVALID, nullptr},
    };
    if (player.api.render_context_create(&player.render, player.handle, render_init) < 0)
        return mpv_failure(cfg, L"mpv D3D11 render context failed");
    player.api.render_context_set_update_callback(player.render, [](void* event) {
        SetEvent(static_cast<HANDLE>(event));
    }, update.value);
    const auto source = utf8_path(file);
    if (source.empty()) return E_INVALIDARG;
    const char* load[] = {"loadfile", source.c_str(), "replace", nullptr};
    if (player.api.command(player.handle, load) < 0) return mpv_failure(cfg, L"mpv loadfile failed");

    DWORD width = 0, height = 0;
    for (int attempt = 0; attempt != 10000 && (!width || !height); ++attempt) {
        const auto* event = player.api.wait_event(player.handle, 0.001);
        if (event && (event->event_id == MPV_EVENT_SHUTDOWN || event->event_id == MPV_EVENT_END_FILE))
            return mpv_failure(cfg, L"mpv ended before publishing a frame");
        int64_t w = 0, h = 0;
        if (player.api.get_property(player.handle, "video-params/w", MPV_FORMAT_INT64, &w) >= 0 &&
            player.api.get_property(player.handle, "video-params/h", MPV_FORMAT_INT64, &h) >= 0 &&
            w > 0 && h > 0 && w <= 8192 && h <= 8192) {
            width = static_cast<DWORD>(w);
            height = static_cast<DWORD>(h);
        }
    }
    if (!width || !height) return mpv_failure(cfg, L"mpv video dimensions unavailable");
    // Cap superultrawide / 8K render targets within 4K / primary-screen bounds
    // so textures stay below hardware overlay limits and avoid excessive VRAM/copy load.
    fit_video_output(max_width, width, height);
    D3D11_TEXTURE2D_DESC desc{};
    desc.Width = width;
    desc.Height = height;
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

    const bool warm = cfg.warm != 0;
    Handle audio{want_audio ? open_named_event(cfg.audio_event_name, SYNCHRONIZE) : nullptr};
    SceneAudio audio_session(want_audio ? cfg.audio_event_name : nullptr,
                             want_audio ? cfg.audio_wake_name : nullptr);
    if (want_audio) audio_session.start(GetCurrentProcessId());
    bool muted = true;
    bool paused = true;
    LoopFade loop;
    double duration = 0.0;
    UINT64 serial = 0;
    UINT64 armed = 0;
    const bool loop_fade = cfg.loop_fade != 0;
    const HANDLE waits_for_use[] = {parent, consumed.value};
    const HANDLE waits_for_mpv[] = {parent, update.value};

    while (WaitForSingleObject(parent, 0) == WAIT_TIMEOUT) {
        if (serial && used->GetCompletedValue() < serial) {
            if (armed != serial) {
                TRY(used->SetEventOnCompletion(serial, consumed.value));
                armed = serial;
            }
            // A hidden or retained preview eventually stops consuming. Pause
            // once, then sleep until the viewer actually uses that frame.
            const DWORD result = WaitForMultipleObjects(2, waits_for_use, FALSE, paused ? INFINITE : 80);
            if (result == WAIT_OBJECT_0) break;
            if (result == WAIT_FAILED) return HRESULT_FROM_WIN32(GetLastError());
            if (result == WAIT_TIMEOUT) {
                player.api.set_property_string(player.handle, "pause", "yes");
                paused = true;
                SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
            }
            continue;
        }
        if (paused) {
            player.api.set_property_string(player.handle, "pause", "no");
            paused = false;
        }
        const bool mute = !audio.value || WaitForSingleObject(audio.value, 0) != WAIT_OBJECT_0;
        if (mute != muted) {
            player.api.set_property_string(player.handle, "mute", mute ? "yes" : "no");
            player.api.set_property_string(player.handle, "volume", mute ? "0" : "100");
            audio_session.refresh();
            muted = mute;
        }
        while (const auto* event = player.api.wait_event(player.handle, 0.0)) {
            if (event->event_id == MPV_EVENT_NONE) break;
            if (event->event_id == MPV_EVENT_SHUTDOWN) {
                return mpv_failure(cfg, L"mpv shutdown");
            }
        }
        const auto updates = player.api.render_context_update(player.render);
        if (!(updates & MPV_RENDER_UPDATE_FRAME)) {
            // Let libmpv wake us as soon as the next frame can render.
            const DWORD result = WaitForMultipleObjects(2, waits_for_mpv, FALSE, 100);
            if (result == WAIT_OBJECT_0) break;
            if (result == WAIT_FAILED) return HRESULT_FROM_WIN32(GetLastError());
            continue;
        }
        mpv_render_frame_info frame_info{};
        mpv_render_param info_param{MPV_RENDER_PARAM_NEXT_FRAME_INFO, &frame_info};
        if (player.api.render_context_get_info(player.render, info_param) < 0 ||
            !(frame_info.flags & MPV_RENDER_FRAME_INFO_PRESENT)) {
            const DWORD result = WaitForMultipleObjects(2, waits_for_mpv, FALSE, 4);
            if (result == WAIT_OBJECT_0) break;
            if (result == WAIT_FAILED) return HRESULT_FROM_WIN32(GetLastError());
            continue;
        }
        const bool repeat = (frame_info.flags & MPV_RENDER_FRAME_INFO_REPEAT) != 0;

        mpv_d3d11_fbo fbo{shared.Get()};
        int block = 1;
        int skip = repeat ? 1 : 0;
        mpv_render_param render_params[] = {
            {MPV_RENDER_PARAM_D3D11_FBO, &fbo},
            {MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, &block},
            {MPV_RENDER_PARAM_SKIP_RENDERING, &skip},
            {MPV_RENDER_PARAM_INVALID, nullptr},
        };
        if (player.api.render_context_render(player.render, render_params) < 0) {
            return mpv_failure(cfg, L"mpv D3D11 frame render failed");
        }
        if (skip) continue;

        if (!serial) {
            double seconds = 0.0;
            if (player.api.get_property(player.handle, "duration", MPV_FORMAT_DOUBLE, &seconds) >= 0)
                duration = seconds;
            if (loop_fade && duration > 4.0 && FAILED(loop.capture(device.Get(), context.Get(), shared.Get(), desc)))
                loop = {};
        } else if (loop_fade && loop.duration > 0.0) {
            double position = 0.0;
            if (player.api.get_property(player.handle, "time-pos", MPV_FORMAT_DOUBLE, &position) >= 0)
                loop.apply(context.Get(), position);
        }
        TRY(context->Signal(ready.Get(), ++serial));
        context->Flush();
        if (serial == 1) {
            if (warm) {
                player.api.set_property_string(player.handle, "pause", "yes");
                paused = true;
            }
            cache_first_frame_to(cfg.cache_frame_path, context.Get(), shared.Get());
            if (!publish_info_to(cfg.info_path, cfg.frame_event_name, desc, texture_handle, ready_handle.value, used_handle.value)) return E_FAIL;
            if (loop_fade && loop.head && FAILED(loop.prepare(device.Get(), shared.Get(), duration))) loop = {};
            SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
        } else if (serial == 60) {
            SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
        }
    }
    return S_OK;
}

static HRESULT play_media_foundation(const IkaVideoConfig& cfg) {
    const wchar_t* file = cfg.file_path;
    HANDLE parent = cfg.stop_event;
    const bool image = cfg.is_image != 0;
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> immediate;
    TRY_CFG(cfg, D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, nullptr, 0,
        D3D11_SDK_VERSION, &device, nullptr, &immediate));
    ComPtr<ID3D11Multithread> guard;
    TRY_CFG(cfg, device.As(&guard));
    guard->SetMultithreadProtected(TRUE);
    ComPtr<ID3D11Device5> dev5;
    ComPtr<ID3D11DeviceContext4> context;
    TRY_CFG(cfg, device.As(&dev5));
    TRY_CFG(cfg, immediate.As(&context));
    if (image) return still(cfg);

    UINT token{};
    ComPtr<IMFDXGIDeviceManager> manager;
    TRY(MFCreateDXGIDeviceManager(&token, &manager));
    TRY(manager->ResetDevice(device.Get(), token));
    const auto events = Make<Events>();
    if (!events) return E_OUTOFMEMORY;
    ComPtr<IMFAttributes> attrs;
    TRY(MFCreateAttributes(&attrs, 3));
    TRY(attrs->SetUnknown(MF_MEDIA_ENGINE_CALLBACK, events.Get()));
    TRY(attrs->SetUnknown(MF_MEDIA_ENGINE_DXGI_MANAGER, manager.Get()));
    TRY(attrs->SetUINT32(MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM));
    ComPtr<IMFMediaEngineClassFactory> factory;
    TRY(CoCreateInstance(CLSID_MFMediaEngineClassFactory, nullptr, CLSCTX_INPROC_SERVER,
        IID_PPV_ARGS(&factory)));
    Player player;
    TRY(factory->CreateInstance(0, attrs.Get(), &player.engine));
    auto engine = player.engine.Get();
    TRY(engine->SetMuted(TRUE));
    TRY(engine->SetVolume(0.0));
    Handle audio{open_named_event(cfg.audio_event_name, SYNCHRONIZE)};
    // Enforce the setting on the WASAPI session too: Media Foundation can
    // create a new audio renderer when the source or output device changes.
    SceneAudio audio_session(cfg.audio_event_name, cfg.audio_wake_name);
    if (cfg.audio_event_name && *cfg.audio_event_name) audio_session.start(GetCurrentProcessId());
    const bool warm = cfg.warm != 0;
    bool muted = true;
    TRY(engine->SetLoop(TRUE));
    BSTR url = SysAllocString(file);
    if (!url) return E_OUTOFMEMORY;
    const auto loaded = engine->SetSource(url);
    SysFreeString(url);
    TRY(loaded);
    TRY(engine->SetMuted(TRUE));
    TRY(engine->SetVolume(0.0));
    TRY(engine->Play());

    ComPtr<ID3D11Texture2D> shared;
    ComPtr<ID3D11Fence> ready, used;
    Handle ready_handle, used_handle;
    HANDLE texture_handle{};
    UINT64 serial = 0;
    RECT output{};
    MFVideoNormalizedRect input{0, 0, 1, 1};
    MFARGB black{0, 0, 0, 255};
    LoopFade loop;
    double duration = 0.0;
    bool paused = false;
    const bool loop_fade = cfg.loop_fade != 0;
    auto stall_start = std::chrono::steady_clock::now();
    while (WaitForSingleObject(parent, 4) == WAIT_TIMEOUT) {
        TRY(events->failure.load());
        const bool mute = !audio.value || WaitForSingleObject(audio.value, 0) != WAIT_OBJECT_0;
        if (mute != muted) {
            TRY(engine->SetVolume(mute ? 0.0 : 1.0));
            TRY(engine->SetMuted(mute));
            audio_session.refresh();
            muted = mute;
        }
        if (serial && used->GetCompletedValue() < serial) {
            if (!paused && std::chrono::steady_clock::now() - stall_start > std::chrono::milliseconds(120)) {
                TRY(engine->Pause());
                paused = true;
            }
            continue;
        }
        stall_start = std::chrono::steady_clock::now();
        if (paused) {
            TRY(engine->Play());
            paused = false;
        }
        LONGLONG timestamp{};
        const HRESULT tick = engine->OnVideoStreamTick(&timestamp);
        if (tick != S_OK) continue;
        D3D11_TEXTURE2D_DESC desc{};
        if (!shared) {
            DWORD width{}, height{};
            TRY(engine->GetNativeVideoSize(&width, &height));
            if (!width || !height || width > 8192 || height > 8192) return E_INVALIDARG;
            output = {0, 0, static_cast<LONG>(width), static_cast<LONG>(height)};
            desc.Width = width;
            desc.Height = height;
            desc.MipLevels = desc.ArraySize = desc.SampleDesc.Count = 1;
            desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
            desc.BindFlags = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
            desc.MiscFlags = D3D11_RESOURCE_MISC_SHARED;
            TRY(device->CreateTexture2D(&desc, nullptr, &shared));
            ComPtr<IDXGIResource> resource;
            TRY(shared.As(&resource));
            TRY(resource->GetSharedHandle(&texture_handle));
            TRY(dev5->CreateFence(0, D3D11_FENCE_FLAG_SHARED, IID_PPV_ARGS(&ready)));
            TRY(dev5->CreateFence(0, D3D11_FENCE_FLAG_SHARED, IID_PPV_ARGS(&used)));
            TRY(ready->CreateSharedHandle(nullptr, GENERIC_ALL, nullptr, &ready_handle.value));
            TRY(used->CreateSharedHandle(nullptr, GENERIC_ALL, nullptr, &used_handle.value));
        }
        TRY(engine->TransferVideoFrame(shared.Get(), &input, &output, &black));
        if (!serial) {
            duration = engine->GetDuration();
            if (loop_fade && std::isfinite(duration) && duration > 4.0 &&
                FAILED(loop.capture(device.Get(), context.Get(), shared.Get(), desc))) {
                loop = {};
            }
        } else if (loop_fade && loop.duration > 0.0) {
            loop.apply(context.Get(), timestamp / 10'000'000.0);
        }
        TRY(context->Signal(ready.Get(), ++serial));
        context->Flush();
        if (serial == 1) {
            if (warm) {
                TRY(engine->Pause());
                paused = true;
            }
            cache_first_frame_to(cfg.cache_frame_path, context.Get(), shared.Get());
            if (!publish_info_to(cfg.info_path, cfg.frame_event_name, desc, texture_handle, ready_handle.value, used_handle.value)) return E_FAIL;
            // Prepare the loop after publishing the first drawable frame.
            if (loop_fade && loop.head && FAILED(loop.prepare(device.Get(), shared.Get(), duration))) {
                loop = {};
            }
            SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
        }
    }
    return S_OK;
}

extern "C" IKA_VIDEO_API int __stdcall ika_video_run(const IkaVideoConfig* cfg_ptr) {
    if (!cfg_ptr || !cfg_ptr->file_path || !cfg_ptr->stop_event || !cfg_ptr->info_path) return 2;
    const IkaVideoConfig& cfg = *cfg_ptr;
    struct PeriodGuard {
        PeriodGuard() { timeBeginPeriod(1); }
        ~PeriodGuard() { timeEndPeriod(1); }
    } period_guard;
    HRESULT hr = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    if (FAILED(hr)) return 4;
    struct ComGuard { ~ComGuard() { CoUninitialize(); } } com_guard;

    const bool is_image = cfg.is_image != 0;
    const wchar_t* backend = cfg.backend_override;
    const bool has_backend = backend && *backend;
    const bool force_mf = is_image || (has_backend && _wcsicmp(backend, L"mf") == 0);
    const bool force_mpv = !is_image && (
        (has_backend && _wcsicmp(backend, L"mpv") == 0) ||
        cfg.mpv_copy != 0 || cfg.mpv_software != 0);
    const bool force_native = !is_image && has_backend && _wcsicmp(backend, L"native") == 0;
    const bool force_mft = !is_image && has_backend && _wcsicmp(backend, L"mft") == 0;

    if (is_image) {
        hr = still(cfg);
    } else if (force_mf) {
        if (SUCCEEDED(hr = MFStartup(MF_VERSION))) {
            hr = play_media_foundation(cfg);
            MFShutdown();
        }
    } else if (force_mft) {
        hr = play_mp4_mft_d3d11(cfg);
    } else if (force_native) {
        hr = play_native_d3d11(cfg);
    } else {
        hr = force_mpv ? kNativeVideoFallback : play_mp4_mft_d3d11(cfg);
        if (hr == kNativeVideoFallback && !force_mpv) {
            hr = play_native_d3d11(cfg);
        }
        if (hr == kNativeVideoFallback) {
            if (!force_mpv) {
                log_status_to(cfg.log_path, L"Native D3D11VA unavailable for media; using libmpv fallback", hr);
            }
            hr = play_mpv(cfg);
            if (hr == HRESULT_FROM_WIN32(ERROR_MOD_NOT_FOUND)) {
                log_status_to(cfg.log_path, L"libmpv unavailable; using Media Foundation fallback", hr);
                if (SUCCEEDED(hr = MFStartup(MF_VERSION))) {
                    IkaVideoConfig mf_cfg = cfg;
                    mf_cfg.is_image = 0;
                    hr = play_media_foundation(mf_cfg);
                    MFShutdown();
                }
            }
        }
    }
    if (FAILED(hr)) {
        log_status_to(cfg.log_path, L"Media playback failed", hr);
        return 5;
    }
    return 0;
}

extern "C" IKA_VIDEO_API void __stdcall ika_video_trim() {
    SharedD3d11::instance().trim_gpu();
}

#ifndef IKA_VIDEO_DLL
int wmain(int argc, wchar_t** argv) {
    if (argc < 3) return 2;
    wchar_t* end{};
    const auto pid = wcstoul(argv[2], &end, 10);
    Handle parent{(*end || !pid) ? nullptr : OpenProcess(SYNCHRONIZE, FALSE, pid)};
    if (!parent.value) return 3;
    bool is_image = false;
    DWORD max_width = 0;
    for (int i = 3; i < argc; ++i) {
        if (wcscmp(argv[i], L"--image") == 0) {
            is_image = true;
        } else if (wcscmp(argv[i], L"--max-width") == 0 && i + 1 < argc) {
            wchar_t* width_end{};
            const auto parsed = wcstoul(argv[++i], &width_end, 10);
            if (*width_end || !parsed || parsed > 8192) return 2;
            max_width = static_cast<DWORD>(parsed);
        } else {
            return 2;
        }
    }
    auto get_env = [](const wchar_t* name, std::wstring& out) -> const wchar_t* {
        wchar_t buf[32768]{};
        const DWORD n = GetEnvironmentVariableW(name, buf, ARRAYSIZE(buf));
        if (!n || n >= ARRAYSIZE(buf)) return nullptr;
        out.assign(buf, n);
        return out.c_str();
    };
    std::wstring info, log, frame_ev, cache_fr, audio_ev, audio_wk, backend;
    IkaVideoConfig cfg{};
    cfg.file_path = argv[1];
    cfg.stop_event = parent.value;
    cfg.info_path = get_env(L"IKA_WE_BRIDGE_INFO", info);
    cfg.log_path = get_env(L"IKA_WE_BRIDGE_LOG", log);
    cfg.frame_event_name = get_env(L"IKA_WE_BRIDGE_FRAME_EVENT", frame_ev);
    cfg.cache_frame_path = get_env(L"IKA_WE_BRIDGE_CACHE_FRAME", cache_fr);
    cfg.audio_event_name = get_env(L"IKA_WE_BRIDGE_AUDIO", audio_ev);
    cfg.audio_wake_name = get_env(L"IKA_WE_BRIDGE_AUDIO_WAKE", audio_wk);
    cfg.backend_override = get_env(L"IKA_VIDEO_BACKEND", backend);
    cfg.max_width = max_width;
    cfg.is_image = is_image ? 1 : 0;
    cfg.warm = GetEnvironmentVariableW(L"IKA_WE_BRIDGE_PREPARE", nullptr, 0) != 0 ? 1 : 0;
    cfg.loop_fade = GetEnvironmentVariableW(L"IKA_VIDEO_LOOP_FADE", nullptr, 0) != 0 ? 1 : 0;
    cfg.mpv_copy = GetEnvironmentVariableW(L"IKA_MPV_COPY", nullptr, 0) != 0 ? 1 : 0;
    cfg.mpv_software = GetEnvironmentVariableW(L"IKA_MPV_SOFTWARE", nullptr, 0) != 0 ? 1 : 0;
    char cs[48]{}, ce[48]{};
    if (GetEnvironmentVariableA("IKA_PROFILE_VIDEO_START", cs, sizeof(cs)) > 0 &&
        GetEnvironmentVariableA("IKA_PROFILE_VIDEO_END", ce, sizeof(ce)) > 0) {
        cfg.has_cover = 1;
        cfg.cover_start = std::atof(cs);
        cfg.cover_end = std::atof(ce);
    }
    return ika_video_run(&cfg);
}
#endif
