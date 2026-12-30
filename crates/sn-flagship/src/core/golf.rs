//! Pure-Rust 3D Isometric Mini-Golf (`gid = 8`) across the Sharbh Trinity.

use crate::core::math::{SplitMix64, Vec3};
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_ASPHALT_WET, MAT_BRUSHED_STEEL, MAT_CHROME, MAT_ENERGY,
    MAT_FELT, MAT_GOLF_BALL, MAT_LACQUER, ParticleDraw, SceneFrame, ShockRing, pack_header_flags,
    push_ring, step_rings,
};
use crate::core::sim::{FlagshipGame, GolfMutator, WorldPack};
use core::f32::consts::{FRAC_PI_2, TAU};

const GX: f32 = 7.6;
const GZ: f32 = 4.6;
const BALL_R: f32 = 0.24;
const CUP_R: f32 = 0.58;
const MAX_HOLES: i32 = 3;
const MAX_PARTICLES: usize = 64;

#[derive(Debug, Clone, Copy)]
struct Block {
    cx: f32,
    cz: f32,
    hx: f32,
    hz: f32,
}

#[derive(Debug, Clone, Copy)]
struct HoleDef {
    sx: f32,
    sz: f32,
    hx: f32,
    hz: f32,
    par: i32,
    blocks: [Block; 3],
    block_n: usize,
    gate_cx: f32,
    gate_cz: f32,
    gate_span: f32,
    gate_spd: f32,
    boost_x: f32,
    boost_z: f32,
    boost_dir_x: f32,
    boost_dir_z: f32,
    bmp: [(f32, f32); 2],
    p1: (f32, f32),
    p2: (f32, f32),
}

const fn blk(cx: f32, cz: f32, hx: f32, hz: f32) -> Block {
    Block { cx, cz, hx, hz }
}

const ZERO_BLK: Block = blk(0.0, 0.0, 0.0, 0.0);

fn build_hole(stage: u8, hole: i32) -> HoleDef {
    let idx = (usize::from(stage % 3) + (hole - 1).max(0) as usize) % 3;
    match idx {
        0 => HoleDef {
            sx: -5.4,
            sz: 0.0,
            hx: 5.4,
            hz: 0.0,
            par: 2,
            blocks: [blk(0.0, 0.0, 0.55, 1.55), ZERO_BLK, ZERO_BLK],
            block_n: 1,
            gate_cx: 2.6,
            gate_cz: 0.0,
            gate_span: 2.2,
            gate_spd: 1.5,
            boost_x: -2.0,
            boost_z: -2.4,
            boost_dir_x: 1.0,
            boost_dir_z: 0.0,
            bmp: [(-1.8, 2.2), (4.0, -2.5)],
            p1: (-2.5, -2.4),
            p2: (4.2, 2.5),
        },
        1 => HoleDef {
            sx: -5.8,
            sz: 2.5,
            hx: 5.6,
            hz: -2.4,
            par: 3,
            blocks: [
                blk(-1.8, 0.2, 0.55, 2.0),
                blk(2.0, -0.4, 0.55, 2.0),
                ZERO_BLK,
            ],
            block_n: 2,
            gate_cx: 0.1,
            gate_cz: 0.0,
            gate_span: 2.4,
            gate_spd: 1.9,
            boost_x: 0.1,
            boost_z: 2.6,
            boost_dir_x: 1.0,
            boost_dir_z: -0.35,
            bmp: [(0.1, -2.3), (4.0, 1.8)],
            p1: (-4.1, -2.2),
            p2: (3.9, 2.1),
        },
        _ => HoleDef {
            sx: -5.8,
            sz: -2.4,
            hx: 5.8,
            hz: 2.2,
            par: 4,
            blocks: [
                blk(-2.4, -1.6, 0.55, 1.4),
                blk(0.0, 1.6, 0.55, 1.4),
                blk(2.6, -1.2, 0.55, 1.6),
            ],
            block_n: 3,
            gate_cx: 1.3,
            gate_cz: 0.0,
            gate_span: 2.0,
            gate_spd: 2.2,
            boost_x: -1.2,
            boost_z: 2.8,
            boost_dir_x: 1.0,
            boost_dir_z: 0.0,
            bmp: [(-1.0, -2.4), (3.8, -2.2)],
            p1: (-4.0, 2.3),
            p2: (4.2, -1.6),
        },
    }
}

/// Deterministic pure-Rust 3D Isometric Mini-Golf simulation.
pub struct GolfGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    stage: u8,
    rng: SplitMix64,
    time_s: f32,
    hole: i32,
    def: HoleDef,
    bx: f32,
    bz: f32,
    vx: f32,
    vz: f32,
    roll_x: f32,
    roll_z: f32,
    swing_t: f32,
    aim_yaw: f32,
    power: f32,
    strokes: i32,
    score: i64,
    spin_lock: bool,
    boost_used: bool,
    portal_cd: f32,
    hole_wait: f32,
    last_ptr: (f32, f32),
    last_actions: u32,
    flash_t: f32,
    particles: Vec<(Vec3, Vec3, f32, [f32; 3])>,
    rings: Vec<ShockRing>,
    game_over: bool,
    victory: bool,
    cvd_safe: bool,
    reduced_motion: bool,
    caption: &'static str,
}

impl<W: WorldPack> GolfGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, flags: u32) -> Self {
        let s = stage % 3;
        let def = build_hole(s, 1);
        let seed =
            (u64::from(utc_day) << 16) ^ (u64::from(s) * 0x9E37_79B9_7F4A_7C15) ^ 0x474F_4C46;
        Self {
            world,
            utc_day,
            stage: s,
            rng: SplitMix64::new(seed),
            time_s: 0.0,
            hole: 1,
            def,
            bx: def.sx,
            bz: def.sz,
            vx: 0.0,
            vz: 0.0,
            roll_x: 0.0,
            roll_z: 0.0,
            swing_t: 0.0,
            aim_yaw: (def.hx - def.sx).atan2(def.hz - def.sz),
            power: 0.68,
            strokes: 0,
            score: 0,
            spin_lock: false,
            boost_used: false,
            portal_cd: 0.0,
            hole_wait: 0.0,
            last_ptr: (0.0, 0.0),
            last_actions: 0,
            flash_t: 0.0,
            particles: Vec::with_capacity(MAX_PARTICLES),
            rings: Vec::with_capacity(12),
            game_over: false,
            victory: false,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            caption: world.golf_caption_start(),
        }
    }

    pub fn score(&self) -> i64 {
        self.score
    }

    pub fn hole(&self) -> i32 {
        self.hole
    }

    pub fn strokes(&self) -> i32 {
        self.strokes
    }

    pub fn ball_x(&self) -> f32 {
        self.bx
    }

    pub fn ball_z(&self) -> f32 {
        self.bz
    }

    pub fn ball_speed(&self) -> f32 {
        self.vx.hypot(self.vz)
    }

    pub fn aim_yaw(&self) -> f32 {
        self.aim_yaw
    }

    fn load_hole(&mut self, hole: i32) {
        self.hole = hole;
        self.def = build_hole(self.stage, hole);
        self.bx = self.def.sx;
        self.bz = self.def.sz;
        self.vx = 0.0;
        self.vz = 0.0;
        self.roll_x = 0.0;
        self.roll_z = 0.0;
        self.swing_t = 0.0;
        self.strokes = 0;
        self.boost_used = false;
        self.portal_cd = 0.0;
        self.hole_wait = 0.0;
        self.aim_yaw = (self.def.hx - self.def.sx).atan2(self.def.hz - self.def.sz);
        self.power = 0.68;
    }

    fn ring(&mut self, pos: [f32; 3], rgb: [f32; 3]) {
        push_ring(&mut self.rings, pos, rgb, 12, self.reduced_motion);
    }

    fn spawn_sparks(&mut self, x: f32, z: f32, rgb: [f32; 3], n: usize) {
        if n >= 8 {
            self.ring([x, 0.12, z], rgb);
        }
        for _ in 0..n {
            if self.particles.len() >= MAX_PARTICLES {
                return;
            }
            let vx = (self.rng.next_f32() - 0.5) * 4.2;
            let vy = 1.0 + self.rng.next_f32() * 2.2;
            let vz = (self.rng.next_f32() - 0.5) * 4.2;
            self.particles
                .push((Vec3::new(x, 0.22, z), Vec3::new(vx, vy, vz), 0.36, rgb));
        }
    }

    fn bounce_aabb(&mut self, cx: f32, cz: f32, hx: f32, hz: f32) -> bool {
        let ex = hx + BALL_R;
        let ez = hz + BALL_R;
        let dx = self.bx - cx;
        let dz = self.bz - cz;
        if dx.abs() < ex && dz.abs() < ez {
            let ox = ex - dx.abs();
            let oz = ez - dz.abs();
            if ox < oz {
                self.bx += if dx >= 0.0 { ox } else { -ox };
                self.vx = -self.vx * 0.84;
            } else {
                self.bz += if dz >= 0.0 { oz } else { -oz };
                self.vz = -self.vz * 0.84;
            }
            return true;
        }
        false
    }

    fn step_physics(&mut self, dt: f32, audio: &mut Vec<u8>) {
        let sub = 4;
        let hdt = dt / (sub as f32);
        let drag = 0.986_f32.powf(hdt * 60.0);
        let mut wall_hit = false;
        let gate_z =
            self.def.gate_cz + (self.time_s * self.def.gate_spd).sin() * self.def.gate_span;

        for _ in 0..sub {
            self.bx += self.vx * hdt;
            self.bz += self.vz * hdt;
            self.roll_x = (self.roll_x + (self.vz * hdt) / BALL_R).rem_euclid(TAU);
            self.roll_z = (self.roll_z - (self.vx * hdt) / BALL_R).rem_euclid(TAU);
            self.vx *= drag;
            self.vz *= drag;

            let mx = GX - BALL_R - 0.14;
            let mz = GZ - BALL_R - 0.14;
            if self.bx.abs() > mx {
                self.bx = self.bx.signum() * mx;
                self.vx = -self.vx * 0.82;
                wall_hit = true;
            }
            if self.bz.abs() > mz {
                self.bz = self.bz.signum() * mz;
                self.vz = -self.vz * 0.82;
                wall_hit = true;
            }

            let block_n = self.def.block_n;
            let blocks = self.def.blocks;
            for b in &blocks[..block_n] {
                if self.bounce_aabb(b.cx, b.cz, b.hx, b.hz) {
                    wall_hit = true;
                }
            }
            if self.bounce_aabb(self.def.gate_cx, gate_z, 0.22, 0.86) {
                wall_hit = true;
            }

            match self.world.golf_mutator() {
                GolfMutator::GravWell => {
                    if !self.boost_used
                        && (self.bx - self.def.boost_x).abs() < 1.15
                        && (self.bz - self.def.boost_z).abs() < 0.72
                    {
                        self.boost_used = true;
                        self.vx += self.def.boost_dir_x * 6.5;
                        self.vz += self.def.boost_dir_z * 6.5;
                        self.score += 100;
                        self.spawn_sparks(self.bx, self.bz, self.world.runner_courier_visor(), 8);
                        self.caption = "Holo-boost strip engaged (+100)!";
                        audio.push(AudioCue::BoardOn as u8);
                    }
                }
                GolfMutator::MagmaBumper => {
                    for (px, pz) in self.def.bmp {
                        let dx = self.bx - px;
                        let dz = self.bz - pz;
                        let d = dx.hypot(dz);
                        let min_d = BALL_R + 0.52;
                        if d > 0.001 && d < min_d {
                            let nx = dx / d;
                            let nz = dz / d;
                            self.bx = px + nx * (min_d + 0.02);
                            self.bz = pz + nz * (min_d + 0.02);
                            let spd = (self.vx.hypot(self.vz) * 1.28).clamp(5.0, 18.0);
                            self.vx = nx * spd;
                            self.vz = nz * spd;
                            self.score += 150;
                            self.spawn_sparks(px, pz, [1.0, 0.56, 0.14], 10);
                            self.caption = "Magma bumper ricochet (+150)!";
                            audio.push(AudioCue::Cascade as u8);
                        }
                    }
                }
                GolfMutator::PortalPair => {
                    if self.portal_cd <= 0.0 {
                        let d1 = (self.bx - self.def.p1.0).hypot(self.bz - self.def.p1.1);
                        let d2 = (self.bx - self.def.p2.0).hypot(self.bz - self.def.p2.1);
                        if d1 < 0.62 {
                            self.bx = self.def.p2.0;
                            self.bz = self.def.p2.1;
                            self.portal_cd = 0.45;
                            self.score += 200;
                            self.spawn_sparks(self.bx, self.bz, [0.96, 0.36, 0.94], 10);
                            self.caption = "Portal warp jump (+200)!";
                            audio.push(AudioCue::SpecialBlast as u8);
                        } else if d2 < 0.62 {
                            self.bx = self.def.p1.0;
                            self.bz = self.def.p1.1;
                            self.portal_cd = 0.45;
                            self.score += 200;
                            self.spawn_sparks(self.bx, self.bz, [0.30, 0.92, 1.0], 10);
                            self.caption = "Portal warp jump (+200)!";
                            audio.push(AudioCue::SpecialBlast as u8);
                        }
                    }
                }
            }

            let dist = (self.bx - self.def.hx).hypot(self.bz - self.def.hz);
            let max_spd = if self.spin_lock { 9.0 } else { 7.5 };
            let cap_r = if self.spin_lock { CUP_R * 1.15 } else { CUP_R };
            if dist < cap_r && self.vx.hypot(self.vz) < max_spd {
                self.bx = self.def.hx;
                self.bz = self.def.hz;
                self.vx = 0.0;
                self.vz = 0.0;
                self.hole_wait = 1.1;
                self.flash_t = 0.16;
                let (pts, msg) = if self.strokes <= 1 {
                    (600, "Hole in One (+600)!")
                } else if self.strokes < self.def.par {
                    (450, "Birdie (+450)!")
                } else if self.strokes == self.def.par {
                    (300, "Par (+300)!")
                } else {
                    (150, "Hole sunk (+150)!")
                };
                self.score += pts;
                self.caption = msg;
                self.spawn_sparks(self.bx, self.bz, [0.24, 0.98, 0.62], 14);
                audio.push(AudioCue::StageClear as u8);
                return;
            }
        }

        if wall_hit {
            self.spawn_sparks(self.bx, self.bz, self.world.runner_courier_visor(), 4);
            audio.push(AudioCue::LaneShift as u8);
        }
        if self.vx.hypot(self.vz) < 0.08 {
            self.vx = 0.0;
            self.vz = 0.0;
            self.boost_used = false;
        }
    }
}

impl<W: WorldPack> FlagshipGame for GolfGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        if (input.options & OPT_RESTART) != 0 {
            let opt = (input.options & (OPT_CVD_SAFE | OPT_REDUCED_MOTION))
                | if self.cvd_safe { OPT_CVD_SAFE } else { 0 };
            *self = Self::new(self.world, self.utc_day, self.stage, opt);
            return;
        }
        if (input.actions & IN_STAGE_NEXT) != 0 {
            let opt = if self.cvd_safe { OPT_CVD_SAFE } else { 0 }
                | if self.reduced_motion {
                    OPT_REDUCED_MOTION
                } else {
                    0
                };
            *self = Self::new(self.world, self.utc_day, (self.stage + 1) % 3, opt);
            return;
        }
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;

        let rising = input.actions & !self.last_actions;
        self.last_actions = input.actions;
        if self.game_over || self.victory || dt_s <= 0.0 || !dt_s.is_finite() {
            return;
        }
        let dt = dt_s.min(0.05);
        self.time_s += dt;
        self.flash_t = (self.flash_t - dt).max(0.0);
        self.swing_t = (self.swing_t - dt).max(0.0);
        self.portal_cd = (self.portal_cd - dt).max(0.0);

        if self.hole_wait > 0.0 {
            self.hole_wait -= dt;
            if self.hole_wait <= 0.0 {
                if self.hole >= MAX_HOLES {
                    self.victory = true;
                    self.caption = "Course complete! Next Stage or Copy Share Card.";
                } else {
                    let next = self.hole + 1;
                    self.load_hole(next);
                    self.caption = "Next hole ready! Aim and press Space to putt.";
                }
            }
        } else if self.ball_speed() < 0.08 {
            if (input.actions & IN_LEFT) != 0 {
                self.aim_yaw += 1.95 * dt;
            }
            if (input.actions & IN_RIGHT) != 0 {
                self.aim_yaw -= 1.95 * dt;
            }
            if (input.actions & IN_JUMP) != 0 {
                self.power = (self.power + 0.65 * dt).min(1.0);
            }
            if (input.actions & IN_ROLL) != 0 {
                self.power = (self.power - 0.65 * dt).max(0.25);
            }
            let ptr_moved = (input.ptr_x - self.last_ptr.0).abs() > 0.004
                || (input.ptr_y - self.last_ptr.1).abs() > 0.004;
            if ptr_moved && (input.ptr_x.abs() > 0.01 || input.ptr_y.abs() > 0.01) {
                let tx = input.ptr_x * GX;
                let tz = input.ptr_y * GZ;
                let dx = tx - self.bx;
                let dz = tz - self.bz;
                let d = dx.hypot(dz);
                if d > 0.25 {
                    self.aim_yaw = dx.atan2(dz);
                    self.power = (d / 7.2).clamp(0.30, 1.0);
                }
            }
            self.last_ptr = (input.ptr_x, input.ptr_y);
            if (rising & IN_BOARD) != 0 {
                self.spin_lock = !self.spin_lock;
                self.caption = if self.spin_lock {
                    "Precision Grip ON (1.15x cup magnetism)."
                } else {
                    "Precision Grip OFF."
                };
            }
            if (rising & IN_SWAP) != 0 {
                let spd = 4.5 + self.power * 13.5;
                self.vx = self.aim_yaw.sin() * spd;
                self.vz = self.aim_yaw.cos() * spd;
                self.swing_t = 0.28;
                self.strokes += 1;
                self.spawn_sparks(self.bx, self.bz, [1.0, 1.0, 1.0], 6);
                self.caption = "Putt away!";
                audio.push(AudioCue::Pickup as u8);
            }
        } else {
            self.step_physics(dt, audio);
        }

        crate::core::scene::step_v3(&mut self.particles, dt, 5.8);
        step_rings(&mut self.rings, dt, 0.42);
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let opt = self.world.optics(self.cvd_safe);
        let accent = opt.primary;
        let pal = self.world.match3_gem_palette(self.cvd_safe);
        let turf = match self.world.golf_mutator() {
            GolfMutator::GravWell => [0.014, 0.038, 0.042],
            GolfMutator::MagmaBumper => [0.028, 0.022, 0.028],
            GolfMutator::PortalPair => [0.016, 0.026, 0.048],
        };

        frame.setup_top(self.time_s, 2.0, [0.0, 14.2, 12.8], [0.0, 0.0, 0.2], 0.64);
        frame.set_env(
            self.world.runner_bg_fog(),
            0.006,
            self.world.runner_light(),
            [-0.34, 0.86, 0.38],
            0.80,
        );
        frame.ortho_light(
            [-10.0, 10.0, -8.0, 8.0, 0.5, 32.0],
            [-5.0, 14.0, 8.0],
            [0.0, 0.0, 0.0],
        );
        frame.set_fx(self.reduced_motion, self.flash_t * 0.25, true);
        frame.mirror_floor_y = Some(-0.05);
        frame.push_light(
            [self.def.hx, 2.2, self.def.hz],
            11.0,
            [1.0, 0.90, 0.72],
            1.5,
        );
        frame.push_light([self.bx, 1.8, self.bz], 8.0, accent, 1.1);

        frame.mat_trs(
            MeshId::Slab,
            [0.0, -0.05, 0.0],
            [15.4 / 9.6, 1.0, 9.4 / 8.4],
            turf,
            0.0,
            MAT_ASPHALT_WET,
        );
        for side in [-1.0_f32, 1.0_f32] {
            frame.mat_trs(
                MeshId::Rail,
                [side * GX, 0.08, 0.0],
                [1.6, 2.2, 9.4 / 8.4],
                [0.014, 0.018, 0.030],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::Rail,
                [side * GX, 0.24, 0.0],
                [0.42, 0.28, 9.4 / 8.4],
                accent,
                0.88,
                MAT_ENERGY,
            );
            frame.mat_trrs(
                MeshId::Rail,
                [0.0, 0.08, side * GZ],
                [FRAC_PI_2, 0.0, 0.0],
                [1.6, 2.2, 15.6 / 8.4],
                [0.014, 0.018, 0.030],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trrs(
                MeshId::Rail,
                [0.0, 0.24, side * GZ],
                [FRAC_PI_2, 0.0, 0.0],
                [0.42, 0.28, 15.6 / 8.4],
                accent,
                0.88,
                MAT_ENERGY,
            );
        }

        for b in &self.def.blocks[..self.def.block_n] {
            frame.mat_trs(
                MeshId::Rail,
                [b.cx, 0.0, b.cz],
                [b.hx / 0.13, 2.4, b.hz / 4.2],
                [0.016, 0.022, 0.036],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::Rail,
                [b.cx, 0.32, b.cz],
                [b.hx / 0.16, 0.35, b.hz / 4.2],
                accent,
                0.85,
                MAT_ENERGY,
            );
        }

        let gate_z =
            self.def.gate_cz + (self.time_s * self.def.gate_spd).sin() * self.def.gate_span;
        frame.mat_trs(
            MeshId::Rail,
            [self.def.gate_cx, 0.14, gate_z],
            [2.2, 1.9, 1.72 / 8.4],
            pal[2],
            0.06,
            MAT_CHROME,
        );
        frame.mat_trs(
            MeshId::Rail,
            [self.def.gate_cx, 0.40, gate_z],
            [1.8, 0.25, 1.65 / 8.4],
            pal[2],
            1.20,
            MAT_ENERGY,
        );

        frame.mat_trs(
            MeshId::Orb,
            [self.def.sx, 0.02, self.def.sz],
            [0.46, 0.06, 0.46],
            accent,
            0.75,
            MAT_ENERGY,
        );
        frame.mat_trs(
            MeshId::Orb,
            [self.def.hx, 0.02, self.def.hz],
            [0.56, 0.06, 0.56],
            [0.02, 0.03, 0.04],
            0.0,
            MAT_LACQUER,
        );
        frame.mat_trs(
            MeshId::Ring,
            [self.def.hx, 0.08, self.def.hz],
            [0.68, 0.45, 0.68],
            [0.92, 0.94, 0.98],
            0.08,
            MAT_CHROME,
        );
        frame.mat_trs(
            MeshId::CapsuleLimb,
            [self.def.hx, 0.96, self.def.hz],
            [0.22, 1.95, 0.22],
            [0.92, 0.94, 0.98],
            0.08,
            MAT_CHROME,
        );
        let flag_rgb = if self.spin_lock {
            [0.24, 0.98, 0.62]
        } else {
            [0.98, 0.34, 0.28]
        };
        for seg in 0..3 {
            let fs = seg as f32;
            let wave = (self.time_s * 5.2 - fs * 1.1).sin() * (0.04 + fs * 0.035);
            frame.mat_trrs(
                MeshId::Slab,
                [self.def.hx + 0.14 + fs * 0.22, 1.84, self.def.hz + wave],
                [wave * 1.2, 0.0, 0.0],
                [0.13 / 4.8, 1.35 - fs * 0.15, 0.05 / 4.2],
                flag_rgb,
                0.42,
                MAT_FELT,
            );
        }
        frame.gem_trrs(
            MeshId::CutDiamond,
            [self.def.hx, 2.04, self.def.hz],
            [self.time_s * 1.6, 0.0, 0.0],
            [0.24, 0.34, 0.24],
            flag_rgb,
            0.94,
        );

        match self.world.golf_mutator() {
            GolfMutator::GravWell => {
                frame.mat_trrs(
                    MeshId::Rail,
                    [self.def.boost_x, 0.03, self.def.boost_z],
                    [self.def.boost_dir_x.atan2(self.def.boost_dir_z), 0.0, 0.0],
                    [3.2, 0.25, 2.1 / 8.4],
                    accent,
                    1.05,
                    MAT_ENERGY,
                );
            }
            GolfMutator::MagmaBumper => {
                for &(px, pz) in &self.def.bmp {
                    frame.gem_trrs(
                        MeshId::OctaGem,
                        [px, 0.34, pz],
                        [self.time_s * 1.5, 0.0, 0.0],
                        [0.54; 3],
                        [1.0, 0.50, 0.14],
                        0.92,
                    );
                }
            }
            GolfMutator::PortalPair => {
                for (i, &(px, pz)) in [self.def.p1, self.def.p2].iter().enumerate() {
                    let col = if i == 0 {
                        [0.30, 0.92, 1.0]
                    } else {
                        [0.96, 0.36, 0.94]
                    };
                    frame.gem_trrs(
                        MeshId::HexPrismGem,
                        [px, 0.30, pz],
                        [self.time_s * 2.0, 0.0, 0.0],
                        [0.58, 0.32, 0.58],
                        col,
                        0.94,
                    );
                }
            }
        }

        if self.ball_speed() < 0.08 && self.hole_wait <= 0.0 {
            let dot_col = if self.power > 0.78 {
                [1.0, 0.42, 0.20]
            } else if self.spin_lock {
                [0.24, 0.98, 0.62]
            } else {
                accent
            };
            for i in 1..=6 {
                let d = (i as f32) * (0.48 + self.power * 0.38);
                frame.mat_trs(
                    MeshId::Orb,
                    [
                        self.bx + self.aim_yaw.sin() * d,
                        0.16,
                        self.bz + self.aim_yaw.cos() * d,
                    ],
                    [0.12 - (i as f32) * 0.008; 3],
                    dot_col,
                    1.25,
                    MAT_ENERGY,
                );
            }
        }

        if self.hole_wait <= 0.0 {
            frame.instances.push(InstanceDraw::contact_shadow(
                [self.bx, -0.036, self.bz],
                BALL_R * 1.38,
                BALL_R * 1.38,
                turf,
                0.74,
            ));
            frame.mat_trrs(
                MeshId::Orb,
                [self.bx, BALL_R + 0.02, self.bz],
                [0.0, self.roll_x, self.roll_z],
                [BALL_R * 1.06; 3],
                [0.98, 0.98, 1.0],
                0.04,
                MAT_GOLF_BALL,
            );
            if !self.reduced_motion && self.ball_speed() > 1.8 {
                frame.particles.push(ParticleDraw::streak(
                    Vec3::new(self.bx, BALL_R, self.bz),
                    Vec3::new(-self.vx * 0.22, 0.0, -self.vz * 0.22),
                    0.11,
                    accent,
                    1.25,
                ));
            }
            if self.ball_speed() < 0.08 || self.swing_t > 0.0 {
                let (dx, dz) = (self.aim_yaw.sin(), self.aim_yaw.cos());
                let back = if self.swing_t > 0.0 {
                    -0.45 + (1.0 - self.swing_t / 0.28) * 0.95
                } else {
                    -0.30 - self.power * 0.45
                };
                let px = self.bx + dx * back;
                let pz = self.bz + dz * back;
                frame.mat_trrs(
                    MeshId::BevelCube,
                    [px, BALL_R + 0.04, pz],
                    [self.aim_yaw, 0.0, 0.0],
                    [0.52, 0.18, 0.12],
                    [0.86, 0.90, 0.96],
                    0.05,
                    MAT_CHROME,
                );
                let sx = dz * 0.22;
                let sz = -dx * 0.22;
                frame.mat_trrs(
                    MeshId::CapsuleLimb,
                    [px + sx, BALL_R + 0.86, pz + sz],
                    [self.aim_yaw, 0.0, 0.18],
                    [0.07, 1.65, 0.07],
                    [0.72, 0.76, 0.82],
                    0.02,
                    MAT_BRUSHED_STEEL,
                );
            }
        } else {
            frame.particles.push(ParticleDraw::ring(
                Vec3::new(self.def.hx, 0.20, self.def.hz),
                0.55 + (1.2 - self.hole_wait).max(0.0) * 1.6,
                flag_rgb,
                1.8,
            ));
        }

        frame.emit_rings(&self.rings, 0.42, 0.30, 1.55);
        frame.emit_v3(&self.particles, 0.09, 0.36, 1.45);
    }

    fn hud(&self) -> HudSnapshot {
        let (a, b) = (
            ("Hole", i64::from(self.hole)),
            ("Strokes", i64::from(self.strokes)),
        );
        let f = [
            self.game_over,
            self.victory,
            self.spin_lock,
            self.hole_wait > 0.0,
        ];
        let ex = format!(
            "Hole {}/{MAX_HOLES} | Par {} | Strokes {} | Stage {}",
            self.hole,
            self.def.par,
            self.strokes,
            self.stage + 1
        );
        HudSnapshot::make(
            self.world.golf_title(),
            self.utc_day,
            self.score,
            a,
            b,
            self.caption,
            f,
            ex,
        )
    }

    fn header_flags(&self) -> u32 {
        let (go, vi, rm) = (self.game_over, self.victory, self.reduced_motion);
        pack_header_flags(true, go, vi, rm, self.spin_lock, self.hole_wait > 0.0)
    }
}
