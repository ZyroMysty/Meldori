//! GPU-Compositing mit wgpu: Ebenen (Bilder) mit Transform und Deckkraft übereinanderlegen.
//!
//! Jede Ebene ist ein Rechteck mit vier Eckpunkten in Leinwandpixeln. Vorher läuft ihre
//! Effektkette (Plugin-Shader, je ein oder mehrere Durchgänge) in der Auflösung der Quelle.
//! Übergänge setzen zwei Ebenen zuerst einzeln auf leinwandgroße Zwischenbilder und mischen
//! diese dann mit dem Übergangs-Shader. Das Ergebnis wird zurückgelesen (Vorschau, später Export).

pub mod text;

use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use wgpu::util::DeviceExt;

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("Keine passende Grafikkarte gefunden (DirectX 12 oder Vulkan nötig)")]
    NoAdapter,
    #[error("Grafikkarte: {0}")]
    Device(String),
    #[error("Grafikkarte wurde zurückgesetzt")]
    DeviceLost,
}

/// Ein Plugin-Shader mit seinen gepackten Parametern für dieses Bild.
pub struct EffectProgram<'a> {
    /// Eindeutiger Schlüssel (z. B. „meldori.vignette@1.0.0“) für den Pipeline-Cache.
    pub key: &'a str,
    /// Vollständiger, bereits geprüfter WGSL-Code (siehe `editor_plugin_api::shader_source`).
    pub shader: &'a str,
    pub passes: u32,
    pub params: Vec<u8>,
}

/// Etwas, das auf die Leinwand gelegt wird.
pub enum Item<'a> {
    Layer(Layer<'a>),
    /// `a` endet, `b` beginnt. Fehlt eine Seite, ist sie durchsichtig.
    Transition { a: Option<Layer<'a>>, b: Option<Layer<'a>>, program: EffectProgram<'a>, progress: f32 },
}

/// Eine Ebene: RGBA8-Bild und seine vier Ecken (oben links, oben rechts, unten rechts, unten links)
/// in Leinwandpixeln.
pub struct Layer<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub corners: [[f32; 2]; 4],
    pub opacity: f32,
    /// Zuschnitt links, oben, rechts, unten als Anteil (0 = nichts). Der Rest bleibt an seinem Platz.
    pub crop: [f32; 4],
    /// Effektkette (oben zuerst).
    pub effects: Vec<EffectProgram<'a>>,
    /// Füllmethode (0 = normal, Reihenfolge wie `BlendMode::ALL` im Projekt).
    pub blend: u32,
    /// Einstellungsebene: Die Effekte wirken auf alles darunter (`rgba` wird nicht benutzt).
    pub adjust: bool,
}

const BLEND_MANIFEST: &str = r#"{"id":"meldori.blend","name":{"en":"Blend"},"version":"1.0.0","apiVersion":1,"kind":"transition","author":{"name":"Meldori"},"license":"MIT","entry":{"shader":"blend.wgsl"},"params":[{"id":"mode","type":"float","min":0,"max":16,"default":0,"label":{"en":"Mode"}}]}"#;

/// `src` = Ebene (gerade Alpha), `src_b` = was schon darunter liegt.
const BLEND_CODE: &str = "
fn soft(b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    return select(b - (1.0 - 2.0 * s) * b * (1.0 - b), b + (2.0 * s - 1.0) * (sqrt(b) - b), s > vec3<f32>(0.5));
}
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let s = sample_src(uv);
    let b = sample_b(uv);
    let m = u32(params.mode + 0.5);
    var r = s.rgb;
    switch m {
        case 1u: { r = b.rgb * s.rgb; }
        case 2u: { r = 1.0 - (1.0 - b.rgb) * (1.0 - s.rgb); }
        case 3u: { r = select(2.0 * b.rgb * s.rgb, 1.0 - 2.0 * (1.0 - b.rgb) * (1.0 - s.rgb), b.rgb > vec3<f32>(0.5)); }
        case 4u: { r = soft(b.rgb, s.rgb); }
        case 5u: { r = min(b.rgb + s.rgb, vec3<f32>(1.0)); }
        case 6u: { r = min(b.rgb, s.rgb); }
        case 7u: { r = max(b.rgb, s.rgb); }
        case 8u: { r = abs(b.rgb - s.rgb); }
        default: {}
    }
    return vec4<f32>(mix(b.rgb, r, s.a), b.a);
}
";

/// Kein Zuschnitt.
pub const NO_CROP: [f32; 4] = [0.0; 4];

/// Punkt im (verzerrten) Viereck `c` bei den relativen Koordinaten `u`, `v` (0–1).
pub fn quad_point(c: &[[f32; 2]; 4], u: f32, v: f32) -> [f32; 2] {
    let top = [c[0][0] + (c[1][0] - c[0][0]) * u, c[0][1] + (c[1][1] - c[0][1]) * u];
    let bottom = [c[3][0] + (c[2][0] - c[3][0]) * u, c[3][1] + (c[2][1] - c[3][1]) * u];
    [top[0] + (bottom[0] - top[0]) * v, top[1] + (bottom[1] - top[1]) * v]
}

/// Ecken und Texturkoordinaten nach dem Zuschnitt.
pub fn cropped(corners: &[[f32; 2]; 4], crop: [f32; 4]) -> ([[f32; 2]; 4], [[f32; 2]; 4]) {
    let [mut l, mut t, mut r, mut b] = crop.map(|v| v.clamp(0.0, 0.95));
    // Mindestens 2 % des Bildes bleiben sichtbar
    if l + r > 0.98 {
        let k = 0.98 / (l + r);
        (l, r) = (l * k, r * k);
    }
    if t + b > 0.98 {
        let k = 0.98 / (t + b);
        (t, b) = (t * k, b * k);
    }
    let uv = [[l, t], [1.0 - r, t], [1.0 - r, 1.0 - b], [l, 1.0 - b]];
    (uv.map(|[u, v]| quad_point(corners, u, v)), uv)
}

/// Ecken eines Bildes `src_w`×`src_h`, das zuerst ins Projektformat eingepasst („contain“),
/// dann um `scale` vergrößert, um `rotation_deg` (im Uhrzeigersinn) gedreht und um `x`/`y`
/// Leinwandpixel aus der Mitte verschoben wird.
pub fn place(canvas_w: f32, canvas_h: f32, src_w: f32, src_h: f32, x: f32, y: f32, scale: f32, rotation_deg: f32) -> [[f32; 2]; 4] {
    let fit = (canvas_w / src_w).min(canvas_h / src_h);
    let (hw, hh) = (src_w * fit * scale / 2.0, src_h * fit * scale / 2.0);
    let (sin, cos) = rotation_deg.to_radians().sin_cos();
    let (cx, cy) = (canvas_w / 2.0 + x, canvas_h / 2.0 + y);
    [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]].map(|[px, py]| [cx + px * cos - py * sin, cy + px * sin + py * cos])
}

/// Wie [`place`], aber ohne Einpassen: das Bild behält seine Pixelgröße (Text, Formen).
pub fn place_exact(canvas_w: f32, canvas_h: f32, w: f32, h: f32, x: f32, y: f32, scale: f32, rotation_deg: f32) -> [[f32; 2]; 4] {
    // place() passt ein; mit einer Leinwand, in die das Bild genau passt, bleibt die Größe erhalten
    let mut c = place(w, h, w, h, 0.0, 0.0, scale, rotation_deg);
    let (dx, dy) = (canvas_w / 2.0 + x - w / 2.0, canvas_h / 2.0 + y - h / 2.0);
    for p in &mut c {
        p[0] += dx;
        p[1] += dy;
    }
    c
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LayerUniform {
    /// Ecken in Clip-Koordinaten (xy) und Texturkoordinaten (zw)
    corners: [[f32; 4]; 4],
    opacity: f32,
    _pad: [f32; 3],
}

const SHADER: &str = r#"
struct Layer { corners: array<vec4<f32>, 4>, opacity: f32 };
@group(0) @binding(0) var<uniform> layer: Layer;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct Out { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    // zwei Dreiecke: 0-1-2, 0-2-3
    var idx = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    let c = idx[i];
    var o: Out;
    o.pos = vec4(layer.corners[c].xy, 0.0, 1.0);
    o.uv = layer.corners[c].zw;
    return o;
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv);
    return vec4(c.rgb, c.a * layer.opacity);
}
"#;

pub struct Compositor {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Quelltexturen nach Größe wiederverwenden (eine pro Ebene und Größe).
    textures: HashMap<(usize, u32, u32), wgpu::Texture>,
    target: Option<(u32, u32, wgpu::Texture, wgpu::Buffer)>,
    adapter_name: String,
    effect_layout: wgpu::BindGroupLayout,
    effect_pipeline_layout: wgpu::PipelineLayout,
    /// Pipelines pro Plugin; `Err` = Shader von der Grafikkarte abgelehnt (wird übersprungen).
    effect_pipelines: HashMap<String, Result<wgpu::RenderPipeline, String>>,
    /// Zwischenbilder pro Größe; `scratch_used` zählt, wie viele in diesem Bild vergeben sind.
    scratch: HashMap<(u32, u32), Vec<wgpu::Texture>>,
    scratch_used: HashMap<(u32, u32), usize>,
    lost: Arc<AtomicBool>,
    /// Plugins, deren Shader die Grafikkarte abgelehnt hat (für Meldungen).
    pub rejected: Vec<(String, String)>,
    /// Durchsichtiger statt schwarzer Hintergrund (Export mit Alphakanal). Das Ergebnis hat dann
    /// gerade (nicht vormultiplizierte) Farben.
    pub transparent: bool,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// GPU-Verbindung der Oberfläche; ist sie gesetzt, nutzen alle Compositoren sie mit.
/// Jede eigene Verbindung kostet rund 100 MB Arbeitsspeicher (Treiber).
static SHARED_DEVICE: std::sync::OnceLock<(wgpu::Device, wgpu::Queue, String)> = std::sync::OnceLock::new();

/// Einmal beim Start aufrufen, bevor die erste Vorschau rendert.
pub fn share_device(device: wgpu::Device, queue: wgpu::Queue, adapter_name: String) {
    let _ = SHARED_DEVICE.set((device, queue, adapter_name));
}

impl Compositor {
    pub fn new() -> Result<Self, RenderError> {
        let (device, queue, adapter_name) = match SHARED_DEVICE.get() {
            Some(s) => s.clone(),
            None => Self::own_device()?,
        };
        Self::with_device(device, queue, adapter_name)
    }

    fn own_device() -> Result<(wgpu::Device, wgpu::Queue, String), RenderError> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12 | wgpu::Backends::VULKAN | wgpu::Backends::METAL;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .or_else(|_| {
            // Ohne passende GPU (z. B. CI): Software-Renderer (WARP unter Windows)
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                force_fallback_adapter: true,
                ..Default::default()
            }))
        })
        .map_err(|_| RenderError::NoAdapter)?;
        let adapter_name = adapter.get_info().name;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("meldori"),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .map_err(|e| RenderError::Device(e.to_string()))?;
        Ok((device, queue, adapter_name))
    }

    fn with_device(device: wgpu::Device, queue: wgpu::Queue, adapter_name: String) -> Result<Self, RenderError> {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("compositor"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layer"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("compositor"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("compositor"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let uniform_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let effect_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effect"),
            entries: &[
                tex_entry(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                uniform_entry(2),
                uniform_entry(3),
                tex_entry(4),
            ],
        });
        let effect_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("effect"),
            bind_group_layouts: &[Some(&effect_layout)],
            ..Default::default()
        });
        let lost = Arc::new(AtomicBool::new(false));
        let flag = lost.clone();
        device.set_device_lost_callback(move |_, msg| {
            eprintln!("Grafikkarte verloren: {msg}");
            flag.store(true, Ordering::Relaxed);
        });
        Ok(Self {
            device,
            queue,
            pipeline,
            layout,
            sampler,
            textures: HashMap::new(),
            target: None,
            adapter_name,
            effect_layout,
            effect_pipeline_layout,
            effect_pipelines: HashMap::new(),
            scratch: HashMap::new(),
            scratch_used: HashMap::new(),
            lost,
            rejected: vec![],
            transparent: false,
        })
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    fn source_texture(&mut self, slot: usize, w: u32, h: u32) -> &wgpu::Texture {
        let device = &self.device;
        self.textures.entry((slot, w, h)).or_insert_with(|| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("layer"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        })
    }

    fn ensure_target(&mut self, w: u32, h: u32) {
        if matches!(&self.target, Some((tw, th, ..)) if *tw == w && *th == h) {
            return;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("canvas"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (padded_row(w) * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        self.target = Some((w, h, texture, buffer));
    }

    /// Ist die Grafikkarte verloren gegangen (Treiber-Reset)? Dann neuen Compositor anlegen.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    fn effect_pipeline(&mut self, key: &str, shader: &str) -> Option<wgpu::RenderPipeline> {
        if !self.effect_pipelines.contains_key(key) {
            let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(key),
                source: wgpu::ShaderSource::Wgsl(shader.into()),
            });
            let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(key),
                layout: Some(&self.effect_pipeline_layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("meldori_vs"), buffers: &[], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("meldori_fs"),
                    targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });
            let result = match pollster::block_on(scope.pop()) {
                None => Ok(pipeline),
                Some(e) => {
                    self.rejected.push((key.to_string(), e.to_string()));
                    Err(e.to_string())
                }
            };
            self.effect_pipelines.insert(key.to_string(), result);
        }
        self.effect_pipelines[key].as_ref().ok().cloned()
    }

    /// Zwischenbild der Größe w×h, in diesem Bild noch nicht vergeben.
    /// Pipeline und Parameterpuffer für Füllmethoden.
    fn blend_pipeline(&mut self) -> Option<(wgpu::RenderPipeline, Vec<u8>)> {
        let m = editor_plugin_api::Manifest::parse(BLEND_MANIFEST).ok()?;
        let src = editor_plugin_api::shader_source(&m, BLEND_CODE);
        let params = m.pack_params(&Default::default());
        Some((self.effect_pipeline("meldori.blend@1", &src)?, params))
    }

    fn scratch(&mut self, w: u32, h: u32) -> wgpu::Texture {
        let used = self.scratch_used.entry((w, h)).or_insert(0);
        let pool = self.scratch.entry((w, h)).or_default();
        if *used >= pool.len() {
            pool.push(self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("scratch"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }));
        }
        *used += 1;
        pool[*used - 1].clone()
    }

    /// Ein Shader-Durchgang: `src` (und `src_b`) → neues Zwischenbild der Größe w×h.
    #[allow(clippy::too_many_arguments)]
    fn run_program(&mut self, encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::RenderPipeline, src: &wgpu::Texture, src_b: &wgpu::Texture, params: &[u8], w: u32, h: u32, time: f32, progress: f32, pass: u32) -> wgpu::Texture {
        let out = self.scratch(w, h);
        let params_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("params"), contents: params, usage: wgpu::BufferUsages::UNIFORM });
        let frame = editor_plugin_api::pack_frame(w, h, time, progress, pass);
        let frame_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("frame"), contents: &frame, usage: wgpu::BufferUsages::UNIFORM });
        let (va, vb) = (src.create_view(&Default::default()), src_b.create_view(&Default::default()));
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effect"),
            layout: &self.effect_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&va) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: params_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&vb) },
            ],
        });
        let view = out.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("effect"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        out
    }

    /// Quelle hochladen und Effektkette anwenden; liefert die fertige Textur der Ebene.
    fn prepare_layer(&mut self, encoder: &mut wgpu::CommandEncoder, slot: usize, l: &Layer, time: f32) -> wgpu::Texture {
        let tex = self.source_texture(slot, l.width, l.height).clone();
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            l.rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(l.width * 4), rows_per_image: Some(l.height) },
            wgpu::Extent3d { width: l.width, height: l.height, depth_or_array_layers: 1 },
        );
        self.run_effects(encoder, tex, l, l.width, l.height, time)
    }

    fn run_effects(&mut self, encoder: &mut wgpu::CommandEncoder, start: wgpu::Texture, l: &Layer, w: u32, h: u32, time: f32) -> wgpu::Texture {
        let mut current = start;
        for fx in &l.effects {
            let Some(pipeline) = self.effect_pipeline(fx.key, fx.shader) else { continue };
            for pass in 0..fx.passes.max(1) {
                current = self.run_program(encoder, &pipeline, &current.clone(), &current.clone(), &fx.params, w, h, time, 0.0, pass);
            }
        }
        current
    }

    /// Zeichnet eine fertige Ebenen-Textur mit Transform auf `target` (Inhalt bleibt erhalten,
    /// außer `clear`).
    #[allow(clippy::too_many_arguments)]
    fn draw_layer(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture, tw: u32, th: u32, tex: &wgpu::Texture, corners: [[f32; 2]; 4], crop: [f32; 4], opacity: f32, clear: bool) {
        let (pos, uv) = cropped(&corners, crop);
        let to_clip = |i: usize| [pos[i][0] / tw as f32 * 2.0 - 1.0, 1.0 - pos[i][1] / th as f32 * 2.0, uv[i][0], uv[i][1]];
        let uniform = LayerUniform { corners: [0, 1, 2, 3].map(to_clip), opacity: opacity.clamp(0.0, 1.0), _pad: [0.0; 3] };
        let buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("layer"), contents: bytemuck::bytes_of(&uniform), usage: wgpu::BufferUsages::UNIFORM });
        let view = tex.create_view(&Default::default());
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("layer"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let target_view = target.create_view(&Default::default());
        let load = if clear { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("layer"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..6, 0..1);
    }

    /// Legt die Elemente (unterstes zuerst) auf eine schwarze Leinwand und liefert RGBA8 ohne Padding.
    /// `time` (Sekunden) steht Effekten als `frame.time` zur Verfügung.
    pub fn compose(&mut self, width: u32, height: u32, items: &[Item], time: f32) -> Result<Vec<u8>, RenderError> {
        if self.is_lost() {
            return Err(RenderError::DeviceLost);
        }
        self.ensure_target(width, height);
        self.scratch_used.clear();
        let target = self.target.as_ref().unwrap().2.clone();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let view = target.create_view(&Default::default());
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(if self.transparent { wgpu::Color::TRANSPARENT } else { wgpu::Color::BLACK }), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
        }
        let full = [[0.0, 0.0], [width as f32, 0.0], [width as f32, height as f32], [0.0, height as f32]];
        let mut slot = 0;
        for item in items {
            match item {
                Item::Layer(l) if l.adjust => {
                    // Bisheriges Bild kopieren, Effekte darauf anwenden, Ergebnis darüberlegen
                    let below = self.scratch(width, height);
                    let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
                    encoder.copy_texture_to_texture(target.as_image_copy(), below.as_image_copy(), size);
                    let out = self.run_effects(&mut encoder, below, l, width, height, time);
                    self.draw_layer(&mut encoder, &target, width, height, &out, full, l.crop, l.opacity, false);
                }
                Item::Layer(l) => {
                    let tex = self.prepare_layer(&mut encoder, slot, l, time);
                    slot += 1;
                    match (l.blend != 0).then(|| self.blend_pipeline()).flatten() {
                        None => self.draw_layer(&mut encoder, &target, width, height, &tex, l.corners, l.crop, l.opacity, false),
                        Some((pipe, params)) => {
                            // Ebene auf eine leere Leinwand, das Bisherige kopieren, beides verrechnen
                            let layer = self.scratch(width, height);
                            self.draw_layer(&mut encoder, &layer, width, height, &tex, l.corners, l.crop, l.opacity, true);
                            let below = self.scratch(width, height);
                            let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
                            encoder.copy_texture_to_texture(target.as_image_copy(), below.as_image_copy(), size);
                            let mut p = params;
                            p[0..4].copy_from_slice(&(l.blend as f32).to_le_bytes());
                            let mixed = self.run_program(&mut encoder, &pipe, &layer, &below, &p, width, height, time, 0.0, 0);
                            self.draw_layer(&mut encoder, &target, width, height, &mixed, full, NO_CROP, 1.0, false);
                        }
                    }
                }
                Item::Transition { a, b, program, progress } => {
                    // Beide Seiten auf leinwandgroße, durchsichtige Zwischenbilder setzen
                    let mut sides = Vec::with_capacity(2);
                    for side in [a, b] {
                        let canvas = self.scratch(width, height);
                        let mut cleared = false;
                        if let Some(l) = side {
                            let tex = self.prepare_layer(&mut encoder, slot, l, time);
                            slot += 1;
                            self.draw_layer(&mut encoder, &canvas, width, height, &tex, l.corners, l.crop, l.opacity, true);
                            cleared = true;
                        }
                        if !cleared {
                            let view = canvas.create_view(&Default::default());
                            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                label: Some("leer"),
                                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                    view: &view,
                                    depth_slice: None,
                                    resolve_target: None,
                                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                                })],
                                ..Default::default()
                            });
                        }
                        sides.push(canvas);
                    }
                    let mixed = match self.effect_pipeline(program.key, program.shader) {
                        Some(p) => self.run_program(&mut encoder, &p, &sides[0], &sides[1], &program.params, width, height, time, *progress, 0),
                        // Übergang unbrauchbar → harter Schnitt
                        None => sides[if *progress < 0.5 { 0 } else { 1 }].clone(),
                    };
                    self.draw_layer(&mut encoder, &target, width, height, &mixed, full, NO_CROP, 1.0, false);
                }
            }
        }

        let (_, _, target, readback) = self.target.as_ref().unwrap();
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: target, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: readback,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded_row(width)), rows_per_image: Some(height) },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);

        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        if self.is_lost() {
            return Err(RenderError::DeviceLost);
        }
        let mut out = Vec::with_capacity((width * height * 4) as usize);
        {
            let data = slice.get_mapped_range().expect("Puffer ist gemappt");
            let row = (width * 4) as usize;
            for y in 0..height as usize {
                let start = y * padded_row(width) as usize;
                out.extend_from_slice(&data[start..start + row]);
            }
        }
        readback.unmap();
        if self.transparent {
            // Die Ebenen wurden auf Durchsichtiges gemischt: Farben sind mit Alpha multipliziert
            for px in out.chunks_exact_mut(4) {
                let a = px[3] as u32;
                if a > 0 && a < 255 {
                    for c in &mut px[..3] {
                        *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
        }
        Ok(out)
    }
}

/// Zeilenlänge in Bytes, auf 256 aufgerundet (Vorgabe für Kopien Textur → Puffer).
fn padded_row(width: u32) -> u32 {
    let row = width * 4;
    row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        rgba.iter().copied().cycle().take((w * h * 4) as usize).collect()
    }

    fn px(img: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2], img[i + 3]]
    }

    #[test]
    fn place_contains_scales_rotates_and_moves() {
        // 16:9-Bild in 16:9-Leinwand füllt genau aus
        assert_eq!(place(160.0, 90.0, 1920.0, 1080.0, 0.0, 0.0, 1.0, 0.0), [[0.0, 0.0], [160.0, 0.0], [160.0, 90.0], [0.0, 90.0]]);
        // halbe Größe, nach rechts verschoben
        let c = place(160.0, 90.0, 16.0, 9.0, 40.0, 0.0, 0.5, 0.0);
        assert_eq!(c[0], [80.0, 22.5]);
        // 90° gedreht: obere linke Ecke wandert nach oben rechts
        let r = place(100.0, 100.0, 10.0, 10.0, 0.0, 0.0, 1.0, 90.0);
        assert!((r[0][0] - 100.0).abs() < 1e-3 && r[0][1].abs() < 1e-3, "{r:?}");
    }

    #[test]
    fn place_exact_keeps_pixel_size() {
        assert_eq!(place_exact(100.0, 50.0, 20.0, 10.0, 0.0, 0.0, 1.0, 0.0), [[40.0, 20.0], [60.0, 20.0], [60.0, 30.0], [40.0, 30.0]]);
        assert_eq!(place_exact(100.0, 50.0, 20.0, 10.0, 10.0, -5.0, 2.0, 0.0)[0], [40.0, 10.0]);
    }

    #[test]
    fn composes_picture_in_picture_with_opacity() {
        let mut c = Compositor::new().expect("GPU oder Software-Renderer");
        let (w, h) = (64u32, 36u32);
        let red = solid(16, 9, [255, 0, 0, 255]);
        let blue = solid(16, 9, [0, 0, 255, 255]);
        let layers = [
            Item::Layer(Layer { rgba: &red, width: 16, height: 9, corners: place(64.0, 36.0, 16.0, 9.0, 0.0, 0.0, 1.0, 0.0), opacity: 1.0, crop: NO_CROP, effects: vec![], blend: 0, adjust: false }),
            // Bild-in-Bild: Viertelgröße, unten rechts, halb durchsichtig
            Item::Layer(Layer { rgba: &blue, width: 16, height: 9, corners: place(64.0, 36.0, 16.0, 9.0, 20.0, 10.0, 0.25, 0.0), opacity: 0.5, crop: NO_CROP, effects: vec![], blend: 0, adjust: false }),
        ];
        let img = c.compose(w, h, &layers, 0.0).unwrap();
        assert_eq!(img.len(), (w * h * 4) as usize);
        assert_eq!(px(&img, w, 4, 4), [255, 0, 0, 255], "Hintergrund rot");
        let mix = px(&img, w, 52, 28);
        assert!((120..=136).contains(&mix[0]) && (120..=136).contains(&mix[2]), "halb rot, halb blau: {mix:?}");
    }

    #[test]
    fn empty_canvas_is_black_and_sizes_can_change() {
        let mut c = Compositor::new().unwrap();
        assert!(c.compose(10, 10, &[], 0.0).unwrap().chunks(4).all(|p| p == [0, 0, 0, 255]));
        assert_eq!(c.compose(70, 3, &[], 0.0).unwrap().len(), 70 * 3 * 4);
    }

    // ------------------------------------------------------------ Plugins

    use editor_plugin_api::{Manifest, shader_source};
    use std::collections::BTreeMap;

    fn builtin(slug: &str) -> (Manifest, String) {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins-builtin").join(slug);
        let m = Manifest::parse(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
        let code = m.entry.shader.as_deref().map(|s| std::fs::read_to_string(dir.join(s)).unwrap()).unwrap_or_default();
        let src = shader_source(&m, &code);
        (m, src)
    }

    fn gradient(w: u32, h: u32) -> Vec<u8> {
        (0..w * h).flat_map(|i| [((i % w) * 255 / w) as u8, ((i / w) * 255 / h) as u8, 128, 255]).collect()
    }

    fn full(w: f32, h: f32) -> [[f32; 2]; 4] {
        [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]
    }

    #[test]
    fn every_builtin_effect_renders_and_changes_the_image() {
        let mut c = Compositor::new().unwrap();
        let (w, h) = (64u32, 36u32);
        let src = gradient(w, h);
        let plain = c.compose(w, h, &[Item::Layer(Layer { rgba: &src, width: w, height: h, corners: full(64.0, 36.0), opacity: 1.0, crop: NO_CROP, effects: vec![], blend: 0, adjust: false })], 0.0).unwrap();
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins-builtin");
        let mut checked = 0;
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let slug = entry.file_name().to_string_lossy().into_owned();
            let (m, shader) = builtin(&slug);
            if m.kind != editor_plugin_api::PluginKind::VideoEffect {
                continue;
            }
            // Werte so wählen, dass jeder Effekt sichtbar etwas tut
            let mut v: BTreeMap<String, Vec<f64>> = BTreeMap::new();
            for (k, val) in [("brightness", 0.3), ("saturation", 0.0), ("temperature", 1.0), ("radius", 20.0), ("amount", 1.0), ("size", 8.0), ("tolerance", 0.9), ("gain_amount", 0.5), ("master_mids", 0.4)] {
                v.insert(k.into(), vec![val]);
            }
            v.insert("key".into(), vec![0.5, 0.5, 0.5, 1.0]);
            let key = format!("{}@{}", m.id, m.version);
            let fx = EffectProgram { key: &key, shader: &shader, passes: m.passes, params: m.pack_params(&v) };
            let out = c.compose(w, h, &[Item::Layer(Layer { rgba: &src, width: w, height: h, corners: full(64.0, 36.0), opacity: 1.0, crop: NO_CROP, effects: vec![fx], blend: 0, adjust: false })], 1.0).unwrap();
            assert_ne!(out, plain, "{slug} verändert das Bild nicht");
            checked += 1;
        }
        assert_eq!(checked, 15);
        assert!(c.rejected.is_empty(), "{:?}", c.rejected);
    }

    #[test]
    fn blend_modes_mix_with_layers_below() {
        let mut c = Compositor::new().unwrap();
        let (w, h) = (32u32, 18u32);
        editor_plugin_api::Manifest::parse(super::BLEND_MANIFEST).unwrap();
        let base = solid(w, h, [200, 100, 50, 255]);
        let top = solid(w, h, [128, 128, 128, 255]);
        let run = |c: &mut Compositor, blend| {
            let l = |rgba, blend| Item::Layer(Layer { rgba, width: w, height: h, corners: full(32.0, 18.0), opacity: 1.0, crop: NO_CROP, effects: vec![], blend, adjust: false });
            px(&c.compose(w, h, &[l(&base, 0), l(&top, blend)], 0.0).unwrap(), w, 5, 5)
        };
        assert_eq!(run(&mut c, 0)[0], 128);
        let m = run(&mut c, 1); // Multiplizieren
        assert!((m[0] as i32 - 100).abs() <= 2 && (m[1] as i32 - 50).abs() <= 2, "{m:?} {:?}", c.rejected);
        let s = run(&mut c, 2); // Negativ multiplizieren
        assert!(s[0] > 200 && s[2] > 128, "{s:?}");
        let d = run(&mut c, 8); // Differenz
        assert!((d[0] as i32 - 72).abs() <= 2 && (d[2] as i32 - 78).abs() <= 2, "{d:?}");
        assert!(c.rejected.is_empty(), "{:?}", c.rejected);
    }

    #[test]
    fn adjustment_layer_changes_everything_below() {
        let mut c = Compositor::new().unwrap();
        let (w, h) = (32u32, 18u32);
        let base = solid(w, h, [200, 100, 50, 255]);
        let (m, shader) = builtin("black-white");
        let fx = EffectProgram { key: "bw@1", shader: &shader, passes: m.passes, params: m.pack_params(&Default::default()) };
        let blank = vec![0u8; (w * h * 4) as usize];
        let items = [
            Item::Layer(Layer { rgba: &base, width: w, height: h, corners: full(32.0, 18.0), opacity: 1.0, crop: NO_CROP, effects: vec![], blend: 0, adjust: false }),
            Item::Layer(Layer { rgba: &blank, width: w, height: h, corners: full(32.0, 18.0), opacity: 1.0, crop: NO_CROP, effects: vec![fx], blend: 0, adjust: true }),
        ];
        let out = px(&c.compose(w, h, &items, 0.0).unwrap(), w, 5, 5);
        assert!(out[0] == out[1] && out[1] == out[2] && out[0] > 50, "{out:?}");
    }

    #[test]
    fn generators_draw_on_transparent_source() {
        let mut c = Compositor::new().unwrap();
        let (w, h) = (64u32, 36u32);
        let empty = vec![0u8; (w * h * 4) as usize];
        for slug in ["solid", "gradient", "shape"] {
            let (m, shader) = builtin(slug);
            let key = format!("{}@{}", m.id, m.version);
            let fx = EffectProgram { key: &key, shader: &shader, passes: 1, params: m.pack_params(&BTreeMap::new()) };
            let out = c.compose(w, h, &[Item::Layer(Layer { rgba: &empty, width: w, height: h, corners: full(64.0, 36.0), opacity: 1.0, crop: NO_CROP, effects: vec![fx], blend: 0, adjust: false })], 0.0).unwrap();
            assert!(px(&out, w, 32, 18) != [0, 0, 0, 255], "{slug} zeichnet in der Mitte");
            if slug == "shape" {
                assert_eq!(px(&out, w, 1, 1), [0, 0, 0, 255], "Form lässt den Rand frei");
            }
        }
    }

    #[test]
    fn transition_progress_goes_from_a_to_b() {
        let mut c = Compositor::new().unwrap();
        let (w, h) = (32u32, 18u32);
        let red = solid(w, h, [255, 0, 0, 255]);
        let blue = solid(w, h, [0, 0, 255, 255]);
        let (m, shader) = builtin("crossfade");
        let layer = |rgba| Layer { rgba, width: w, height: h, corners: full(32.0, 18.0), opacity: 1.0, crop: NO_CROP, effects: vec![], blend: 0, adjust: false };
        let at = |c: &mut Compositor, p: f32| {
            let item = Item::Transition { a: Some(layer(&red)), b: Some(layer(&blue)), program: EffectProgram { key: "x@1", shader: &shader, passes: 1, params: m.pack_params(&BTreeMap::new()) }, progress: p };
            px(&c.compose(w, h, &[item], 0.0).unwrap(), w, 16, 9)
        };
        assert_eq!(at(&mut c, 0.0), [255, 0, 0, 255]);
        assert_eq!(at(&mut c, 1.0), [0, 0, 255, 255]);
        let mid = at(&mut c, 0.5);
        assert!((120..=135).contains(&mid[0]) && (120..=135).contains(&mid[2]), "{mid:?}");
    }

    #[test]
    fn crop_cuts_away_sides_in_place() {
        let mut c = Compositor::new().unwrap();
        // Links rot, rechts blau; rechte Hälfte wegschneiden → rechts bleibt schwarz, links unverändert rot
        let (w, h) = (16u32, 8u32);
        let src: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }).collect();
        let layer = Layer { rgba: &src, width: w, height: h, corners: [[0.0, 0.0], [16.0, 0.0], [16.0, 8.0], [0.0, 8.0]], opacity: 1.0, crop: [0.0, 0.0, 0.5, 0.0], effects: vec![], blend: 0, adjust: false };
        let out = c.compose(w, h, &[Item::Layer(layer)], 0.0).unwrap();
        let px = |x: u32, y: u32| &out[((y * w + x) * 4) as usize..((y * w + x) * 4 + 4) as usize];
        assert_eq!(&px(3, 4)[..3], &[255, 0, 0]);
        assert_eq!(&px(12, 4)[..3], &[0, 0, 0], "zugeschnittener Teil ist leer");
        let (pos, uv) = cropped(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]], [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(pos[0], [1.0, 2.0]);
        assert_eq!(pos[2], [7.0, 6.0]);
        assert_eq!(uv[2], [0.7, 0.6]);
    }

    #[test]
    fn shader_rejected_by_gpu_is_skipped() {
        let mut c = Compositor::new().unwrap();
        let src = solid(8, 8, [10, 20, 30, 255]);
        // Absichtlich kaputt (kommt so nie durch die naga-Prüfung, hier direkt an die GPU)
        let fx = EffectProgram { key: "kaputt@1", shader: "das ist kein wgsl", passes: 1, params: vec![0; 16] };
        let out = c.compose(8, 8, &[Item::Layer(Layer { rgba: &src, width: 8, height: 8, corners: full(8.0, 8.0), opacity: 1.0, crop: NO_CROP, effects: vec![fx], blend: 0, adjust: false })], 0.0).unwrap();
        assert_eq!(px(&out, 8, 4, 4), [10, 20, 30, 255], "Effekt übersprungen, Bild bleibt");
        assert_eq!(c.rejected.len(), 1);
    }
}
