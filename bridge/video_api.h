#pragma once
#include <windows.h>

#ifdef IKA_VIDEO_DLL
#define IKA_VIDEO_API __declspec(dllexport)
#else
#define IKA_VIDEO_API
#endif

struct IkaVideoConfig {
    const wchar_t* file_path;
    HANDLE stop_event;
    const wchar_t* info_path;
    const wchar_t* log_path;
    const wchar_t* frame_event_name;
    const wchar_t* cache_frame_path;
    const wchar_t* audio_event_name;
    const wchar_t* audio_wake_name;
    const wchar_t* mpv_dll_dir;
    const wchar_t* backend_override;
    DWORD max_width;
    int is_image;
    int warm;
    int has_cover;
    double cover_start;
    double cover_end;
    int loop_fade;
    int mpv_copy;
    int mpv_software;
};

extern "C" IKA_VIDEO_API int __stdcall ika_video_run(const IkaVideoConfig* cfg);
extern "C" IKA_VIDEO_API void __stdcall ika_video_trim();
