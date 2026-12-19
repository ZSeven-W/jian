//! The round advances only on a real contact with the next cake.
//! Physics ticks, not screen frames, drive both flight and scoring.
use jian_ui::{physics3d::*, scene3d::*};

pub const STEPS: [(f32, f32); 7] = [
    (0., 0.),
    (4.2, -0.68),
    (9.4, 0.4),
    (13., -1.),
    (18.5, 0.5),
    (22.4, -1.3),
    (27.25, 0.),
];
pub const RADIUS: f32 = 1.13;
const FLOOR: f32 = 0.51;
const GRAVITY: f32 = 15.;
const SPEED: f32 = 6.2;
pub fn plate(i: usize) -> Vec3 {
    Vec3::new(STEPS[i].0, 0., STEPS[i].1)
}

pub struct Round {
    pub score: usize,
    pub perfect: usize,
    pub misses: usize,
    pub camera_x: f32,
    pub clock: f32,
    pub landed: f32,
    pub missed: f32,
    pub last_perfect: bool,
    sim: Physics3d,
    player: RigidBodyHandle,
    platforms: Vec<RigidBodyHandle>,
    start: Option<f32>,
    launch: Option<f32>,
    balance: f64,
}

impl Default for Round {
    fn default() -> Self {
        let mut sim = Physics3d::default();
        sim.gravity = Vec3::NEG_Y * GRAVITY;
        let platforms = (0..STEPS.len())
            .map(|i| {
                sim.insert(
                    RigidBodyBuilder::fixed()
                        .translation((plate(i) - Vec3::Y * 0.25).to_array().into()),
                    ColliderBuilder::cylinder(0.25, RADIUS).friction(0.7),
                )
            })
            .collect();
        let player = sim.insert(
            RigidBodyBuilder::dynamic()
                .translation([0., FLOOR, 0.].into())
                .lock_rotations()
                .ccd_enabled(true)
                .can_sleep(false),
            ColliderBuilder::capsule_y(0.26, 0.25).friction(0.).mass(1.),
        );
        sim.step();
        Self {
            score: 0,
            perfect: 0,
            misses: 0,
            camera_x: 2.1,
            clock: 0.,
            landed: -9.,
            missed: -9.,
            last_perfect: false,
            sim,
            player,
            platforms,
            start: None,
            launch: None,
            balance: 0.,
        }
    }
}
impl Round {
    pub fn finished(&self) -> bool {
        self.score + 1 == STEPS.len()
    }
    pub fn airborne(&self) -> bool {
        self.launch.is_some()
    }
    pub fn charging(&self) -> bool {
        self.start.is_some()
    }
    pub fn feet(&self) -> Vec3 {
        self.sim.transform(self.player).unwrap().w_axis.truncate() - Vec3::Y * FLOOR
    }
    pub fn begin(&mut self) {
        if !self.airborne() && !self.finished() && !self.charging() {
            self.start = Some(self.clock);
        }
    }
    pub fn cancel(&mut self) {
        self.start = None;
    }
    pub fn charge(&self) -> f32 {
        self.start.map_or(0., |t| {
            1. - (((self.clock - t) / 1.15).rem_euclid(2.) - 1.).abs()
        })
    }
    pub fn goal(&self) -> f32 {
        if self.finished() {
            return 0.;
        }
        (plate(self.score + 1) - self.feet()).with_y(0.).length() / 7.
    }
    fn velocity(&self) -> Vec3 {
        let dir = (plate(self.score + 1) - self.feet())
            .with_y(0.)
            .normalize_or_zero();
        dir * (7. * self.charge() * GRAVITY / (2. * SPEED)) + Vec3::Y * SPEED
    }
    pub fn guide(&self, t: f32) -> Vec3 {
        let seconds = t * (2. * SPEED / GRAVITY);
        self.feet() + self.velocity() * seconds - Vec3::Y * (0.5 * GRAVITY * seconds * seconds)
    }
    pub fn release(&mut self) {
        if self.start.is_none() {
            return;
        }
        let v = self.velocity();
        self.start = None;
        self.sim.bodies[self.player].set_linvel([0.; 3].into(), true);
        self.sim.impulse(self.player, v);
        self.launch = Some(self.clock);
    }
    fn rest(&mut self, spot: Vec3) {
        let body = &mut self.sim.bodies[self.player];
        body.set_translation((spot.with_y(FLOOR)).to_array().into(), true);
        body.set_linvel([0.; 3].into(), true);
        self.launch = None;
    }
    pub fn advance(&mut self, dt: f32) {
        self.balance += dt.clamp(0., 0.25) as f64 * 120.;
        while self.balance >= 1. {
            self.balance -= 1.;
            self.clock += 1. / 120.;
            self.sim.step();
            if let Some(start) = self.launch {
                let p = self.feet();
                let next = self.score + 1;
                let error = (p - plate(next)).with_y(0.).length();
                if self.clock - start > 0.5
                    && p.y > -0.05
                    && error <= RADIUS
                    && self.sim.touching(self.player, self.platforms[next])
                {
                    self.score = next;
                    self.last_perfect = error < 0.34;
                    self.perfect += usize::from(self.last_perfect);
                    self.landed = self.clock;
                    self.rest(p);
                } else if p.y < -2.5
                    || self.clock - start > 1.6
                    || (self.clock - start > 0.5
                        && self.sim.touching(self.player, self.platforms[self.score]))
                {
                    self.missed = self.clock;
                    self.misses += 1;
                    self.rest(plate(self.score));
                }
            }
            let target = if self.finished() {
                plate(self.score).x
            } else {
                (self.feet().x + plate(self.score + 1).x) * 0.5
            };
            self.camera_x += (target - self.camera_x) * 0.066;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn miss_retry_then_win_by_contact() {
        let mut game = Round::default();
        game.begin();
        game.advance(0.08);
        game.release();
        for _ in 0..90 {
            game.advance(1. / 60.);
        }
        assert_eq!((game.score, game.misses), (0, 1));
        for i in 1..STEPS.len() {
            game.begin();
            for _ in 0..150 {
                if game.charge() >= game.goal() {
                    break;
                }
                game.advance(1. / 120.);
            }
            game.release();
            for _ in 0..90 {
                game.advance(1. / 60.);
            }
            assert_eq!(game.score, i);
        }
        assert!(game.finished());
        assert_eq!(game.perfect, STEPS.len() - 1);
    }
}
