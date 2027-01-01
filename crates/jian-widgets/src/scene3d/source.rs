//! Non-owning liveness handle for a mesh's shared geometry buffers.
use super::{Arc, Mesh3d, RadianceViews, VertexWeights};
use std::sync::Weak;

/// Non-owning liveness handle for a mesh's shared geometry buffers.
/// Mirrors [`super::Texture3d::source_handle`] so GPU caches can keep resident
/// geometry across camera cuts without preventing deallocation.
#[derive(Debug, Clone)]
pub struct MeshSource {
    positions: Weak<[[f32; 3]]>,
    indices: Weak<[u32]>,
    weights: Option<Weak<[VertexWeights]>>,
    uvs: Option<Weak<[[f32; 2]]>>,
    normals: Option<Weak<[[f32; 3]]>>,
    occlusion: Option<Weak<[f32]>>,
    colors: Option<Weak<[[u8; 4]]>>,
    radiance: Option<Weak<[[u8; 4]]>>,
    views: Option<Weak<[u8]>>,
}

impl MeshSource {
    /// True while every buffer defining this geometry still has an owner.
    pub fn is_alive(&self) -> bool {
        self.positions.strong_count() > 0
            && self.indices.strong_count() > 0
            && self.weights.as_ref().is_none_or(|w| w.strong_count() > 0)
            && self.uvs.as_ref().is_none_or(|w| w.strong_count() > 0)
            && self.normals.as_ref().is_none_or(|w| w.strong_count() > 0)
            && self.occlusion.as_ref().is_none_or(|w| w.strong_count() > 0)
            && self.colors.as_ref().is_none_or(|w| w.strong_count() > 0)
            && self.radiance.as_ref().is_none_or(|w| w.strong_count() > 0)
            && self.views.as_ref().is_none_or(|w| w.strong_count() > 0)
    }

    /// True while the shared index allocation still has an owner.
    pub fn indices_alive(&self) -> bool {
        self.indices.strong_count() > 0
    }

    /// Data pointer of the shared index allocation (stable while `self` lives).
    pub fn indices_ptr(&self) -> usize {
        self.indices.as_ptr().cast::<u32>() as usize
    }

    /// Extract the non-owning index handle for 1-frame retired buffer reuse.
    pub fn into_indices(self) -> Weak<[u32]> {
        self.indices
    }
}

impl Mesh3d {
    /// Non-owning handle to all shared geometry buffers that define this mesh's
    /// GPU representation, keeping allocation addresses unique while held.
    pub fn source_handle(&self) -> MeshSource {
        MeshSource {
            positions: Arc::downgrade(&self.positions),
            indices: Arc::downgrade(&self.indices),
            weights: self.gpu_pose.as_ref().map(|(w, _)| Arc::downgrade(w)),
            uvs: self.uvs.as_ref().map(Arc::downgrade),
            normals: self.normals.as_ref().map(Arc::downgrade),
            occlusion: self.occlusion.as_ref().map(Arc::downgrade),
            colors: self.colors.as_ref().map(Arc::downgrade),
            radiance: self.radiance.as_ref().map(Arc::downgrade),
            views: self.views.as_ref().map(RadianceViews::source_handle),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene3d::Mat4;

    #[test]
    fn mesh_source_tracks_clones_skinning_deformation_and_drop() {
        let base = Mesh3d::new(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![0, 1, 2],
        )
        .unwrap();
        let handle = base.source_handle();
        assert!(handle.is_alive());
        assert!(handle.indices_alive());
        assert_eq!(handle.indices_ptr(), base.indices().as_ptr() as usize);

        // GPU skin pose updates keep rest vertices and weight buffers shared.
        let mut rig = base
            .clone()
            .bind_skin(
                vec![VertexWeights::single(0); base.positions().len()].into(),
                1,
            )
            .unwrap();
        let rig_handle = rig.source_handle();
        rig.pose_skin(&[Mat4::from_translation(glam::Vec3::X)])
            .unwrap();
        assert!(rig_handle.is_alive());

        // CPU deformation replaces positions while preserving the index buffer.
        let deformed = base
            .clone()
            .with_positions(base.positions().to_vec())
            .unwrap();
        drop(base);
        drop(rig);
        assert!(!rig_handle.is_alive());
        assert!(!handle.is_alive());
        assert!(handle.indices_alive());
        assert_eq!(handle.indices_ptr(), deformed.indices().as_ptr() as usize);

        drop(deformed);
        assert!(!handle.indices_alive());
    }
}
