// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Optional GPU scaling for fixed-mode panels with no usable KMS plane scaler.
//! Only the native surface is ever queued for scanout. The smaller surface
//! stays on the GPU and its back buffer is reused as the next frame's target.

use super::GbmDisplay;
use gbm::AsRaw;
use glow::HasContext;
use glutin::{
    context::PossiblyCurrentContext,
    display::GetGlDisplay,
    prelude::*,
    surface::{Surface, SurfaceAttributesBuilder, WindowSurface},
};
use i_slint_core::graphics::{Rgba8Pixel, SharedPixelBuffer};
use raw_window_handle::{GbmWindowHandle, RawWindowHandle};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

thread_local! {
    static LAST_FRAME: RefCell<Weak<ScaledSurface>> = const { RefCell::new(Weak::new()) };
}

/// Return an upright, half-size preview of the last scaled frame. The render
/// surface is never swapped, so this doesn't redraw the scene or read scanout.
/// Only available on the rendering thread with the original context current.
pub fn scaled_frame_preview() -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let frame = LAST_FRAME.with(|slot| slot.borrow().upgrade())?;
    let context = frame.context.upgrade()?;
    if !context.is_current()
        || !frame.surface.is_current_read(&context)
        || crate::display::runtime_rotation()
            .is_some_and(|r| r != crate::display::RenderingRotation::NoRotation)
        || std::env::var_os("SLINT_KMS_ROTATION").is_some()
    {
        return None;
    }
    let (w, h) = frame.size;
    let (tw, th) = (w / 2, h / 2);
    if tw == 0 || th == 0 {
        return None;
    }
    let gl = &frame.gl;
    // The current context owns the entry points. Require tightly packed
    // RGBA rows in client memory and the default read/draw framebuffers.
    unsafe {
        if gl.get_parameter_i32(glow::READ_FRAMEBUFFER_BINDING) != 0
            || gl.get_parameter_i32(glow::DRAW_FRAMEBUFFER_BINDING) != 0
            || gl.is_enabled(glow::SCISSOR_TEST)
            || gl.get_parameter_i32(glow::PIXEL_PACK_BUFFER_BINDING) != 0
            || gl.get_parameter_i32(glow::PACK_ROW_LENGTH) != 0
            || gl.get_parameter_i32(glow::PACK_SKIP_PIXELS) != 0
            || gl.get_parameter_i32(glow::PACK_SKIP_ROWS) != 0
            || gl.get_parameter_i32(glow::PACK_ALIGNMENT) > 4
            || gl.get_error() != glow::NO_ERROR
        {
            return None;
        }
        // Reading XRGB directly forces an expensive format conversion on
        // Adreno 506. Blit into RGBA8, downsample and flip in one GPU pass.
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(tw, th);
        let previous = gl.get_parameter_renderbuffer(glow::RENDERBUFFER_BINDING);
        let fb = gl.create_framebuffer().ok()?;
        let Ok(color) = gl.create_renderbuffer() else {
            gl.delete_framebuffer(fb);
            return None;
        };
        let (tw, th) = (tw as i32, th as i32);
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(fb));
        gl.bind_renderbuffer(glow::RENDERBUFFER, Some(color));
        gl.renderbuffer_storage(glow::RENDERBUFFER, glow::RGBA8, tw, th);
        gl.framebuffer_renderbuffer(
            glow::DRAW_FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::RENDERBUFFER,
            Some(color),
        );
        let complete =
            gl.check_framebuffer_status(glow::DRAW_FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
        if complete {
            gl.blit_framebuffer(
                0,
                0,
                w as i32,
                h as i32,
                0,
                th,
                tw,
                0,
                glow::COLOR_BUFFER_BIT,
                glow::LINEAR,
            );
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(fb));
            gl.read_pixels(
                0,
                0,
                tw,
                th,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(buf.make_mut_bytes())),
            );
        }
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.bind_renderbuffer(glow::RENDERBUFFER, previous);
        gl.delete_renderbuffer(color);
        gl.delete_framebuffer(fb);
        (gl.get_error() == glow::NO_ERROR && complete).then_some(buf)
    }
}

fn render_size((pw, ph): (u32, u32), width: u32) -> Option<(u32, u32)> {
    // Preserve the panel aspect ratio exactly, including after rotation.
    if width == 0 || width >= pw || ph == 0 {
        return None;
    }
    let h = width.checked_mul(ph)?;
    (h % pw == 0).then_some((width, h / pw))
}

pub(super) fn requested_size(panel: (u32, u32)) -> Option<(u32, u32)> {
    let width = std::env::var("CHEIP_RENDER_WIDTH").ok()?.parse().ok()?;
    render_size(panel, width)
}

pub(super) struct ScaledSurface {
    context: Weak<PossiblyCurrentContext>,
    // The EGL window must be dropped before its native GBM surface.
    pub surface: Surface<WindowSurface>,
    _native: gbm::Surface<()>,
    pub size: (u32, u32),
    panel_size: (u32, u32),
    gl: glow::Context,
}

impl ScaledSurface {
    pub fn new(
        display: &GbmDisplay,
        config: &glutin::config::Config,
        context: &Rc<PossiblyCurrentContext>,
        panel: &Surface<WindowSurface>,
        size: (u32, u32),
    ) -> Result<Rc<Self>, Box<dyn std::error::Error + Send + Sync>> {
        let egl = config.display();
        // The panel's GL context is current here and owns all the entry points.
        let gl = unsafe { glow::Context::from_loader_function_cstr(|n| egl.get_proc_address(n)) };
        if !gl.version().is_embedded || gl.version().major < 3 || config.num_samples() != 0 {
            return Err("requires GLES 3 and a single-sample EGL config".into());
        }
        let native = display.render_surface(size.0, size.1)?;
        let raw =
            std::ptr::NonNull::new(native.as_raw().cast_mut()).ok_or("invalid GBM surface")?;
        let handle = GbmWindowHandle::new(raw.cast());
        let attrs = SurfaceAttributesBuilder::<WindowSurface>::new().build(
            RawWindowHandle::Gbm(handle),
            size.0.try_into()?,
            size.1.try_into()?,
        );
        // The handle and the EGL config belong to the same GBM display.
        let surface = unsafe { egl.create_window_surface(config, &attrs)? };
        // Check split read/draw support before changing Slint's window size.
        context.make_current_draw_read(panel, &surface)?;
        context.make_current(&surface)?;
        Ok(Rc::new(Self {
            context: Rc::downgrade(context),
            surface,
            _native: native,
            size,
            panel_size: display.drm_output.size(),
            gl,
        }))
    }

    pub fn remember_frame(self: &Rc<Self>) {
        LAST_FRAME.with(|slot| *slot.borrow_mut() = Rc::downgrade(self));
    }

    pub fn blit(
        &self,
        context: &PossiblyCurrentContext,
        panel: &Surface<WindowSurface>,
    ) -> Result<(), glutin::error::Error> {
        // The final color buffer is all that is needed from the tile renderer.
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            self.gl.disable(glow::SCISSOR_TEST);
            self.gl
                .invalidate_framebuffer(glow::FRAMEBUFFER, &[glow::DEPTH, glow::STENCIL]);
        }
        context.make_current_draw_read(panel, &self.surface)?;
        unsafe {
            self.gl.blit_framebuffer(
                0,
                0,
                self.size.0 as i32,
                self.size.1 as i32,
                0,
                0,
                self.panel_size.0 as i32,
                self.panel_size.1 as i32,
                glow::COLOR_BUFFER_BIT,
                glow::LINEAR,
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::render_size;

    #[test]
    fn preview_requires_a_frame_on_this_thread() {
        assert!(super::scaled_frame_preview().is_none());
    }

    #[test]
    fn preserves_aspect_and_logical_size() {
        for w in [360, 450, 540, 720, 900] {
            let (w, h) = render_size((1080, 1920), w).unwrap();
            let scale = 3. * w as f32 / 1080.;
            assert_eq!((w as f32 / scale, h as f32 / scale), (360., 640.));
        }
    }

    #[test]
    fn rejects_empty_distorted_and_oversized_surfaces() {
        for width in [0, 541, 1080, 2160, u32::MAX] {
            assert_eq!(render_size((1080, 1920), width), None);
        }
        assert_eq!(render_size((0, 0), 540), None);
    }
}
