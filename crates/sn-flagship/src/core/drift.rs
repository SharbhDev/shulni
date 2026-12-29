//! Pure-Rust 3D Cyber Drift / Isometric Time-Trial Racer (`gid = 6`) across the Trinity.

use crate::core::math::{Mat4, SplitMix64, Vec3};
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_ASPHALT_WET, MAT_BRUSHED_STEEL, MAT_CARBON, MAT_CHROME,
    MAT_ENERGY, MAT_LACQUER, ParticleDraw, SceneFrame, ShockRing, pack_header_flags, push_ring,
    step_rings,
};
use crate::core::sim::{DriftMutator, FlagshipGame, WorldPack};
use core::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

const SEG_COUNT: usize = 72;
const TRACK_HALF_W: f32 = 2.65;
const CRAFT_HALF_W: f32 = 1.12;
const MAX_LAPS: i32 = 3;
const MAX_PARTICLES: usize = 64;
const GATE_SEGS: [usize; 4] = [9, 27, 45, 63];

#[derive(Debug, Clone, Copy)]
struct TrackSeg {
    cx: f32,
    cz: f32,
    nx: f32,
    nz: f32,
    len: f32,
    yaw: f32,
    l_cx: f32,
    l_cz: f32,
    l_yaw: f32,
    l_len: f32,
    r_cx: f32,
    r_cz: f32,
    r_yaw: f32,
    r_len: f32,
    curb_accent: bool,
}

/// Deterministic pure-Rust 3D Cyber Drift simulation.
pub struct DriftGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    stage: u8,
    rng: SplitMix64,
    segs: [TrackSeg; SEG_COUNT],
    total_len: f32,
    time_s: f32,
    race_time_s: f32,
    x: f32,
    z: f32,
    yaw: f32,
    speed: f32,
    drift_yaw: f32,
    drift_t: f32,
    drifting: bool,
    drift_chain: i32,
    nitro: f32,
    boost_t: f32,
    lap: i32,
    sector_mask: u8,
    cur_seg: usize,
    score: i64,
    score_accum: f32,
    started: bool,
    last_actions: u32,
    gate_cd: [f32; 4],
    ghost_u: f32,
    flash_t: f32,
    particles: Vec<(Vec3, Vec3, f32, [f32; 3])>,
    rings: Vec<ShockRing>,
    game_over: bool,
    victory: bool,
    cvd_safe: bool,
    reduced_motion: bool,
    caption: &'static str,
}

impl<W: WorldPack> DriftGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, flags: u32) -> Self {
        let s = stage % 3;
        let (segs, total_len) = build_track(s);
        let p0 = segs[0];
        let seed =
            (u64::from(utc_day) << 16) ^ (u64::from(s) * 0x9E37_79B9_7F4A_7C15) ^ 0x4452_4946;
        Self {
            world,
            utc_day,
            stage: s,
            rng: SplitMix64::new(seed),
            segs,
            total_len,
            time_s: 0.0,
            race_time_s: 0.0,
            x: p0.cx,
            z: p0.cz,
            yaw: p0.yaw,
            speed: 0.0,
            drift_yaw: 0.0,
            drift_t: 0.0,
            drifting: false,
            drift_chain: 0,
            nitro: 50.0,
            boost_t: 0.0,
            lap: 1,
            sector_mask: 0,
            cur_seg: 0,
            score: 0,
            score_accum: 0.0,
            started: false,
            last_actions: 0,
            gate_cd: [0.0; 4],
            ghost_u: 0.04,
            flash_t: 0.0,
            particles: Vec::with_capacity(MAX_PARTICLES),
            rings: Vec::with_capacity(12),
            game_over: false,
            victory: false,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            caption: world.drift_caption_start(),
        }
    }

    fn ring(&mut self, pos: [f32; 3], rgb: [f32; 3]) {
        push_ring(&mut self.rings, pos, rgb, 12, self.reduced_motion);
    }

    pub fn score(&self) -> i64 {
        self.score
    }

    pub fn lap(&self) -> i32 {
        self.lap
    }

    pub fn nitro(&self) -> f32 {
        self.nitro
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn lateral_offset(&self) -> f32 {
        let seg = self.segs[self.cur_seg];
        (self.x - seg.cx) * seg.nx + (self.z - seg.cz) * seg.nz
    }

    fn spawn_spark(&mut self, x: f32, z: f32, rgb: [f32; 3]) {
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        let vx = (self.rng.next_f32() - 0.5) * 3.8;
        let vy = 0.8 + self.rng.next_f32() * 1.8;
        let vz = (self.rng.next_f32() - 0.5) * 3.8;
        self.particles
            .push((Vec3::new(x, 0.14, z), Vec3::new(vx, vy, vz), 0.30, rgb));
    }

    fn sample_spline(&self, u: f32) -> (f32, f32, f32) {
        let wrapped = u.rem_euclid(1.0) * (SEG_COUNT as f32);
        let i0 = (wrapped.floor() as usize) % SEG_COUNT;
        let i1 = (i0 + 1) % SEG_COUNT;
        let f = wrapped.fract();
        let a = self.segs[i0];
        let b = self.segs[i1];
        (
            a.cx + (b.cx - a.cx) * f,
            a.cz + (b.cz - a.cz) * f,
            a.yaw + angle_diff(b.yaw, a.yaw) * f,
        )
    }

    fn update_track_projection(&mut self, audio: &mut Vec<u8>) {
        let mut best_i = self.cur_seg;
        let mut best_d2 = f32::MAX;
        for (i, seg) in self.segs.iter().enumerate() {
            let dx = self.x - seg.cx;
            let dz = self.z - seg.cz;
            let d2 = dx * dx + dz * dz;
            if d2 < best_d2 {
                best_d2 = d2;
                best_i = i;
            }
        }
        let seg = self.segs[best_i];
        let lat = (self.x - seg.cx) * seg.nx + (self.z - seg.cz) * seg.nz;
        let max_lat = TRACK_HALF_W - CRAFT_HALF_W;
        if lat.abs() > max_lat {
            let clamped = lat.signum() * max_lat;
            let corr = clamped - lat;
            self.x += seg.nx * corr;
            self.z += seg.nz * corr;
            self.speed *= 0.88;
            self.yaw += angle_diff(seg.yaw, self.yaw) * 0.28;
            self.spawn_spark(self.x, self.z, [1.0, 0.72, 0.24]);
        }

        // Sequential 4-sector lap validation.
        if (15..=21).contains(&best_i) {
            self.sector_mask |= 1 << 0;
        } else if (33..=39).contains(&best_i) {
            self.sector_mask |= 1 << 1;
        } else if (51..=57).contains(&best_i) {
            self.sector_mask |= 1 << 2;
        } else if best_i <= 4 && self.cur_seg >= SEG_COUNT - 7 && self.sector_mask == 0b111 {
            self.sector_mask = 0;
            self.score += 1000;
            self.nitro = (self.nitro + 30.0).min(100.0);
            if self.lap >= MAX_LAPS {
                self.victory = true;
                self.score += ((90.0 - self.race_time_s).max(0.0) * 40.0) as i64;
                self.caption = "Finish! 3 laps complete — Next Stage or Copy Share Card.";
                audio.push(AudioCue::StageClear as u8);
            } else {
                self.lap += 1;
                self.ring([self.x, 0.24, self.z], self.world.runner_courier_visor());
                self.caption = "Lap complete (+1000)! Nitro recharged.";
                audio.push(AudioCue::Cascade as u8);
            }
        }
        self.cur_seg = best_i;

        // Apex Slipstream / Boost Gates.
        for (gi, &gs) in GATE_SEGS.iter().enumerate() {
            if self.gate_cd[gi] <= 0.0 && best_i == gs {
                self.gate_cd[gi] = 4.0;
                let (refill, bonus) = match self.world.drift_mutator() {
                    DriftMutator::SlipstreamGate => (35.0, 260),
                    _ => (18.0, 140),
                };
                self.nitro = (self.nitro + refill).min(100.0);
                self.score += bonus * i64::from((self.drift_chain + 1).min(3));
                self.flash_t = 0.14;
                let g = self.segs[gs];
                self.spawn_spark(g.cx, g.cz, self.world.runner_courier_visor());
                self.ring([g.cx, 0.22, g.cz], self.world.runner_courier_visor());
                self.caption = if self.world.drift_mutator() == DriftMutator::SlipstreamGate {
                    "Slipstream gate! +35% Nitro charged."
                } else {
                    "Apex gate cleared!"
                };
                audio.push(AudioCue::Pickup as u8);
            }
        }
    }
}

fn angle_diff(a: f32, b: f32) -> f32 {
    let mut d = (a - b) % TAU;
    if d > PI {
        d -= TAU;
    } else if d < -PI {
        d += TAU;
    }
    d
}

fn catmull_rom(
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    p3: (f32, f32),
    t: f32,
) -> (f32, f32) {
    let t2 = t * t;
    let t3 = t2 * t;
    let x = 0.5
        * ((2.0 * p1.0)
            + (-p0.0 + p2.0) * t
            + (2.0 * p0.0 - 5.0 * p1.0 + 4.0 * p2.0 - p3.0) * t2
            + (-p0.0 + 3.0 * p1.0 - 3.0 * p2.0 + p3.0) * t3);
    let z = 0.5
        * ((2.0 * p1.1)
            + (-p0.1 + p2.1) * t
            + (2.0 * p0.1 - 5.0 * p1.1 + 4.0 * p2.1 - p3.1) * t2
            + (-p0.1 + 3.0 * p1.1 - 3.0 * p2.1 + p3.1) * t3);
    (x, z)
}

fn build_track(stage: u8) -> ([TrackSeg; SEG_COUNT], f32) {
    let ctrl: [f32; 24] = match stage % 3 {
        1 => [
            0.0, 12.5, 9.5, 12.0, 16.0, 6.5, 15.0, -2.0, 9.0, -6.5, 7.5, -12.5, -1.0, -14.0, -10.5,
            -11.0, -16.0, -4.0, -13.5, 3.0, -14.5, 9.5, -8.0, 12.5,
        ],
        2 => [
            0.0, 12.0, 10.5, 11.5, 16.5, 5.0, 14.0, -3.0, 14.5, -10.5, 5.0, -13.5, -3.5, -10.5,
            -12.5, -11.5, -16.5, -4.0, -14.0, 4.0, -13.5, 10.5, -7.0, 12.0,
        ],
        _ => [
            0.0, 12.0, 9.5, 11.8, 16.0, 6.0, 16.0, -3.5, 10.5, -10.8, 2.0, -11.5, -6.5, -12.5,
            -14.5, -8.5, -16.5, -0.5, -13.5, 5.5, -12.0, 10.5, -6.8, 12.0,
        ],
    };
    let n = 12usize;
    let c = |k: usize| (ctrl[k * 2], ctrl[k * 2 + 1]);
    let mut pts = [(0.0f32, 0.0f32); SEG_COUNT];
    for (i, slot) in pts.iter_mut().enumerate() {
        let u = (i as f32) / (SEG_COUNT as f32) * (n as f32);
        let seg = (u.floor() as usize) % n;
        *slot = catmull_rom(
            c((seg + n - 1) % n),
            c(seg),
            c((seg + 1) % n),
            c((seg + 2) % n),
            u.fract(),
        );
    }

    // Compute miter-bisector vertex normals for watertight outer/inner curbs.
    let curb_off = TRACK_HALF_W + 0.10;
    let mut l_pts = [(0.0f32, 0.0f32); SEG_COUNT];
    let mut r_pts = [(0.0f32, 0.0f32); SEG_COUNT];
    for i in 0..SEG_COUNT {
        let prev = pts[(i + SEG_COUNT - 1) % SEG_COUNT];
        let cur = pts[i];
        let next = pts[(i + 1) % SEG_COUNT];

        let in_dx = cur.0 - prev.0;
        let in_dz = cur.1 - prev.1;
        let in_len = (in_dx * in_dx + in_dz * in_dz).sqrt().max(0.001);
        let n_in = (-in_dz / in_len, in_dx / in_len);

        let out_dx = next.0 - cur.0;
        let out_dz = next.1 - cur.1;
        let out_len = (out_dx * out_dx + out_dz * out_dz).sqrt().max(0.001);
        let n_out = (-out_dz / out_len, out_dx / out_len);

        let bx = n_in.0 + n_out.0;
        let bz = n_in.1 + n_out.1;
        let b_len = (bx * bx + bz * bz).sqrt();
        let (vx, vz) = if b_len > 0.001 {
            (bx / b_len, bz / b_len)
        } else {
            n_out
        };
        l_pts[i] = (cur.0 - vx * curb_off, cur.1 - vz * curb_off);
        r_pts[i] = (cur.0 + vx * curb_off, cur.1 + vz * curb_off);
    }

    let mut segs = [TrackSeg {
        cx: 0.0,
        cz: 0.0,
        nx: 0.0,
        nz: 1.0,
        len: 1.0,
        yaw: 0.0,
        l_cx: 0.0,
        l_cz: 0.0,
        l_yaw: 0.0,
        l_len: 1.0,
        r_cx: 0.0,
        r_cz: 0.0,
        r_yaw: 0.0,
        r_len: 1.0,
        curb_accent: false,
    }; SEG_COUNT];
    let mut total = 0.0f32;
    for i in 0..SEG_COUNT {
        let next_i = (i + 1) % SEG_COUNT;
        let a = pts[i];
        let b = pts[next_i];
        let dx = b.0 - a.0;
        let dz = b.1 - a.1;
        let len = (dx * dx + dz * dz).sqrt().max(0.2);
        let tx = dx / len;
        let tz = dz / len;
        total += len;

        let la = l_pts[i];
        let lb = l_pts[next_i];
        let ldx = lb.0 - la.0;
        let ldz = lb.1 - la.1;
        let l_len = (ldx * ldx + ldz * ldz).sqrt().max(0.1);

        let ra = r_pts[i];
        let rb = r_pts[next_i];
        let rdx = rb.0 - ra.0;
        let rdz = rb.1 - ra.1;
        let r_len = (rdx * rdx + rdz * rdz).sqrt().max(0.1);

        segs[i] = TrackSeg {
            cx: (a.0 + b.0) * 0.5,
            cz: (a.1 + b.1) * 0.5,
            nx: -tz,
            nz: tx,
            len,
            yaw: tx.atan2(tz),
            l_cx: (la.0 + lb.0) * 0.5,
            l_cz: (la.1 + lb.1) * 0.5,
            l_yaw: ldx.atan2(ldz),
            l_len,
            r_cx: (ra.0 + rb.0) * 0.5,
            r_cz: (ra.1 + rb.1) * 0.5,
            r_yaw: rdx.atan2(rdz),
            r_len,
            curb_accent: i % 2 == 0,
        };
    }
    (segs, total)
}

impl<W: WorldPack> FlagshipGame for DriftGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        if (input.options & OPT_RESTART) != 0 {
            let opt = (input.options & (OPT_CVD_SAFE | OPT_REDUCED_MOTION))
                | if self.cvd_safe { OPT_CVD_SAFE } else { 0 };
            *self = Self::new(self.world, self.utc_day, self.stage, opt);
            return;
        }
        if (input.actions & IN_STAGE_NEXT) != 0 {
            let next = (self.stage + 1) % 3;
            let opt = if self.cvd_safe { OPT_CVD_SAFE } else { 0 }
                | if self.reduced_motion {
                    OPT_REDUCED_MOTION
                } else {
                    0
                };
            *self = Self::new(self.world, self.utc_day, next, opt);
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
        for cd in &mut self.gate_cd {
            *cd = (*cd - dt).max(0.0);
        }

        let throttle = (input.actions & IN_JUMP) != 0;
        let brake = (input.actions & IN_ROLL) != 0;
        let steer: f32 = (if (input.actions & IN_LEFT) != 0 {
            1.0
        } else {
            0.0
        }) - (if (input.actions & IN_RIGHT) != 0 {
            1.0
        } else {
            0.0
        });
        let want_drift = (input.actions & IN_SWAP) != 0;
        if throttle || steer.abs() > 0.0 || want_drift {
            self.started = true;
        }
        if (rising & IN_BOARD) != 0 && self.nitro >= 30.0 {
            self.nitro -= 30.0;
            self.boost_t = 2.2;
            self.flash_t = 0.16;
            self.ring([self.x, 0.22, self.z], [1.0, 0.56, 0.14]);
            self.caption = "Nitro engaged!";
            audio.push(AudioCue::SpecialBlast as u8);
        }

        if self.started {
            self.race_time_s += dt;
            self.boost_t = (self.boost_t - dt).max(0.0);
            let boost_bonus = if self.boost_t > 0.0 {
                if self.world.drift_mutator() == DriftMutator::ThermalNitro {
                    6.8
                } else {
                    5.5
                }
            } else {
                0.0
            };
            let max_spd = 17.5 + boost_bonus;
            if throttle {
                self.speed = (self.speed + 18.0 * dt).min(max_spd);
            } else if brake {
                self.speed = (self.speed - 22.0 * dt).max(-4.5);
            } else {
                let target = if self.boost_t > 0.0 { max_spd } else { 7.5 };
                self.speed += (target - self.speed) * (dt * 2.4).min(1.0);
            }

            let was_drifting = self.drifting;
            self.drifting = want_drift && self.speed > 5.5 && steer.abs() > 0.1;
            let turn_rate = if self.drifting { 2.95 } else { 1.95 };
            let spd_factor = (self.speed.abs() / 10.0).clamp(0.35, 1.15);
            self.yaw += steer * turn_rate * spd_factor * dt;

            let target_slip = if self.drifting { steer * 0.44 } else { 0.0 };
            self.drift_yaw += (target_slip - self.drift_yaw) * (dt * 9.0).min(1.0);
            if self.drifting {
                self.drift_t += dt;
                self.nitro = (self.nitro + 18.0 * dt).min(100.0);
                self.score_accum += 42.0 * dt * ((self.drift_chain + 1).min(3) as f32);
                if self.rng.next_f32() > 0.45 {
                    self.spawn_spark(self.x, self.z, [1.0, 0.56, 0.14]);
                }
            } else if was_drifting && self.drift_t > 0.35 {
                self.drift_chain = (self.drift_chain + 1).min(3);
                if self.world.drift_mutator() == DriftMutator::ThermalNitro && self.drift_t > 0.65 {
                    self.boost_t = self.boost_t.max(1.8);
                    self.ring([self.x, 0.22, self.z], [1.0, 0.42, 0.12]);
                    self.caption = "Thermal Afterburner ignited (+28% speed)!";
                    audio.push(AudioCue::BoardOn as u8);
                }
                self.drift_t = 0.0;
            } else if !self.drifting {
                self.drift_t = 0.0;
            }

            let move_yaw = self.yaw - self.drift_yaw * 0.35;
            self.x += move_yaw.sin() * self.speed * dt;
            self.z += move_yaw.cos() * self.speed * dt;
            self.update_track_projection(audio);

            // Ghost paces along the racing line.
            let ghost_spd = 12.4 / self.total_len.max(1.0);
            self.ghost_u = (self.ghost_u + ghost_spd * dt).rem_euclid(1.0);
            if self.world.drift_mutator() == DriftMutator::GhostSplit {
                let player_u = (self.cur_seg as f32) / (SEG_COUNT as f32);
                if (player_u - self.ghost_u).rem_euclid(1.0) < 0.35 {
                    self.score_accum += 30.0 * dt;
                }
            }
            if self.score_accum >= 1.0 {
                let whole = self.score_accum.floor() as i64;
                self.score += whole;
                self.score_accum -= whole as f32;
            }
            if self.boost_t > 0.0 && self.rng.next_f32() > 0.35 {
                self.spawn_spark(
                    self.x - self.yaw.sin() * 0.65,
                    self.z - self.yaw.cos() * 0.65,
                    self.world.runner_courier_visor(),
                );
            }
        }

        crate::core::scene::step_v3(&mut self.particles, dt, 5.2);
        step_rings(&mut self.rings, dt, 0.45);
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let opt = self.world.optics(self.cvd_safe);
        let accent = opt.primary;
        let rail_rgb = self.world.runner_rail_color();
        let pal = self.world.match3_gem_palette(self.cvd_safe);

        let fov = (0.72_f32 + if self.boost_t > 0.0 { 0.08 } else { 0.0 }).min(0.84);
        frame.setup_top(
            self.time_s,
            0.0,
            [
                self.x - self.yaw.sin() * 2.4,
                13.2,
                self.z + 12.8 - self.yaw.cos() * 1.8,
            ],
            [
                self.x + self.yaw.sin() * 2.6,
                0.0,
                self.z + self.yaw.cos() * 2.6,
            ],
            fov,
        );
        frame.set_env(
            self.world.runner_bg_fog(),
            0.011,
            self.world.runner_light(),
            [-0.36, 0.86, 0.36],
            0.82,
        );
        frame.ortho_light(
            [-20.0, 20.0, -20.0, 20.0, 0.5, 42.0],
            [self.x - 8.0, 18.0, self.z + 8.0],
            [self.x, 0.0, self.z],
        );
        frame.set_fx(self.reduced_motion, self.flash_t * 0.26, true);
        frame.mirror_floor_y = Some(-0.06);
        frame.post_fx.chroma_aberration = if self.boost_t > 0.0 { 0.32 } else { 0.0 };
        frame.push_light(
            [
                self.x + self.yaw.sin() * 2.2,
                0.9,
                self.z + self.yaw.cos() * 2.2,
            ],
            11.0,
            [1.0, 0.96, 0.84],
            2.1,
        );
        if self.boost_t > 0.0 || self.drifting {
            frame.push_light(
                [
                    self.x - self.yaw.sin() * 1.4,
                    0.6,
                    self.z - self.yaw.cos() * 1.4,
                ],
                8.5,
                if self.boost_t > 0.0 {
                    [1.0, 0.52, 0.14]
                } else {
                    accent
                },
                2.4,
            );
        }

        // Road ribbon slabs, centerline dashes, and watertight vertex-to-vertex curbs.
        let road_w = TRACK_HALF_W * 2.0 + 0.16;
        for (i, seg) in self.segs.iter().enumerate() {
            let slab_col = if i == 0 {
                [0.075, 0.095, 0.14]
            } else {
                [0.028, 0.036, 0.054]
            };
            let slab_y = -0.06 - ((i % 2) as f32) * 0.004;
            frame.mat_trrs(
                MeshId::Slab,
                [seg.cx, slab_y, seg.cz],
                [seg.yaw, 0.0, 0.0],
                [road_w / 9.6, 0.8, (seg.len * 1.65) / 8.4],
                slab_col,
                if i == 0 { 0.14 } else { 0.0 },
                MAT_ASPHALT_WET,
            );
            if i % 2 == 0 && i != 0 {
                frame.mat_trrs(
                    MeshId::Rail,
                    [seg.cx, -0.02, seg.cz],
                    [seg.yaw, 0.0, 0.0],
                    [0.55, 0.14, (seg.len * 0.52) / 8.4],
                    accent,
                    0.26,
                    MAT_ENERGY,
                );
            }
            let (curb_col, curb_em, curb_mat) = if seg.curb_accent {
                (accent, 0.48, MAT_ENERGY)
            } else {
                (rail_rgb, 0.04, MAT_BRUSHED_STEEL)
            };
            frame.mat_trrs(
                MeshId::Rail,
                [seg.l_cx, 0.02, seg.l_cz],
                [seg.l_yaw, 0.0, 0.0],
                [0.95, 1.15, (seg.l_len + 0.12) / 8.4],
                curb_col,
                curb_em,
                curb_mat,
            );
            frame.mat_trrs(
                MeshId::Rail,
                [seg.r_cx, 0.02, seg.r_cz],
                [seg.r_yaw, 0.0, 0.0],
                [0.95, 1.15, (seg.r_len + 0.12) / 8.4],
                curb_col,
                curb_em,
                curb_mat,
            );
        }

        let s0 = self.segs[0];
        for side in [-1.0_f32, 1.0_f32] {
            let px = s0.cx + s0.nx * side * (TRACK_HALF_W + 0.2);
            let pz = s0.cz + s0.nz * side * (TRACK_HALF_W + 0.2);
            frame.mat_trrs(
                MeshId::BevelCube,
                [px, 0.95, pz],
                [s0.yaw + FRAC_PI_4, 0.0, 0.0],
                [0.55, 2.5, 0.55],
                rail_rgb,
                0.20,
                MAT_BRUSHED_STEEL,
            );
        }
        frame.mat_trrs(
            MeshId::Rail,
            [s0.cx, 1.95, s0.cz],
            [s0.yaw + FRAC_PI_2, 0.0, 0.0],
            [1.4, 1.2, (road_w + 0.6) / 8.4],
            accent,
            0.95,
            MAT_ENERGY,
        );

        for (gi, &gs) in GATE_SEGS.iter().enumerate() {
            let g = self.segs[gs];
            let active = self.gate_cd[gi] <= 0.0;
            let col = if active {
                pal[gi % 6]
            } else {
                [0.22, 0.26, 0.34]
            };
            frame.mat_trrs(
                MeshId::Rail,
                [g.cx, -0.01, g.cz],
                [g.yaw + FRAC_PI_2, 0.0, 0.0],
                [1.8, 0.25, (TRACK_HALF_W * 2.0 - 0.5) / 8.4],
                col,
                if active { 0.85 } else { 0.10 },
                MAT_ENERGY,
            );
            for side in [-1.0_f32, 1.0_f32] {
                let px = g.cx + g.nx * side * (TRACK_HALF_W - 0.1);
                let pz = g.cz + g.nz * side * (TRACK_HALF_W - 0.1);
                frame.gem_trrs(
                    MeshId::CutDiamond,
                    [px, 0.72, pz],
                    [self.time_s * 1.8, 0.0, 0.0],
                    [0.46; 3],
                    col,
                    0.92,
                );
            }
        }

        for k in 0..12_usize {
            let ang = (k as f32) * TAU / 12.0;
            let rad = 23.5 + ((k % 3) as f32) * 2.0;
            let (mx, mz, h) = (
                ang.cos() * rad,
                ang.sin() * rad,
                3.6 + ((k * 7) % 5) as f32 * 0.9,
            );
            let bcol = if k % 2 == 0 { accent } else { pal[k % 6] };
            frame.mat_trrs(
                MeshId::BevelCube,
                [mx, h * 0.5 - 0.06, mz],
                [FRAC_PI_4, 0.0, 0.0],
                [2.6, h, 2.6],
                [0.09, 0.12, 0.18],
                0.0,
                MAT_CARBON,
            );
            frame.mat_trrs(
                MeshId::BevelCube,
                [mx, h * 0.5 - 0.3, mz],
                [FRAC_PI_4, 0.0, 0.0],
                [2.72, h * 0.10, 2.72],
                bcol,
                1.05,
                MAT_ENERGY,
            );
            frame.mat_trrs(
                MeshId::BevelCube,
                [mx, h - 0.4, mz],
                [FRAC_PI_4, 0.0, 0.0],
                [2.25, 0.20, 2.25],
                [0.78, 0.84, 0.94],
                0.0,
                MAT_CHROME,
            );
            frame.mat_trs(
                MeshId::Orb,
                [mx, h + 0.1, mz],
                [0.42; 3],
                bcol,
                1.25,
                MAT_ENERGY,
            );
        }

        let visual_yaw = self.yaw + self.drift_yaw;
        let boost = self.boost_t > 0.0;
        let car_s = 0.80_f32;
        let body_col = if boost {
            [1.0, 0.42, 0.14]
        } else {
            self.world.runner_train_color()
        };
        let (sy, cy) = (visual_yaw.sin(), visual_yaw.cos());
        let roll_ang = -self.drift_yaw * 0.22;
        let pitch_ang = if boost { -0.05 } else { 0.0 };
        frame.push_light([self.x, 0.45, self.z], 6.5, accent, 1.3);
        frame.instances.push(InstanceDraw::with_mat(
            MeshId::Orb,
            Mat4::trrs(
                [self.x, -0.046, self.z],
                visual_yaw,
                0.0,
                0.0,
                [1.05, 0.012, 1.65],
            ),
            [0.11, 0.14, 0.20],
            0.78,
            crate::core::scene::MAT_CONTACT_SHADOW,
        ));
        frame.mat_trrs(
            MeshId::Rail,
            [self.x, 0.08, self.z],
            [visual_yaw, pitch_ang, roll_ang],
            [0.52 * car_s, 0.08, (2.2 * car_s) / 8.4],
            accent,
            if boost { 1.45 } else { 0.95 },
            MAT_ENERGY,
        );
        frame.mat_trrs(
            MeshId::DriftCar,
            [self.x, 0.16, self.z],
            [visual_yaw, pitch_ang, roll_ang],
            [car_s; 3],
            body_col,
            if boost { 0.35 } else { 0.0 },
            MAT_LACQUER,
        );
        frame.mat_trrs(
            MeshId::BevelCube,
            [
                self.x - sy * 0.10 * car_s,
                0.52 * car_s + 0.14,
                self.z - cy * 0.10 * car_s,
            ],
            [visual_yaw, pitch_ang, roll_ang],
            [0.92 * car_s, 0.24 * car_s, 1.18 * car_s],
            [0.04, 0.08, 0.14],
            0.04,
            MAT_LACQUER,
        );
        let spin_w = self.time_s * self.speed * 1.4;
        for (wx, wz) in [
            (-0.84_f32 * car_s, 0.98_f32 * car_s),
            (0.84 * car_s, 0.98 * car_s),
            (-0.86 * car_s, -0.96 * car_s),
            (0.86 * car_s, -0.96 * car_s),
        ] {
            let (px, pz) = (self.x + cy * wx + sy * wz, self.z - sy * wx + cy * wz);
            let steer = if wz > 0.0 {
                -self.drift_yaw * 0.45
            } else {
                0.0
            };
            frame.mat_trrs(
                MeshId::Ring,
                [px, 0.25, pz],
                [visual_yaw + steer, spin_w, FRAC_PI_2],
                [0.46 * car_s, 0.65 * car_s, 0.46 * car_s],
                [0.06, 0.07, 0.09],
                0.0,
                MAT_CARBON,
            );
            frame.mat_trrs(
                MeshId::BevelCube,
                [px, 0.25, pz],
                [visual_yaw + steer, spin_w, 0.0],
                [0.10 * car_s, 0.34 * car_s, 0.08 * car_s],
                [0.86, 0.90, 0.96],
                0.08,
                MAT_CHROME,
            );
            frame.mat_trs(
                MeshId::Orb,
                [px, 0.25, pz],
                [0.24 * car_s; 3],
                [0.86, 0.90, 0.96],
                0.05,
                MAT_CHROME,
            );
        }
        for side in [-0.56_f32 * car_s, 0.56_f32 * car_s] {
            frame.mat_trs(
                MeshId::Orb,
                [
                    self.x + sy * 1.56 * car_s + cy * side,
                    0.32,
                    self.z + cy * 1.56 * car_s - sy * side,
                ],
                [0.18 * car_s, 0.12 * car_s, 0.12 * car_s],
                [1.0, 0.96, 0.80],
                2.2,
                MAT_ENERGY,
            );
            let (bx, bz) = (
                self.x - sy * 1.62 * car_s + cy * side * 0.72,
                self.z - cy * 1.62 * car_s - sy * side * 0.72,
            );
            frame.mat_trs(
                MeshId::Orb,
                [bx, 0.32, bz],
                [if boost { 0.28 * car_s } else { 0.16 * car_s }; 3],
                if boost {
                    [1.0, 0.65, 0.16]
                } else {
                    [1.0, 0.16, 0.18]
                },
                if boost { 2.4 } else { 1.4 },
                MAT_ENERGY,
            );
            if self.drifting && self.speed > 5.0 && !self.reduced_motion {
                frame.particles.push(ParticleDraw::streak(
                    Vec3::new(bx, 0.12, bz),
                    Vec3::new(-sy * 5.0, 0.9, -cy * 5.0),
                    0.11,
                    [1.0, 0.56, 0.14],
                    1.75,
                ));
            }
            if self.speed > 6.0 && !self.reduced_motion {
                frame.particles.push(ParticleDraw::streak(
                    Vec3::new(bx - sy * 0.12, 0.28, bz - cy * 0.12),
                    Vec3::new(
                        -sy * (if boost { 9.0 } else { 3.5 }),
                        0.0,
                        -cy * (if boost { 9.0 } else { 3.5 }),
                    ),
                    if boost { 0.18 } else { 0.09 },
                    if boost { [1.0, 0.62, 0.18] } else { accent },
                    if boost { 2.2 } else { 1.1 },
                ));
            }
        }
        if boost {
            frame.particles.push(ParticleDraw::ring(
                Vec3::new(self.x - sy * 1.9 * car_s, 0.34, self.z - cy * 1.9 * car_s),
                0.85 + (self.time_s * 12.0).sin().abs() * 0.25,
                [1.0, 0.58, 0.16],
                1.6,
            ));
        }

        let (gx, gz, gyaw) = self.sample_spline(self.ghost_u);
        frame.mat_trs(
            MeshId::Ring,
            [gx, 0.04, gz],
            [1.15, 0.08, 1.15],
            pal[4],
            1.05,
            MAT_ENERGY,
        );
        frame.gem_trrs(
            MeshId::DriftCar,
            [gx, 0.16, gz],
            [gyaw, 0.0, 0.0],
            [0.95 * car_s; 3],
            pal[4],
            0.88,
        );
        frame.emit_rain(
            [self.x, 0.0, self.z],
            self.time_s,
            opt.rain,
            self.reduced_motion,
        );
        frame.emit_rings(&self.rings, 0.45, 0.45, 2.8);
        frame.emit_v3(&self.particles, 0.08, 0.30, 1.45);
    }

    fn hud(&self) -> HudSnapshot {
        let (a, b) = (
            ("Lap", i64::from(self.lap)),
            ("Nitro", self.nitro.round() as i64),
        );
        let f = [
            self.game_over,
            self.victory,
            self.boost_t > 0.0 || self.drifting,
            self.drift_chain > 0,
        ];
        let ex = format!(
            "Lap {}/{MAX_LAPS} | {:.1}s | Stage {}",
            self.lap,
            self.race_time_s,
            self.stage + 1
        );
        HudSnapshot::make(
            self.world.drift_title(),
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
        let a = self.boost_t > 0.0 || self.drifting;
        pack_header_flags(true, go, vi, rm, a, self.drift_chain > 0)
    }
}
