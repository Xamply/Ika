#include <windows.h>
#include <audioclient.h>
#include <mmdeviceapi.h>
#include <d3d11_4.h>
#include <dxgi1_2.h>
#include <detours.h>
#include <wrl/client.h>
#include "frame_info.h"
#include "frame_cache.h"
#include <algorithm>
#include <atomic>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>

using Microsoft::WRL::ComPtr;
extern "C" void DetourOrdinal1() {}
using Present = HRESULT(STDMETHODCALLTYPE*)(IDXGISwapChain*, UINT, UINT);
using Present1 = HRESULT(STDMETHODCALLTYPE*)(IDXGISwapChain1*, UINT, UINT, const DXGI_PRESENT_PARAMETERS*);
using GetBuffer = HRESULT(STDMETHODCALLTYPE*)(IDXGISwapChain*, UINT, REFIID, void**);
using AudioClientInitialize = HRESULT(STDMETHODCALLTYPE*)(
    IAudioClient*, AUDCLNT_SHAREMODE, DWORD, REFERENCE_TIME, REFERENCE_TIME,
    const WAVEFORMATEX*, LPCGUID);
using ScreenToClientFn = BOOL(WINAPI*)(HWND, LPPOINT);
using CreateProcessWFn = BOOL(WINAPI*)(LPCWSTR, LPWSTR, LPSECURITY_ATTRIBUTES, LPSECURITY_ATTRIBUTES,
                                       BOOL, DWORD, LPVOID, LPCWSTR, LPSTARTUPINFOW, LPPROCESS_INFORMATION);
static Present original;
static Present1 original1;
static GetBuffer original_getbuffer;
using CoCreateInstanceFn = HRESULT(WINAPI*)(REFCLSID, LPUNKNOWN, DWORD, REFIID, LPVOID*);
static AudioClientInitialize original_audio_initialize;
static CoCreateInstanceFn original_co_create_instance = CoCreateInstance;
static ScreenToClientFn original_screen_to_client = ScreenToClient;
static CreateProcessWFn original_create_process_w = CreateProcessW;
static char producer_dll_path[MAX_PATH]{};
static bool is_web_process = false;
static bool is_web_gpu_process = false;
static std::mutex detour_lock;
static std::atomic<bool> audio_hook_done{false};
static thread_local bool in_audio_hook = false;
static std::atomic<HWND> scene_window{nullptr};
static std::atomic<HWND> viewer_window{nullptr};
static std::atomic<DWORD> viewer_pid{0};
static std::recursive_mutex bridge_lock;

struct Bridge {
    ComPtr<ID3D11Texture2D> shared;
    ComPtr<ID3D11DeviceContext4> context;
    ComPtr<ID3D11Fence> ready, used;
    HANDLE ready_handle{}, used_handle{};
    HANDLE texture{};
    HANDLE consumed{};
    UINT64 serial = 0;
    IDXGISwapChain* source{};
    bool direct = false;
    bool alias = false;
    bool nt = false;
    bool read_only = false;
    bool flush = true;
    bool region = false;
    ~Bridge() {
        if (consumed) CloseHandle(consumed);
        if (texture) CloseHandle(texture);
    }
};
static Bridge bridge;

enum class TransferArch {
    Copy, CopyNt, CopyRead, CopyRegion, CopyRegionRead, CopyNoFlush, Direct, DirectAlias
};

static TransferArch transfer_arch() {
    wchar_t value[32]{};
    const DWORD size = GetEnvironmentVariableW(L"IKA_TRANSFER_ARCH", value, ARRAYSIZE(value));
    if (size && size < ARRAYSIZE(value)) {
        if (_wcsicmp(value, L"copy") == 0) return TransferArch::Copy;
        if (_wcsicmp(value, L"direct") == 0) return TransferArch::Direct;
        if (_wcsicmp(value, L"copy_nt") == 0) return TransferArch::CopyNt;
        if (_wcsicmp(value, L"copy_read") == 0) return TransferArch::CopyRead;
        if (_wcsicmp(value, L"copy_region") == 0) return TransferArch::CopyRegion;
        if (_wcsicmp(value, L"copy_region_read") == 0) return TransferArch::CopyRegionRead;
        if (_wcsicmp(value, L"copy_noflush") == 0) return TransferArch::CopyNoFlush;
        if (_wcsicmp(value, L"direct_alias") == 0) return TransferArch::DirectAlias;
    }
    // DirectAlias is production default: the engine renders into the shared
    // target, so bridge performs no full-frame GPU copy.
    return TransferArch::DirectAlias;
}

static HRESULT init(IDXGISwapChain* swap, ID3D11Texture2D* back) {
    ComPtr<ID3D11Device> dev;
    ComPtr<ID3D11Device5> dev5;
    ComPtr<ID3D11DeviceContext> immediate;
    back->GetDevice(&dev);
    auto hr = dev.As(&dev5);
    if (FAILED(hr)) return hr;
    dev->GetImmediateContext(&immediate);
    if (FAILED(hr = immediate.As(&bridge.context))) return hr;
    D3D11_TEXTURE2D_DESC desc{};
    back->GetDesc(&desc);
    if (desc.SampleDesc.Count != 1 || (desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM &&
        desc.Format != DXGI_FORMAT_R8G8B8A8_UNORM)) return DXGI_ERROR_UNSUPPORTED;
    const auto arch = transfer_arch();
    bridge.direct = arch == TransferArch::Direct;
    bridge.alias = arch == TransferArch::DirectAlias;
    bridge.nt = arch == TransferArch::CopyNt;
    bridge.read_only = arch == TransferArch::CopyRead || arch == TransferArch::CopyRegionRead;
    bridge.flush = arch != TransferArch::CopyNoFlush;
    bridge.region = arch == TransferArch::CopyRegion || arch == TransferArch::CopyRegionRead;
    if (bridge.direct && !bridge.alias) {
        // A swapchain backbuffer may already be shareable. Reusing its handle
        // removes the producer-side CopyResource. If the engine created a
        // private backbuffer, caller falls back to the copy architecture.
        ComPtr<IDXGIResource> dxgi;
        HRESULT direct_hr = back->QueryInterface(IID_PPV_ARGS(&dxgi));
        if (SUCCEEDED(direct_hr)) direct_hr = dxgi->GetSharedHandle(&bridge.texture);
        if (FAILED(direct_hr) || !bridge.texture) {
            // Some drivers expose only the NT-handle path. It is still the
            // same backbuffer and avoids allocating a second full-size image.
            ComPtr<IDXGIResource1> resource1;
            bridge.texture = nullptr;
            direct_hr = back->QueryInterface(IID_PPV_ARGS(&resource1));
            if (SUCCEEDED(direct_hr)) {
                direct_hr = resource1->CreateSharedHandle(
                    nullptr, DXGI_SHARED_RESOURCE_READ, nullptr, &bridge.texture);
                if (FAILED(direct_hr)) {
                    bridge.texture = nullptr;
                    direct_hr = resource1->CreateSharedHandle(
                        nullptr, DXGI_SHARED_RESOURCE_READ | DXGI_SHARED_RESOURCE_WRITE,
                        nullptr, &bridge.texture);
                }
            }
        }
        if (SUCCEEDED(direct_hr) && bridge.texture) {
            log_status(L"Direct frame bridge selected", S_OK);
        } else {
            log_status(L"Direct frame bridge unavailable", direct_hr);
            // Keep the experiment isolated: an explicit direct request must
            // never silently benchmark the copy path under a different name.
            return direct_hr;
        }
    }
    if (!bridge.direct || bridge.alias) {
        desc.Usage = D3D11_USAGE_DEFAULT;
        desc.BindFlags = D3D11_BIND_SHADER_RESOURCE |
            (bridge.read_only ? 0u : D3D11_BIND_RENDER_TARGET);
        desc.CPUAccessFlags = 0;
        desc.MiscFlags = bridge.nt ? D3D11_RESOURCE_MISC_SHARED_NTHANDLE : D3D11_RESOURCE_MISC_SHARED;
        if (FAILED(hr = dev->CreateTexture2D(&desc, nullptr, &bridge.shared))) {
            log_status(L"Copy texture creation failed", hr);
            return hr;
        }
        if (bridge.nt) {
            ComPtr<IDXGIResource1> dxgi;
            if (FAILED(hr = bridge.shared.As(&dxgi))) {
                log_status(L"Copy NT resource query failed", hr);
                return hr;
            }
            if (FAILED(hr = dxgi->CreateSharedHandle(nullptr, GENERIC_ALL, nullptr,
                                                      &bridge.texture))) {
                log_status(L"Copy NT handle creation failed", hr);
                return hr;
            }
            log_status(L"Copy NT frame bridge selected", S_OK);
        } else {
            ComPtr<IDXGIResource> dxgi;
            if (FAILED(hr = bridge.shared.As(&dxgi))) {
                log_status(L"Copy resource query failed", hr);
                return hr;
            }
            if (FAILED(hr = dxgi->GetSharedHandle(&bridge.texture))) {
                log_status(L"Copy handle creation failed", hr);
                return hr;
            }
            log_status(bridge.alias ? L"Direct alias target selected" :
                                     bridge.read_only ? L"Copy read-only bridge selected" :
                                                         L"Copy frame bridge selected", S_OK);
        }
    }
    if (FAILED(hr = dev5->CreateFence(0, D3D11_FENCE_FLAG_SHARED, IID_PPV_ARGS(&bridge.ready)))) return hr;
    if (FAILED(hr = dev5->CreateFence(0, D3D11_FENCE_FLAG_SHARED, IID_PPV_ARGS(&bridge.used)))) return hr;
    if (FAILED(hr = bridge.ready->CreateSharedHandle(nullptr, GENERIC_ALL, nullptr, &bridge.ready_handle))) return hr;
    if (FAILED(hr = bridge.used->CreateSharedHandle(nullptr, GENERIC_ALL, nullptr, &bridge.used_handle))) return hr;
    bridge.consumed = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    if (!bridge.consumed) return HRESULT_FROM_WIN32(GetLastError());
    bridge.source = swap;
    log_status(L"Official frame bridge ready", S_OK);
    return S_OK;
}

static DWORD load_viewer_pid() {
    DWORD pid = viewer_pid.load(std::memory_order_relaxed);
    if (pid) return pid;
    wchar_t buf[32]{};
    const DWORD n = GetEnvironmentVariableW(L"IKA_WE_BRIDGE_VIEWER_PID", buf, ARRAYSIZE(buf));
    if (!n || n >= ARRAYSIZE(buf)) return 0;
    wchar_t* end = nullptr;
    const unsigned long parsed = wcstoul(buf, &end, 10);
    if (!parsed || (end && *end)) return 0;
    pid = static_cast<DWORD>(parsed);
    viewer_pid.store(pid, std::memory_order_relaxed);
    return pid;
}

struct ViewerSearch {
    DWORD pid;
    HWND found;
    long long area;
};

static BOOL CALLBACK find_viewer_window(HWND hwnd, LPARAM lparam) {
    auto* search = reinterpret_cast<ViewerSearch*>(lparam);
    DWORD owner = 0;
    GetWindowThreadProcessId(hwnd, &owner);
    if (owner != search->pid || !IsWindowVisible(hwnd) || GetWindow(hwnd, GW_OWNER)) {
        return TRUE;
    }
    RECT rect{};
    if (GetClientRect(hwnd, &rect) && rect.right >= 64 && rect.bottom >= 64) {
        const long long area = static_cast<long long>(rect.right) * rect.bottom;
        if (area > search->area) {
            search->area = area;
            search->found = hwnd;
        }
    }
    return TRUE;
}

static HWND resolve_viewer_window() {
    HWND cached = viewer_window.load(std::memory_order_relaxed);
    if (cached && IsWindow(cached) && IsWindowVisible(cached)) {
        return cached;
    }
    const DWORD pid = load_viewer_pid();
    if (!pid) return nullptr;
    ViewerSearch search{pid, nullptr, 0};
    EnumWindows(find_viewer_window, reinterpret_cast<LPARAM>(&search));
    if (search.found) {
        viewer_window.store(search.found, std::memory_order_relaxed);
    }
    return search.found;
}

static BOOL WINAPI hooked_screen_to_client(HWND hwnd, LPPOINT pt) {
    if (pt && hwnd && hwnd == scene_window.load(std::memory_order_relaxed)) {
        HWND target = resolve_viewer_window();
        if (target && !IsIconic(target)) {
            RECT vrect{};
            RECT srect{};
            if (GetClientRect(target, &vrect) && GetClientRect(hwnd, &srect) &&
                vrect.right > 0 && vrect.bottom > 0 &&
                srect.right > 0 && srect.bottom > 0) {
                POINT mapped = *pt;
                if (original_screen_to_client(target, &mapped)) {
                    const double vw = static_cast<double>(vrect.right);
                    const double vh = static_cast<double>(vrect.bottom);
                    const double sw = static_cast<double>(srect.right);
                    const double sh = static_cast<double>(srect.bottom);
                    const double sx = vw / sw;
                    const double sy = vh / sh;
                    const double scale = sx > sy ? sx : sy;
                    const double ox = (vw - sw * scale) * 0.5;
                    const double oy = (vh - sh * scale) * 0.5;
                    pt->x = static_cast<LONG>((static_cast<double>(mapped.x) - ox) / scale + 0.5);
                    pt->y = static_cast<LONG>((static_cast<double>(mapped.y) - oy) / scale + 0.5);
                    return TRUE;
                }
            }
        }
    }
    return original_screen_to_client(hwnd, pt);
}

static HRESULT STDMETHODCALLTYPE hooked_audio_initialize(
    IAudioClient* self, AUDCLNT_SHAREMODE mode, DWORD flags,
    REFERENCE_TIME buffer_duration, REFERENCE_TIME periodicity,
    const WAVEFORMATEX* format, LPCGUID session_guid) {
    if ((flags & AUDCLNT_STREAMFLAGS_LOOPBACK) &&
        (!session_guid || IsEqualGUID(*session_guid, GUID_NULL))) {
        session_guid = &kIkaLoopbackSessionGuid;
    }
    return original_audio_initialize(
        self, mode, flags, buffer_duration, periodicity, format, session_guid);
}

static void install_audio_client_hook(IMMDeviceEnumerator* enumerator) {
    if (!enumerator || audio_hook_done.load(std::memory_order_acquire)) return;
    std::lock_guard guard(detour_lock);
    if (audio_hook_done.load(std::memory_order_relaxed)) return;
    ComPtr<IMMDevice> endpoint;
    ComPtr<IAudioClient> sample_audio;
    HRESULT hr = enumerator->GetDefaultAudioEndpoint(eRender, eConsole, &endpoint);
    if (FAILED(hr)) {
        hr = enumerator->GetDefaultAudioEndpoint(eRender, eMultimedia, &endpoint);
    }
    if (SUCCEEDED(hr) && endpoint &&
        SUCCEEDED(endpoint->Activate(__uuidof(IAudioClient), CLSCTX_ALL, nullptr,
                                     reinterpret_cast<void**>(sample_audio.GetAddressOf())))) {
        auto fn = reinterpret_cast<AudioClientInitialize>(
            (*reinterpret_cast<void***>(sample_audio.Get()))[3]);
        if (fn) {
            original_audio_initialize = fn;
            DetourTransactionBegin();
            DetourUpdateThread(GetCurrentThread());
            DetourAttach(&(PVOID&)original_audio_initialize, hooked_audio_initialize);
            const auto result = DetourTransactionCommit();
            log_status(L"Audio loopback boundary installed", HRESULT_FROM_WIN32(result));
            if (result == NO_ERROR) {
                audio_hook_done.store(true, std::memory_order_release);
            }
        }
    }
}

static HRESULT WINAPI hooked_co_create_instance(
    REFCLSID rclsid, LPUNKNOWN outer, DWORD ctx, REFIID riid, LPVOID* ppv) {
    const HRESULT hr = original_co_create_instance(rclsid, outer, ctx, riid, ppv);
    if (SUCCEEDED(hr) && ppv && *ppv && !in_audio_hook &&
        !audio_hook_done.load(std::memory_order_acquire) &&
        IsEqualCLSID(rclsid, __uuidof(MMDeviceEnumerator))) {
        in_audio_hook = true;
        ComPtr<IMMDeviceEnumerator> enumerator;
        if (SUCCEEDED(reinterpret_cast<IUnknown*>(*ppv)->QueryInterface(IID_PPV_ARGS(&enumerator)))) {
            install_audio_client_hook(enumerator.Get());
        }
        in_audio_hook = false;
    }
    return hr;
}

static bool wallpaper_swapchain(IDXGISwapChain* swap) {
    DXGI_SWAP_CHAIN_DESC desc{};
    if (FAILED(swap->GetDesc(&desc))) return false;
    if (is_web_gpu_process) {
        if (desc.OutputWindow) {
            wchar_t cls[128]{};
            return GetClassNameW(desc.OutputWindow, cls, ARRAYSIZE(cls)) &&
                   wcscmp(cls, L"Intermediate D3D Window") == 0;
        }
        ComPtr<IDXGISwapChain1> swap1;
        DXGI_SWAP_CHAIN_DESC1 desc1{};
        return SUCCEEDED(swap->QueryInterface(IID_PPV_ARGS(&swap1))) &&
               SUCCEEDED(swap1->GetDesc1(&desc1)) &&
               desc1.Width >= 256 && desc1.Height >= 256;
    }
    if (!desc.OutputWindow) return false;
    wchar_t cls[128]{};
    if (GetClassNameW(desc.OutputWindow, cls, ARRAYSIZE(cls)) &&
        wcscmp(cls, L"WPEDesktopDX11Window") == 0) {
        scene_window.store(desc.OutputWindow, std::memory_order_relaxed);
        return true;
    }
    return false;
}

static const std::wstring& catalog_capture_path() {
    static const auto path = [] {
        wchar_t buffer[32768]{};
        const DWORD len = GetEnvironmentVariableW(L"IKA_WE_BRIDGE_CATALOG_CAPTURE", buffer, ARRAYSIZE(buffer));
        return len && len < ARRAYSIZE(buffer) ? std::wstring(buffer, len) : std::wstring();
    }();
    return path;
}

static DWORD still_delay_ms() {
    static const DWORD delay = [] {
        wchar_t buffer[32]{};
        const DWORD len = GetEnvironmentVariableW(L"IKA_WE_BRIDGE_STILL_DELAY_MS", buffer, ARRAYSIZE(buffer));
        if (!len || len >= ARRAYSIZE(buffer)) return 0ul;
        const unsigned long value = wcstoul(buffer, nullptr, 10);
        return value > 60000ul ? 60000ul : static_cast<DWORD>(value);
    }();
    return delay;
}

static bool capture_delayed_still(IDXGISwapChain* swap, DWORD delay_ms) {
    static bool done = false;
    if (done) {
        Sleep(16);
        return true;
    }
    static const LONGLONG freq = [] { LARGE_INTEGER t{}; QueryPerformanceFrequency(&t); return t.QuadPart; }();
    static LONGLONG start = 0;
    static LONGLONG last = 0;
    LARGE_INTEGER now{};
    QueryPerformanceCounter(&now);
    if (!start) {
        start = now.QuadPart;
        last = now.QuadPart;
    }
    const double elapsed_ms = static_cast<double>(now.QuadPart - start) * 1000.0 / static_cast<double>(freq);
    if (elapsed_ms < static_cast<double>(delay_ms)) {
        const double frame_ms = static_cast<double>(now.QuadPart - last) * 1000.0 / static_cast<double>(freq);
        if (frame_ms < 32.0) {
            Sleep(static_cast<DWORD>(33.0 - frame_ms));
            QueryPerformanceCounter(&now);
        }
        last = now.QuadPart;
        return true;
    }
    ComPtr<ID3D11Texture2D> source;
    if (FAILED(original_getbuffer(swap, 0, IID_PPV_ARGS(&source)))) return true;
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> context;
    source->GetDevice(&device);
    device->GetImmediateContext(&context);
    cache_first_frame(context.Get(), source.Get());
    if (const auto ready = open_bridge_event(L"IKA_WE_BRIDGE_FRAME_EVENT", EVENT_MODIFY_STATE)) {
        SetEvent(ready);
        CloseHandle(ready);
    }
    done = true;
    return true;
}

static HANDLE catalog_pipe(const std::wstring& ready) {
    wchar_t name[256]{};
    const DWORD len = GetEnvironmentVariableW(L"IKA_WE_BRIDGE_CATALOG_PIPE", name, ARRAYSIZE(name));
    if (!len || len >= ARRAYSIZE(name)) return INVALID_HANDLE_VALUE;
    const HANDLE pipe = CreateNamedPipeW(name, PIPE_ACCESS_OUTBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
        PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS, 1, 1u << 20, 0, 0, nullptr);
    if (pipe == INVALID_HANDLE_VALUE) return pipe;
    const HANDLE signal = CreateFileW(ready.c_str(), GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_DELETE,
        nullptr, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (signal == INVALID_HANDLE_VALUE) {
        CloseHandle(pipe);
        return INVALID_HANDLE_VALUE;
    }
    CloseHandle(signal);
    // Python starts FFmpeg only after this server has published its marker.
    if (!ConnectNamedPipe(pipe, nullptr) && GetLastError() != ERROR_PIPE_CONNECTED) {
        CloseHandle(pipe);
        return INVALID_HANDLE_VALUE;
    }
    return pipe;
}

// Dedicated host; never wait on the main viewer's texture or fences.
static void capture_catalog_frame(IDXGISwapChain* swap, const std::wstring& path) {
    constexpr UINT width = 512, height = 352, fps = 60, count = fps * 10;
    static const LONGLONG freq = [] { LARGE_INTEGER t{}; QueryPerformanceFrequency(&t); return t.QuadPart; }();
    static const LONGLONG ready_at = [] { LARGE_INTEGER t{}; QueryPerformanceCounter(&t); return t.QuadPart + freq / 3; }();
    static LONGLONG start = 0;
    static UINT written = 0;
    static ComPtr<ID3D11Texture2D> staging;
    static std::vector<unsigned char> data(width * height * 3);
    static HANDLE out = INVALID_HANDLE_VALUE;
    LARGE_INTEGER now{};
    QueryPerformanceCounter(&now);
    if (written >= count || now.QuadPart < ready_at) { Sleep(2); return; }
    const UINT target = start ? (std::min)(count - 1, static_cast<UINT>(
        ((now.QuadPart - start) * fps + freq / 2) / freq)) : 0;
    if (target < written) { Sleep(1); return; }

    ComPtr<ID3D11Texture2D> source;
    if (FAILED(original_getbuffer(swap, 0, IID_PPV_ARGS(&source)))) return;
    D3D11_TEXTURE2D_DESC desc{};
    source->GetDesc(&desc);
    const bool bgra = desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM ||
                      desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB;
    if (!desc.Width || !desc.Height || desc.Width > 1024 || desc.Height > 1024 || desc.SampleDesc.Count != 1 ||
        (!bgra && desc.Format != DXGI_FORMAT_R8G8B8A8_UNORM && desc.Format != DXGI_FORMAT_R8G8B8A8_UNORM_SRGB)) return;
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> context;
    source->GetDevice(&device);
    device->GetImmediateContext(&context);
    if (staging) {
        D3D11_TEXTURE2D_DESC previous{};
        staging->GetDesc(&previous);
        if (previous.Width != desc.Width || previous.Height != desc.Height || previous.Format != desc.Format)
            staging.Reset();
    }
    if (!staging) {
        auto readable = desc;
        readable.Usage = D3D11_USAGE_STAGING;
        readable.BindFlags = readable.MiscFlags = 0;
        readable.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        if (FAILED(device->CreateTexture2D(&readable, nullptr, &staging))) return;
    }
    if (out == INVALID_HANDLE_VALUE) {
        out = catalog_pipe(path);
        if (out == INVALID_HANDLE_VALUE) {
            written = count;
            return;
        }
        QueryPerformanceCounter(&now);
        start = now.QuadPart;
    }
    context->CopyResource(staging.Get(), source.Get());
    D3D11_MAPPED_SUBRESOURCE map{};
    if (FAILED(context->Map(staging.Get(), 0, D3D11_MAP_READ, 0, &map))) return;
    auto write = [&]() {
        DWORD bytes{};
        if (!WriteFile(out, data.data(), static_cast<DWORD>(data.size()), &bytes, nullptr) || bytes != data.size()) {
            CloseHandle(out);
            out = INVALID_HANDLE_VALUE;
            written = count;
            return false;
        }
        ++written;
        return true;
    };
    // If the engine missed a sample, repeat the last source frame in its place.
    while (written < target && write()) {}
    const UINT crop_w = (std::min)(desc.Width, desc.Height * width / height);
    const UINT crop_h = (std::min)(desc.Height, desc.Width * height / width);
    const auto* pixels = static_cast<const unsigned char*>(map.pData);
    auto* dst = data.data();
    for (UINT y = 0; y < height; ++y) {
        const UINT sy = ((desc.Height - crop_h) * 128) + y * crop_h * 256 / height;
        const auto* row0 = pixels + map.RowPitch * (sy >> 8);
        const auto* row1 = pixels + map.RowPitch * (std::min)(desc.Height - 1, (sy >> 8) + 1);
        const UINT fy = sy & 255;
        for (UINT x = 0; x < width; ++x) {
            const UINT sx = ((desc.Width - crop_w) * 128) + x * crop_w * 256 / width;
            const UINT x0 = (sx >> 8) * 4, x1 = (std::min)(desc.Width - 1, (sx >> 8) + 1) * 4;
            const UINT fx = sx & 255;
            for (UINT channel = 0; channel < 3; ++channel) {
                const UINT k = bgra ? 2 - channel : channel;
                const UINT a = row0[x0 + k] * (256 - fx) + row0[x1 + k] * fx;
                const UINT b = row1[x0 + k] * (256 - fx) + row1[x1 + k] * fx;
                *dst++ = static_cast<unsigned char>((a * (256 - fy) + b * fy + 32768) >> 16);
            }
        }
    }
    context->Unmap(staging.Get(), 0);
    if (out != INVALID_HANDLE_VALUE && write() && written == count) {
        FlushFileBuffers(out);
        CloseHandle(out);
        out = INVALID_HANDLE_VALUE;
    }
}

static HRESULT STDMETHODCALLTYPE getbuffer(IDXGISwapChain* swap, UINT index, REFIID riid,
                                            void** surface) {
    const auto hr = original_getbuffer(swap, index, riid, surface);
    if (FAILED(hr) || index != 0 || riid != __uuidof(ID3D11Texture2D) ||
        transfer_arch() != TransferArch::DirectAlias || !catalog_capture_path().empty() || still_delay_ms() > 0 || !wallpaper_swapchain(swap)) {
        return hr;
    }
    std::lock_guard lock(bridge_lock);
    if (!bridge.source) {
        ComPtr<ID3D11Texture2D> original_back;
        if (FAILED(original_getbuffer(swap, index, IID_PPV_ARGS(&original_back)))) return hr;
        const auto init_hr = init(swap, original_back.Get());
        if (FAILED(init_hr)) {
            log_status(L"Direct alias initialization failed", init_hr);
            return init_hr;
        }
        log_status(L"Direct alias bridge selected", S_OK);
    }
    if (bridge.alias && bridge.source == swap) {
        // Engine receives the shared texture as its render target. Present is
        // still intercepted, but no frame copy is needed afterward.
        if (*surface) {
            reinterpret_cast<IUnknown*>(*surface)->Release();
            *surface = nullptr;
        }
        return bridge.shared->QueryInterface(riid, surface);
    }
    return hr;
}

static bool intercept(IDXGISwapChain* swap, UINT flags) {
    if (flags & DXGI_PRESENT_TEST) return false;
    if (!wallpaper_swapchain(swap)) return false;
    std::lock_guard lock(bridge_lock);
    if (const auto& path = catalog_capture_path(); !path.empty()) {
        capture_catalog_frame(swap, path);
        return true;
    }
    if (const DWORD delay = still_delay_ms(); delay > 0) {
        return capture_delayed_still(swap, delay);
    }
    if (bridge.source && bridge.source != swap) return false;
    // Scene pacing and the consumption fence below already provide backpressure.
    if (bridge.serial && bridge.used->GetCompletedValue() < bridge.serial) return true;
    ComPtr<ID3D11Texture2D> back;
    if (FAILED(swap->GetBuffer(0, IID_PPV_ARGS(&back)))) return false;
    static bool failed = false;
    if (failed) return false;
    if (!bridge.source) {
        auto hr = init(swap, back.Get());
        if (FAILED(hr)) { failed = true; log_status(L"Share initialization failed", hr); return false; }
    }
    if (!bridge.direct && !bridge.alias) {
        if (bridge.region) {
            D3D11_TEXTURE2D_DESC region_desc{};
            back->GetDesc(&region_desc);
            D3D11_BOX box{0, 0, 0, region_desc.Width, region_desc.Height, 1};
            bridge.context->CopySubresourceRegion(bridge.shared.Get(), 0, 0, 0, 0,
                                                   back.Get(), 0, &box);
        } else {
            bridge.context->CopyResource(bridge.shared.Get(), back.Get());
        }
    }
    const auto hr = bridge.context->Signal(bridge.ready.Get(), ++bridge.serial);
    if (bridge.flush) bridge.context->Flush();
    if (FAILED(hr)) { log_status(L"Signal failed", hr); return false; }
    if (bridge.serial == 1) {
        D3D11_TEXTURE2D_DESC shared_desc{};
        (bridge.direct ? back.Get() : bridge.shared.Get())->GetDesc(&shared_desc);
        cache_first_frame(bridge.context.Get(), bridge.direct ? back.Get() : bridge.shared.Get());
        if (!publish_info(shared_desc, bridge.texture, bridge.ready_handle, bridge.used_handle)) return false;
    } else if (bridge.serial == 60 || bridge.serial == 180) {
        SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1);
    }
    // Stop building frames when the viewer has stopped consuming them.
    // The isolated host closes its job when the producer is no longer needed.
    const auto wait = bridge.used->SetEventOnCompletion(bridge.serial, bridge.consumed);
    if (FAILED(wait)) { log_status(L"Frame consumption wait failed", wait); return false; }
    if (WaitForSingleObject(bridge.consumed, INFINITE) != WAIT_OBJECT_0) return false;
    if (is_web_gpu_process) {
        static LARGE_INTEGER freq{};
        static LARGE_INTEGER last{};
        static HANDLE timer = CreateWaitableTimerExW(
            nullptr, nullptr, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
        if (!freq.QuadPart) QueryPerformanceFrequency(&freq);
        LARGE_INTEGER now{};
        QueryPerformanceCounter(&now);
        if (last.QuadPart) {
            const double elapsed_ms = static_cast<double>(now.QuadPart - last.QuadPart) * 1000.0 /
                                      static_cast<double>(freq.QuadPart);
            const double target_ms = 1000.0 / 60.0;
            if (timer && elapsed_ms < target_ms - 0.5) {
                LARGE_INTEGER due{};
                due.QuadPart = -static_cast<LONGLONG>((target_ms - elapsed_ms) * 10000.0);
                if (SetWaitableTimer(timer, &due, 0, nullptr, nullptr, FALSE)) {
                    WaitForSingleObject(timer, INFINITE);
                }
                QueryPerformanceCounter(&now);
            } else if (!timer && elapsed_ms < target_ms - 1.0) {
                Sleep(static_cast<DWORD>(target_ms - elapsed_ms));
                QueryPerformanceCounter(&now);
            }
        }
        last = now;
    }
    return true;
}

static HRESULT STDMETHODCALLTYPE present(IDXGISwapChain* s, UINT sync, UINT flags) {
    return intercept(s, flags) ? S_OK : original(s, sync, flags);
}
static HRESULT STDMETHODCALLTYPE present1(IDXGISwapChain1* s, UINT sync, UINT flags, const DXGI_PRESENT_PARAMETERS* p) {
    return intercept(s, flags) ? S_OK : original1(s, sync, flags, p);
}

static DWORD WINAPI install(void*) {
    HWND hwnd = CreateWindowExW(0, L"STATIC", L"", WS_POPUP, 0, 0, 8, 8, nullptr, nullptr, nullptr, nullptr);
    if (!hwnd) return 1;
    DXGI_SWAP_CHAIN_DESC desc{};
    desc.BufferDesc.Width = desc.BufferDesc.Height = 8;
    desc.BufferDesc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    desc.SampleDesc.Count = 1;
    desc.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    desc.BufferCount = 2;
    desc.OutputWindow = hwnd;
    desc.Windowed = TRUE;
    desc.SwapEffect = DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL;
    ComPtr<IDXGISwapChain> sample;
    const auto hr = D3D11CreateDeviceAndSwapChain(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, nullptr, 0, D3D11_SDK_VERSION, &desc, &sample, nullptr, nullptr, nullptr);
    if (FAILED(hr)) { DestroyWindow(hwnd); log_status(L"Probe device failed", hr); return 2; }
    ComPtr<IDXGISwapChain1> sample1;
    sample.As(&sample1);
    original = reinterpret_cast<Present>((*reinterpret_cast<void***>(sample.Get()))[8]);
    original_getbuffer = reinterpret_cast<GetBuffer>((*reinterpret_cast<void***>(sample.Get()))[9]);
    if (sample1) original1 = reinterpret_cast<Present1>((*reinterpret_cast<void***>(sample1.Get()))[22]);
    LONG result = NO_ERROR;
    {
        std::lock_guard guard(detour_lock);
        DetourTransactionBegin();
        DetourUpdateThread(GetCurrentThread());
        DetourAttach(&(PVOID&)original, present);
        DetourAttach(&(PVOID&)original_getbuffer, getbuffer);
        if (original1) DetourAttach(&(PVOID&)original1, present1);
        result = DetourTransactionCommit();
    }
    log_status(L"DXGI boundary installed", HRESULT_FROM_WIN32(result));
    sample1.Reset(); sample.Reset(); DestroyWindow(hwnd);
    return result;
}

// Wallpaper Engine disables camera parallax mouse influence in -screensaver
// mode by testing bit 0x200000 alongside the user parallax toggle (0x200).
// Narrow that mask in memory to 0x200 so parallax responds to the mapped cursor
// while keeping the scene's own Parallax setting working.
static void enable_screensaver_parallax() {
    auto* base = reinterpret_cast<BYTE*>(GetModuleHandleW(nullptr));
    if (!base) return;
    const auto* dos = reinterpret_cast<const IMAGE_DOS_HEADER*>(base);
    if (dos->e_magic != IMAGE_DOS_SIGNATURE) return;
    const auto* nt = reinterpret_cast<const IMAGE_NT_HEADERS*>(base + dos->e_lfanew);
    if (nt->Signature != IMAGE_NT_SIGNATURE) return;
    const auto* sections = IMAGE_FIRST_SECTION(nt);
    static constexpr BYTE kPattern[] = {
        0x8B, 0x88, 0x18, 0x01, 0x00, 0x00,
        0xF7, 0xC1, 0x00, 0x02, 0x20, 0x00,
        0x75,
    };
    BYTE* found = nullptr;
    for (WORD i = 0; i < nt->FileHeader.NumberOfSections; ++i) {
        if (!(sections[i].Characteristics & IMAGE_SCN_MEM_EXECUTE)) continue;
        BYTE* start = base + sections[i].VirtualAddress;
        const SIZE_T size = sections[i].Misc.VirtualSize;
        if (size < sizeof(kPattern)) continue;
        for (SIZE_T off = 0; off + sizeof(kPattern) <= size; ++off) {
            if (std::memcmp(start + off, kPattern, sizeof(kPattern)) == 0) {
                if (found) return;
                found = start + off;
            }
        }
    }
    if (!found) return;
    BYTE* mask_byte = found + 10;
    DWORD old_protect = 0;
    if (VirtualProtect(mask_byte, 1, PAGE_EXECUTE_READWRITE, &old_protect)) {
        *mask_byte = 0x00;
        DWORD ignored = 0;
        VirtualProtect(mask_byte, 1, old_protect, &ignored);
        FlushInstructionCache(GetCurrentProcess(), mask_byte, 1);
        log_status(L"Camera parallax enabled", S_OK);
    }
}

static bool targets_webwallpaper(LPCWSTR app, LPCWSTR cmd) {
    auto has = [](LPCWSTR text) {
        if (!text) return false;
        for (const wchar_t* p = text; *p; ++p) {
            if (_wcsnicmp(p, L"webwallpaper64.exe", 18) == 0) return true;
        }
        return false;
    };
    return has(app) || has(cmd);
}

static BOOL WINAPI hooked_create_process_w(
    LPCWSTR app, LPWSTR cmd, LPSECURITY_ATTRIBUTES proc_attr, LPSECURITY_ATTRIBUTES thread_attr,
    BOOL inherit, DWORD flags, LPVOID env, LPCWSTR cwd, LPSTARTUPINFOW startup, LPPROCESS_INFORMATION info) {
    if (producer_dll_path[0] && targets_webwallpaper(app, cmd)) {
        wchar_t cef_dir[MAX_PATH]{};
        const DWORD cef_len = !is_web_process
            ? GetEnvironmentVariableW(L"IKA_WEB_CEF_DIR", cef_dir, ARRAYSIZE(cef_dir))
            : 0;
        if (cef_len && cef_len < ARRAYSIZE(cef_dir) && (!cmd || !wcsstr(cmd, L"--user-data-dir"))) {
            std::wstring patched = cmd ? cmd : (app ? std::wstring(L"\"") + app + L"\"" : L"webwallpaper64.exe");
            patched += L" --user-data-dir=\"";
            patched += cef_dir;
            patched += L"\"";
            return DetourCreateProcessWithDllExW(
                app, patched.data(), proc_attr, thread_attr, inherit, flags, env, cwd, startup, info,
                producer_dll_path, original_create_process_w);
        }
        return DetourCreateProcessWithDllExW(
            app, cmd, proc_attr, thread_attr, inherit, flags, env, cwd, startup, info,
            producer_dll_path, original_create_process_w);
    }
    return original_create_process_w(app, cmd, proc_attr, thread_attr, inherit, flags, env, cwd, startup, info);
}

BOOL WINAPI DllMain(HINSTANCE instance, DWORD reason, LPVOID) {
    if (DetourIsHelperProcess()) return TRUE;
    if (reason == DLL_PROCESS_ATTACH) {
        DetourRestoreAfterWith();
        DisableThreadLibraryCalls(instance);
        GetModuleFileNameA(instance, producer_dll_path, ARRAYSIZE(producer_dll_path));
        wchar_t exe[MAX_PATH]{};
        if (GetModuleFileNameW(nullptr, exe, ARRAYSIZE(exe))) {
            const wchar_t* base = wcsrchr(exe, L'\\');
            is_web_process = _wcsicmp(base ? base + 1 : exe, L"webwallpaper64.exe") == 0;
        }
        const wchar_t* cmdline = GetCommandLineW();
        is_web_gpu_process = is_web_process && cmdline && wcsstr(cmdline, L"--type=gpu-process") != nullptr;
        if (!is_web_process) enable_screensaver_parallax();
        std::lock_guard guard(detour_lock);
        DetourTransactionBegin();
        DetourUpdateThread(GetCurrentThread());
        DetourAttach(&(PVOID&)original_co_create_instance, hooked_co_create_instance);
        if (!is_web_process) DetourAttach(&(PVOID&)original_screen_to_client, hooked_screen_to_client);
        if (!is_web_gpu_process) DetourAttach(&(PVOID&)original_create_process_w, hooked_create_process_w);
        DetourTransactionCommit();
        if (!is_web_process || is_web_gpu_process) {
            if (auto thread = CreateThread(nullptr, 0, install, nullptr, 0, nullptr)) CloseHandle(thread);
        }
    }
    return TRUE;
}
