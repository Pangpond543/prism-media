//! GPU surface that mpv renders into (texture + framebuffer), registered once with egui.
use crate::mpv::Mpv;
use eframe::egui::{self, Rect, TextureId};
use eframe::glow::{self, HasContext};

const AMB_W: i32 = 512;
const AMB_H: i32 = 288;

#[derive(Default)]
pub struct Surface {
    tex: Option<glow::Texture>,
    fbo: Option<glow::Framebuffer>,
    id: Option<TextureId>,
    size: [i32; 2],
    has_frame: bool,
    fresh: bool,
    // ambient: 512×288 (mipmapped, for the refraction shader) then 32×18 copies of the frame (bilinear blits) for the blurred backdrop
    amb: Option<(glow::Texture, glow::Framebuffer, glow::Texture, glow::Framebuffer, TextureId)>,
}

impl Surface {
    /// Render the latest mpv frame at `size` physical pixels when needed. Returns the texture id.
    pub fn update(&mut self, frame: &mut eframe::Frame, mpv: &Mpv, size: [i32; 2]) -> Option<TextureId> {
        let gl = frame.gl()?.clone();
        let size = [size[0].max(16), size[1].max(16)];
        let resized = size != self.size;
        unsafe {
            if self.tex.is_none() {
                let tex = gl.create_texture().ok()?;
                let fbo = gl.create_framebuffer().ok()?;
                self.tex = Some(tex);
                self.fbo = Some(fbo);
                self.id = Some(frame.register_native_glow_texture(tex));
            }
            if resized {
                gl.bind_texture(glow::TEXTURE_2D, self.tex);
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, size[0], size[1], 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.bind_framebuffer(glow::FRAMEBUFFER, self.fbo);
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, self.tex, 0);
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                self.size = size;
            }
            if mpv.needs_frame() || resized {
                let fbo = self.fbo.map(|f| f.0.get()).unwrap_or(0);
                mpv.render(fbo, size[0], size[1]);
                self.has_frame = true;
                self.fresh = true;
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            }
        }
        self.id
    }

    /// Blurred, tiny copy of the current frame (for a light-refracting backdrop). GPU blits only.
    pub fn ambient(&mut self, frame: &mut eframe::Frame) -> Option<TextureId> {
        let gl = frame.gl()?.clone();
        unsafe {
            if self.amb.is_none() {
                let mk = |w: i32, h: i32| -> Option<(glow::Texture, glow::Framebuffer)> {
                    let t = gl.create_texture().ok()?;
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                    for (k, v) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
                        gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
                    }
                    gl.bind_texture(glow::TEXTURE_2D, None);
                    let f = gl.create_framebuffer().ok()?;
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(f));
                    gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(t), 0);
                    gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                    Some((t, f))
                };
                let (t1, f1) = mk(AMB_W, AMB_H)?;
                gl.bind_texture(glow::TEXTURE_2D, Some(t1));
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
                gl.generate_mipmap(glow::TEXTURE_2D);
                gl.bind_texture(glow::TEXTURE_2D, None);
                let (t2, f2) = mk(32, 18)?;
                let id = frame.register_native_glow_texture(t2);
                self.amb = Some((t1, f1, t2, f2, id));
                self.fresh = true;
            }
            let (_, f1, _, f2, id) = self.amb?;
            if self.fresh && self.has_frame {
                self.fresh = false;
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, self.fbo);
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(f1));
                gl.blit_framebuffer(0, 0, self.size[0], self.size[1], 0, 0, AMB_W, AMB_H, glow::COLOR_BUFFER_BIT, glow::LINEAR);
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(f1));
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(f2));
                gl.blit_framebuffer(0, 0, AMB_W, AMB_H, 0, 0, 32, 18, glow::COLOR_BUFFER_BIT, glow::LINEAR);
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                let (t1, ..) = self.amb?;
                gl.bind_texture(glow::TEXTURE_2D, Some(t1));
                gl.generate_mipmap(glow::TEXTURE_2D);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            Some(id)
        }
    }

    /// Raw mipmapped downscale of the frame (call `ambient` first in the same frame).
    pub fn ambient_mip(&self) -> Option<glow::Texture> {
        self.amb.map(|a| a.0)
    }

    /// Read one RGBA pixel of the last rendered frame (x, y from top-left, physical px).
    pub fn read_pixel(&self, frame: &eframe::Frame, x: i32, y: i32) -> Option<[u8; 4]> {
        let gl = frame.gl()?;
        if x < 0 || y < 0 || x >= self.size[0] || y >= self.size[1] {
            return None;
        }
        let mut px = [0u8; 4];
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, self.fbo);
            gl.read_pixels(x, y, 1, 1, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        Some(px)
    }
    pub fn size(&self) -> [i32; 2] {
        self.size
    }

    pub fn paint(&self, ui: &egui::Ui, rect: Rect) {
        if let Some(id) = self.id {
            ui.painter().image(id, rect, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
    }
}
