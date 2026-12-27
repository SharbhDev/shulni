//! Pure-Rust 3D Isometric Billiards / Pool (`gid = 9`) across the Sharbh Trinity.

use crate::core::math::{Mat4, Vec3, format_utc_day};
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_BALL_SOLID, MAT_BALL_STRIPE, MAT_CHROME, MAT_ENERGY, MAT_FELT,
    MAT_WOOD, ParticleDraw, SceneFrame, Spark, pack_header_flags, step_sparks,
};
use crate::core::sim::{FlagshipGame, PoolMutator, WorldPack};
use core::f32::consts::{FRAC_PI_2, TAU};

const TX: f32 = 6.8;
const TZ: f32 = 3.6;
const BALL_R: f32 = 0.27;
const POCKET_R: f32 = 0.56;
const MAX_BALLS: usize = 11;
const MAX_PARTICLES: usize = 64;
const POCKETS: [(f32, f32); 6] = [
    (-TX, -TZ),
    (TX, -TZ),
    (-TX, TZ),
    (TX, TZ),
    (0.0, -TZ - 0.08),
    (0.0, TZ + 0.08),
];

#[derive(Debug, Clone, Copy)]
struct Ball {
    x: f32,
    z: f32,
    vx: f32,
    vz: f32,
    rx: f32,
    rz: f32,
    active: bool,
    is_cue: bool,
    is_eight: bool,
    banked: bool,
    color_idx: u8,
}

pub struct PoolGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    stage: u8,
    cvd_safe: bool,
    reduced_motion: bool,
    balls: [Ball; MAX_BALLS],
    ball_n: usize,
    aim_yaw: f32,
    power: f32,
    spin_lock: bool,
    cue_thrust: f32,
    shots_left: i32,
    score: i64,
    combo: i64,
    pot_this_shot: i32,
    shot_active: bool,
    cue_scratched: bool,
    last_ptr: (f32, f32),
    flash_t: f32,
    time_s: f32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    particles: Vec<Spark>,
    rings: Vec<([f32; 3], f32, [f32; 3])>,
}

fn is_near_pocket(x: f32, z: f32) -> bool {
    for (px, pz) in POCKETS {
        if (x - px).hypot(z - pz) < POCKET_R + 0.14 {
            return true;
        }
    }
    false
}

fn rack_coords(stage: u8) -> (usize, i32, [(f32, f32); MAX_BALLS - 1]) {
    let mut pts = [(0.0_f32, 0.0_f32); MAX_BALLS - 1];
    let sp = BALL_R * 2.08;
    let dx = sp * 0.87;
    let mut n = 0usize;
    match stage % 3 {
        0 => {
            for col in 0..3 {
                for row in 0..=col {
                    pts[n] = (
                        2.4 + (col as f32) * dx,
                        ((row as f32) - (col as f32) * 0.5) * sp,
                    );
                    n += 1;
                }
            }
            (n, 14, pts)
        }
        1 => {
            let counts = [1usize, 2, 3, 2, 1];
            for (col, &cnt) in counts.iter().enumerate() {
                for row in 0..cnt {
                    pts[n] = (
                        1.8 + (col as f32) * dx,
                        ((row as f32) - ((cnt - 1) as f32) * 0.5) * sp,
                    );
                    n += 1;
                }
            }
            (n, 16, pts)
        }
        _ => {
            for col in 0..4 {
                for row in 0..=col {
                    pts[n] = (
                        2.1 + (col as f32) * dx,
                        ((row as f32) - (col as f32) * 0.5) * sp,
                    );
                    n += 1;
                }
            }
            (n, 18, pts)
        }
    }
}

impl<W: WorldPack> PoolGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, flags: u32) -> Self {
        let mut g = Self {
            world,
            utc_day,
            stage: stage % 3,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            balls: [Ball {
                x: 0.0,
                z: 0.0,
                vx: 0.0,
                vz: 0.0,
                rx: 0.0,
                rz: 0.0,
                active: false,
                is_cue: false,
                is_eight: false,
                banked: false,
                color_idx: 0,
            }; MAX_BALLS],
            ball_n: 0,
            aim_yaw: FRAC_PI_2,
            power: 0.72,
            spin_lock: false,
            cue_thrust: 0.0,
            shots_left: 14,
            score: 0,
            combo: 0,
            pot_this_shot: 0,
            shot_active: false,
            cue_scratched: false,
            last_ptr: (0.0, 0.0),
            flash_t: 0.0,
            time_s: 0.0,
            game_over: false,
            victory: false,
            caption: world.pool_caption_start(),
            particles: Vec::with_capacity(MAX_PARTICLES),
            rings: Vec::with_capacity(12),
        };
        g.reset_rack();
        g
    }

    pub fn aim_yaw(&self) -> f32 {
        self.aim_yaw
    }

    pub fn cue_x(&self) -> f32 {
        self.balls[0].x
    }

    pub fn cue_z(&self) -> f32 {
        self.balls[0].z
    }

    pub fn balls_left(&self) -> i32 {
        self.balls[1..self.ball_n]
            .iter()
            .filter(|b| b.active)
            .count() as i32
    }

    pub fn shots_left(&self) -> i32 {
        self.shots_left
    }

    pub fn score(&self) -> i64 {
        self.score
    }

    fn reset_rack(&mut self) {
        let (obj_n, shots, pts) = rack_coords(self.stage);
        self.balls[0] = Ball {
            x: -3.8,
            z: 0.0,
            vx: 0.0,
            vz: 0.0,
            rx: 0.0,
            rz: 0.0,
            active: true,
            is_cue: true,
            is_eight: false,
            banked: false,
            color_idx: 0,
        };
        for i in 0..obj_n {
            self.balls[i + 1] = Ball {
                x: pts[i].0,
                z: pts[i].1,
                vx: 0.0,
                vz: 0.0,
                rx: (i as f32) * 0.45,
                rz: (i as f32) * 0.30,
                active: true,
                is_cue: false,
                is_eight: i + 1 == obj_n,
                banked: false,
                color_idx: (i % 6) as u8,
            };
        }
        self.ball_n = obj_n + 1;
        self.aim_yaw = FRAC_PI_2;
        self.power = 0.76;
        self.spin_lock = false;
        self.cue_thrust = 0.0;
        self.shots_left = shots;
        self.combo = 0;
        self.pot_this_shot = 0;
        self.shot_active = false;
        self.cue_scratched = false;
        self.flash_t = 0.0;
        self.game_over = false;
        self.victory = false;
        self.caption = self.world.pool_caption_start();
        self.particles.clear();
        self.rings.clear();
    }

    fn settled(&self) -> bool {
        self.balls[..self.ball_n]
            .iter()
            .all(|b| !b.active || b.vx.hypot(b.vz) < 0.06)
    }

    fn spawn_sparks(&mut self, x: f32, z: f32, rgb: [f32; 3], n: usize) {
        if self.reduced_motion {
            return;
        }
        for i in 0..n {
            if self.particles.len() >= MAX_PARTICLES {
                break;
            }
            let a = (i as f32) * (TAU / n.max(1) as f32) + self.time_s;
            let spd = 1.8 + (i % 3) as f32 * 0.9;
            self.particles
                .push(([x, 0.28, z], [a.cos() * spd, 2.6, a.sin() * spd], 0.36, rgb));
        }
    }

    fn cast_aim(&self, ox: f32, oz: f32, dx: f32, dz: f32) -> (f32, f32, f32, f32, bool) {
        let mut best_t = 20.0_f32;
        let mut nx = 0.0_f32;
        let mut nz = 0.0_f32;
        let mut hit_ball = false;
        if dx > 0.001 {
            let t = ((TX - BALL_R) - ox) / dx;
            if t > 0.05 && t < best_t {
                best_t = t;
                nx = -1.0;
                nz = 0.0;
            }
        } else if dx < -0.001 {
            let t = ((-TX + BALL_R) - ox) / dx;
            if t > 0.05 && t < best_t {
                best_t = t;
                nx = 1.0;
                nz = 0.0;
            }
        }
        if dz > 0.001 {
            let t = ((TZ - BALL_R) - oz) / dz;
            if t > 0.05 && t < best_t {
                best_t = t;
                nx = 0.0;
                nz = -1.0;
            }
        } else if dz < -0.001 {
            let t = ((-TZ + BALL_R) - oz) / dz;
            if t > 0.05 && t < best_t {
                best_t = t;
                nx = 0.0;
                nz = 1.0;
            }
        }
        let rad = BALL_R * 2.0;
        for b in &self.balls[1..self.ball_n] {
            if !b.active {
                continue;
            }
            let lx = b.x - ox;
            let lz = b.z - oz;
            let proj = lx * dx + lz * dz;
            if proj <= 0.05 {
                continue;
            }
            let perp2 = (lx * lx + lz * lz) - proj * proj;
            if perp2 < rad * rad {
                let t = proj - (rad * rad - perp2).sqrt();
                if t > 0.05 && t < best_t {
                    best_t = t;
                    let hx = ox + dx * t;
                    let hz = oz + dz * t;
                    let l = (b.x - hx).hypot(b.z - hz).max(0.001);
                    nx = (b.x - hx) / l;
                    nz = (b.z - hz) / l;
                    hit_ball = true;
                }
            }
        }
        (ox + dx * best_t, oz + dz * best_t, nx, nz, hit_ball)
    }

    fn strike_cue(&mut self, audio: &mut Vec<u8>) {
        if !self.settled() || self.game_over || self.victory || self.shots_left <= 0 {
            return;
        }
        let mut spd = 9.0 + self.power * 16.5;
        if self.world.pool_mutator() == PoolMutator::PowerBreak && self.power >= 0.80 {
            spd *= 1.18;
        }
        self.balls[0].vx = self.aim_yaw.sin() * spd;
        self.balls[0].vz = self.aim_yaw.cos() * spd;
        self.shots_left -= 1;
        self.pot_this_shot = 0;
        self.shot_active = true;
        self.cue_thrust = 1.0;
        self.caption = "Clean break!";
        self.spawn_sparks(
            self.balls[0].x,
            self.balls[0].z,
            self.world.runner_courier_visor(),
            6,
        );
        audio.push(AudioCue::GemSwap as u8);
    }

    fn step_physics(&mut self, dt_s: f32, audio: &mut Vec<u8>) {
        let mut sub_dt = dt_s * 0.25;
        if sub_dt > 0.01 {
            sub_dt = 0.01;
        }
        let drag = 0.986_f32.powf((dt_s * 60.0) * 0.25);
        let mut hit_sfx = false;
        let pal = self.world.match3_gem_palette(self.cvd_safe);
        let mut sparks: Vec<(f32, f32, [f32; 3], usize)> = Vec::new();
        let mut new_rings: Vec<([f32; 3], [f32; 3])> = Vec::new();
        for _ in 0..4 {
            for b in &mut self.balls[..self.ball_n] {
                if !b.active {
                    continue;
                }
                b.x += b.vx * sub_dt;
                b.z += b.vz * sub_dt;
                b.rx = (b.rx + (b.vz * sub_dt) / BALL_R).rem_euclid(TAU);
                b.rz = (b.rz - (b.vx * sub_dt) / BALL_R).rem_euclid(TAU);
                b.vx *= drag;
                b.vz *= drag;
                if self.world.pool_mutator() == PoolMutator::RefractBank && !b.is_cue {
                    for (px, pz) in POCKETS {
                        let dx = px - b.x;
                        let dz = pz - b.z;
                        let d = dx.hypot(dz);
                        if d > 0.05 && d < POCKET_R * 1.35 {
                            b.vx += (dx / d) * 3.8 * sub_dt;
                            b.vz += (dz / d) * 3.8 * sub_dt;
                        }
                    }
                }
                if !is_near_pocket(b.x, b.z) {
                    if b.x < -TX + BALL_R {
                        b.x = -TX + BALL_R;
                        b.vx = b.vx.abs() * 0.86;
                        if !b.is_cue {
                            b.banked = true;
                        }
                    } else if b.x > TX - BALL_R {
                        b.x = TX - BALL_R;
                        b.vx = -b.vx.abs() * 0.86;
                        if !b.is_cue {
                            b.banked = true;
                        }
                    }
                    if b.z < -TZ + BALL_R {
                        b.z = -TZ + BALL_R;
                        b.vz = b.vz.abs() * 0.86;
                        if !b.is_cue {
                            b.banked = true;
                        }
                    } else if b.z > TZ - BALL_R {
                        b.z = TZ - BALL_R;
                        b.vz = -b.vz.abs() * 0.86;
                        if !b.is_cue {
                            b.banked = true;
                        }
                    }
                } else {
                    b.x = b.x.clamp(-TX - 0.18, TX + 0.18);
                    b.z = b.z.clamp(-TZ - 0.24, TZ + 0.24);
                }
            }
            for i in 0..self.ball_n {
                if !self.balls[i].active {
                    continue;
                }
                for j in (i + 1)..self.ball_n {
                    if !self.balls[j].active {
                        continue;
                    }
                    let dx = self.balls[j].x - self.balls[i].x;
                    let dz = self.balls[j].z - self.balls[i].z;
                    let d = dx.hypot(dz);
                    let min_d = BALL_R * 2.0;
                    if d > 0.0001 && d < min_d {
                        let nx = dx / d;
                        let nz = dz / d;
                        let ov = (min_d - d) * 0.5;
                        self.balls[i].x -= nx * ov;
                        self.balls[i].z -= nz * ov;
                        self.balls[j].x += nx * ov;
                        self.balls[j].z += nz * ov;
                        let rvx = self.balls[j].vx - self.balls[i].vx;
                        let rvz = self.balls[j].vz - self.balls[i].vz;
                        let vn = rvx * nx + rvz * nz;
                        if vn < 0.0 {
                            let imp = -1.94 * vn * 0.5;
                            self.balls[i].vx -= imp * nx;
                            self.balls[i].vz -= imp * nz;
                            self.balls[j].vx += imp * nx;
                            self.balls[j].vz += imp * nz;
                            if imp > 1.8 {
                                hit_sfx = true;
                            }
                            if imp > 4.2 && !self.reduced_motion {
                                let mx = (self.balls[i].x + self.balls[j].x) * 0.5;
                                let mz = (self.balls[i].z + self.balls[j].z) * 0.5;
                                new_rings.push(([mx, 0.22, mz], self.world.runner_courier_visor()));
                            }
                        }
                    }
                }
            }
            for i in 0..self.ball_n {
                if !self.balls[i].active {
                    continue;
                }
                let (bx, bz, is_cue, banked, cidx) = (
                    self.balls[i].x,
                    self.balls[i].z,
                    self.balls[i].is_cue,
                    self.balls[i].banked,
                    self.balls[i].color_idx,
                );
                let mut potted = false;
                for (px, pz) in POCKETS {
                    if (bx - px).hypot(bz - pz) < POCKET_R {
                        potted = true;
                        break;
                    }
                }
                if potted {
                    self.balls[i].active = false;
                    self.balls[i].vx = 0.0;
                    self.balls[i].vz = 0.0;
                    if is_cue {
                        self.cue_scratched = true;
                        self.combo = 0;
                        self.score = (self.score - 100).max(0);
                        self.caption = "Scratch! Cue ball resets (-100).";
                        sparks.push((bx, bz, [0.98, 0.30, 0.24], 8));
                        audio.push(AudioCue::Stumble as u8);
                    } else {
                        self.pot_this_shot += 1;
                        self.combo = (self.combo + 1).min(5);
                        let mut pts = 200 * self.combo;
                        match self.world.pool_mutator() {
                            PoolMutator::LaserSight if self.spin_lock => {
                                pts = (pts * 135) / 100;
                                self.caption = "Laser sight pot (+35%)!";
                            }
                            PoolMutator::PowerBreak if self.pot_this_shot >= 2 => {
                                pts += 150;
                                self.caption = "Molten double pot (+150)!";
                            }
                            PoolMutator::RefractBank if banked => {
                                pts += 250;
                                self.caption = "Refract bank pot (+250)!";
                            }
                            _ => {
                                self.caption = "Ball pocketed!";
                            }
                        }
                        self.score += pts;
                        self.flash_t = 0.35;
                        let pcol = pal[usize::from(cidx) % 6];
                        sparks.push((bx, bz, pcol, 10));
                        if !self.reduced_motion {
                            new_rings.push(([bx, 0.16, bz], pcol));
                        }
                        audio.push(if self.combo > 1 {
                            AudioCue::Cascade as u8
                        } else {
                            AudioCue::Pickup as u8
                        });
                    }
                }
            }
        }
        for (sx, sz, rgb, n) in sparks {
            self.spawn_sparks(sx, sz, rgb, n);
        }
        for (pos, rgb) in new_rings {
            if self.rings.len() < 12 {
                self.rings.push((pos, 0.0, rgb));
            }
        }
        if hit_sfx && audio.len() < 12 {
            audio.push(AudioCue::Step as u8);
        }
    }
}

impl<W: WorldPack> FlagshipGame for PoolGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        self.flash_t = (self.flash_t - dt).max(0.0);
        self.cue_thrust = (self.cue_thrust - dt * 4.5).max(0.0);
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        if (input.options & OPT_RESTART) != 0 {
            self.score = 0;
            self.reset_rack();
            return;
        }
        if (input.actions & IN_STAGE_NEXT) != 0 {
            self.stage = (self.stage + 1) % 3;
            self.reset_rack();
            return;
        }
        if (input.actions & IN_BOARD) != 0 {
            self.spin_lock = !self.spin_lock;
            self.caption = if self.spin_lock {
                "Fine aim / Laser Sight ON."
            } else {
                "Standard cue aim."
            };
        }

        let turn_spd = if self.spin_lock { 0.9 } else { 1.9 };
        if (input.actions & IN_LEFT) != 0 {
            self.aim_yaw += turn_spd * dt;
        }
        if (input.actions & IN_RIGHT) != 0 {
            self.aim_yaw -= turn_spd * dt;
        }
        if (input.actions & IN_JUMP) != 0 {
            self.power = (self.power + 0.65 * dt).min(1.0);
        }
        if (input.actions & IN_ROLL) != 0 {
            self.power = (self.power - 0.65 * dt).max(0.22);
        }
        let pd = (input.ptr_x - self.last_ptr.0).hypot(input.ptr_y - self.last_ptr.1);
        if pd > 0.008 && self.settled() {
            self.last_ptr = (input.ptr_x, input.ptr_y);
            let wx = input.ptr_x * TX;
            let wz = input.ptr_y * TZ * 1.15;
            self.aim_yaw = (wx - self.balls[0].x).atan2(wz - self.balls[0].z);
        }
        if (input.actions & IN_SWAP) != 0 {
            self.strike_cue(audio);
        }

        if !self.settled() {
            self.step_physics(dt, audio);
        } else {
            for b in &mut self.balls[..self.ball_n] {
                b.vx = 0.0;
                b.vz = 0.0;
                b.banked = false;
            }
            if self.cue_scratched {
                self.cue_scratched = false;
                self.balls[0].x = -3.8;
                self.balls[0].z = 0.0;
                self.balls[0].active = true;
            }
            if self.shot_active {
                self.shot_active = false;
                if self.pot_this_shot == 0 {
                    self.combo = 0;
                }
                if self.balls_left() == 0 {
                    self.victory = true;
                    self.score += 500 + i64::from(self.shots_left) * 40;
                    self.caption = "Table cleared! Press Next Stage.";
                    audio.push(AudioCue::StageClear as u8);
                } else if self.shots_left <= 0 {
                    self.game_over = true;
                    self.caption = "Out of shots! Press R to rack again.";
                }
            }
        }

        step_sparks(&mut self.particles, dt, 7.5);
        self.rings.retain_mut(|r| {
            r.1 += dt;
            r.1 < 0.40
        });
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.world.match3_gem_palette(self.cvd_safe);
        let accent = self.world.runner_courier_visor();
        let _rail_rgb = self.world.runner_rail_color();
        let felt = match self.world.pool_mutator() {
            PoolMutator::LaserSight => [0.06, 0.34, 0.30],
            PoolMutator::PowerBreak => [0.22, 0.28, 0.20],
            PoolMutator::RefractBank => [0.10, 0.20, 0.42],
        };
        let trim = [0.34, 0.14, 0.08];

        frame.clear();
        frame.time_s = self.time_s;
        frame.sky_mode = 2.0;
        frame.camera.eye = Vec3::new(0.0, 16.0, 9.4);
        frame.camera.target = Vec3::new(0.0, 0.0, 0.0);
        frame.camera.fov_y_rad = 0.60;
        frame.fog_color = self.world.runner_bg_fog();
        frame.fog_density = 0.006;
        frame.light_dir = Vec3::new(-0.34, 0.86, 0.38).normalize();
        frame.light_color = [1.0, 0.96, 0.88];
        frame.puddle_strength = 0.0;
        frame.light_vp = Mat4::ortho(-10.0, 10.0, -7.0, 7.0, 0.5, 32.0).mul(Mat4::look_at(
            Vec3::new(-5.0, 14.0, 8.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ));
        frame.post_fx.is_match3 = true;
        frame.post_fx.reduced_motion = self.reduced_motion;
        frame.post_fx.flash_intensity = if self.reduced_motion {
            0.0
        } else {
            self.flash_t * 0.22
        };
        frame.push_light([-3.2, 6.5, 0.0], 16.0, [1.0, 0.95, 0.84], 1.8);
        frame.push_light([3.2, 6.5, 0.0], 16.0, [1.0, 0.95, 0.84], 1.8);
        if self.flash_t > 0.02 {
            frame.push_light(
                [self.balls[0].x, 1.8, self.balls[0].z],
                7.0,
                accent,
                self.flash_t * 3.0,
            );
        }

        frame.mat_trs(
            MeshId::Slab,
            [0.0, -0.05, 0.0],
            [14.2 / 9.6, 1.0, 7.8 / 8.4],
            felt,
            0.0,
            MAT_FELT,
        );
        for s in [-1.0_f32, 1.0_f32] {
            frame.mat_trrs(
                MeshId::Rail,
                [0.0, 0.06, s * (TZ + 0.38)],
                [FRAC_PI_2, 0.0, 0.0],
                [2.2, 2.2, 7.45 / 4.2],
                trim,
                0.0,
                MAT_WOOD,
            );
            frame.mat_trs(
                MeshId::Rail,
                [s * (TX + 0.38), 0.06, 0.0],
                [2.2, 2.2, 4.18 / 4.2],
                trim,
                0.0,
                MAT_WOOD,
            );
            for sx in [-3.4_f32, 3.4_f32] {
                frame.mat_trrs(
                    MeshId::Rail,
                    [sx, 0.04, s * (TZ + 0.14)],
                    [FRAC_PI_2, 0.0, 0.0],
                    [1.1, 1.85, 2.70 / 4.2],
                    felt,
                    0.0,
                    MAT_FELT,
                );
            }
            frame.mat_trs(
                MeshId::Rail,
                [s * (TX + 0.14), 0.04, 0.0],
                [1.1, 1.85, 2.92 / 4.2],
                felt,
                0.0,
                MAT_FELT,
            );
        }

        for (px, pz) in POCKETS {
            frame.trs(
                MeshId::Orb,
                [px, 0.02, pz],
                [0.56, 0.05, 0.56],
                [0.01, 0.01, 0.02],
                0.0,
            );
            frame.mat_trs(
                MeshId::Ring,
                [px, 0.18, pz],
                [0.68, 0.42, 0.68],
                [0.86, 0.68, 0.28],
                0.04,
                MAT_CHROME,
            );
            frame.gem_trrs(
                MeshId::HexPrismGem,
                [px * 1.03, 0.28, pz * 1.05],
                [self.time_s * 0.9, 0.0, 0.0],
                [0.24, 0.14, 0.24],
                accent,
                0.96,
            );
        }

        for b in &self.balls[..self.ball_n] {
            if !b.active {
                continue;
            }
            let (rgb, mat) = if b.is_cue {
                ([0.97, 0.96, 0.92], MAT_BALL_SOLID)
            } else if b.is_eight {
                let c = if self.cvd_safe {
                    [0.98, 0.84, 0.18]
                } else {
                    [0.08, 0.09, 0.12]
                };
                (c, MAT_BALL_SOLID)
            } else {
                let m = if b.color_idx % 2 == 1 {
                    MAT_BALL_STRIPE
                } else {
                    MAT_BALL_SOLID
                };
                (pal[usize::from(b.color_idx) % 6], m)
            };
            frame.instances.push(InstanceDraw::contact_shadow(
                [b.x, -0.036, b.z],
                BALL_R * 1.28,
                BALL_R * 1.28,
                felt,
                0.74,
            ));
            frame.mat_trrs(
                MeshId::Orb,
                [b.x, BALL_R + 0.02, b.z],
                [0.0, b.rx, b.rz],
                [BALL_R * 1.06; 3],
                rgb,
                0.02,
                mat,
            );
        }
        for r in &self.rings {
            let t = r.1 / 0.40;
            frame.particles.push(ParticleDraw::ring(
                Vec3::new(r.0[0], r.0[1], r.0[2]),
                0.42 + t * 1.65,
                r.2,
                (1.0 - t) * 1.7,
            ));
        }

        if self.settled() && self.balls[0].active && !self.game_over && !self.victory {
            let (dx, dz) = (self.aim_yaw.sin(), self.aim_yaw.cos());
            let pull = 1.38 + self.power * 0.55 - self.cue_thrust * 0.55;
            let b0 = self.balls[0];
            frame.mat_trrs(
                MeshId::CapsuleLimb,
                [
                    b0.x - dx * (pull + 0.6),
                    BALL_R + 0.34,
                    b0.z - dz * (pull + 0.6),
                ],
                [self.aim_yaw, FRAC_PI_2 - 0.18, 0.0],
                [0.14, 1.5, 0.14],
                [0.42, 0.20, 0.12],
                0.0,
                MAT_WOOD,
            );
            frame.mat_trrs(
                MeshId::CapsuleLimb,
                [
                    b0.x - dx * (pull - 0.35),
                    BALL_R + 0.22,
                    b0.z - dz * (pull - 0.35),
                ],
                [self.aim_yaw, FRAC_PI_2 - 0.18, 0.0],
                [0.09, 1.2, 0.09],
                [0.88, 0.72, 0.48],
                0.0,
                MAT_WOOD,
            );
            frame.mat_trs(
                MeshId::Orb,
                [
                    b0.x - dx * (pull - 0.72),
                    BALL_R + 0.15,
                    b0.z - dz * (pull - 0.72),
                ],
                [0.08; 3],
                [0.18, 0.56, 0.92],
                0.15,
                MAT_ENERGY,
            );
            let (hx, hz, nx, nz, hit_ball) = self.cast_aim(b0.x, b0.z, dx, dz);
            let dist = (hx - b0.x).hypot(hz - b0.z);
            let dot_col = if self.power >= 0.80 {
                [1.0, 0.44, 0.22]
            } else if self.spin_lock {
                [0.24, 0.98, 0.62]
            } else {
                accent
            };
            for i in 1..=6 {
                let d = dist * (i as f32) / 6.5;
                frame.trs(
                    MeshId::Orb,
                    [b0.x + dx * d, 0.18, b0.z + dz * d],
                    [0.12; 3],
                    dot_col,
                    0.98,
                );
            }
            frame.trs(
                MeshId::Orb,
                [hx, 0.14, hz],
                [0.22, 0.06, 0.22],
                dot_col,
                0.98,
            );
            if self.spin_lock || self.world.pool_mutator() == PoolMutator::LaserSight {
                let (rx, rz) = if hit_ball {
                    (nx, nz)
                } else {
                    let dp = dx * nx + dz * nz;
                    (dx - 2.0 * dp * nx, dz - 2.0 * dp * nz)
                };
                for i in 1..=3 {
                    let d = (i as f32) * 0.56;
                    frame.trs(
                        MeshId::Orb,
                        [hx + rx * d, 0.16, hz + rz * d],
                        [0.11; 3],
                        [0.98, 0.90, 0.34],
                        0.98,
                    );
                }
            }
        }

        for p in &self.particles {
            frame.particles.push(ParticleDraw::streak(
                Vec3::new(p.0[0], p.0[1], p.0[2]),
                Vec3::new(p.1[0], p.1[1], p.1[2]),
                0.09 * (p.2 / 0.36).clamp(0.25, 1.0),
                p.3,
                1.35,
            ));
        }
    }

    fn hud(&self) -> HudSnapshot {
        HudSnapshot {
            title: self.world.pool_title(),
            date_utc: format_utc_day(self.utc_day),
            score: self.score,
            metric_a_label: "Left",
            metric_a: i64::from(self.balls_left()),
            metric_b_label: "Shots",
            metric_b: i64::from(self.shots_left),
            status: self.caption,
            game_over: self.game_over,
            victory: self.victory,
            board_active: self.spin_lock,
            magnet_active: !self.settled(),
            share_line: format!(
                "{} {} | Score {} | Left {} | Shots {} | Stage {}",
                self.world.pool_title(),
                format_utc_day(self.utc_day),
                self.score,
                self.balls_left(),
                self.shots_left,
                self.stage + 1
            ),
        }
    }

    fn header_flags(&self) -> u32 {
        pack_header_flags(
            true,
            self.game_over,
            self.victory,
            self.reduced_motion,
            self.spin_lock,
            !self.settled(),
        )
    }
}
