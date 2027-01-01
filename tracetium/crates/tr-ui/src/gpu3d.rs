//! GPU path of the board 3D view (brand item 4 budget: 60 fps on the largest board).
//!
//! The scene's triangles are uploaded once per scene (vertex buffers on the GPU) and every frame is rendered with a
//! depth buffer into an off-screen texture of the view's size, which egui then shows as an image. Only a uniform
//! (the camera) changes per frame, so the UI thread's cost no longer grows with the triangle count. The same
//! renderer runs headless in the tests (`Core` + `Target` + `read_rgba`).
//!
//! Lighting equals the painter path in `view3d::paint`: two-sided, light fixed in view space from the upper left
//! (k = 0.35 + 0.65 · |n · l|), computed per vertex from the triangle's vertex normals (QUEUE Q-226) and interpolated
//! across it; a triangle without vertex normals (`view3d::FLAT`) gets its face normal at all three vertices. The board solid (closed, outward winding) is drawn with back faces culled.
//! The painter path stays as the fallback when the app has no wgpu render state (tests, other renderers).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use egui_wgpu::wgpu;

use crate::view3d::{Camera, Scene3d, Tri, BOARD};

/// Bytes per vertex: position 3 × f32, normal 4 × snorm8, colour 4 × unorm8 (linear RGB).
pub const VERTEX_BYTES: usize = 20;
/// Vertices per GPU buffer (keeps every buffer far below the default 256 MB limit). A whole number of triangles:
/// every buffer is drawn as its own triangle list from vertex 0, so a buffer that began in the middle of a triangle
/// would join the vertices of neighbouring triangles into long stray wedges for the rest of the scene (it was
/// 2^20 = 3·349525 + 1 – scenes above ~350 k triangles, i.e. every corpus board with its models, drew grey wedges and
/// lines across the board: QUEUE Q-226, owner report 18c / 18d).
pub const CHUNK_VERTICES: usize = (1 << 20) / 3 * 3;
const _: () = assert!(CHUNK_VERTICES.is_multiple_of(3));
/// Off-screen colour format. egui takes the bytes of a texture as they are, already sRGB-encoded, and asks for this
/// format; with an sRGB format the sampler decodes them once more and the whole view comes out far too dark. The
/// shader therefore encodes the colour itself. (A second view of the texture in the other format would do too, but
/// the GL backend has none.)
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Graphics APIs the app and the GPU tests may pick (QUEUE Q-265): `WGPU_BACKEND` wins when it is set; otherwise
/// Windows gets DX12 with GL as the fallback and never Vulkan, every other system the egui default (primary + GL).
/// On Windows the Vulkan path is a driver risk without a gain: on an Intel UHD 630 (driver 31.0.101.2145, one GPU
/// listed twice through a virtual display) `vkCreateDevice` itself ends the process with 0xc0000005 before any
/// drawing, while DX12 and GL render the same scenes correctly.
pub fn backends() -> wgpu::Backends {
    backends_for(wgpu::Backends::from_env(), cfg!(windows))
}

/// [`backends`] for a given `WGPU_BACKEND` value and system, so the choice is testable on every machine.
pub fn backends_for(from_env: Option<wgpu::Backends>, windows: bool) -> wgpu::Backends {
    match from_env {
        Some(b) => b,
        None if windows => wgpu::Backends::DX12 | wgpu::Backends::GL,
        None => wgpu::Backends::PRIMARY | wgpu::Backends::GL,
    }
}

/// How eframe creates its wgpu device: egui's own defaults with the backends of [`backends`].
pub fn wgpu_setup() -> egui_wgpu::WgpuSetup {
    let mut s = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    s.instance_descriptor.backends = backends();
    s.into()
}

const SHADER: &str = r#"
struct U { m0: vec4f, m1: vec4f, m2: vec4f, r0: vec4f, r1: vec4f, r2: vec4f };
@group(0) @binding(0) var<uniform> u: U;
struct VIn { @location(0) pos: vec3f, @location(1) nrm: vec4f, @location(2) col: vec4f };
struct VOut { @builtin(position) clip: vec4f, @location(0) col: vec4f };
@vertex fn vs(v: VIn) -> VOut {
    let p = vec4f(v.pos, 1.0);
    var o: VOut;
    o.clip = vec4f(dot(u.m0, p), dot(u.m1, p), dot(u.m2, p), 1.0);
    let n = vec3f(dot(u.r0.xyz, v.nrm.xyz), dot(u.r1.xyz, v.nrm.xyz), dot(u.r2.xyz, v.nrm.xyz));
    let l = normalize(vec3f(-0.35, 0.45, 1.0));
    let k = 0.35 + 0.65 * abs(dot(normalize(n), l));
    o.col = vec4f(clamp(v.col.rgb * k, vec3f(0.0), vec3f(1.0)), v.col.a);
    return o;
}
@fragment fn fs(i: VOut) -> @location(0) vec4f {
    let c = clamp(i.col.rgb, vec3f(0.0), vec3f(1.0));
    let srgb = select(1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055, 12.92 * c, c <= vec3f(0.0031308));
    return vec4f(srgb, i.col.a);
}
"#;

/// The scene's vertices in GPU layout: the board solids, everything else, then the parts that can be seen through.
pub struct Vertices {
    pub bytes: Vec<u8>,
    /// Vertices of the board solids.
    pub board: u32,
    /// Vertices before the ones that can be seen through.
    pub opaque: u32,
    pub clear: Vec<Clear>,
}

/// A part that can be seen through: its vertices, and its box (mm in the scene) to tell what is in front of what.
#[derive(Debug, Clone, PartialEq)]
pub struct Clear {
    pub vertices: std::ops::Range<u32>,
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Clear {
    /// How near to the viewer its nearest corner is. A part around another one is always the nearer one.
    fn near(&self, cam: &Camera) -> f32 {
        let corner = |c: usize, k: usize| [self.min[k], self.max[k]][c >> k & 1];
        (0..8)
            .map(|c| cam.view([0, 1, 2].map(|k| corner(c, k)))[2])
            .fold(f32::NEG_INFINITY, f32::max)
    }
}

/// [`Vertices`] of a scene. Degenerate triangles are dropped (no normal).
pub fn vertices(scene: &Scene3d) -> Vertices {
    let mut out = Vec::with_capacity(scene.tris.len() * 3 * VERTEX_BYTES);
    let count = |out: &Vec<u8>| (out.len() / VERTEX_BYTES) as u32;
    // 255 means opaque; a triangle that two parts name belongs to the first one
    let mut alpha = vec![255u8; scene.tris.len()];
    let mut parts = Vec::new();
    for p in scene.parts.iter().filter(|p| p.alpha < 1.0) {
        let end = p.end.min(alpha.len());
        let range = p.start.min(end)..end;
        let a = (p.alpha.max(0.0) * 255.0).round().min(254.0) as u8;
        alpha[range.clone()]
            .iter_mut()
            .filter(|x| **x == 255)
            .for_each(|x| *x = a);
        parts.push((range, a));
    }
    let full = |board: bool| {
        let tris = scene.tris.iter().zip(&alpha);
        tris.filter(move |(t, a)| **a == 255 && (t.group == BOARD) == board)
            .map(|(t, _)| t)
    };
    push(&mut out, full(true), 255);
    let board = count(&out);
    push(&mut out, full(false), 255);
    let opaque = count(&out);
    let mut clear = Vec::new();
    for (range, alpha) in parts {
        let from = count(&out);
        let tris = &scene.tris[range];
        push(&mut out, tris.iter(), alpha);
        let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for (p, k) in tris
            .iter()
            .flat_map(|t| t.p)
            .flat_map(|p| [(p, 0), (p, 1), (p, 2)])
        {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
        if count(&out) > from {
            clear.push(Clear {
                vertices: from..count(&out),
                min,
                max,
            });
        }
    }
    Vertices {
        bytes: out,
        board,
        opaque,
        clear,
    }
}

/// Appends the vertices of `tris`, all with `alpha`.
fn push<'a>(out: &mut Vec<u8>, tris: impl Iterator<Item = &'a Tri>, alpha: u8) {
    for t in tris {
        let [a, b, c] = t.p;
        let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len < 1e-12 || !len.is_finite() {
            continue;
        }
        let sn = |x: f32| ((x / len) * 127.0).round().clamp(-127.0, 127.0) as i8 as u8;
        let face = [sn(n[0]), sn(n[1]), sn(n[2]), 0];
        let un = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        let cb = [un(t.color[0]), un(t.color[1]), un(t.color[2]), alpha];
        for (k, p) in [a, b, c].into_iter().enumerate() {
            for v in p {
                out.extend_from_slice(&v.to_le_bytes());
            }
            if t.n == crate::view3d::FLAT {
                out.extend_from_slice(&face);
            } else {
                let v = t.n[k];
                out.extend_from_slice(&[v[0] as u8, v[1] as u8, v[2] as u8, 0]);
            }
            out.extend_from_slice(&cb);
        }
    }
}

/// Camera uniform (6 × vec4): clip-space rows m0..m2 (x, y, depth) and the view rotation rows r0..r2 for normals.
/// Orthographic: clip x = view x · scale / (w / 2), clip y = view y · scale / (h / 2) (w, h in points),
/// depth = 0.5 − view z / (2.02 R) with R = the scene's radius around the target (so the whole scene lies in 0..1).
pub fn uniform(scene: &Scene3d, cam: &Camera, size_points: [f32; 2]) -> [f32; 24] {
    let (sy, cy) = cam.yaw.sin_cos();
    let (sp, cp) = cam.pitch.sin_cos();
    let r0 = [cy, sy, 0.0];
    let r1 = [-cp * sy, cp * cy, sp];
    let r2 = [sp * sy, -sp * cy, cp];
    let t = cam.target;
    let c = [
        (scene.min[0] + scene.max[0]) / 2.0,
        (scene.min[1] + scene.max[1]) / 2.0,
        (scene.min[2] + scene.max[2]) / 2.0,
    ];
    let half = [
        (scene.max[0] - scene.min[0]) / 2.0,
        (scene.max[1] - scene.min[1]) / 2.0,
        (scene.max[2] - scene.min[2]) / 2.0,
    ];
    let dist = |a: [f32; 3], b: [f32; 3]| {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    };
    let radius = dist(c, t) + dist(half, [0.0; 3]) + 1.0;
    let ax = cam.scale / (size_points[0].max(1.0) / 2.0);
    let ay = cam.scale / (size_points[1].max(1.0) / 2.0);
    let az = 1.0 / (2.02 * radius);
    let dot = |r: [f32; 3]| r[0] * t[0] + r[1] * t[1] + r[2] * t[2];
    let mut u = [0f32; 24];
    let rows = [
        [ax * r0[0], ax * r0[1], ax * r0[2], -ax * dot(r0)],
        [ay * r1[0], ay * r1[1], ay * r1[2], -ay * dot(r1)],
        [-az * r2[0], -az * r2[1], -az * r2[2], 0.5 + az * dot(r2)],
        [r0[0], r0[1], r0[2], 0.0],
        [r1[0], r1[1], r1[2], 0.0],
        [r2[0], r2[1], r2[2], 0.0],
    ];
    for (i, r) in rows.iter().enumerate() {
        u[i * 4..i * 4 + 4].copy_from_slice(r);
    }
    u
}

/// Pipelines for one device: board solids with back faces culled, everything else two-sided. What can be seen
/// through is drawn after both, part by part from the farthest one, each first only into the depth buffer (`depth`),
/// then mixed with what is behind it (`mix`): so its nearest surface shows, whatever the order of its triangles, and
/// the parts behind it through that.
pub struct Core {
    cull: wgpu::RenderPipeline,
    both: wgpu::RenderPipeline,
    depth: wgpu::RenderPipeline,
    mix: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    samples: u32,
}

/// A scene on the GPU.
pub struct GpuMesh {
    buffers: Vec<(wgpu::Buffer, u32)>,
    board: u32,
    opaque: u32,
    clear: Vec<Clear>,
    pub vertices: u32,
}

/// Off-screen colour (+ MSAA) and depth textures of one view, with its camera uniform.
pub struct Target {
    pub size: [u32; 2],
    pub color: wgpu::Texture,
    pub view: wgpu::TextureView,
    msaa: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
    ubuf: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

impl Core {
    /// `samples` = MSAA sample count (1 or 4); [`Core::samples_for`] picks what the adapter supports.
    pub fn new(device: &wgpu::Device, samples: u32) -> Core {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tr_view3d"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tr_view3d_uniform"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tr_view3d"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |cull: Option<wgpu::Face>,
                    blend: Option<wgpu::BlendState>,
                    write: wgpu::ColorWrites| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("tr_view3d"),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: VERTEX_BYTES as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Unorm8x4],
                    })],
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: cull,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: samples,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR_FORMAT,
                        blend,
                        write_mask: write,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let all = wgpu::ColorWrites::ALL;
        // the picture itself stays opaque
        let over = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        Core {
            cull: make(Some(wgpu::Face::Back), None, all),
            both: make(None, None, all),
            depth: make(None, None, wgpu::ColorWrites::empty()),
            mix: make(None, Some(over), all),
            layout,
            samples,
        }
    }

    /// 4× MSAA where the adapter supports it for the colour and depth formats, else 1; 1 on a software adapter
    /// (llvmpipe / WARP: MSAA multiplies its fill cost).
    pub fn samples_for(adapter: &wgpu::Adapter) -> u32 {
        if adapter.get_info().device_type == wgpu::DeviceType::Cpu {
            return 1;
        }
        let ok = |f: wgpu::TextureFormat| {
            adapter
                .get_texture_format_features(f)
                .flags
                .sample_count_supported(4)
        };
        if ok(COLOR_FORMAT) && ok(DEPTH_FORMAT) {
            4
        } else {
            1
        }
    }

    pub fn upload(&self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene3d) -> GpuMesh {
        let Vertices {
            bytes,
            board,
            opaque,
            clear,
        } = vertices(scene);
        let total = (bytes.len() / VERTEX_BYTES) as u32;
        let mut buffers = vec![];
        for chunk in bytes.chunks(CHUNK_VERTICES * VERTEX_BYTES) {
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("tr_view3d_vertices"),
                size: chunk.len() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&b, 0, chunk);
            buffers.push((b, (chunk.len() / VERTEX_BYTES) as u32));
        }
        GpuMesh {
            buffers,
            board,
            opaque,
            clear,
            vertices: total,
        }
    }

    pub fn target(&self, device: &wgpu::Device, size: [u32; 2]) -> Target {
        let size = [size[0].max(1), size[1].max(1)];
        let extent = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        let tex = |format, samples, usage, label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let color = tex(
            COLOR_FORMAT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            "tr_view3d_color",
        );
        let view = color.create_view(&Default::default());
        let msaa = (self.samples > 1).then(|| {
            tex(
                COLOR_FORMAT,
                self.samples,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
                "tr_view3d_msaa",
            )
            .create_view(&Default::default())
        });
        let depth = tex(
            DEPTH_FORMAT,
            self.samples,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
            "tr_view3d_depth",
        )
        .create_view(&Default::default());
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tr_view3d_camera"),
            size: 24 * 4,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tr_view3d_camera"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ubuf.as_entire_binding(),
            }],
        });
        Target {
            size,
            color,
            view,
            msaa,
            depth,
            ubuf,
            bind,
        }
    }

    /// Render `mesh` with `cam` into `target` (`size_points` = the view rect in points; `bg` = clear colour).
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &Target,
        mesh: &GpuMesh,
        scene: &Scene3d,
        cam: &Camera,
        size_points: [f32; 2],
        bg: egui::Color32,
    ) -> wgpu::SubmissionIndex {
        let u = uniform(scene, cam, size_points);
        let bytes: Vec<u8> = u.iter().flat_map(|f| f.to_le_bytes()).collect();
        queue.write_buffer(&target.ubuf, 0, &bytes);
        let clear = |v: u8| f64::from(v) / 255.0;
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("tr_view3d"),
        });
        {
            let (view, resolve) = match &target.msaa {
                Some(m) => (m, Some(&target.view)),
                None => (&target.view, None),
            };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("tr_view3d"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: resolve,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear(bg.r()),
                            g: clear(bg.g()),
                            b: clear(bg.b()),
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &target.bind, &[]);
            // each range of vertices() may span several buffers
            let mut steps = vec![
                (&self.cull, 0..mesh.board),
                (&self.both, mesh.board..mesh.opaque),
            ];
            let mut clear: Vec<&Clear> = mesh.clear.iter().collect();
            clear.sort_by(|a, b| a.near(cam).total_cmp(&b.near(cam)));
            for c in clear {
                steps.push((&self.depth, c.vertices.clone()));
                steps.push((&self.mix, c.vertices.clone()));
            }
            for (pipeline, range) in steps {
                if range.is_empty() {
                    continue;
                }
                pass.set_pipeline(pipeline);
                let mut start = 0u32;
                for (buf, n) in &mesh.buffers {
                    let end = start + n;
                    let (a, b) = (range.start.max(start), range.end.min(end));
                    if a < b {
                        pass.set_vertex_buffer(0, buf.slice(..));
                        pass.draw(a - start..b - start, 0..1);
                    }
                    start = end;
                }
            }
        }
        queue.submit([enc.finish()])
    }
}

/// Read a target's colour texture back (tests): RGBA8 (sRGB-encoded), rows tightly packed.
pub fn read_rgba(device: &wgpu::Device, queue: &wgpu::Queue, target: &Target) -> Vec<u8> {
    let [w, h] = target.size;
    let row = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("tr_view3d_readback"),
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        target.color.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let Ok(data) = slice.get_mapped_range() else {
        return vec![];
    };
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let s = (y * row) as usize;
        out.extend_from_slice(&data[s..s + (w * 4) as usize]);
    }
    out
}

/// One board tab's GPU state.
struct ViewState {
    scene: usize,
    mesh: GpuMesh,
    target: Target,
    texture: egui::TextureId,
    last: Option<(Camera, [u32; 2])>,
    used: u64,
}

/// The app's 3D renderer: the eframe wgpu render state + per-view state.
pub struct Renderer3d {
    rs: egui_wgpu::RenderState,
    core: Core,
    views: HashMap<String, ViewState>,
    tick: u64,
    /// Frames rendered on the GPU (diagnostics / tests).
    pub frames: u64,
}

/// Views kept on the GPU at once (least recently drawn ones are freed).
const MAX_VIEWS: usize = 3;

static GPU: OnceLock<Mutex<Renderer3d>> = OnceLock::new();

/// Called once by the binary with eframe's wgpu render state: from then on board 3D views render on the GPU.
pub fn install(rs: &egui_wgpu::RenderState) {
    let samples = Core::samples_for(&rs.adapter);
    let core = Core::new(&rs.device, samples);
    let _ = GPU.set(Mutex::new(Renderer3d {
        rs: rs.clone(),
        core,
        views: HashMap::new(),
        tick: 0,
        frames: 0,
    }));
}

/// The installed renderer (None = painter fallback).
pub fn renderer() -> Option<&'static Mutex<Renderer3d>> {
    GPU.get()
}

impl Renderer3d {
    /// Render `scene` for view `key` (re-uploads when the scene changed, re-renders only when the camera or the size
    /// changed) and return the egui texture showing it.
    pub fn frame(
        &mut self,
        key: &str,
        scene: &Arc<Scene3d>,
        cam: &Camera,
        rect: egui::Rect,
        pixels_per_point: f32,
        bg: egui::Color32,
    ) -> egui::TextureId {
        self.tick += 1;
        let size = [
            (rect.width() * pixels_per_point).round().max(1.0) as u32,
            (rect.height() * pixels_per_point).round().max(1.0) as u32,
        ];
        let sid = Arc::as_ptr(scene) as usize;
        let (device, queue) = (&self.rs.device, &self.rs.queue);
        if !self.views.contains_key(key) && self.views.len() >= MAX_VIEWS {
            if let Some(old) = self
                .views
                .iter()
                .min_by_key(|(_, v)| v.used)
                .map(|(k, _)| k.clone())
            {
                if let Some(v) = self.views.remove(&old) {
                    self.rs.renderer.write().free_texture(&v.texture);
                }
            }
        }
        let v = match self.views.remove(key) {
            Some(mut v) => {
                if v.scene != sid {
                    v.mesh = self.core.upload(device, queue, scene);
                    v.scene = sid;
                    v.last = None;
                }
                if v.target.size != size {
                    v.target = self.core.target(device, size);
                    self.rs
                        .renderer
                        .write()
                        .update_egui_texture_from_wgpu_texture(
                            device,
                            &v.target.view,
                            wgpu::FilterMode::Nearest,
                            v.texture,
                        );
                    v.last = None;
                }
                v
            }
            None => {
                let mesh = self.core.upload(device, queue, scene);
                let target = self.core.target(device, size);
                let texture = self.rs.renderer.write().register_native_texture(
                    device,
                    &target.view,
                    wgpu::FilterMode::Nearest,
                );
                ViewState {
                    scene: sid,
                    mesh,
                    target,
                    texture,
                    last: None,
                    used: 0,
                }
            }
        };
        let mut v = v;
        v.used = self.tick;
        if v.last != Some((*cam, size)) {
            self.core.render(
                device,
                queue,
                &v.target,
                &v.mesh,
                scene,
                cam,
                [rect.width(), rect.height()],
                bg,
            );
            v.last = Some((*cam, size));
            self.frames += 1;
        }
        let id = v.texture;
        self.views.insert(key.to_string(), v);
        id
    }

    /// Adapter name + backend (shown in the view's status line).
    pub fn adapter(&self) -> String {
        let i = self.rs.adapter.get_info();
        format!("{} ({:?})", i.name, i.backend)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_never_picks_vulkan_unless_wgpu_backend_asks_for_it() {
        let win = backends_for(None, true);
        assert!(!win.contains(wgpu::Backends::VULKAN), "{win:?}");
        assert!(
            win.contains(wgpu::Backends::DX12) && win.contains(wgpu::Backends::GL),
            "{win:?}"
        );
        let other = backends_for(None, false);
        assert_eq!(other, wgpu::Backends::PRIMARY | wgpu::Backends::GL);
        let env = wgpu::Backends::from_comma_list("vulkan");
        assert_eq!(backends_for(Some(env), true), wgpu::Backends::VULKAN);
        assert_eq!(backends_for(Some(env), false), wgpu::Backends::VULKAN);
    }

    /// egui takes the bytes of a texture as sRGB-encoded colour: an sRGB format would decode them twice.
    #[test]
    fn the_view_texture_has_the_format_egui_asks_for() {
        assert_eq!(COLOR_FORMAT, wgpu::TextureFormat::Rgba8Unorm);
    }

    fn scene_one_tri(group: u8) -> Scene3d {
        let mut s = Scene3d::default();
        s.tris.push(crate::view3d::Tri {
            p: [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            color: [1.0, 0.5, 0.0],
            group,
            n: crate::view3d::FLAT,
        });
        s.tris.push(crate::view3d::Tri {
            p: [[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            color: [1.0, 0.5, 0.0],
            group: BOARD,
            n: crate::view3d::FLAT,
        });
        s.min = [0.0; 3];
        s.max = [1.0, 1.0, 0.0];
        s
    }

    #[test]
    fn vertices_put_the_board_first_and_drop_degenerate_triangles() {
        let mut s = scene_one_tri(crate::view3d::TOP_ART);
        s.tris.push(crate::view3d::Tri {
            p: [[0.0, 0.0, 1.0], [0.0, 1.0, 1.0], [1.0, 0.0, 1.0]],
            color: [0.0, 0.0, 1.0],
            group: BOARD,
            n: crate::view3d::FLAT,
        });
        let Vertices {
            bytes: b,
            board,
            opaque,
            clear,
        } = vertices(&s);
        assert_eq!(b.len(), 6 * VERTEX_BYTES);
        assert_eq!((board, opaque), (3, 6));
        assert!(clear.is_empty());
        // first vertex = the board triangle at z = 1, normal −z (clockwise seen from above)
        assert_eq!(f32::from_le_bytes(b[8..12].try_into().unwrap()), 1.0);
        assert_eq!(b[14] as i8, -127);
        assert_eq!(&b[16..20], &[0, 0, 255, 255]);
    }

    #[test]
    fn what_can_be_seen_through_comes_last_with_its_alpha() {
        let mut s = scene_one_tri(crate::view3d::TOP_ART);
        s.tris.remove(1);
        let mut behind = s.tris[0];
        behind.color = [0.0, 0.0, 1.0];
        s.tris.push(behind);
        s.parts = [(0, 0.4), (1, 1.0)]
            .map(|(start, alpha)| crate::view3d::Part {
                start,
                end: start + 1,
                normal: [0.0, 0.0, 1.0],
                center: [0.0; 3],
                alpha,
            })
            .to_vec();
        let v = vertices(&s);
        assert_eq!((v.board, v.opaque, v.clear.len()), (0, 3, 1));
        assert_eq!(v.clear[0].vertices, 3..6);
        assert_eq!(&v.bytes[16..20], &[0, 0, 255, 255]);
        assert_eq!(
            &v.bytes[3 * VERTEX_BYTES + 16..3 * VERTEX_BYTES + 20],
            &[255, 128, 0, 102]
        );
    }

    #[test]
    fn vertices_carry_the_triangles_vertex_normals() {
        let mut s = Scene3d::default();
        s.tris.push(crate::view3d::Tri {
            p: [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            color: [1.0, 1.0, 1.0],
            group: crate::view3d::TOP_BODY,
            n: [[127, 0, 0], [0, 127, 0], [0, -90, 90]],
        });
        let b = vertices(&s).bytes;
        let nrm = |v: usize| &b[v * VERTEX_BYTES + 12..v * VERTEX_BYTES + 16];
        assert_eq!(nrm(0), &[127, 0, 0, 0]);
        assert_eq!(nrm(1), &[0, 127, 0, 0]);
        assert_eq!(nrm(2), &[0, -90i8 as u8, 90, 0]);
    }

    #[test]
    fn uniform_matches_the_painter_camera() {
        let s = scene_one_tri(crate::view3d::TOP_ART);
        let cam = Camera {
            yaw: 0.7,
            pitch: 0.4,
            target: [0.2, 0.3, 0.1],
            scale: 50.0,
        };
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 100.0));
        let u = uniform(&s, &cam, [200.0, 100.0]);
        for p in [[1.0, 0.0, 0.0], [0.3, 0.9, 0.5], [-2.0, 1.0, 0.0]] {
            let (screen, depth) = cam.project(p, rect);
            let row = |i: usize| {
                u[i * 4] * p[0] + u[i * 4 + 1] * p[1] + u[i * 4 + 2] * p[2] + u[i * 4 + 3]
            };
            // clip → screen: x = c + clip·w/2, y = c − clip·h/2
            assert!((100.0 + row(0) * 100.0 - screen.x).abs() < 1e-3);
            assert!((50.0 - row(1) * 50.0 - screen.y).abs() < 1e-3);
            // depth = 0.5 − view z · az, inside 0..1
            let z = row(2);
            assert!((0.0..=1.0).contains(&z), "{z}");
            let az = (u[8] * u[8] + u[9] * u[9] + u[10] * u[10]).sqrt();
            assert!((z - (0.5 - depth * az)).abs() < 1e-5, "{z} {depth}");
        }
        // nearer (larger view z) = smaller depth
        let near = cam.project([0.0, 0.0, 1.0], rect).1 > cam.project([0.0, 0.0, 0.0], rect).1;
        let d = |p: [f32; 3]| u[8] * p[0] + u[9] * p[1] + u[10] * p[2] + u[11];
        assert_eq!(near, d([0.0, 0.0, 1.0]) < d([0.0, 0.0, 0.0]));
    }
}
