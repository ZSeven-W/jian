//! Fixed-step Rapier simulation. Units are meters and seconds. The render
//! transform maps the collider's local frame to world space without scaling.
use crate::scene3d::{Mat4, Quat, Vec3};
pub use rapier3d as rapier;
use rapier3d::prelude::*;
pub use rapier3d::prelude::{ColliderBuilder, RigidBodyBuilder, RigidBodyHandle};

pub struct Physics3d {
    pub gravity: Vec3,
    pub bodies: RigidBodySet,
    pub colliders: ColliderSet,
    pub joints: ImpulseJointSet,
    pub multibody_joints: MultibodyJointSet,
    pub contacts: NarrowPhase,
    pub queries: QueryPipeline,
    pipeline: PhysicsPipeline,
    islands: IslandManager,
    broad: DefaultBroadPhase,
    ccd: CCDSolver,
    params: IntegrationParameters,
    accumulated: f64,
}

impl Default for Physics3d {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0., -9.81, 0.),
            bodies: RigidBodySet::new(),
            colliders: ColliderSet::new(),
            joints: ImpulseJointSet::new(),
            multibody_joints: MultibodyJointSet::new(),
            contacts: NarrowPhase::new(),
            queries: QueryPipeline::new(),
            pipeline: PhysicsPipeline::new(),
            islands: IslandManager::new(),
            broad: DefaultBroadPhase::new(),
            ccd: CCDSolver::new(),
            params: IntegrationParameters {
                dt: 1. / 120.,
                ..Default::default()
            },
            accumulated: 0.,
        }
    }
}

impl Physics3d {
    pub fn insert(&mut self, body: RigidBodyBuilder, shape: ColliderBuilder) -> RigidBodyHandle {
        let handle = self.bodies.insert(body.build());
        self.colliders
            .insert_with_parent(shape.build(), handle, &mut self.bodies);
        handle
    }

    pub fn remove(&mut self, h: RigidBodyHandle) -> bool {
        self.bodies
            .remove(
                h,
                &mut self.islands,
                &mut self.colliders,
                &mut self.joints,
                &mut self.multibody_joints,
                true,
            )
            .is_some()
    }

    pub fn transform(&self, h: RigidBodyHandle) -> Option<Mat4> {
        let p = self.bodies.get(h)?.position();
        let t = p.translation.vector;
        let q = p.rotation.quaternion();
        Some(Mat4::from_rotation_translation(
            Quat::from_xyzw(q.i, q.j, q.k, q.w),
            Vec3::new(t.x, t.y, t.z),
        ))
    }

    pub fn impulse(&mut self, h: RigidBodyHandle, impulse: Vec3) -> bool {
        let Some(body) = self.bodies.get_mut(h) else {
            return false;
        };
        if !body.is_dynamic() || !impulse.is_finite() {
            return false;
        }
        body.apply_impulse(impulse.to_array().into(), true);
        true
    }

    /// Check contacts and sensor overlaps after a simulation step.
    pub fn touching(&self, a: RigidBodyHandle, b: RigidBodyHandle) -> bool {
        let (Some(a), Some(b)) = (self.bodies.get(a), self.bodies.get(b)) else {
            return false;
        };
        a.colliders().iter().any(|&x| {
            b.colliders().iter().any(|&y| {
                self.contacts
                    .contact_pair(x, y)
                    .is_some_and(|c| c.has_any_active_contact)
                    || self.contacts.intersection_pair(x, y) == Some(true)
            })
        })
    }

    /// Step one physics tick. Use a known tick count for offline rendering.
    pub fn step(&mut self) {
        self.pipeline.step(
            &self.gravity.to_array().into(),
            &self.params,
            &mut self.islands,
            &mut self.broad,
            &mut self.contacts,
            &mut self.bodies,
            &mut self.colliders,
            &mut self.joints,
            &mut self.multibody_joints,
            &mut self.ccd,
            Some(&mut self.queries),
            &(),
            &(),
        );
    }

    /// Advance a wall-clock delta. Limit catch-up to 30 ticks after a long pause.
    pub fn advance(&mut self, seconds: f32) -> usize {
        if !seconds.is_finite() || seconds <= 0. {
            return 0;
        }
        self.accumulated += f64::from(seconds.min(0.25)) * 120.;
        let n = self.accumulated.floor() as usize;
        self.accumulated -= n as f64;
        for _ in 0..n {
            self.step();
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drop_contact_impulse_and_removal() {
        let mut sim = Physics3d::default();
        let ground = sim.insert(
            RigidBodyBuilder::fixed().translation([0., -0.5, 0.].into()),
            ColliderBuilder::cuboid(5., 0.5, 5.),
        );
        let ball = sim.insert(
            RigidBodyBuilder::dynamic()
                .translation([0., 2., 0.].into())
                .ccd_enabled(true),
            ColliderBuilder::ball(0.25).mass(1.),
        );
        assert_eq!(sim.advance(1. / 60.), 2);
        for _ in 0..180 {
            sim.step();
        }
        assert!(sim.touching(ground, ball));
        let y = sim.transform(ball).unwrap().w_axis.y;
        assert!((y - 0.25).abs() < 0.01);
        assert!(sim.impulse(ball, Vec3::Y * 4.));
        assert_eq!(sim.advance(1.), 30);
        assert!(sim.transform(ball).unwrap().w_axis.y > 0.8);
        assert!(!sim.touching(ground, ball));
        assert!(sim.remove(ball));
        assert!(sim.transform(ball).is_none());
    }
}
