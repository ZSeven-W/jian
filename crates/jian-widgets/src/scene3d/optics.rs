use super::Mesh3d;

/// Optional surface lighting models. The discriminant is part of the
/// per-instance GPU record, not of the vertex or texture format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum SurfaceOptics {
    #[default]
    Standard = 0,
    Patent = 1,
    Sheer = 2,
    /// The V axis of the surface parameterization runs from root to tip.
    Hair = 3,
    /// Dielectric pearl with an angle-dependent body tint.
    Nacre = 4,
}

impl Mesh3d {
    pub fn with_optics(mut self, optics: SurfaceOptics) -> Self {
        self.optics = optics;
        self
    }

    /// On an explicitly layered material, draw fully covered texels with depth
    /// before blending the softer edges. The texture cutoff selects the core.
    pub fn with_alpha_core(mut self, enabled: bool) -> Self {
        self.alpha_core = enabled;
        self
    }

    pub fn alpha_core(&self) -> bool {
        self.alpha_core
    }

    pub fn optics(&self) -> SurfaceOptics {
        self.optics
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alpha_core_is_an_instance_local_option() {
        let base = Mesh3d::new(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![0, 1, 2],
        )
        .unwrap();
        let dense = base.clone().with_alpha_core(true);
        assert!(dense.alpha_core());
        assert!(!base.alpha_core());
        assert_eq!(dense.positions().as_ptr(), base.positions().as_ptr());
        assert!(!dense.with_alpha_core(false).alpha_core());
    }
    #[test]
    fn optics_are_instance_local_and_do_not_rebuild_geometry() {
        let base = Mesh3d::new(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![0, 1, 2],
        )
        .unwrap();
        for opt in [
            SurfaceOptics::Patent,
            SurfaceOptics::Sheer,
            SurfaceOptics::Hair,
            SurfaceOptics::Nacre,
        ] {
            let alt = base.clone().with_optics(opt);
            assert_eq!(alt.optics(), opt);
            assert_eq!(alt.positions().as_ptr(), base.positions().as_ptr());
            assert_eq!(base.optics(), SurfaceOptics::Standard);
        }
    }
}
