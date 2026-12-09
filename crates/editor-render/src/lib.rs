//! GPU-Compositing mit wgpu: Ebenen (Bilder) mit Transform und Deckkraft übereinanderlegen.
//!
//! Phase 3: Jede Ebene ist ein Rechteck mit vier Eckpunkten in Leinwandpixeln. Das Ergebnis
//! wird zurückgelesen (Vorschau Stufe A, später Export). Effekt-Plugins (Phase 4) hängen sich
//! als weitere Render-Durchgänge pro Ebene ein.

use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("Keine passende Grafikkarte gefunden (DirectX 12 oder Vulkan nötig)")]
    NoAdapter,
    #[error("Grafikkarte: {0}")]
    Device(String),
}

/// Eine Ebene: RGBA8-Bild und seine vier Ecken (oben links, oben rechts, unten rechts, unten links)
/// in Leinwandpixeln.
pub struct Layer<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub corners: [[f32; 2]; 4],
    pub opacity: f32,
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

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LayerUniform {
    /// Ecken in Clip-Koordinaten (xy) – vier vec4 wegen Ausrichtung, zw ungenutzt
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
    var uvs = array<vec2<f32>, 4>(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0));
    let c = idx[i];
    var o: Out;
    o.pos = vec4(layer.corners[c].xy, 0.0, 1.0);
    o.uv = uvs[c];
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
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

impl Compositor {
    pub fn new() -> Result<Self, RenderError> {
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
            ..Default::default()
        }))
        .map_err(|e| RenderError::Device(e.to_string()))?;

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
        Ok(Self { device, queue, pipeline, layout, sampler, textures: HashMap::new(), target: None, adapter_name })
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
                texture_binding_view_dimension: None,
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
            texture_binding_view_dimension: None,
        });
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (padded_row(w) * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        self.target = Some((w, h, texture, buffer));
    }

    /// Legt die Ebenen (unterste zuerst) auf eine schwarze Leinwand und liefert RGBA8 ohne Padding.
    pub fn compose(&mut self, width: u32, height: u32, layers: &[Layer]) -> Vec<u8> {
        self.ensure_target(width, height);
        let mut bind_groups = Vec::with_capacity(layers.len());
        for (slot, l) in layers.iter().enumerate() {
            let tex = self.source_texture(slot, l.width, l.height).clone();
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                l.rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(l.width * 4), rows_per_image: Some(l.height) },
                wgpu::Extent3d { width: l.width, height: l.height, depth_or_array_layers: 1 },
            );
            let to_clip = |[x, y]: [f32; 2]| [x / width as f32 * 2.0 - 1.0, 1.0 - y / height as f32 * 2.0, 0.0, 0.0];
            let uniform = LayerUniform { corners: l.corners.map(to_clip), opacity: l.opacity.clamp(0.0, 1.0), _pad: [0.0; 3] };
            let buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("layer"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let view = tex.create_view(&Default::default());
            bind_groups.push(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("layer"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            }));
        }

        let (_, _, target, readback) = self.target.as_ref().unwrap();
        let view = target.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("compose"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            for bg in &bind_groups {
                pass.set_bind_group(0, bg, &[]);
                pass.draw(0..6, 0..1);
            }
        }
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
        out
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
    fn composes_picture_in_picture_with_opacity() {
        let mut c = Compositor::new().expect("GPU oder Software-Renderer");
        let (w, h) = (64u32, 36u32);
        let red = solid(16, 9, [255, 0, 0, 255]);
        let blue = solid(16, 9, [0, 0, 255, 255]);
        let layers = [
            Layer { rgba: &red, width: 16, height: 9, corners: place(64.0, 36.0, 16.0, 9.0, 0.0, 0.0, 1.0, 0.0), opacity: 1.0 },
            // Bild-in-Bild: Viertelgröße, unten rechts, halb durchsichtig
            Layer { rgba: &blue, width: 16, height: 9, corners: place(64.0, 36.0, 16.0, 9.0, 20.0, 10.0, 0.25, 0.0), opacity: 0.5 },
        ];
        let img = c.compose(w, h, &layers);
        assert_eq!(img.len(), (w * h * 4) as usize);
        assert_eq!(px(&img, w, 4, 4), [255, 0, 0, 255], "Hintergrund rot");
        let mix = px(&img, w, 52, 28);
        assert!((120..=136).contains(&mix[0]) && (120..=136).contains(&mix[2]), "halb rot, halb blau: {mix:?}");
    }

    #[test]
    fn empty_canvas_is_black_and_sizes_can_change() {
        let mut c = Compositor::new().unwrap();
        assert!(c.compose(10, 10, &[]).chunks(4).all(|p| p == [0, 0, 0, 255]));
        assert_eq!(c.compose(70, 3, &[]).len(), 70 * 3 * 4);
    }
}
