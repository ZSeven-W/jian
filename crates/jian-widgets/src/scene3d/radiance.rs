//! View-major RGBA captures. Alpha is confidence in the measured color.
//! Selecting a neighboring pair changes only offsets and instance parameters.
use super::{Arc, Mesh3d};

#[derive(Debug, Clone, PartialEq)]
pub struct RadianceViews {
    samples: Arc<[u8]>,
    offsets: [u64; 2],
    fraction: f32,
    weight: f32,
}

impl RadianceViews {
    pub fn samples(&self) -> &[u8] {
        &self.samples
    }
    pub fn offsets(&self) -> [u64; 2] {
        self.offsets
    }
    pub fn blend(&self) -> [f32; 2] {
        [self.fraction, self.weight]
    }
    pub fn source_handle(&self) -> std::sync::Weak<[u8]> {
        Arc::downgrade(&self.samples)
    }
}

impl Mesh3d {
    /// Bind a circular sequence of views. Each view is one RGBA8 sample per
    /// vertex, in vertex order. The second view wraps past the last view.
    pub fn with_radiance_views(
        mut self,
        samples: Arc<[u8]>,
        first: usize,
        fraction: f32,
        weight: f32,
    ) -> Result<Self, &'static str> {
        let stride = self.positions.len() * 4;
        let count = samples.len() / stride;
        if count < 2
            || !samples.len().is_multiple_of(stride)
            || first >= count
            || !(0.0..=1.).contains(&fraction)
            || !(0.0..=1.).contains(&weight)
        {
            return Err("invalid radiance views or blend");
        }
        self.radiance = None;
        self.views = Some(RadianceViews {
            samples,
            offsets: [
                (first * stride) as u64,
                ((first + 1) % count * stride) as u64,
            ],
            fraction,
            weight,
        });
        Ok(self)
    }

    pub fn radiance_views(&self) -> Option<&RadianceViews> {
        self.views.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn views_share_storage_wrap_validate_and_replace_static_samples() {
        let mesh = Mesh3d::cube();
        let n = mesh.positions().len();
        let data: Arc<[u8]> = vec![0; n * 12].into();
        let bind = |i, t| mesh.clone().with_radiance_views(data.clone(), i, t, 1.);
        assert!(bind(3, 0.).is_err());
        assert!(bind(0, f32::NAN).is_err());
        assert!(mesh
            .clone()
            .with_radiance_views(vec![0; n * 8 - 1].into(), 0, 0., 1.)
            .is_err());
        let lit = bind(2, 0.25).unwrap();
        let views = lit.radiance_views().unwrap();
        assert_eq!(views.offsets(), [(n * 8) as u64, 0]);
        assert!(std::ptr::eq(views.samples(), &*data));
        assert_eq!(views.blend(), [0.25, 1.]);
        let flat = lit.with_radiance(vec![[255; 4]; n]).unwrap();
        assert!(flat.radiance_views().is_none());
        assert!(flat
            .with_radiance_views(data, 0, 0., 1.)
            .unwrap()
            .radiance()
            .is_none());
    }
}
