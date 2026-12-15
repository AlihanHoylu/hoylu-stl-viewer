//! GPU side of the 3D view. Meshes live in egui-wgpu's callback resources and
//! are drawn inside egui's own render pass through a paint callback.

use std::collections::HashMap;

use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor};
use eframe::wgpu::{self, util::DeviceExt};
use glam::{Mat4, Vec3};
use mesh_core::Mesh;

pub const MSAA_SAMPLES: u32 = 4;
pub const DEPTH_BITS: u8 = 24;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;

pub type ModelId = u64;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    light: [f32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ModelUniform {
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LineVertex {
    pub pos: [f32; 3],
    pub color: [f32; 4],
}

impl LineVertex {
    pub fn new(pos: Vec3, color: [f32; 4]) -> Self {
        LineVertex { pos: pos.to_array(), color }
    }
}

struct Lines {
    buffer: wgpu::Buffer,
    vertex_count: u32,
}

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// Open, non-manifold and flipped edges.
    defects: Option<Lines>,
}

pub struct SceneResources {
    mesh_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    overlay_pipeline: wgpu::RenderPipeline,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    model_layout: wgpu::BindGroupLayout,
    meshes: HashMap<ModelId, GpuMesh>,
    plate: Option<Lines>,
    gamma_output: bool,
}

impl SceneResources {
    pub fn install(rs: &egui_wgpu::RenderState) {
        let device = &rs.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let uniform_entry = |visibility| wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera"),
            entries: &[uniform_entry(wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT)],
        });
        let model_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model"),
            entries: &[uniform_entry(wgpu::ShaderStages::FRAGMENT)],
        });
        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera"),
            size: size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: camera_buffer.as_entire_binding() }],
        });

        let mesh_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mesh"),
            bind_group_layouts: &[Some(&camera_layout), Some(&model_layout)],
            immediate_size: 0,
        });
        let line_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lines"),
            bind_group_layouts: &[Some(&camera_layout)],
            immediate_size: 0,
        });

        let target = rs.target_format;
        let mesh_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: 12,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3],
        })];
        let line_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<LineVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
        })];
        let pipeline = |label: &str,
                        layout: &wgpu::PipelineLayout,
                        buffers: &[Option<wgpu::VertexBufferLayout>],
                        entry: (&str, &str),
                        topology: wgpu::PrimitiveTopology,
                        depth_write: bool,
                        depth_compare: wgpu::CompareFunction| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(entry.0),
                    buffers,
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState { topology, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(depth_compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: MSAA_SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry.1),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        use wgpu::{CompareFunction as Cmp, PrimitiveTopology as Topo};
        let resources = SceneResources {
            mesh_pipeline: pipeline(
                "mesh",
                &mesh_layout,
                &mesh_buffers,
                ("vs_mesh", "fs_mesh"),
                Topo::TriangleList,
                true,
                Cmp::Less,
            ),
            line_pipeline: pipeline(
                "lines",
                &line_layout,
                &line_buffers,
                ("vs_line", "fs_line"),
                Topo::LineList,
                false,
                Cmp::LessEqual,
            ),
            overlay_pipeline: pipeline(
                "overlay",
                &line_layout,
                &line_buffers,
                ("vs_line", "fs_line"),
                Topo::LineList,
                false,
                Cmp::Always,
            ),
            camera_buffer,
            camera_bind_group,
            model_layout,
            meshes: HashMap::new(),
            plate: None,
            gamma_output: !target.is_srgb(),
        };
        rs.renderer.write().callback_resources.insert(resources);
    }

    pub fn upload_mesh(rs: &egui_wgpu::RenderState, id: ModelId, mesh: &Mesh, defects: &[LineVertex]) {
        let device = &rs.device;
        let mut renderer = rs.renderer.write();
        let Some(scene) = renderer.callback_resources.get_mut::<SceneResources>() else { return };
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mesh vertices"),
            contents: bytemuck::cast_slice(&mesh.positions),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mesh indices"),
            contents: bytemuck::cast_slice(&mesh.triangles),
            usage: wgpu::BufferUsages::INDEX,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model"),
            size: size_of::<ModelUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("model"),
            layout: &scene.model_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        scene.meshes.insert(
            id,
            GpuMesh {
                vertices,
                indices,
                index_count: (mesh.triangles.len() * 3) as u32,
                uniform,
                bind_group,
                defects: lines(device, defects),
            },
        );
    }

    pub fn remove_mesh(rs: &egui_wgpu::RenderState, id: ModelId) {
        if let Some(scene) = rs.renderer.write().callback_resources.get_mut::<SceneResources>() {
            scene.meshes.remove(&id);
        }
    }

    pub fn set_plate(rs: &egui_wgpu::RenderState, vertices: &[LineVertex]) {
        let plate = lines(&rs.device, vertices);
        if let Some(scene) = rs.renderer.write().callback_resources.get_mut::<SceneResources>() {
            scene.plate = plate;
        }
    }
}

fn lines(device: &wgpu::Device, vertices: &[LineVertex]) -> Option<Lines> {
    (!vertices.is_empty()).then(|| Lines {
        buffer: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("lines"),
            contents: bytemuck::cast_slice(vertices),
            usage: wgpu::BufferUsages::VERTEX,
        }),
        vertex_count: vertices.len() as u32,
    })
}

pub struct DrawModel {
    pub id: ModelId,
    pub color: [f32; 4],
    pub show_defects: bool,
}

/// One frame of the 3D view.
pub struct SceneCallback {
    pub view_proj: Mat4,
    pub eye: Vec3,
    pub light: Vec3,
    pub models: Vec<DrawModel>,
    pub show_plate: bool,
}

impl CallbackTrait for SceneCallback {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(scene) = resources.get::<SceneResources>() else { return Vec::new() };
        let camera = CameraUniform {
            view_proj: self.view_proj.to_cols_array_2d(),
            eye: self.eye.extend(1.0).to_array(),
            light: self.light.extend(0.0).to_array(),
            params: [if scene.gamma_output { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
        };
        queue.write_buffer(&scene.camera_buffer, 0, bytemuck::bytes_of(&camera));
        for model in &self.models {
            if let Some(gpu) = scene.meshes.get(&model.id) {
                queue.write_buffer(&gpu.uniform, 0, bytemuck::bytes_of(&ModelUniform { color: model.color }));
            }
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: eframe::egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let Some(scene) = resources.get::<SceneResources>() else { return };
        pass.set_bind_group(0, &scene.camera_bind_group, &[]);

        if let (true, Some(plate)) = (self.show_plate, &scene.plate) {
            pass.set_pipeline(&scene.line_pipeline);
            pass.set_vertex_buffer(0, plate.buffer.slice(..));
            pass.draw(0..plate.vertex_count, 0..1);
        }

        pass.set_pipeline(&scene.mesh_pipeline);
        for model in &self.models {
            let Some(gpu) = scene.meshes.get(&model.id) else { continue };
            pass.set_bind_group(1, &gpu.bind_group, &[]);
            pass.set_vertex_buffer(0, gpu.vertices.slice(..));
            pass.set_index_buffer(gpu.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..gpu.index_count, 0, 0..1);
        }

        // Defects are drawn on top so holes behind the part are still found.
        pass.set_pipeline(&scene.overlay_pipeline);
        for model in self.models.iter().filter(|m| m.show_defects) {
            let Some(defects) = scene.meshes.get(&model.id).and_then(|g| g.defects.as_ref()) else { continue };
            pass.set_vertex_buffer(0, defects.buffer.slice(..));
            pass.draw(0..defects.vertex_count, 0..1);
        }
    }
}
