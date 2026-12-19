//! A camera-relative 3D platformer. Every landing comes from a Rapier contact.
//! The player can explore the archipelago in any order.
use jian_ui::{physics3d::*, scene3d::*};
use std::f32::consts::TAU;

pub const ISLANDS: [(f32, f32, f32, f32); 7] = [
    (0., 0., 0., 3.85),
    (-1.35, 0.58, -6.94, 2.24),
    (5.15, 1.12, -5.84, 2.65),
    (7.25, 0.38, 0.95, 2.28),
    (-6.82, 0.55, -0.12, 2.17),
    (-7.57, 1.38, -6.45, 2.67),
    (0.4, 2.03, -12.42, 3.08),
];
pub const COUNT: usize = ISLANDS.len() - 1;
pub const GATE: [(f32, f32); 2] = [(-2.08, -1.79), (1.77, -1.79)];
const FOOT: f32 = 0.59;
const DT: f32 = 1. / 120.;

pub fn plate(i: usize) -> Vec3 {
    let (x, y, z, _) = ISLANDS[i];
    Vec3::new(x, y, z)
}
pub fn prize(i: usize) -> Vec3 {
    let offset = [
        (0., 0.),
        (0., 0.2),
        (-0.5, 0.32),
        (0.3, -0.23),
        (0., 0.),
        (0.35, 0.52),
        (-0.3, 0.82),
    ][i];
    plate(i) + Vec3::new(offset.0, 0., offset.1)
}
pub fn radius(i: usize) -> f32 {
    ISLANDS[i].3
}
/// Position and radius of solid scenery, shared by rendering and collision.
pub const PROPS: [(usize, f32, f32, f32); 11] = [
    (0, -2.56, 1.48, 0.16),
    (0, 2.60, 1.64, 0.18),
    (0, 3.11, 0.83, 0.11),
    (1, -1.27, -0.72, 0.14),
    (2, 1.22, -0.94, 0.32),
    (2, 1.67, 0.74, 0.16),
    (3, 1.09, 1.09, 0.22),
    (4, -1.20, 0.91, 0.17),
    (5, -1.13, -0.86, 0.73),
    (5, -1.45, 0.66, 0.16),
    (6, 0., -1.23, 1.10),
];

pub struct Round {
    pub collected: [bool; COUNT + 1],
    pub clock: f32,
    pub landed: f32,
    pub missed: f32,
    pub misses: usize,
    pub last_star: Option<(Vec3, f32)>,
    pub facing: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub moving: bool,
    pub checkpoint: usize,
    follow: Vec3,
    sim: Physics3d,
    player: RigidBodyHandle,
    platforms: Vec<RigidBodyHandle>,
    input: [bool; 6],
    jump_held: bool,
    jump_buffer: f32,
    grace: f32,
    extra: bool,
    on_ground: bool,
    balance: f64,
}
impl Default for Round {
    fn default() -> Self {
        let mut sim = Physics3d::default();
        sim.gravity = Vec3::NEG_Y * 16.;
        let platforms = (0..ISLANDS.len())
            .map(|i| {
                let h = radius(i) * 0.36;
                sim.insert(
                    RigidBodyBuilder::fixed()
                        .translation((plate(i) - Vec3::Y * h).to_array().into()),
                    ColliderBuilder::cylinder(h, radius(i)).friction(0.),
                )
            })
            .collect();
        for (i, x, z, r) in PROPS.into_iter().chain(GATE.map(|(x, z)| (0, x, z, 0.39))) {
            let h = if r > 0.35 { 1.32 } else { 0.62 };
            sim.insert(
                RigidBodyBuilder::fixed()
                    .translation((plate(i) + Vec3::new(x, h, z)).to_array().into()),
                ColliderBuilder::cylinder(h, r),
            );
        }
        let start = Vec3::new(0., 0., 1.28);
        let player = sim.insert(
            RigidBodyBuilder::dynamic()
                .translation((start + Vec3::Y * FOOT).to_array().into())
                .lock_rotations()
                .ccd_enabled(true)
                .can_sleep(false),
            ColliderBuilder::capsule_y(FOOT - 0.285, 0.285)
                .mass(1.)
                .friction(0.),
        );
        sim.step();
        Self {
            collected: [false; COUNT + 1],
            clock: 0.,
            landed: -8.,
            missed: -8.,
            misses: 0,
            last_star: None,
            facing: 0.45,
            yaw: 0.18,
            pitch: 0.33,
            zoom: 7.18,
            moving: false,
            checkpoint: 0,
            follow: start,
            sim,
            player,
            platforms,
            input: [false; 6],
            jump_held: false,
            jump_buffer: 0.,
            grace: 0.1,
            extra: true,
            on_ground: true,
            balance: 0.,
        }
    }
}
impl Round {
    pub fn score(&self) -> usize {
        self.collected.iter().filter(|c| **c).count()
    }
    pub fn finished(&self) -> bool {
        self.score() == COUNT
    }
    pub fn airborne(&self) -> bool {
        !self.on_ground
    }
    pub fn feet(&self) -> Vec3 {
        self.sim.transform(self.player).unwrap().w_axis.truncate() - Vec3::Y * FOOT
    }
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw = (self.yaw - dx * 0.006).rem_euclid(TAU);
        self.pitch = (self.pitch + dy * 0.005).clamp(0.06, 1.35);
    }
    pub fn zoom_by(&mut self, delta: f32) {
        self.zoom = (self.zoom * (delta * 0.0016).exp()).clamp(3.9, 13.5);
    }
    pub fn camera(&self, aspect: f32) -> Camera3d {
        let (s, c) = self.yaw.sin_cos();
        let (v, h) = self.pitch.sin_cos();
        let dir = Vec3::new(h * s, v, h * c);
        let target = self.follow + Vec3::new(-s * 0.82, 1.17, -c * 0.82);
        let mut dist = self.zoom * (1.33 / aspect).max(1.);
        // Keep the camera in front of obstacles between the player and the eye.
        use rapier::prelude::{QueryFilter, Ray};
        let ray = Ray::new(target.to_array().into(), dir.to_array().into());
        if let Some((_, d)) = self.sim.queries.cast_ray(
            &self.sim.bodies,
            &self.sim.colliders,
            &ray,
            dist,
            true,
            QueryFilter::only_fixed(),
        ) {
            if d > 1.7 {
                dist = (d - 0.25).max(1.7);
            }
        }
        Camera3d {
            eye: target + dir * dist,
            target,
            fov_y: 51_f32.to_radians(),
            ..Default::default()
        }
    }
    pub fn key(&mut self, code: &str, down: bool) {
        let i = match code {
            "w" | "up" => 0,
            "s" | "down" => 1,
            "a" | "left" => 2,
            "d" | "right" => 3,
            "q" => 4,
            "e" => 5,
            "space" => {
                if down && !self.jump_held {
                    self.jump_buffer = 0.125;
                }
                self.jump_held = down;
                return;
            }
            "r" if down => {
                self.recover(false);
                return;
            }
            "v" if down => {
                self.yaw = self.facing + std::f32::consts::PI;
                self.pitch = 0.41;
                self.zoom = 6.55;
                return;
            }
            _ => return,
        };
        self.input[i] = down;
    }
    pub fn cancel(&mut self) {
        self.input.fill(false);
        self.jump_held = false;
        self.jump_buffer = 0.;
    }
    fn recover(&mut self, miss: bool) {
        let p = plate(self.checkpoint) + Vec3::Y * (FOOT + 0.03);
        let body = &mut self.sim.bodies[self.player];
        body.set_translation(p.to_array().into(), true);
        body.set_linvel([0.; 3].into(), true);
        self.follow = p - Vec3::Y * FOOT;
        self.on_ground = true;
        self.extra = true;
        self.grace = 0.12;
        self.jump_buffer = 0.;
        if miss {
            self.missed = self.clock;
            self.misses += 1;
        }
    }
    pub fn advance(&mut self, dt: f32) {
        self.balance += dt.clamp(0., 0.25) as f64 * 120.;
        while self.balance >= 1. {
            self.balance -= 1.;
            self.step();
        }
    }
    fn step(&mut self) {
        self.clock += DT;
        let held = |i: usize| f32::from(self.input[i]);
        self.yaw = (self.yaw + DT * 2.25 * (held(4) - held(5))).rem_euclid(TAU);
        let local = Vec3::new(held(3) - held(2), 0., held(1) - held(0)).normalize_or_zero();
        let dir = Quat::from_rotation_y(self.yaw) * local;
        self.moving = dir.length_squared() > 0.1;
        if self.moving {
            let delta = dir.x.atan2(dir.z) - self.facing;
            self.facing += delta.sin().atan2(delta.cos()) * 0.19;
        }
        let body = &mut self.sim.bodies[self.player];
        let v = *body.linvel();
        let mut velocity = Vec3::new(v.x, v.y, v.z);
        let movement = (dir * 5.7 - velocity.with_y(0.)).clamp_length_max(if self.on_ground {
            0.5
        } else {
            0.25
        });
        velocity += movement;
        if self.jump_buffer > 0. && (self.grace > 0. || self.extra) {
            velocity.y = if self.grace > 0. {
                7.65
            } else {
                self.extra = false;
                6.62
            };
            self.jump_buffer = 0.;
            self.grace = 0.;
            self.on_ground = false;
        }
        self.jump_buffer -= DT;
        self.grace -= DT;
        body.set_linvel(velocity.to_array().into(), true);
        self.sim.step();
        let feet = self.feet();
        if feet.y < -3.7 {
            self.recover(true);
            return;
        }
        let ground = self
            .platforms
            .iter()
            .enumerate()
            .find(|(i, h)| {
                let d = feet - plate(*i);
                d.y.abs() < 0.055
                    && d.with_y(0.).length() <= radius(*i) + 0.07
                    && self.sim.bodies[self.player].linvel().y < 0.3
                    && self.sim.touching(self.player, **h)
            })
            .map(|(i, _)| i);
        if let Some(i) = ground {
            if !self.on_ground {
                self.landed = self.clock;
            }
            self.checkpoint = i;
            self.grace = 0.105;
            self.extra = true;
        }
        self.on_ground = ground.is_some();
        for i in 1..ISLANDS.len() {
            let d = feet - prize(i);
            if !self.collected[i] && d.with_y(0.).length() < 0.91 && (-0.4..1.45).contains(&d.y) {
                self.collected[i] = true;
                self.last_star = Some((prize(i), self.clock));
            }
        }
        let factor = if self.on_ground { 0.12 } else { 0.040 };
        self.follow += (feet - self.follow) * Vec3::new(0.14, factor, 0.14);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reach_every_star_with_real_movement_contacts_and_double_jumps() {
        let mut g = Round::default();
        // Move with the same keys as the desktop player. Neither teleport
        // nor award scores in this test. Visit two branches from the hub.
        for i in [1, 5, 4, 0, 3, 2, 6] {
            let target = prize(i);
            let d = target - g.feet();
            g.orbit((g.yaw - (-d.x).atan2(-d.z)) / 0.006, 0.);
            g.key("w", true);
            for tick in 0..270 {
                let remain = (target - g.feet()).with_y(0.).length();
                if remain < 0.57 {
                    g.key("w", false);
                }
                if matches!(tick, 18 | 81) {
                    g.key("space", true);
                }
                if matches!(tick, 20 | 83) {
                    g.key("space", false);
                }
                g.advance(DT);
            }
            assert_eq!(
                g.checkpoint,
                i,
                "feet {:?}, target {target:?}, misses {}",
                g.feet(),
                g.misses
            );
            assert!(i == 0 || g.collected[i]);
        }
        assert!(g.finished());
        assert_eq!(g.misses, 0);
        assert_eq!(g.score(), COUNT);
    }

    #[test]
    fn fall_and_return_to_checkpoint() {
        let mut g = Round::default();
        g.key("s", true);
        for _ in 0..180 {
            g.advance(DT);
            if g.misses > 0 {
                break;
            }
        }
        g.cancel();
        assert_eq!(g.misses, 1);
        assert!((g.feet() - plate(0)).length() < 0.2);
    }
}
