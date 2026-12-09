use windows::{
    Win32::Graphics::DirectComposition::{
        DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, DCompositionCreateDevice,
        IDCompositionDevice, IDCompositionRectangleClip, IDCompositionTarget, IDCompositionVisual,
    },
    core::Interface,
};
use windows_numerics::Matrix3x2;
use winit::window::Window;

pub struct VideoPlanes {
    device: IDCompositionDevice,
    _target: IDCompositionTarget,
    root: IDCompositionVisual,
    clip: IDCompositionRectangleClip,
    video: IDCompositionVisual,
    ui: IDCompositionVisual,
    profile: IDCompositionVisual,
    pub surface: wgpu::Surface<'static>,
    profile_surface: wgpu::Surface<'static>,
    profile_size: [u32; 2],
    profile_presented: Option<([u32; 4], u64)>,
    video_size: [u32; 2],
    view_size: [u32; 2],
    crop: [f32; 4],
    video_attached: bool,
}

impl VideoPlanes {
    pub fn new(
        instance: &wgpu::Instance,
        window: &Window,
    ) -> crate::Result<(Self, wgpu::Surface<'static>)> {
        let hwnd = crate::titlebar::window_handle(window)?;
        // The visual targets retain both composition swapchains; the window
        // itself is owned by the winit session.
        unsafe {
            let device: IDCompositionDevice = DCompositionCreateDevice(None)?;
            let target = device.CreateTargetForHwnd(hwnd, true)?;
            let root = device.CreateVisual()?;
            let clip = device.CreateRectangleClip()?;
            let video = device.CreateVisual()?;
            let ui = device.CreateVisual()?;
            let profile = device.CreateVisual()?;
            root.SetClip(&clip)?;
            // Attach only the PreMultiplied UI visual by default; the optional
            // video plane is attached lazily on show_video().
            root.AddVisual(&ui, false, None)?;
            target.SetRoot(&root)?;
            video.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
            let surface = instance.create_surface_unsafe(
                wgpu::SurfaceTargetUnsafe::CompositionVisual(video.as_raw()),
            )?;
            let overlay = instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CompositionVisual(ui.as_raw()))?;
            let profile_surface = instance.create_surface_unsafe(
                wgpu::SurfaceTargetUnsafe::CompositionVisual(profile.as_raw()),
            )?;
            Ok((
                Self {
                    device,
                    _target: target,
                    root,
                    clip,
                    video,
                    ui,
                    profile,
                    surface,
                    profile_surface,
                    profile_size: [0; 2],
                    profile_presented: None,
                    video_size: [0; 2],
                    view_size: [0; 2],
                    crop: [0.0; 4],
                    video_attached: false,
                },
                overlay,
            ))
        }
    }

    pub fn resize(&mut self, size: [u32; 2]) -> crate::Result<()> {
        self.view_size = size;
        unsafe {
            self.clip.SetRight2(size[0] as f32)?;
            self.clip.SetBottom2(size[1] as f32)?;
        }
        self.commit()
    }

    pub fn configure(
        &mut self,
        device: &wgpu::Device,
        config: &wgpu::SurfaceConfiguration,
        source_size: [u32; 2],
    ) -> crate::Result<()> {
        if self.video_size != source_size {
            self.surface.configure(
                device,
                &wgpu::SurfaceConfiguration {
                    width: source_size[0],
                    height: source_size[1],
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
                    alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                    view_formats: vec![],
                    desired_maximum_frame_latency: 2,
                    ..config.clone()
                },
            );
            self.video_size = source_size;
            self.commit()?;
            println!(
                "DirectComposition video: {}x{}",
                source_size[0], source_size[1]
            );
        }
        Ok(())
    }

    /// DirectComposition video planes allocate a swapchain at `source_size`
    /// and rely on DWM to scale and composite it beneath the transparent UI
    /// layer. Avoid that path when:
    /// - the source is meaningfully larger than the window (for example 4K or
    ///   ultrawide video on a 1440p monitor, where a second oversized swapchain
    ///   plus 120 Hz parallax DWM downscaling costs much more GPU than the
    ///   single-swapchain shader pass), allowing a small taskbar margin so
    ///   1440p video in a maximized 2560x1392 window keeps its native plane; or
    /// - the transformed visual exceeds 4096 px (breaking DWM/MPO limits).
    pub fn can_present(source_size: [u32; 2], view_size: [u32; 2], crop: [f32; 4]) -> bool {
        const MAX_VISUAL_EXTENT: f32 = 4096.0;
        const TASKBAR_MARGIN: u32 = 64;
        if source_size[0] > view_size[0].saturating_add(TASKBAR_MARGIN)
            || source_size[1] > view_size[1].saturating_add(TASKBAR_MARGIN)
        {
            return false;
        }
        let [vw, vh] = source_size.map(|n| n as f32);
        let [w, h] = view_size.map(|n| n as f32);
        if vw <= 0.0 || vh <= 0.0 || w <= 0.0 || h <= 0.0 {
            return false;
        }
        let [sx, sy, _, _] = crop;
        let (scaled_w, scaled_h) = if sx > 0.0 && sy > 0.0 {
            (1.0 / sx, 1.0 / sy)
        } else {
            let s = (w / vw).max(h / vh);
            (vw * s, vh * s)
        };
        scaled_w <= MAX_VISUAL_EXTENT && scaled_h <= MAX_VISUAL_EXTENT
    }

    pub fn is_video_attached(&self) -> bool {
        self.video_attached
    }

    pub fn show_video(&mut self) -> crate::Result<bool> {
        if self.video_attached {
            return Ok(false);
        }
        unsafe {
            self.root.AddVisual(&self.video, false, &self.ui)?;
        }
        self.video_attached = true;
        Ok(true)
    }

    pub fn hide_video(&mut self) -> crate::Result<()> {
        if !self.video_attached {
            return Ok(());
        }
        unsafe {
            self.root.RemoveVisual(&self.video)?;
            self.device.Commit()?;
        }
        self.video_attached = false;
        Ok(())
    }

    /// Updates the DirectComposition video transform without committing yet so
    /// the caller can batch the Commit right after swapchain presents.
    pub fn set_crop(&mut self, crop: [f32; 4]) -> crate::Result<bool> {
        if self.crop == crop {
            return Ok(false);
        }
        self.crop = crop;
        self.apply_transform()?;
        Ok(true)
    }

    pub fn flush_commit(&self) -> crate::Result<()> {
        unsafe {
            self.device.Commit()?;
        }
        Ok(())
    }

    fn apply_transform(&self) -> crate::Result<()> {
        let [w, h] = self.view_size.map(|n| n as f32);
        let [vw, vh] = self.video_size.map(|n| n as f32);
        unsafe {
            if vw > 0.0 && vh > 0.0 {
                let [sx, sy, ox, oy] = self.crop;
                let matrix = if sx > 0.0 && sy > 0.0 {
                    Matrix3x2 {
                        M11: 1.0 / (vw * sx),
                        M12: 0.0,
                        M21: 0.0,
                        M22: 1.0 / (vh * sy),
                        M31: -ox / sx,
                        M32: -oy / sy,
                    }
                } else {
                    let s = (w / vw).max(h / vh);
                    Matrix3x2 {
                        M11: s,
                        M12: 0.0,
                        M21: 0.0,
                        M22: s,
                        M31: (w - vw * s) * 0.5,
                        M32: (h - vh * s) * 0.5,
                    }
                };
                self.video.SetTransform2(&matrix)?;
            }
        }
        Ok(())
    }

    pub fn commit(&self) -> crate::Result<()> {
        self.apply_transform()?;
        self.flush_commit()
    }

    pub fn acquire_profile(
        &mut self,
        device: &wgpu::Device,
        config: &wgpu::SurfaceConfiguration,
        region: [u32; 4],
        stamp: u64,
    ) -> crate::Result<Option<wgpu::SurfaceTexture>> {
        if self.profile_presented == Some((region, stamp)) {
            return Ok(None);
        }
        let [_, _, width, height] = region;
        let setup = |surface: &wgpu::Surface<'_>| {
            surface.configure(
                device,
                &wgpu::SurfaceConfiguration {
                    width,
                    height,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    ..config.clone()
                },
            );
        };
        if self.profile_size != [width, height] {
            setup(&self.profile_surface);
            self.profile_size = [width, height];
        }
        let mut swap = self.profile_surface.get_current_texture();
        if matches!(swap, wgpu::CurrentSurfaceTexture::Outdated) {
            setup(&self.profile_surface);
            swap = self.profile_surface.get_current_texture();
        }
        match swap {
            wgpu::CurrentSurfaceTexture::Success(swap)
            | wgpu::CurrentSurfaceTexture::Suboptimal(swap) => Ok(Some(swap)),
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => Ok(None),
            _ => Err("Se perdió la capa del perfil".into()),
        }
    }

    pub fn present_profile(
        &mut self,
        swap: wgpu::SurfaceTexture,
        region: [u32; 4],
        stamp: u64,
    ) -> crate::Result<()> {
        swap.present();
        if self.profile_presented.is_none_or(|(old, _)| old != region) {
            unsafe {
                self.profile.SetOffsetX2(region[0] as f32)?;
                self.profile.SetOffsetY2(region[1] as f32)?;
                if self.profile_presented.is_none() {
                    self.root.AddVisual(&self.profile, true, &self.ui)?;
                }
                self.device.Commit()?;
            }
        }
        self.profile_presented = Some((region, stamp));
        Ok(())
    }

    pub fn hide_profile(&mut self) -> crate::Result<()> {
        if self.profile_presented.is_some() {
            unsafe {
                self.root.RemoveVisual(&self.profile)?;
                self.device.Commit()?;
            }
            self.profile_presented = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::VideoPlanes;

    #[test]
    fn rejects_superultrawide_and_oversized_directcomposition_visuals() {
        let crop_1440p = [1.0 / (2560.0 * 1.1), 1.0 / (1440.0 * 1.1), 0.0, 0.0];
        // Native 1080p and 1440p on a 1440p screen (including maximized 2560x1392) fit cleanly.
        assert!(VideoPlanes::can_present([1920, 1080], [2560, 1440], crop_1440p));
        assert!(VideoPlanes::can_present([2560, 1440], [2560, 1392], crop_1440p));

        // 4K video on a 4K screen at 1.0x fits cleanly.
        assert!(VideoPlanes::can_present([3840, 2160], [3840, 2160], [0.0; 4]));

        // 4K, 21:9, and 32:9 sources exceed a 1440p window and use the single-swapchain shader path.
        assert!(!VideoPlanes::can_present([3840, 2160], [2560, 1440], crop_1440p));
        let crop_21_9 = [1.0 / (3440.0 * 1.1), 1.0 / (1440.0 * 1.1), 0.0, 0.0];
        assert!(!VideoPlanes::can_present([3440, 1440], [2560, 1440], crop_21_9));
        assert!(!VideoPlanes::can_present([3840, 1080], [2560, 1440], [0.0; 4]));

        // Deep 2x zoom on 16:9 2560x1440 -> 5120x2880 (too wide for MPO/DComp).
        let crop_zoom = [1.0 / 5120.0, 1.0 / 2880.0, 0.0, 0.0];
        assert!(!VideoPlanes::can_present([2560, 1440], [2560, 1440], crop_zoom));
    }
}
