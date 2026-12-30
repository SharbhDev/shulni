//! Pure-Rust 3D Ten-Pin Bowling (`gid = 10`) across the Sharbh Trinity.

use crate::core::math::{Mat4, Vec3};
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_ASPHALT_WET, MAT_BALL_STRIPE, MAT_BRUSHED_STEEL, MAT_ENERGY,
    MAT_LACQUER, ParticleDraw, SceneFrame, ShockRing, pack_header_flags, push_ring, step_rings,
    step_sparks,
};
use crate::core::sim::{BowlMutator, FlagshipGame, WorldPack};
use core::f32::consts::{FRAC_PI_2, TAU};

type Spark = ([f32; 3], [f32; 3], f32, [f32; 3]);

const LANE_HW: f32 = 1.65;
const GUTTER_X: f32 = 1.98;
const BALL_R: f32 = 0.24;
const PIN_R: f32 = 0.13;
const START_Z: f32 = 8.4;
const HEADPIN_Z: f32 = -8.6;
const END_Z: f32 = -12.6;
const MAX_PARTICLES: usize = 48;

#[derive(Debug, Clone, Copy)]
struct Pin {
    x: f32,
    z: f32,
    vx: f32,
    vz: f32,
    tilt: f32,
    vtilt: f32,
    standing: bool,
    counted: bool,
}

pub struct BowlGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    oil_pattern: u8,
    cvd_safe: bool,
    reduced_motion: bool,
    pins: [Pin; 10],
    bx: f32,
    bz: f32,
    vx: f32,
    vz: f32,
    roll_x: f32,
    roll_z: f32,
    rolling: bool,
    in_gutter: bool,
    aim_x: f32,
    spin: f32,
    power: f32,
    mutator_on: bool,
    rolls: [u8; 21],
    roll_n: usize,
    frame_idx: u8,
    ball_in_frame: u8,
    bonus_score: i64,
    roll_pins: u8,
    settle_t: f32,
    last_ptr: (f32, f32),
    flash_t: f32,
    time_s: f32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    particles: Vec<Spark>,
    rings: Vec<ShockRing>,
}

fn rack_pins() -> [Pin; 10] {
    let mut pins = [Pin {
        x: 0.0,
        z: 0.0,
        vx: 0.0,
        vz: 0.0,
        tilt: 0.0,
        vtilt: 0.0,
        standing: true,
        counted: false,
    }; 10];
    let dx = 0.68_f32;
    let dz = 0.60_f32;
    let mut i = 0usize;
    for row in 0..4 {
        for col in 0..=row {
            pins[i].x = ((col as f32) - (row as f32) * 0.5) * dx;
            pins[i].z = HEADPIN_Z - (row as f32) * dz;
            i += 1;
        }
    }
    pins
}

pub fn tenpin_score(rolls: &[u8; 21], roll_n: usize) -> i64 {
    let mut total = 0_i64;
    let mut i = 0usize;
    for _ in 0..10 {
        if i >= roll_n {
            break;
        }
        let r0 = i64::from(rolls[i]);
        if r0 == 10 {
            let b1 = rolls.get(i + 1).copied().unwrap_or(0);
            let b2 = rolls.get(i + 2).copied().unwrap_or(0);
            total += 10 + i64::from(b1) + i64::from(b2);
            i += 1;
        } else {
            let r1 = i64::from(rolls.get(i + 1).copied().unwrap_or(0));
            if r0 + r1 == 10 {
                let b = rolls.get(i + 2).copied().unwrap_or(0);
                total += 10 + i64::from(b);
            } else {
                total += r0 + r1;
            }
            i += 2;
        }
    }
    total
}

impl<W: WorldPack> BowlGame<W> {
    pub fn new(world: W, utc_day: u32, oil_pattern: u8, flags: u32) -> Self {
        let mut g = Self {
            world,
            utc_day,
            oil_pattern: oil_pattern % 3,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            pins: rack_pins(),
            bx: 0.0,
            bz: START_Z,
            vx: 0.0,
            vz: 0.0,
            roll_x: 0.0,
            roll_z: 0.0,
            rolling: false,
            in_gutter: false,
            aim_x: 0.0,
            spin: 0.0,
            power: 0.78,
            mutator_on: true,
            rolls: [0; 21],
            roll_n: 0,
            frame_idx: 0,
            ball_in_frame: 0,
            bonus_score: 0,
            roll_pins: 0,
            settle_t: 0.0,
            last_ptr: (0.0, 0.0),
            flash_t: 0.0,
            time_s: 0.0,
            game_over: false,
            victory: false,
            caption: world.bowl_caption_start(),
            particles: Vec::with_capacity(MAX_PARTICLES),
            rings: Vec::with_capacity(10),
        };
        g.bx = g.aim_x;
        g
    }

    pub fn aim_x(&self) -> f32 {
        self.aim_x
    }

    pub fn ball_z(&self) -> f32 {
        self.bz
    }

    pub fn standing_pins(&self) -> u8 {
        self.pins.iter().filter(|p| p.standing).count() as u8
    }

    pub fn score(&self) -> i64 {
        tenpin_score(&self.rolls, self.roll_n) + self.bonus_score
    }

    pub fn roll_now(&mut self, audio: &mut Vec<u8>) {
        if self.rolling || self.victory || self.game_over {
            return;
        }
        self.bx = self.aim_x;
        self.bz = START_Z;
        let speed = 11.5 + self.power * 7.5;
        self.vx = -self.spin * 0.45;
        self.vz = -speed;
        self.rolling = true;
        self.in_gutter = false;
        self.roll_pins = 0;
        self.settle_t = 0.0;
        audio.push(AudioCue::LaneShift as u8);
    }

    fn ring(&mut self, pos: [f32; 3], rgb: [f32; 3]) {
        push_ring(&mut self.rings, pos, rgb, 10, self.reduced_motion);
    }

    fn spawn_sparks(&mut self, x: f32, z: f32, rgb: [f32; 3], n: usize) {
        if n >= 6 {
            self.ring([x, 0.14, z], rgb);
        }
        if self.reduced_motion {
            return;
        }
        for i in 0..n {
            if self.particles.len() >= MAX_PARTICLES {
                break;
            }
            let a = (i as f32) * 1.15 + self.time_s * 3.0;
            self.particles.push((
                [x, 0.36, z],
                [a.cos() * 2.8, 2.4 + (i % 3) as f32 * 0.8, a.sin() * 2.8],
                0.38,
                rgb,
            ));
        }
    }

    fn finish_roll(&mut self, audio: &mut Vec<u8>) {
        let knocked = self.roll_pins.min(10);
        if self.roll_n < 21 {
            self.rolls[self.roll_n] = knocked;
            self.roll_n += 1;
        }
        self.rolling = false;
        let standing = self.standing_pins();
        if self.frame_idx < 9 {
            if self.ball_in_frame == 0 && knocked == 10 {
                self.bonus_score += match self.world.bowl_mutator() {
                    BowlMutator::LaserPin if self.mutator_on => 25,
                    BowlMutator::HeavyStrike => 50,
                    BowlMutator::RefractSplit => 30,
                    _ => 0,
                };
                self.frame_idx += 1;
                self.pins = rack_pins();
                self.caption = "STRIKE! Full pin rack reset.";
                self.flash_t = 0.55;
                self.ring([0.0, 0.22, HEADPIN_Z], [0.98, 0.82, 0.24]);
                audio.push(AudioCue::StageClear as u8);
            } else if self.ball_in_frame == 0 {
                self.ball_in_frame = 1;
                self.caption = if standing == 0 {
                    "Spare line clear!"
                } else {
                    "Second ball: pick up the spare."
                };
                self.pins
                    .iter_mut()
                    .filter(|p| !p.standing)
                    .for_each(|p| p.counted = true);
            } else {
                self.frame_idx += 1;
                self.ball_in_frame = 0;
                self.caption = if standing == 0 {
                    audio.push(AudioCue::SpecialBlast as u8);
                    "SPARE! Clean rack bonus active."
                } else {
                    "Next frame ready."
                };
                self.pins = rack_pins();
            }
        } else {
            let f10_done = (self.ball_in_frame == 1 && self.rolls[self.roll_n - 2] + knocked < 10)
                || self.ball_in_frame >= 2;
            if f10_done {
                self.victory = true;
                self.caption = "10 frames complete! Press Next Stage or R.";
                audio.push(AudioCue::StageClear as u8);
            } else {
                self.ball_in_frame += 1;
                if standing == 0 {
                    self.pins = rack_pins();
                    self.caption = "Frame 10 bonus roll! Full rack.";
                } else {
                    self.pins
                        .iter_mut()
                        .filter(|p| !p.standing)
                        .for_each(|p| p.counted = true);
                    self.caption = "Frame 10 roll continues.";
                }
            }
        }
        self.bx = self.aim_x;
        self.bz = START_Z;
        self.vx = 0.0;
        self.vz = 0.0;
    }

    fn step_physics(&mut self, dt: f32, audio: &mut Vec<u8>) {
        if self.in_gutter {
            self.bx += ((if self.bx < 0.0 { -GUTTER_X } else { GUTTER_X }) - self.bx) * 10.0 * dt;
            self.vx = 0.0;
        } else {
            let pattern_hook = match self.oil_pattern {
                0 => 2.1,
                1 => 2.9,
                _ => 1.5,
            };
            let hook_mul = if self.world.bowl_mutator() == BowlMutator::RefractSplit {
                1.22
            } else {
                1.0
            };
            self.vx += self.spin * pattern_hook * hook_mul * dt;
            self.vx *= 1.0 - (0.35 * dt);
        }
        self.bx += self.vx * dt;
        self.bz += self.vz * dt;
        self.roll_x = (self.roll_x + (self.vz * dt) / BALL_R).rem_euclid(TAU);
        self.roll_z = (self.roll_z - (self.vx * dt) / BALL_R).rem_euclid(TAU);
        self.vz *= 1.0 - (0.04 * dt);

        if !self.in_gutter && self.bz > HEADPIN_Z - 1.5 && self.bx.abs() > LANE_HW - BALL_R * 0.4 {
            self.in_gutter = true;
            self.caption = "Gutter ball! Adjust aim or hook.";
            audio.push(AudioCue::Stumble as u8);
        }

        let mass_boost = if self.world.bowl_mutator() == BowlMutator::HeavyStrike && self.mutator_on
        {
            1.22
        } else {
            1.0
        };
        let min_bp = BALL_R + PIN_R;
        if !self.in_gutter {
            let mut hit_sparks: Vec<(f32, f32)> = Vec::new();
            for p in &mut self.pins {
                if !p.standing {
                    continue;
                }
                let dx = p.x - self.bx;
                let dz = p.z - self.bz;
                let dist = dx.hypot(dz);
                if dist < min_bp {
                    let nx = if dist > 1e-4 { dx / dist } else { 0.0 };
                    let nz = if dist > 1e-4 { dz / dist } else { -1.0 };
                    p.standing = false;
                    p.vx += (nx * 5.2 + self.vx * 0.6) * mass_boost;
                    p.vz += (nz * 6.8 + self.vz * 0.72) * mass_boost;
                    p.vtilt = 8.5 * mass_boost;
                    self.vx -= nx * 0.35;
                    self.roll_pins += 1;
                    hit_sparks.push((p.x, p.z));
                }
            }
            if !hit_sparks.is_empty() {
                audio.push(AudioCue::GemMatch as u8);
                let col = self.world.runner_courier_visor();
                for (hx, hz) in hit_sparks {
                    self.spawn_sparks(hx, hz, col, 4);
                }
            }
        }

        // Pin-to-pin domino scatter (single fixed pass, zero allocation).
        let min_pp = PIN_R * 2.55;
        let snap = self.pins;
        let magnet = self.world.bowl_mutator() == BowlMutator::RefractSplit && self.mutator_on;
        for i in 0..10 {
            if !self.pins[i].standing {
                continue;
            }
            for (j, other) in snap.iter().enumerate() {
                if i == j || other.standing || other.counted {
                    continue;
                }
                let dx = self.pins[i].x - other.x;
                let dz = self.pins[i].z - other.z;
                let dist = dx.hypot(dz);
                let reach = if magnet { min_pp * 1.28 } else { min_pp };
                if dist < reach && other.vx.hypot(other.vz) > 1.2 {
                    self.pins[i].standing = false;
                    self.pins[i].vx = other.vx * 0.72 + dx * 2.8;
                    self.pins[i].vz = other.vz * 0.72 + dz * 2.8;
                    self.pins[i].vtilt = 7.2;
                    self.roll_pins += 1;
                    break;
                }
            }
        }

        for p in &mut self.pins {
            if !p.standing && !p.counted {
                p.x += p.vx * dt;
                p.z += p.vz * dt;
                p.vx *= 1.0 - (2.4 * dt).min(0.9);
                p.vz *= 1.0 - (2.4 * dt).min(0.9);
                p.tilt = (p.tilt + p.vtilt * dt).min(FRAC_PI_2);
            }
        }

        if self.bz <= END_Z {
            self.settle_t += dt;
            if self.settle_t >= 0.45 {
                self.finish_roll(audio);
            }
        }
    }
}

impl<W: WorldPack> FlagshipGame for BowlGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        if (input.options & OPT_RESTART) != 0 {
            *self = Self::new(
                self.world,
                self.utc_day,
                self.oil_pattern,
                input.options & (OPT_CVD_SAFE | OPT_REDUCED_MOTION),
            );
            return;
        }
        if (input.actions & IN_STAGE_NEXT) != 0 && self.victory {
            *self = Self::new(
                self.world,
                self.utc_day,
                self.oil_pattern + 1,
                input.options & (OPT_CVD_SAFE | OPT_REDUCED_MOTION),
            );
            return;
        }
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        self.flash_t = (self.flash_t - dt).max(0.0);

        if (input.actions & IN_BOARD) != 0 {
            self.mutator_on = !self.mutator_on;
            audio.push(AudioCue::BoardOn as u8);
        }
        if !self.rolling && !self.victory && !self.game_over {
            let step = 1.65 * dt.max(0.016);
            if (input.actions & IN_LEFT) != 0 {
                self.aim_x = (self.aim_x - step).clamp(-1.45, 1.45);
                self.spin = (self.spin - 0.9 * dt.max(0.016)).clamp(-1.0, 1.0);
            }
            if (input.actions & IN_RIGHT) != 0 {
                self.aim_x = (self.aim_x + step).clamp(-1.45, 1.45);
                self.spin = (self.spin + 0.9 * dt.max(0.016)).clamp(-1.0, 1.0);
            }
            if (input.actions & IN_JUMP) != 0 {
                self.power = (self.power + 0.48 * dt.max(0.016)).clamp(0.45, 1.0);
            }
            if (input.actions & IN_ROLL) != 0 {
                self.power = (self.power - 0.48 * dt.max(0.016)).clamp(0.45, 1.0);
            }
            let ptr = (input.ptr_x, input.ptr_y);
            if (ptr.0 - self.last_ptr.0).abs() > 0.005 || (ptr.1 - self.last_ptr.1).abs() > 0.005 {
                self.aim_x = (ptr.0 * 1.45).clamp(-1.45, 1.45);
                self.spin = ptr.1.clamp(-1.0, 1.0);
                self.last_ptr = ptr;
            }
            self.bx = self.aim_x;
            if (input.actions & IN_SWAP) != 0 {
                self.roll_now(audio);
            }
        } else if self.rolling {
            self.step_physics(dt, audio);
        }

        step_sparks(&mut self.particles, dt, 7.5);
        step_rings(&mut self.rings, dt, 0.45);
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let opt = self.world.optics(self.cvd_safe);
        let accent = opt.primary;
        let lane_rgb = [0.018, 0.026, 0.044];
        let ball_rgb = match self.world.bowl_mutator() {
            BowlMutator::LaserPin => opt.primary,
            BowlMutator::HeavyStrike => opt.secondary,
            BowlMutator::RefractSplit => opt.iso,
        };
        let cam_z = if self.rolling {
            (self.bz + 9.2).clamp(-1.0, 14.5)
        } else {
            14.5
        };
        frame.setup_top(
            self.time_s,
            2.0,
            [self.bx * 0.22, 4.9, cam_z],
            [0.0, 0.2, HEADPIN_Z + 1.4],
            0.62,
        );
        frame.set_env(
            self.world.runner_bg_fog(),
            0.012,
            self.world.runner_light(),
            [-0.26, 0.88, 0.42],
            0.84,
        );
        frame.ortho_light(
            [-5.0, 5.0, -14.0, 14.0, 0.5, 34.0],
            [-4.0, 14.0, 4.0],
            [0.0, 0.0, -2.0],
        );
        frame.set_fx(self.reduced_motion, self.flash_t * 0.25, true);
        frame.mirror_floor_y = Some(-0.05);
        frame.push_light([self.bx, 0.72, self.bz], 5.5, ball_rgb, 1.3);
        frame.push_light([0.0, 1.6, HEADPIN_Z], 6.5, accent, 1.1);

        // Wet obsidian glass lane slab, steel gutters, and glowing energy rails.
        frame.mat_trs(
            MeshId::Slab,
            [0.0, -0.05, -2.0],
            [LANE_HW * 2.0 / 9.6, 1.0, 22.8 / 8.4],
            lane_rgb,
            0.0,
            MAT_ASPHALT_WET,
        );
        for s in [-1.0_f32, 1.0_f32] {
            frame.mat_trs(
                MeshId::Rail,
                [s * GUTTER_X, 0.04, -2.0],
                [1.4, 1.1, 22.8 / 8.4],
                [0.10, 0.12, 0.16],
                0.0,
                MAT_BRUSHED_STEEL,
            );
            frame.mat_trs(
                MeshId::Rail,
                [s * (GUTTER_X + 0.34), 0.18, -2.0],
                [0.7, 1.8, 22.8 / 8.4],
                accent,
                0.38,
                MAT_ENERGY,
            );
        }
        // Pinsetter pit backwall, sweep hood, brushed-steel side cheeks, and marquee bar.
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, 0.72, END_Z + 0.4],
            [LANE_HW * 2.55, 1.55, 0.35],
            [0.014, 0.018, 0.030],
            0.0,
            MAT_LACQUER,
        );
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, 1.38, END_Z + 1.25],
            [LANE_HW * 2.58, 0.46, 1.45],
            [0.014, 0.018, 0.030],
            0.0,
            MAT_LACQUER,
        );
        for s in [-1.0_f32, 1.0_f32] {
            frame.mat_trs(
                MeshId::BevelCube,
                [s * (GUTTER_X + 0.34), 0.72, END_Z + 1.15],
                [0.24, 1.48, 1.55],
                [0.28, 0.32, 0.40],
                0.0,
                MAT_BRUSHED_STEEL,
            );
        }
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, 1.26, END_Z + 2.00],
            [LANE_HW * 2.38, 0.10, 0.08],
            accent,
            1.25,
            MAT_ENERGY,
        );
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, 1.14, END_Z + 1.98],
            [LANE_HW * 2.52, 0.07, 0.06],
            accent,
            1.05,
            MAT_ENERGY,
        );
        frame.mat_trrs(
            MeshId::Rail,
            [0.0, -0.02, START_Z - 0.65],
            [FRAC_PI_2, 0.0, 0.0],
            [0.55, 0.14, (LANE_HW * 2.0) / 8.4],
            accent,
            0.95,
            MAT_ENERGY,
        );

        // Laser/guide dots along the lane.
        let show_guide = !self.rolling
            && (self.mutator_on || self.world.bowl_mutator() == BowlMutator::LaserPin);
        if show_guide {
            for i in 1..=7 {
                let t = (i as f32) / 8.0;
                let gx = self.aim_x + self.spin * t * 1.1;
                let gz = START_Z - t * (START_Z - HEADPIN_Z);
                frame.mat_trs(
                    MeshId::Orb,
                    [gx.clamp(-1.55, 1.55), 0.06, gz],
                    [0.09, 0.04, 0.09],
                    accent,
                    0.96,
                    MAT_ENERGY,
                );
            }
        }

        // Bowling ball with striped medallion + ground contact shadow.
        frame.instances.push(InstanceDraw::contact_shadow(
            [self.bx, -0.036, self.bz],
            BALL_R * 1.38,
            BALL_R * 1.38,
            lane_rgb,
            0.74,
        ));
        frame.mat_trrs(
            MeshId::Orb,
            [self.bx, BALL_R + 0.01, self.bz],
            [0.0, self.roll_x, self.roll_z],
            [BALL_R; 3],
            ball_rgb,
            0.16,
            MAT_BALL_STRIPE,
        );
        if self.rolling && !self.reduced_motion && self.vz.abs() > 2.0 {
            frame.particles.push(ParticleDraw::streak(
                Vec3::new(self.bx, BALL_R, self.bz + 0.12),
                Vec3::new(-self.vx * 0.18, 0.0, -self.vz * 0.18),
                0.15,
                ball_rgb,
                1.35,
            ));
        }

        // 10 lacquer pins with neck collar rings, contact shadows, + refractive headpin beacon.
        for p in &self.pins {
            if p.counted {
                continue;
            }
            let pin_rgb = if self.cvd_safe {
                [0.98, 0.94, 0.86]
            } else {
                [0.96, 0.96, 0.98]
            };
            let sh_fade = (1.0 - p.tilt.abs() / 1.05).clamp(0.0, 1.0);
            if sh_fade > 0.15 {
                frame.instances.push(InstanceDraw::contact_shadow(
                    [p.x, -0.036, p.z],
                    0.22,
                    0.22,
                    lane_rgb,
                    0.65 * sh_fade,
                ));
            }
            frame.mat_trrs(
                MeshId::CapsuleLimb,
                [p.x, 0.38, p.z],
                [0.0, p.tilt, 0.0],
                [0.18, 0.56, 0.18],
                pin_rgb,
                0.0,
                MAT_LACQUER,
            );
            let (ts, tc) = p.tilt.sin_cos();
            frame.mat_trrs(
                MeshId::Ring,
                [p.x, 0.38 + 0.18 * tc, p.z + 0.18 * ts],
                [0.0, p.tilt, 0.0],
                [0.14, 0.06, 0.14],
                [0.96, 0.24, 0.22],
                0.22,
                MAT_LACQUER,
            );
        }
        frame.gem(
            MeshId::CutDiamond,
            Mat4::trrs(
                [0.0, 1.55, HEADPIN_Z - 1.2],
                self.time_s,
                0.0,
                0.0,
                [0.36; 3],
            ),
            accent,
            0.96,
        );

        frame.emit_rings(&self.rings, 0.45, 0.38, 2.1);
        frame.emit_streaks(&self.particles, 0.09, 0.38, 0.96);
    }

    fn hud(&self) -> HudSnapshot {
        let (fr, pn) = (self.frame_idx + 1, self.standing_pins());
        let ex = format!("Frame {fr}/10 | Pins {pn}");
        let f = [self.game_over, self.victory, self.mutator_on, self.rolling];
        HudSnapshot::make(
            self.world.bowl_title(),
            self.utc_day,
            self.score(),
            ("Frame", i64::from(fr)),
            ("Pins", i64::from(pn)),
            self.caption,
            f,
            ex,
        )
    }

    fn header_flags(&self) -> u32 {
        let (go, vi, rm) = (self.game_over, self.victory, self.reduced_motion);
        pack_header_flags(true, go, vi, rm, self.mutator_on, self.rolling)
    }
}

#[cfg(test)]
mod tests {
    use super::tenpin_score;

    #[test]
    fn perfect_game_and_spare_scoring_match_tenpin_rules() {
        let mut perfect = [0u8; 21];
        for slot in perfect.iter_mut().take(12) {
            *slot = 10;
        }
        assert_eq!(tenpin_score(&perfect, 12), 300);

        let mut spares = [0u8; 21];
        for slot in spares.iter_mut() {
            *slot = 5;
        }
        assert_eq!(tenpin_score(&spares, 21), 150);
    }
}
