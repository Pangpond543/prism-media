//! Full-screen "light refracted from the video" backdrop + liquid-glass control bar, on the GPU.
//! Same glass formula as Prism Rec's floating bar (`prism-rec/app/src-tauri/src/gfx.rs::refract` + `glass`):
//! lens zoom inside the pill, strong inward bending near the rim with a red/blue split, tint, top light, rim.
//! Static (no animation) — it only changes when the video frame changes.
use eframe::egui::{self, Rect};
use eframe::egui_glow;
use eframe::glow::{self, HasContext};

#[derive(Clone, Copy)]
pub struct Params {
    pub screen_px: [f32; 2],
    /// picture rect, physical px, top-left origin
    pub pic: [f32; 4],
    /// control bar rect, physical px (0 size = none)
    pub bar: [f32; 4],
    pub bar_r: f32,
    pub dark: bool,
    /// true = nothing around the picture (full screen "fill": black bars), the glass bar only bends the picture
    pub plain: bool,
}

#[derive(Default)]
pub struct Refract {
    prog: Option<(glow::Program, glow::VertexArray)>,
    failed: bool,
}

const VS: &str = r#"
void main() {
    vec2 P[3] = vec2[3](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    gl_Position = vec4(P[gl_VertexID], 0.0, 1.0);
}
"#;

const FS: &str = r#"
uniform sampler2D amb;
uniform vec2 scr;
uniform vec4 pic;
uniform vec4 bar;
uniform float barR;
uniform float mode;
uniform float dark;
uniform float plain;
out vec4 o;

vec3 tap(vec2 uv, float l) { return textureLod(amb, clamp(uv, 0.0, 1.0), l).rgb; }

// soft ring of taps = cheap wide blur on top of the mip level
vec3 blur(vec2 uv, float l, float rad) {
    vec3 s = tap(uv, l) * 2.0;
    for (int i = 0; i < 6; i++) {
        float a = float(i) * 1.0472 + 0.3;
        s += tap(uv + vec2(cos(a), sin(a)) * rad, l);
    }
    return s / 8.0;
}

// light leaving the picture and bending outward through the glass around it
vec3 back(vec2 p) {
    if (plain > 0.5) return vec3(0.0);
    vec2 c = (pic.xy + pic.zw) * 0.5;
    vec2 s = max(pic.zw - pic.xy, vec2(1.0));
    vec2 d = (p - c) / s;
    float asp = s.x / s.y;
    float r = length(d * vec2(asp, 1.0));
    float out_ = max(r - 0.5, 0.0);
    float l = 3.2 + 1.6 * clamp(out_, 0.0, 1.0);
    float rad = 0.03 + 0.05 * clamp(out_, 0.0, 1.0);
    float k = 0.86;
    float disp = 0.05 + 0.10 * clamp(out_, 0.0, 1.0);   // prism dispersion grows away from the picture
    vec3 col;
    col.r = blur(0.5 + d * k * (1.0 + disp), l, rad).r;
    col.g = blur(0.5 + d * k, l, rad).g;
    col.b = blur(0.5 + d * k * (1.0 - disp), l, rad).b;
    // halo: the picture's own edge colour spilling out, red reaching farther than blue
    vec2 q = clamp(p, pic.xy, pic.zw);
    float dist = length(p - q);
    vec3 edge = blur((q - pic.xy) / s, 2.4, 0.02);
    float f = scr.y * 0.055;
    vec3 g = vec3(exp(-dist / (f * 1.18)), exp(-dist / f), exp(-dist / (f * 0.84)));
    col = col * 0.62 + edge * g * 0.55;
    // faint spectrum around the picture, only where there is light to split
    float h = atan(d.y, d.x * asp) / 6.2832;
    vec3 spec = 0.5 + 0.5 * cos(6.2832 * (h + vec3(0.0, 0.33, 0.67)));
    float lum = dot(col, vec3(0.299, 0.587, 0.114));
    col += (spec - 0.5) * 0.10 * lum * clamp(out_ * 3.0, 0.0, 1.0);
    // vignette + theme tone
    vec2 n = (p / scr - 0.5) * vec2(1.0, 0.92);
    float v = smoothstep(0.30, 0.78, length(n));
    if (dark > 0.5) {
        col *= 0.92 - 0.42 * v;
    } else {
        col = col * (1.0 - 0.30 * v) * 0.88 + 0.07;
    }
    return col;
}

float sdRR(vec2 p, vec2 c, vec2 h, float r) {
    vec2 q = abs(p - c) - (h - r);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

vec3 scene(vec2 p) {
    if (p.x >= pic.x && p.x <= pic.z && p.y >= pic.y && p.y <= pic.w) {
        return blur((p - pic.xy) / max(pic.zw - pic.xy, vec2(1.0)), 2.0, 0.012); // frosted picture
    }
    return back(p);
}

void main() {
    vec2 p = vec2(gl_FragCoord.x, scr.y - gl_FragCoord.y);
    if (mode < 0.5) {
        o = vec4(back(p), 1.0);
        return;
    }
    vec2 c = (bar.xy + bar.zw) * 0.5;
    vec2 hs = (bar.zw - bar.xy) * 0.5;
    float r = min(barR, min(hs.x, hs.y));
    float sd = sdRR(p, c, hs, r);
    float depth = -sd;
    float a = clamp(depth + 0.5, 0.0, 1.0);
    if (a <= 0.0) discard;
    // Prism Rec glass: lens zoom toward the centre, inward bend near the rim, chromatic split there
    vec2 sp = c + (p - c) * 0.93;
    float band = max(hs.y * 2.0 * 0.42, 2.0);
    float disp = 0.0;
    vec2 nrm = vec2(0.0);
    if (depth < band) {
        float t = 1.0 - depth / band;
        vec2 gr = vec2(sdRR(p + vec2(0.5, 0.0), c, hs, r) - sdRR(p - vec2(0.5, 0.0), c, hs, r),
                       sdRR(p + vec2(0.0, 0.5), c, hs, r) - sdRR(p - vec2(0.0, 0.5), c, hs, r));
        nrm = gr / max(length(gr), 1e-3);
        disp = t * t * band * 0.9;
        sp -= nrm * disp;
    }
    float ca = disp * 0.18;
    vec3 col = vec3(scene(sp + nrm * ca).r, scene(sp).g, scene(sp - nrm * ca).b);
    // tint (diagonal), top light, rim — the values Prism Rec's bar uses, a touch lighter so the video shows
    vec2 sz = bar.zw - bar.xy;
    float tt = clamp(dot(p - bar.xy, sz) / max(dot(sz, sz), 1.0), 0.0, 1.0);
    vec4 tint;
    if (dark > 0.5) {
        vec4 a0 = vec4(58.0, 66.0, 128.0, 0.66 * 255.0) / 255.0;
        vec4 a1 = vec4(30.0, 36.0, 78.0, 0.58 * 255.0) / 255.0;
        vec4 a2 = vec4(48.0, 56.0, 110.0, 0.62 * 255.0) / 255.0;
        tint = tt < 0.5 ? mix(a0, a1, tt * 2.0) : mix(a1, a2, tt * 2.0 - 1.0);
    } else {
        float ta = tt < 0.48 ? mix(0.56, 0.36, tt / 0.48) : mix(0.36, 0.48, (tt - 0.48) / 0.52);
        tint = vec4(1.0, 1.0, 1.0, ta);
    }
    col = mix(col, tint.rgb, tint.a);
    float fy = (p.y - bar.y) / max(sz.y, 1.0);
    col += vec3(1.0) * (dark > 0.5 ? 0.10 : 0.30) * clamp(1.0 - fy / 0.55, 0.0, 1.0);
    float ra = dark > 0.5 ? 0.45 : 1.0;
    float rimA = tt < 0.3 ? mix(1.0, 0.25, tt / 0.3) : (tt < 0.55 ? mix(0.25, 0.08, (tt - 0.3) / 0.25) : mix(0.08, 0.85, (tt - 0.55) / 0.45));
    float rim = clamp(1.0 - abs(depth - 1.2) / 0.9, 0.0, 1.0);
    col = mix(col, vec3(1.0), rim * rimA * ra);
    o = vec4(clamp(col, 0.0, 1.0) * a, a);
}
"#;

impl Refract {
    /// Compile once. Returns false when the GPU/GL version can't run it (caller falls back).
    pub fn ensure(&mut self, gl: &glow::Context) -> bool {
        if self.prog.is_some() {
            return true;
        }
        if self.failed {
            return false;
        }
        let ver = egui_glow::ShaderVersion::get(gl);
        let head = match ver {
            egui_glow::ShaderVersion::Gl140 => "#version 140\n",
            egui_glow::ShaderVersion::Es300 => "#version 300 es\nprecision highp float;\n",
            _ => {
                self.failed = true;
                return false;
            }
        };
        unsafe {
            let Ok(prog) = gl.create_program() else {
                self.failed = true;
                return false;
            };
            let mut shaders = vec![];
            for (kind, src) in [(glow::VERTEX_SHADER, VS), (glow::FRAGMENT_SHADER, FS)] {
                let Ok(s) = gl.create_shader(kind) else {
                    self.failed = true;
                    return false;
                };
                gl.shader_source(s, &format!("{head}{src}"));
                gl.compile_shader(s);
                if !gl.get_shader_compile_status(s) {
                    eprintln!("refract shader: {}", gl.get_shader_info_log(s));
                    self.failed = true;
                    return false;
                }
                gl.attach_shader(prog, s);
                shaders.push(s);
            }
            gl.link_program(prog);
            for s in shaders {
                gl.detach_shader(prog, s);
                gl.delete_shader(s);
            }
            if !gl.get_program_link_status(prog) {
                eprintln!("refract link: {}", gl.get_program_info_log(prog));
                self.failed = true;
                return false;
            }
            let Ok(vao) = gl.create_vertex_array() else {
                self.failed = true;
                return false;
            };
            self.prog = Some((prog, vao));
        }
        true
    }

    /// A paint callback covering `rect`: mode 0 = backdrop, 1 = glass bar.
    pub fn shape(&self, rect: Rect, amb: glow::Texture, mode: f32, p: Params) -> Option<egui::Shape> {
        let (prog, vao) = self.prog?;
        let cb = egui_glow::CallbackFn::new(move |_info, painter| {
            let gl = painter.gl();
            unsafe {
                gl.use_program(Some(prog));
                gl.bind_vertex_array(Some(vao));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(amb));
                let u = |n: &str| gl.get_uniform_location(prog, n);
                gl.uniform_1_i32(u("amb").as_ref(), 0);
                gl.uniform_2_f32(u("scr").as_ref(), p.screen_px[0], p.screen_px[1]);
                gl.uniform_4_f32(u("pic").as_ref(), p.pic[0], p.pic[1], p.pic[2], p.pic[3]);
                gl.uniform_4_f32(u("bar").as_ref(), p.bar[0], p.bar[1], p.bar[2], p.bar[3]);
                gl.uniform_1_f32(u("barR").as_ref(), p.bar_r);
                gl.uniform_1_f32(u("mode").as_ref(), mode);
                gl.uniform_1_f32(u("dark").as_ref(), if p.dark { 1.0 } else { 0.0 });
                gl.uniform_1_f32(u("plain").as_ref(), if p.plain { 1.0 } else { 0.0 });
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                gl.bind_vertex_array(None);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.use_program(None);
            }
        });
        Some(egui::Shape::Callback(egui::PaintCallback { rect, callback: std::sync::Arc::new(cb) }))
    }
}
