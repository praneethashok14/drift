//! GPU rendering for Servo's web pages.
//!
//! Servo's `SoftwareRenderingContext` asks surfman for a software OpenGL adapter, so
//! WebRender rasterises every page on the CPU. `GpuRenderingContext` is the same
//! thing on a hardware adapter: pages are drawn by the graphics card into an
//! offscreen surface, and Drift reads the finished frame back to composite it with
//! the rest of the window, exactly as it did with the software context.
//!
//! If no GPU context can be made (no driver, a remote session, a broken setup),
//! Drift falls back to the software context, so pages still show.
//! `DRIFT_GPU=0` forces software rendering.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use euclid::default::Size2D as UntypedSize2D;
use euclid::Size2D;
use gleam::gl::{self, Gl};
use servo::{DeviceIntRect, RenderingContext, RgbaImage, SoftwareRenderingContext};
use surfman::chains::{PreserveBuffer, SwapChain};
use surfman::{
    Adapter, Connection, Context, ContextAttributeFlags, ContextAttributes, Device, Error, GLApi, Surface, SurfaceAccess, SurfaceInfo, SurfaceTexture, SurfaceType,
};
use winit::dpi::PhysicalSize;

/// 0 = not tried yet, 1 = GPU works, 2 = GPU failed (use software from now on)
static GPU_STATE: AtomicU8 = AtomicU8::new(0);

fn debug() -> bool {
    std::env::var_os("DRIFT_WEBDEBUG").is_some()
}

/// A rendering context for one web view: on the GPU when possible, else in software.
pub fn new_context(size: PhysicalSize<u32>) -> Option<Rc<dyn RenderingContext>> {
    let size = PhysicalSize::new(size.width.max(1), size.height.max(1));
    let off = std::env::var("DRIFT_GPU").map(|v| v == "0" || v.eq_ignore_ascii_case("off")).unwrap_or(false);
    if !off && GPU_STATE.load(Ordering::Relaxed) != 2 {
        match GpuRenderingContext::new(size) {
            Ok(ctx) => {
                if GPU_STATE.swap(1, Ordering::Relaxed) == 0 && debug() {
                    eprintln!("web rendering on the GPU: {}", ctx.renderer());
                }
                return Some(Rc::new(ctx));
            }
            Err(e) => {
                GPU_STATE.store(2, Ordering::Relaxed);
                eprintln!("drift: GPU rendering unavailable ({e:?}); drawing web pages in software");
            }
        }
    }
    SoftwareRenderingContext::new(size).ok().map(|c| Rc::new(c) as Rc<dyn RenderingContext>)
}

pub struct GpuRenderingContext {
    size: Cell<PhysicalSize<u32>>,
    gleam_gl: Rc<dyn Gl>,
    glow_gl: Arc<glow::Context>,
    device: RefCell<Device>,
    context: RefCell<Context>,
    swap_chain: SwapChain<Device>,
}

impl GpuRenderingContext {
    pub fn new(size: PhysicalSize<u32>) -> Result<Self, Error> {
        let connection = Connection::new()?;
        let adapter = connection.create_hardware_adapter()?;
        let mut device = connection.create_device(&adapter)?;
        let flags = ContextAttributeFlags::ALPHA | ContextAttributeFlags::DEPTH | ContextAttributeFlags::STENCIL;
        let gl_api = connection.gl_api();
        let version = match gl_api {
            GLApi::GLES => surfman::GLVersion { major: 3, minor: 0 },
            GLApi::GL => surfman::GLVersion { major: 3, minor: 2 },
        };
        let descriptor = device.create_context_descriptor(&ContextAttributes { flags, version })?;
        let mut context = device.create_context(&descriptor, None)?;
        if let Err(e) = device.make_context_current(&context) {
            let _ = device.destroy_context(&mut context);
            return Err(e);
        }
        // SAFETY: the context is current, and the loaders only resolve GL symbols.
        #[allow(unsafe_code)]
        let gleam_gl = match gl_api {
            GLApi::GL => unsafe { gl::GlFns::load_with(|f| device.get_proc_address(&context, f)) },
            GLApi::GLES => unsafe { gl::GlesFns::load_with(|f| device.get_proc_address(&context, f)) },
        };
        #[allow(unsafe_code)]
        let glow_gl = unsafe { glow::Context::from_loader_function(|f| device.get_proc_address(&context, f)) };

        let surface = match device.create_surface(&context, SurfaceAccess::GPUOnly, SurfaceType::Generic { size: Size2D::new(size.width as i32, size.height as i32) }) {
            Ok(s) => s,
            Err(e) => {
                let _ = device.destroy_context(&mut context);
                return Err(e);
            }
        };
        if let Err((e, mut surface)) = device.bind_surface_to_context(&mut context, surface) {
            let _ = device.destroy_surface(&mut context, &mut surface);
            let _ = device.destroy_context(&mut context);
            return Err(e);
        }
        device.make_context_current(&context)?;
        let swap_chain = SwapChain::create_attached(&mut device, &mut context, SurfaceAccess::GPUOnly)?;
        Ok(GpuRenderingContext { size: Cell::new(size), gleam_gl, glow_gl: Arc::new(glow_gl), device: RefCell::new(device), context: RefCell::new(context), swap_chain })
    }

    /// The GL renderer string, e.g. "AMD Radeon RX 6600 (radeonsi, ...)".
    pub fn renderer(&self) -> String {
        let _ = self.make_current();
        self.gleam_gl.get_string(gl::RENDERER)
    }

    fn framebuffer(&self) -> u32 {
        let device = self.device.borrow();
        let context = self.context.borrow();
        device.context_surface_info(&context).ok().flatten().and_then(|i| i.framebuffer_object).map_or(0, |f| f.0.get())
    }
}

impl Drop for GpuRenderingContext {
    fn drop(&mut self) {
        let device = &mut self.device.borrow_mut();
        let context = &mut self.context.borrow_mut();
        let _ = self.swap_chain.destroy(device, context);
        let _ = device.destroy_context(context);
    }
}

impl RenderingContext for GpuRenderingContext {
    fn prepare_for_rendering(&self) {
        self.gleam_gl.bind_framebuffer(gl::FRAMEBUFFER, self.framebuffer());
    }

    fn read_to_image(&self, r: DeviceIntRect) -> Option<RgbaImage> {
        let gl = &self.gleam_gl;
        gl.bind_framebuffer(gl::FRAMEBUFFER, self.framebuffer());
        gl.bind_vertex_array(0);
        let mut px = gl.read_pixels(r.min.x, r.min.y, r.width(), r.height(), gl::RGBA, gl::UNSIGNED_BYTE);
        // GL rows run bottom-up
        let (w, h) = (r.width().max(0) as usize, r.height().max(0) as usize);
        let stride = w * 4;
        if px.len() < stride * h {
            return None;
        }
        for y in 0..h / 2 {
            let (top, bottom) = px.split_at_mut((h - y - 1) * stride);
            top[y * stride..(y + 1) * stride].swap_with_slice(&mut bottom[..stride]);
        }
        RgbaImage::from_raw(w as u32, h as u32, px)
    }

    fn size(&self) -> PhysicalSize<u32> {
        self.size.get()
    }

    fn resize(&self, size: PhysicalSize<u32>) {
        let size = PhysicalSize::new(size.width.max(1), size.height.max(1));
        if self.size.get() == size {
            return;
        }
        self.size.set(size);
        let device = &mut self.device.borrow_mut();
        let context = &mut self.context.borrow_mut();
        let _ = self.swap_chain.resize(device, context, Size2D::new(size.width as i32, size.height as i32));
    }

    fn present(&self) {
        let device = &mut self.device.borrow_mut();
        let context = &mut self.context.borrow_mut();
        let _ = self.swap_chain.swap_buffers(device, context, PreserveBuffer::No);
    }

    fn make_current(&self) -> Result<(), Error> {
        self.device.borrow().make_context_current(&self.context.borrow())
    }

    fn gleam_gl_api(&self) -> Rc<dyn gleam::gl::Gl> {
        self.gleam_gl.clone()
    }

    fn glow_gl_api(&self) -> Arc<glow::Context> {
        self.glow_gl.clone()
    }

    // WebGL and video hand their frames over as surfaces; let them in like Servo's
    // own contexts do
    fn create_texture(&self, surface: Surface) -> Option<(SurfaceTexture, u32, UntypedSize2D<i32>)> {
        let device = &self.device.borrow();
        let context = &mut self.context.borrow_mut();
        let SurfaceInfo { size, .. } = device.surface_info(&surface);
        let tex = device.create_surface_texture(context, surface).ok()?;
        let id = device.surface_texture_object(&tex).map(|t| t.0.get()).unwrap_or(0);
        Some((tex, id, size))
    }

    fn destroy_texture(&self, tex: SurfaceTexture) -> Option<Surface> {
        let device = &self.device.borrow();
        let context = &mut self.context.borrow_mut();
        device.destroy_surface_texture(context, tex).map_err(|(e, _)| e).ok()
    }

    fn connection(&self) -> Option<Connection> {
        Some(self.device.borrow().connection())
    }

    fn adapter(&self) -> Option<Adapter> {
        Some(self.device.borrow().adapter())
    }
}
