#pragma once
#include <windows.h>
#include <d3d11.h>
#include <cstdio>
#include <cwchar>
#include <guiddef.h>
#include <string>

// Dedicated WASAPI session GUID for Wallpaper Engine loopback capture.
// Keeping loopback in its own session lets SceneAudio mute a scene's own
// sound output without silencing audio-reactive visualizers.
inline constexpr GUID kIkaLoopbackSessionGuid = {
    0x7b6f4e4a, 0x2c5c, 0x4f2d, {0x9f, 0x6b, 0x1a, 0x2b, 0x3c, 0x4d, 0x5e, 0x6f}
};
inline constexpr wchar_t kIkaLoopbackSessionGuidHex[] =
    L"7b6f4e4a-2c5c-4f2d-9f6b-1a2b3c4d5e6f";

inline HANDLE open_named_event(const wchar_t* name, DWORD access) {
    return (name && *name) ? OpenEventW(access, FALSE, name) : nullptr;
}

inline HANDLE open_bridge_event(const wchar_t* key, DWORD access) {
    wchar_t name[256]{};
    const DWORD size = GetEnvironmentVariableW(key, name, ARRAYSIZE(name));
    return size && size < ARRAYSIZE(name) ? OpenEventW(access, FALSE, name) : nullptr;
}

inline void log_status_to(const wchar_t* log_path, const wchar_t* message, HRESULT hr) {
    if (!log_path || !*log_path) return;
    FILE* fp{};
    if (!_wfopen_s(&fp, log_path, L"a")) { fwprintf(fp, L"%ls: 0x%08lx\n", message, hr); fclose(fp); }
}

inline void log_status(const wchar_t* message, HRESULT hr) {
    wchar_t file[32768]{};
    DWORD n = GetEnvironmentVariableW(L"IKA_WE_BRIDGE_LOG", file, ARRAYSIZE(file));
    if (!n || n >= ARRAYSIZE(file)) return;
    log_status_to(file, message, hr);
}

inline bool publish_info_to(const wchar_t* info_path, const wchar_t* frame_event_name,
                            const D3D11_TEXTURE2D_DESC& desc, HANDLE texture, HANDLE ready, HANDLE used) {
    if (!info_path || !*info_path) return false;
    std::wstring tmp(info_path);
    tmp += L".tmp";
    FILE* fp{};
    if (_wfopen_s(&fp, tmp.c_str(), L"w")) return false;
    fprintf(fp, "%lu %u %u %u %llu %llu %llu\n", GetCurrentProcessId(), desc.Width, desc.Height,
            static_cast<unsigned>(desc.Format), reinterpret_cast<unsigned long long>(texture),
            reinterpret_cast<unsigned long long>(ready),
            reinterpret_cast<unsigned long long>(used));
    if (fclose(fp)) return false;
    if (!MoveFileExW(tmp.c_str(), info_path, MOVEFILE_REPLACE_EXISTING)) return false;
    if (const auto ready_event = open_named_event(frame_event_name, EVENT_MODIFY_STATE)) {
        SetEvent(ready_event);
        CloseHandle(ready_event);
    }
    return true;
}

inline bool publish_info(const D3D11_TEXTURE2D_DESC& desc, HANDLE texture, HANDLE ready, HANDLE used) {
    wchar_t file[32768]{};
    DWORD n = GetEnvironmentVariableW(L"IKA_WE_BRIDGE_INFO", file, ARRAYSIZE(file));
    if (!n || n + 5 >= ARRAYSIZE(file)) return false;
    wchar_t frame_event[256]{};
    const DWORD ev_len = GetEnvironmentVariableW(L"IKA_WE_BRIDGE_FRAME_EVENT", frame_event, ARRAYSIZE(frame_event));
    return publish_info_to(file, (ev_len && ev_len < ARRAYSIZE(frame_event)) ? frame_event : nullptr,
                           desc, texture, ready, used);
}
