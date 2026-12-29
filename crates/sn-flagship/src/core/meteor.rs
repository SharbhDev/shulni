//! Pure-Rust 3D Neon Vector Meteor Field (`gid = 21`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_BRUSHED_STEEL, MAT_CARBON, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame,
    ShockRing, Spark, emit_sparks, pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, MeteorMutator, WorldPack};
use core::f32::consts::TAU;

const HALF_W: f32 = 8.4;
const HALF_H: f32 = 6.2;
const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const MAX_SPEED: f32 = 8.8;
const MAX_METEORS: usize = 40;
const MAX_SPARKS: usize = 72;
const MAX_RINGS: usize = 12;

#[derive(Clone, Copy)]
struct Meteor {
    x: f32,
    z: f32,
    vx: f32,
    vz: f32,
    rot: f32,
    vrot: f32,
    tier: u8, // 3=large, 2=medium, 1=small
}

#[derive(Clone, Copy)]
struct Bolt {
    x: f32,
    z: f32,
    vx: f32,
    vz: f32,
    ttl: f32,
    friendly: bool,
    pierce: bool,
}

#[derive(Clone, Copy)]
struct Saucer {
    x: f32,
    z: f32,
    dir: f32,
    fire_cd: f32,
}

fn wrap(v: f32, limit: f32) -> f32 {
    if v > limit {
        v - 2.0 * limit
    } else if v < -limit {
        v + 2.0 * limit
    } else {
        v
    }
}

fn meteor_radius(tier: u8) -> f32 {
    match tier {
        3 => 1.05,
        2 => 0.68,
        _ => 0.38,
    }
}

fn meteor_score(tier: u8) -> i64 {
    match tier {
        3 => 50,
        2 => 100,
        _ => 150,
    }
}

/// Deterministic pure-Rust 3D Neon Vector Meteor Field simulation.
pub struct MeteorGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    stage: u8,
    rng: SplitMix64,
    time_s: f32,
    px: f32,
    pz: f32,
    vx: f32,
    vz: f32,
    yaw: f32,
    fire_cd: f32,
    saucer_cd: f32,
    saucer: Option<Saucer>,
    meteors: Vec<Meteor>,
    bolts: Vec<Bolt>,
    lives: i32,
    score: i64,
    charge: f32,
    mut_t: f32,
    shield_t: f32,
    flash_t: f32,
    thrusting: bool,
    last_actions: u32,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
    game_over: bool,
    victory: bool,
    cvd_safe: bool,
    reduced_motion: bool,
    caption: &'static str,
}

impl<W: WorldPack> MeteorGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, flags: u32) -> Self {
        let s = stage % MAX_STAGE;
        let seed =
            (u64::from(utc_day) << 16) ^ (u64::from(s) * 0x9E37_79B9_7F4A_7C15) ^ 0x4D45_5431;
        let mut rng = SplitMix64::new(seed);
        let count = 4 + 2 * usize::from(s);
        let mut meteors = Vec::with_capacity(MAX_METEORS);
        for _ in 0..count {
            let mut x = (rng.next_f32() * 2.0 - 1.0) * (HALF_W - 0.8);
            let mut z = (rng.next_f32() * 2.0 - 1.0) * (HALF_H - 0.8);
            if x.hypot(z) < 3.2 {
                x = if x >= 0.0 {
                    HALF_W - 1.6
                } else {
                    -HALF_W + 1.6
                };
                z = if z >= 0.0 {
                    HALF_H - 1.2
                } else {
                    -HALF_H + 1.2
                };
            }
            let ang = rng.next_f32() * TAU;
            let spd = 1.4 + rng.next_f32() * (1.2 + f32::from(s) * 0.4);
            let (sa, ca) = ang.sin_cos();
            meteors.push(Meteor {
                x,
                z,
                vx: sa * spd,
                vz: ca * spd,
                rot: rng.next_f32() * TAU,
                vrot: (rng.next_f32() * 2.0 - 1.0) * 1.4,
                tier: 3,
            });
        }
        Self {
            world,
            utc_day,
            stage: s,
            rng,
            time_s: 0.0,
            px: 0.0,
            pz: 0.0,
            vx: 0.0,
            vz: 0.0,
            yaw: 0.0,
            fire_cd: 0.0,
            saucer_cd: 8.5,
            saucer: None,
            meteors,
            bolts: Vec::with_capacity(32),
            lives: START_LIVES,
            score: 0,
            charge: 100.0,
            mut_t: 0.0,
            shield_t: 1.5,
            flash_t: 0.0,
            thrusting: false,
            last_actions: 0,
            sparks: Vec::with_capacity(MAX_SPARKS),
            rings: Vec::with_capacity(MAX_RINGS),
            game_over: false,
            victory: false,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            caption: world.meteor_caption_start(),
        }
    }

    pub fn active_bolts(&self) -> usize {
        self.bolts.len()
    }

    pub fn meteor_count(&self) -> usize {
        self.meteors.len()
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0
    }

    pub fn score(&self) -> i64 {
        self.score
    }

    fn fire(&mut self, audio: &mut Vec<u8>) {
        if self.fire_cd > 0.0 || self.bolts.iter().filter(|b| b.friendly).count() >= 12 {
            return;
        }
        let m = self.world.meteor_mutator();
        if self.mut_t > 0.0 && m == MeteorMutator::PrismSpread {
            for off in [-0.22_f32, 0.0, 0.22] {
                let (s, c) = (self.yaw + off).sin_cos();
                self.bolts.push(Bolt {
                    x: self.px + s * 0.72,
                    z: self.pz - c * 0.72,
                    vx: s * 16.5,
                    vz: -c * 16.5,
                    ttl: 1.15,
                    friendly: true,
                    pierce: false,
                });
            }
            self.fire_cd = 0.20;
        } else {
            let (s, c) = self.yaw.sin_cos();
            let pierce = self.mut_t > 0.0 && m == MeteorMutator::SlagNova;
            self.bolts.push(Bolt {
                x: self.px + s * 0.72,
                z: self.pz - c * 0.72,
                vx: s * (if pierce { 19.5 } else { 16.5 }),
                vz: -c * (if pierce { 19.5 } else { 16.5 }),
                ttl: 1.25,
                friendly: true,
                pierce,
            });
            self.fire_cd = 0.18;
        }
        audio.push(AudioCue::GemSwap as u8);
    }

    fn palette(&self) -> [[f32; 3]; 4] {
        let o = self.world.optics(self.cvd_safe);
        [o.primary, o.secondary, o.hazard, o.iso]
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.charge < 100.0 || self.mut_t > 0.0 {
            return;
        }
        let pal = self.palette();
        self.charge = 0.0;
        match self.world.meteor_mutator() {
            MeteorMutator::CedarPulse => {
                self.mut_t = 3.5;
                self.shield_t = self.shield_t.max(3.5);
                self.bolts.retain(|b| b.friendly);
                let mut kept = Vec::with_capacity(self.meteors.len());
                for m in core::mem::take(&mut self.meteors) {
                    if m.tier == 1 && (m.x - self.px).hypot(m.z - self.pz) < 4.8 {
                        self.score += meteor_score(1);
                        emit_sparks(
                            &mut self.sparks,
                            &mut self.rng,
                            self.reduced_motion,
                            MAX_SPARKS,
                            [m.x, 0.45, m.z],
                            pal[0],
                            6,
                        );
                    } else {
                        kept.push(m);
                    }
                }
                self.meteors = kept;
                self.caption = "Cedar Pulse active! Shards cleared and shield raised.";
            }
            MeteorMutator::SlagNova => {
                self.mut_t = 4.2;
                self.caption = "Slag Nova active! Piercing molten lance online.";
            }
            MeteorMutator::PrismSpread => {
                self.mut_t = 4.5;
                self.vx *= 0.5;
                self.vz *= 0.5;
                self.caption = "Prism Spread active! Triple-fan cannon and drift brake.";
            }
        }
        push_ring(
            &mut self.rings,
            [self.px, 0.45, self.pz],
            pal[0],
            MAX_RINGS,
            self.reduced_motion,
        );
        self.flash_t = 0.30;
        audio.push(AudioCue::BoardOn as u8);
    }

    fn hurt(&mut self, audio: &mut Vec<u8>) {
        if self.shield_t > 0.0 || self.game_over || self.victory {
            return;
        }
        self.lives -= 1;
        self.shield_t = 2.4;
        self.flash_t = 0.45;
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Hull destroyed! Press R or Restart to retry sector.";
            audio.push(AudioCue::Crash as u8);
        } else {
            self.px = 0.0;
            self.pz = 0.0;
            self.vx = 0.0;
            self.vz = 0.0;
            self.caption = "Hull impact! Emergency shield active.";
            audio.push(AudioCue::Stumble as u8);
        }
    }

    fn split_meteor(&mut self, m: Meteor, spawned: &mut Vec<Meteor>) {
        let pal = self.palette();
        self.score += meteor_score(m.tier);
        self.charge = (self.charge + 10.0).min(100.0);
        self.flash_t = 0.22;
        push_ring(
            &mut self.rings,
            [m.x, 0.45, m.z],
            pal[1],
            MAX_RINGS,
            self.reduced_motion,
        );
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [m.x, 0.45, m.z],
            pal[2],
            8,
        );
        if m.tier > 1 && self.meteors.len() + spawned.len() + 2 <= MAX_METEORS {
            let next_tier = m.tier - 1;
            let base = m.vz.atan2(m.vx);
            let spd = m.vx.hypot(m.vz).max(1.8) + 0.9;
            for delta in [-0.65_f32, 0.65] {
                let (sa, ca) = (base + delta).sin_cos();
                spawned.push(Meteor {
                    x: m.x,
                    z: m.z,
                    vx: ca * spd,
                    vz: sa * spd,
                    rot: self.rng.next_f32() * TAU,
                    vrot: (self.rng.next_f32() * 2.0 - 1.0) * 2.4,
                    tier: next_tier,
                });
            }
        }
    }

    fn step_saucer(&mut self, dt_s: f32) {
        if let Some(mut s) = self.saucer {
            s.x += s.dir * 3.8 * dt_s;
            s.fire_cd -= dt_s;
            if s.fire_cd <= 0.0 && self.bolts.len() < 28 {
                let dx = self.px - s.x;
                let dz = self.pz - s.z;
                let l = dx.hypot(dz).max(0.01);
                self.bolts.push(Bolt {
                    x: s.x,
                    z: s.z,
                    vx: (dx / l) * 7.8,
                    vz: (dz / l) * 7.8,
                    ttl: 1.9,
                    friendly: false,
                    pierce: false,
                });
                s.fire_cd = 1.65;
            }
            if s.x.abs() > HALF_W + 1.5 {
                self.saucer = None;
                self.saucer_cd = 10.0;
            } else {
                self.saucer = Some(s);
            }
        } else {
            self.saucer_cd -= dt_s;
            if self.saucer_cd <= 0.0 {
                let dir = if (self.rng.next_u64() & 1) == 0 {
                    1.0
                } else {
                    -1.0
                };
                let z = if (self.rng.next_u64() & 2) == 0 {
                    -4.4
                } else {
                    4.4
                };
                self.saucer = Some(Saucer {
                    x: -dir * (HALF_W + 1.1),
                    z,
                    dir,
                    fire_cd: 1.2,
                });
            }
        }
    }

    fn step_collisions(&mut self, audio: &mut Vec<u8>) {
        let pal = self.palette();
        let bolts = core::mem::take(&mut self.bolts);
        let mut next_b = Vec::with_capacity(bolts.len());
        let mut spawned = Vec::new();
        for b in bolts {
            if b.friendly {
                if let Some(s) = self.saucer
                    && (b.x - s.x).hypot(b.z - s.z) < 0.85
                {
                    self.saucer = None;
                    self.saucer_cd = 11.0;
                    self.score += 500;
                    self.charge = (self.charge + 35.0).min(100.0);
                    push_ring(
                        &mut self.rings,
                        [s.x, 0.55, s.z],
                        pal[1],
                        MAX_RINGS,
                        self.reduced_motion,
                    );
                    audio.push(AudioCue::SpecialBlast as u8);
                    if !b.pierce {
                        continue;
                    }
                }
                let mut hit = false;
                let mut idx = 0usize;
                while idx < self.meteors.len() {
                    let m = self.meteors[idx];
                    if (b.x - m.x).hypot(b.z - m.z) < meteor_radius(m.tier) + 0.18 {
                        let dead = self.meteors.swap_remove(idx);
                        self.split_meteor(dead, &mut spawned);
                        audio.push(AudioCue::Cascade as u8);
                        hit = true;
                        if !b.pierce {
                            break;
                        }
                    } else {
                        idx += 1;
                    }
                }
                if !hit || b.pierce {
                    next_b.push(b);
                }
            } else if (b.x - self.px).hypot(b.z - self.pz) < 0.55 {
                self.hurt(audio);
            } else {
                next_b.push(b);
            }
        }
        self.meteors.extend(spawned);
        self.bolts = next_b;

        for i in 0..self.meteors.len() {
            let m = self.meteors[i];
            if (m.x - self.px).hypot(m.z - self.pz) < meteor_radius(m.tier) + 0.34 {
                self.hurt(audio);
                break;
            }
        }
        if self.meteors.is_empty() && !self.game_over {
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.score += 1_000;
                self.caption = "Victory! All three meteor fields cleared.";
                audio.push(AudioCue::StageClear as u8);
            } else {
                let next_s = self.stage + 1;
                let keep_score = self.score;
                let keep_lives = self.lives;
                let flags = if self.cvd_safe { OPT_CVD_SAFE } else { 0 }
                    | if self.reduced_motion {
                        OPT_REDUCED_MOTION
                    } else {
                        0
                    };
                *self = Self::new(self.world, self.utc_day, next_s, flags);
                self.score = keep_score + 500;
                self.lives = keep_lives;
                audio.push(AudioCue::StageClear as u8);
            }
        }
    }
}

impl<W: WorldPack> FlagshipGame for MeteorGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        if (input.options & OPT_RESTART) != 0 {
            *self = Self::new(self.world, self.utc_day, self.stage, input.options);
            return;
        }
        let rising = input.actions & !self.last_actions;
        self.last_actions = input.actions;
        if (rising & IN_STAGE_NEXT) != 0 {
            *self = Self::new(
                self.world,
                self.utc_day,
                (self.stage + 1) % MAX_STAGE,
                input.options,
            );
            return;
        }
        if self.game_over || self.victory {
            return;
        }
        self.time_s += dt_s;
        self.fire_cd = (self.fire_cd - dt_s).max(0.0);
        self.mut_t = (self.mut_t - dt_s).max(0.0);
        self.shield_t = (self.shield_t - dt_s).max(0.0);
        self.flash_t = (self.flash_t - dt_s).max(0.0);
        step_sparks(&mut self.sparks, dt_s, 0.0);
        step_rings(&mut self.rings, dt_s, 0.45);

        if (input.actions & IN_LEFT) != 0 {
            self.yaw -= 3.8 * dt_s;
        }
        if (input.actions & IN_RIGHT) != 0 {
            self.yaw += 3.8 * dt_s;
        }
        self.thrusting = (input.actions & IN_JUMP) != 0;
        if self.thrusting {
            let (s, c) = self.yaw.sin_cos();
            self.vx += s * 11.5 * dt_s;
            self.vz -= c * 11.5 * dt_s;
        }
        let drag = if (input.actions & IN_ROLL) != 0 {
            0.90_f32
        } else {
            0.992_f32
        };
        self.vx *= drag;
        self.vz *= drag;
        let spd = self.vx.hypot(self.vz);
        if spd > MAX_SPEED {
            let k = MAX_SPEED / spd;
            self.vx *= k;
            self.vz *= k;
        }
        self.px = wrap(self.px + self.vx * dt_s, HALF_W);
        self.pz = wrap(self.pz + self.vz * dt_s, HALF_H);
        if (input.actions & IN_SWAP) != 0 {
            self.fire(audio);
        }
        if (rising & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }
        for m in &mut self.meteors {
            m.x = wrap(m.x + m.vx * dt_s, HALF_W);
            m.z = wrap(m.z + m.vz * dt_s, HALF_H);
            m.rot += m.vrot * dt_s;
        }
        for b in &mut self.bolts {
            b.x = wrap(b.x + b.vx * dt_s, HALF_W);
            b.z = wrap(b.z + b.vz * dt_s, HALF_H);
            b.ttl -= dt_s;
        }
        self.bolts.retain(|b| b.ttl > 0.0);
        self.step_saucer(dt_s);
        self.step_collisions(audio);
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.palette();
        frame.setup_top(self.time_s, 1.0, [0.0, 15.8, 7.6], [0.0, 0.0, 0.0], 0.60);
        frame.set_env(
            [0.014, 0.018, 0.042],
            0.014,
            self.world.runner_light(),
            [-0.35, 0.90, 0.30],
            0.18,
        );
        frame.ortho_light(
            [-11.0, 11.0, -9.0, 9.0, 0.5, 34.0],
            [-4.0, 15.0, 7.0],
            [0.0, 0.0, 0.0],
        );
        frame.set_fx(self.reduced_motion, self.flash_t * 0.38, false);
        frame.push_light([self.px, 1.4, self.pz], 7.5, pal[0], 1.6);
        if let Some(s) = self.saucer {
            frame.push_light([s.x, 1.6, s.z], 8.0, pal[1], 1.7);
        } else if let Some(m) = self.meteors.first() {
            frame.push_light([m.x, 1.6, m.z], 9.0, pal[2], 1.1);
        }
        for sx in [-HALF_W, HALF_W] {
            for sz in [-HALF_H, HALF_H] {
                frame.mat_trs(
                    MeshId::Ring,
                    [sx, 0.12, sz],
                    [0.52, 0.10, 0.52],
                    pal[0],
                    0.95,
                    MAT_ENERGY,
                );
            }
        }
        for m in &self.meteors {
            let r = meteor_radius(m.tier);
            match m.tier {
                3 => {
                    frame.mat_trrs(
                        MeshId::BevelCube,
                        [m.x, 0.45, m.z],
                        [m.rot * 0.7, m.rot, m.rot * 0.4],
                        [r * 1.15; 3],
                        [0.34, 0.38, 0.46],
                        0.12,
                        MAT_BRUSHED_STEEL,
                    );
                    frame.gem_trrs(
                        MeshId::OctaGem,
                        [m.x, 0.45, m.z],
                        [m.rot, -m.rot * 0.5, 0.0],
                        [r * 0.85; 3],
                        pal[2],
                        0.88,
                    );
                }
                2 => {
                    frame.gem_trrs(
                        MeshId::CutDiamond,
                        [m.x, 0.45, m.z],
                        [m.rot * 0.6, m.rot, 0.0],
                        [r * 1.25; 3],
                        pal[1],
                        0.92,
                    );
                }
                _ => {
                    frame.gem_trrs(
                        MeshId::StarFacet,
                        [m.x, 0.45, m.z],
                        [m.rot, m.rot * 1.2, 0.0],
                        [r * 1.45; 3],
                        pal[3],
                        0.95,
                    );
                }
            }
        }
        if let Some(s) = self.saucer {
            frame.mat_trrs(
                MeshId::Ring,
                [s.x, 0.52, s.z],
                [0.0, self.time_s * 3.0, 0.0],
                [0.95, 0.24, 0.95],
                pal[1],
                0.85,
                MAT_CHROME,
            );
            frame.mat_trs(
                MeshId::Orb,
                [s.x, 0.70, s.z],
                [0.38, 0.28, 0.38],
                pal[2],
                1.45,
                MAT_ENERGY,
            );
        }
        let (sy, cy) = self.yaw.sin_cos();
        frame.mat_trrs(
            MeshId::Starfighter,
            [self.px, 0.48, self.pz],
            [0.0, -self.yaw, 0.0],
            [0.56, 0.40, 0.66],
            if self.shield_t > 0.0 { pal[1] } else { pal[0] },
            if self.mut_t > 0.0 { 1.35 } else { 0.85 },
            MAT_CHROME,
        );
        frame.mat_trrs(
            MeshId::BevelCube,
            [self.px, 0.62, self.pz],
            [0.0, -self.yaw, 0.0],
            [0.20, 0.12, 0.34],
            [0.04, 0.06, 0.11],
            0.05,
            MAT_LACQUER,
        );
        frame.mat_trrs(
            MeshId::BevelCube,
            [self.px - sy * 0.34, 0.48, self.pz + cy * 0.34],
            [0.0, -self.yaw, 0.0],
            [0.14, 0.10, 0.18],
            pal[0],
            1.15,
            MAT_CARBON,
        );
        if self.thrusting && !self.reduced_motion {
            frame.streak_v3(
                [self.px - sy * 0.68, 0.48, self.pz + cy * 0.68],
                [-sy * 3.8, 0.0, cy * 3.8],
                0.15,
                pal[1],
                1.65,
            );
        }
        if self.shield_t > 0.0 || self.mut_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                [self.px, 0.48, self.pz],
                [1.05, 0.14, 1.05],
                pal[0],
                1.25,
                MAT_ENERGY,
            );
        }
        for b in &self.bolts {
            let bcol = if b.pierce {
                pal[1]
            } else if b.friendly {
                pal[0]
            } else {
                pal[2]
            };
            frame.mat_trs(
                MeshId::Orb,
                [b.x, 0.48, b.z],
                if b.pierce {
                    [0.20, 0.20, 0.40]
                } else {
                    [0.14; 3]
                },
                bcol,
                1.65,
                MAT_ENERGY,
            );
            if !self.reduced_motion {
                frame.streak_v3(
                    [b.x, 0.48, b.z],
                    [-b.vx * 0.05, 0.0, -b.vz * 0.05],
                    0.09,
                    bcol,
                    1.45,
                );
            }
        }
        frame.emit_rings(&self.rings, 0.45, 0.35, 2.2);
        frame.emit_streaks(&self.sparks, 0.09, 0.42, 1.5);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [
            self.game_over,
            self.victory,
            self.mut_t > 0.0,
            self.saucer.is_some(),
        ];
        let ex = format!(
            "Field {}/{MAX_STAGE} | Rocks {} | Lives {}",
            self.stage + 1,
            self.meteors.len(),
            self.lives
        );
        HudSnapshot::make(
            self.world.meteor_title(),
            self.utc_day,
            self.score,
            ("Field", i64::from(self.stage + 1)),
            ("Rocks", self.meteors.len() as i64),
            self.caption,
            f,
            ex,
        )
    }

    fn header_flags(&self) -> u32 {
        pack_header_flags(
            true,
            self.game_over,
            self.victory,
            self.reduced_motion,
            self.mut_t > 0.0,
            self.saucer.is_some(),
        )
    }
}
