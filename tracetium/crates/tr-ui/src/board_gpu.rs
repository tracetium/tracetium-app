//! Large layer meshes of the 2D board view kept on the graphics card (QUEUE Q-445): the corners go there once, a frame
//! sends only the view and the colour of every layer. The painter path of `tr_render::board` stays for small meshes,
//! for a small part of a large one, over the limit of the memory it may take, for the first frame of a mesh and wherever no wgpu renderer is installed.
//!
//! The picture is the painter's: same triangles in the same order, blended by the same rule in the same render pass
//! (without egui's dither noise, which can change a translucent pixel by one step of 255).
//! Corners are stored as `f32` around the middle of the mesh; where that would move one by a visible part of a pixel
//! (a very close view) the painter draws.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use egui::{Color32, Context, Painter};
use egui_wgpu::{wgpu, CallbackResources, CallbackTrait, ScreenDescriptor};
use tr_render::board::LayerMesh;
use tr_render::board_sink::{set_mesh_sink, MeshSink};
use tr_render::View;

/// Largest error of a corner on the screen, in pixels.
const MAX_ERROR: f64 = 0.02;

/// A mesh that was not drawn for this many frames leaves the graphics memory (a board in a tab behind).
const KEEP_FRAMES: u64 = 600;

/// All meshes together take at most this much of the graphics memory, in bytes: running out of it ends the program.
/// Room for more than 20 million triangles.
const MAX_BYTES: u64 = 512 << 20;

const SHADER: &str = r#"
struct U { scale: vec2f, shift: vec2f, color: vec4f };
@group(0) @binding(0) var<uniform> u: U;
@vertex fn vs(@location(0) pos: vec2f) -> @builtin(position) vec4f {
    return vec4f(pos * u.scale + u.shift, 0.0, 1.0);
}
// the colour is premultiplied sRGB, as egui's own vertices have it
@fragment fn fs_gamma() -> @location(0) vec4f { return u.color; }
@fragment fn fs_linear() -> @location(0) vec4f {
    let c = u.color.rgb;
    let high = pow((c + vec3f(0.055)) / vec3f(1.055), vec3f(2.4));
    return vec4f(select(high, c / vec3f(12.92), c < vec3f(0.04045)), u.color.a);
}
"#;

/// Bytes of the shader's uniform.
const UNIFORM_BYTES: usize = 32;

/// A mesh in the graphics memory.
struct GpuMesh {
    corners: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    /// Its size in the graphics memory.
    bytes: u64,
    /// The world point the corners are stored around.
    origin: [f64; 2],
}

struct Entry {
    /// Gone with the mesh it belongs to.
    token: Weak<()>,
    /// `None` = drawn once so far: a mesh that lives for one frame (a drag, a preview) is not worth the upload.
    mesh: Option<Arc<GpuMesh>>,
    /// The frame it was first and last drawn in.
    first: u64,
    last: u64,
}

/// The meshes of all boards on the graphics card.
pub struct BoardGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: Arc<wgpu::RenderPipeline>,
    layout: wgpu::BindGroupLayout,
    /// Frames of the program so far. Not egui's number: that one counts every program window for itself.
    frame: AtomicU64,
    /// See [`MAX_BYTES`].
    limit: u64,
    /// By the address of the mesh's token, which is not used again while the entry holds its [`Weak`].
    meshes: Mutex<HashMap<usize, Entry>>,
}

static GPU: OnceLock<Arc<BoardGpu>> = OnceLock::new();

/// Called once by the binary with eframe's wgpu render state: from then on large boards are drawn from the graphics
/// memory.
pub fn install(ctx: &Context, rs: &egui_wgpu::RenderState) {
    let gpu = GPU.get_or_init(|| {
        Arc::new(BoardGpu::new(
            rs.device.clone(),
            rs.queue.clone(),
            rs.target_format,
        ))
    });
    set_mesh_sink(ctx, gpu.clone());
}

/// Start of a frame of the program: see [`BoardGpu::begin_frame`].
pub(crate) fn begin_frame() {
    if let Some(g) = GPU.get() {
        g.begin_frame();
    }
}

impl BoardGpu {
    /// `format` is the colour format egui draws into; its render pass has one sample per pixel and no depth buffer
    /// (eframe's defaults, which the app uses).
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> BoardGpu {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tr_board"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tr_board_uniform"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tr_board"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let over = |src_factor, dst_factor| wgpu::BlendComponent {
            src_factor,
            dst_factor,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tr_board"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2],
                })],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(if format.is_srgb() {
                    "fs_linear"
                } else {
                    "fs_gamma"
                }),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: over(wgpu::BlendFactor::One, wgpu::BlendFactor::OneMinusSrcAlpha),
                        alpha: over(wgpu::BlendFactor::OneMinusDstAlpha, wgpu::BlendFactor::One),
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        BoardGpu {
            device,
            queue,
            pipeline: Arc::new(pipeline),
            layout,
            frame: AtomicU64::new(0),
            limit: MAX_BYTES,
            meshes: Mutex::default(),
        }
    }

    /// The same with another limit for all meshes together, in bytes (tests).
    pub fn with_limit(self, limit: u64) -> BoardGpu {
        BoardGpu { limit, ..self }
    }

    fn meshes(&self) -> MutexGuard<'_, HashMap<usize, Entry>> {
        self.meshes.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The number of meshes in the graphics memory (tests, diagnostics).
    pub fn uploaded(&self) -> usize {
        self.meshes().values().filter(|e| e.mesh.is_some()).count()
    }

    /// Closed and changed boards, and those not drawn in the last [`KEEP_FRAMES`] frames, leave the graphics memory.
    pub fn begin_frame(&self) {
        let now = self.frame.fetch_add(1, Relaxed) + 1;
        self.meshes()
            .retain(|_, e| e.token.strong_count() > 0 && now - e.last <= KEEP_FRAMES);
    }

    /// The mesh on the card, uploaded when it is drawn in a second frame. `None` when there is no room for it.
    fn mesh(&self, lm: &LayerMesh) -> Option<Arc<GpuMesh>> {
        let frame = self.frame.load(Relaxed);
        let key = Arc::as_ptr(lm.token()) as usize;
        let mut all = self.meshes();
        let e = all.entry(key).or_insert_with(|| Entry {
            token: Arc::downgrade(lm.token()),
            mesh: None,
            first: frame,
            last: frame,
        });
        e.last = frame;
        if e.mesh.is_some() || frame == e.first {
            return e.mesh.clone();
        }
        let (corners, indices) = (lm.pos.len() as u64 * 8, lm.idx.len() as u64 * 4);
        if corners.max(indices) > self.device.limits().max_buffer_size
            || !make_room(&mut all, self.limit, corners + indices, frame)
        {
            return None;
        }
        let mesh = Arc::new(self.upload(lm)?);
        all.get_mut(&key)?.mesh = Some(mesh.clone());
        Some(mesh)
    }

    fn upload(&self, lm: &LayerMesh) -> Option<GpuMesh> {
        let count = u32::try_from(lm.idx.len()).ok()?;
        let origin = middle(lm);
        let corners: Vec<u8> = (lm.pos.iter())
            .flat_map(|p| [(p[0] - origin[0]) as f32, (p[1] - origin[1]) as f32])
            .flat_map(f32::to_le_bytes)
            .collect();
        let indices: Vec<u8> = lm.idx.iter().flat_map(|i| i.to_le_bytes()).collect();
        Some(GpuMesh {
            corners: self.buffer(&corners, wgpu::BufferUsages::VERTEX),
            indices: self.buffer(&indices, wgpu::BufferUsages::INDEX),
            count,
            bytes: (corners.len() + indices.len()) as u64,
            origin,
        })
    }

    fn buffer(&self, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let b = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tr_board"),
            size: bytes.len() as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&b, 0, bytes);
        b
    }
}

/// Is there room for `bytes` more within `limit`? Meshes that are not drawn now (`frame` or the one before) leave for
/// it, the one drawn longest ago first; when that does not help, none does.
fn make_room(all: &mut HashMap<usize, Entry>, limit: u64, bytes: u64, frame: u64) -> bool {
    let size = |e: &Entry| e.mesh.as_ref().map_or(0, |m| m.bytes);
    let mut used: u64 = all.values().map(size).sum();
    let mut idle: Vec<(u64, usize, u64)> = (all.iter())
        .filter(|(_, e)| e.mesh.is_some() && e.last + 1 < frame)
        .map(|(k, e)| (e.last, *k, size(e)))
        .collect();
    let needed = used.saturating_add(bytes).saturating_sub(limit);
    if idle.iter().map(|x| x.2).sum::<u64>() < needed {
        return false;
    }
    idle.sort_unstable();
    for (_, key, size) in idle {
        if used.saturating_add(bytes) <= limit {
            break;
        }
        all.remove(&key);
        used -= size;
    }
    true
}

/// The middle of the box around `lm`.
fn middle(lm: &LayerMesh) -> [f64; 2] {
    let [a, b] = lm.bounds();
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

/// Is a corner of `lm` stored as `f32` around the middle near enough to its place at `scale` pixels per unit? False
/// when a number is no number.
fn exact_enough(lm: &LayerMesh, scale: f64) -> bool {
    let [a, b] = lm.bounds();
    let reach = (b[0] - a[0]).max(b[1] - a[1]) / 2.0;
    reach * scale * f64::from(f32::EPSILON) <= MAX_ERROR
}

impl MeshSink for BoardGpu {
    fn add(&self, painter: &Painter, view: &View, mesh: &LayerMesh, color: Color32) -> bool {
        let ctx = painter.ctx();
        if !exact_enough(mesh, view.scale * f64::from(ctx.pixels_per_point())) {
            return false;
        }
        let Some(gpu) = self.mesh(mesh) else {
            return false;
        };
        let draw = Draw {
            origin: gpu.origin,
            mesh: gpu,
            view: *view,
            color,
            pipeline: self.pipeline.clone(),
            layout: self.layout.clone(),
            bound: Mutex::default(),
        };
        painter.add(egui_wgpu::Callback::new_paint_callback(
            painter.clip_rect(),
            draw,
        ));
        true
    }
}

/// One layer mesh of one frame.
struct Draw {
    mesh: Arc<GpuMesh>,
    origin: [f64; 2],
    view: View,
    color: Color32,
    pipeline: Arc<wgpu::RenderPipeline>,
    layout: wgpu::BindGroupLayout,
    bound: Mutex<Option<wgpu::BindGroup>>,
}

impl Draw {
    /// The shader's uniform for a window of `size` points: corner → clip space, and the colour.
    fn uniform(&self, size: [f64; 2]) -> [f32; UNIFORM_BYTES / 4] {
        let (v, c) = (&self.view, self.view.screen.center());
        // the origin on the screen in points, y down
        let x = f64::from(c.x) + (self.origin[0] - v.center.0) * v.scale;
        let y = f64::from(c.y) - (self.origin[1] - v.center.1) * v.scale;
        let [r, g, b, a] = self.color.to_array().map(|k| f32::from(k) / 255.0);
        [
            (2.0 * v.scale / size[0]) as f32,
            (2.0 * v.scale / size[1]) as f32,
            (2.0 * x / size[0] - 1.0) as f32,
            (1.0 - 2.0 * y / size[1]) as f32,
            r,
            g,
            b,
            a,
        ]
    }
}

impl CallbackTrait for Draw {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        _resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let size =
            (screen.size_in_pixels).map(|n| f64::from(n) / f64::from(screen.pixels_per_point));
        let bytes: Vec<u8> = self
            .uniform(size)
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tr_board_uniform"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, &bytes);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tr_board"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        *self.bound.lock().unwrap_or_else(|e| e.into_inner()) = Some(group);
        Vec::new()
    }

    fn paint(
        &self,
        info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _resources: &CallbackResources,
    ) {
        let bound = self.bound.lock().unwrap_or_else(|e| e.into_inner());
        let Some(group) = bound.as_ref() else {
            return;
        };
        // the clip rectangle is set; the coordinates are those of the whole window
        let [w, h] = info.screen_size_px;
        pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.set_vertex_buffer(0, self.mesh.corners.slice(..));
        pass.set_index_buffer(self.mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.mesh.count, 0, 0..1);
    }
}
