//! `#[repr(C)]` Pod/Zeroable GPU vertex, instance, and uniform data layouts
//! shared by `pipelines.rs`, `flush.rs`, `render_pass_graph.rs`, and `renderer.rs`.

use bytemuck::{Pod, Zeroable};
use jian_gpu::wgpu;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ViewportUniform {
    pub size: [f32; 2],
    pub inv_size: [f32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct SdfQuadInstance {
    pub bounds: [f32; 4],
    pub radii: [f32; 4],
    pub fill_color: [f32; 4],
    pub stroke_color: [f32; 4],
    pub stroke_params: [f32; 4],
    pub grad_params: [f32; 4],
    pub ids: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ShadowInstance {
    pub bounds: [f32; 4],
    pub radii: [f32; 4],
    pub color: [f32; 4],
    pub params: [f32; 4],
    pub ids: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct SpriteInstance {
    pub bounds: [f32; 4],
    pub uv_rect: [f32; 4],
    pub color: [f32; 4],
    pub ids: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ImageUniform {
    pub bounds: [f32; 4],
    pub radii: [f32; 4],
    pub uv_affine0: [f32; 4],
    pub uv_affine1: [f32; 4],
    pub adj0: [f32; 4],
    pub adj1: [f32; 4],
    pub meta: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct LineInstance {
    pub endpoints: [f32; 4],
    pub color: [f32; 4],
    pub params: [f32; 4],
    pub ids: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct PathUniform {
    pub color: [f32; 4],
    pub bounds: [f32; 4],
    pub grad_params: [f32; 4],
    pub paint_meta: [f32; 4],
    pub ids: [u32; 4],
}

/// Vertex layout for Tier-2 `VectorPathBatch` supporting both `4x MSAA` core
/// meshes (`aa_data = [0, 0, 0, 1]`) and `1px` screen-space analytical AA Fringe
/// meshes (`aa_data = [normal_x, normal_y, shift_px, coverage]`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct PathVertex {
    pub pos: [f32; 2],
    pub aa_data: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct MeshUniform {
    pub bounds: [f32; 4],
    pub radii: [f32; 4],
    pub meta: [f32; 4],
    pub ids: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct MeshVertex {
    pub local_pos: [f32; 2],
    pub color: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CompositeUniform {
    pub src_uv_offset: [f32; 2],
    pub src_uv_scale: [f32; 2],
    pub dst_uv_offset: [f32; 2],
    pub dst_uv_scale: [f32; 2],
    pub opacity: f32,
    pub mode: u32,
    pub _pad0: u32,
    pub _pad1: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct KawaseUniform {
    pub texel_offset: [f32; 2],
    pub uv_max: [f32; 2],
    pub uv_scale: [f32; 2],
    pub _pad: [f32; 2],
}

pub fn sdf_quad_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
        0 => Float32x4,
        1 => Float32x4,
        2 => Float32x4,
        3 => Float32x4,
        4 => Float32x4,
        5 => Float32x4,
        6 => Uint32x4,
    ];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<SdfQuadInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: ATTRS,
    }
}

pub fn shadow_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
        0 => Float32x4,
        1 => Float32x4,
        2 => Float32x4,
        3 => Float32x4,
        4 => Uint32x4,
    ];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<ShadowInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: ATTRS,
    }
}

pub fn sprite_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
        0 => Float32x4,
        1 => Float32x4,
        2 => Float32x4,
        3 => Uint32x4,
    ];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<SpriteInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: ATTRS,
    }
}

pub fn line_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
        0 => Float32x4,
        1 => Float32x4,
        2 => Float32x4,
        3 => Uint32x4,
    ];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<LineInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: ATTRS,
    }
}

pub fn path_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32x4,
    ];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<PathVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: ATTRS,
    }
}

pub fn mesh_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32x4,
    ];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<MeshVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: ATTRS,
    }
}
