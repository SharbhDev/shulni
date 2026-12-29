//! Pure-Rust 3D Neon Lane-Hopper (`gid = 16`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_ASPHALT_WET, MAT_BRUSHED_STEEL, MAT_CARBON, MAT_CHROME,
    MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, pack_header_flags, push_ring,
    step_rings, step_sparks,
};
use crate::core::sim::{CrossMutator, FlagshipGame, WorldPack};
use core::f32::consts::{FRAC_PI_2, PI};

pub const ROWS: usize = 14;
const HALF_W: f32 = 7.5;
const LANE_Z: f32 = 1.65;
const START_LIVES: i32 = 3;
const MAX_STAGE: u8 = 3;
const MAX_SPARKS: usize = 48;

#[derive(Debug, Clone, Copy)]
struct LaneCfg {
    speed: f32,
    count: usize,
    span: f32,
    gap: f32,
}

const LANES: [LaneCfg; ROWS] = [
    LaneCfg {
        speed: 0.0,
        count: 0,
        span: 0.0,
        gap: 0.0,
    },
    LaneCfg {
        speed: 3.1,
        count: 3,
        span: 1.5,
        gap: 5.5,
    },
    LaneCfg {
        speed: -4.2,
        count: 2,
        span: 2.0,
        gap: 7.4,
    },
    LaneCfg {
        speed: 3.8,
        count: 3,
        span: 1.4,
        gap: 5.4,
    },
    LaneCfg {
        speed: -5.0,
        count: 2,
        span: 1.8,
        gap: 7.8,
    },
    LaneCfg {
        speed: 4.5,
        count: 2,
        span: 1.7,
        gap: 7.2,
    },
    LaneCfg {
        speed: 0.0,
        count: 0,
        span: 0.0,
        gap: 0.0,
    },
    LaneCfg {
        speed: 2.6,
        count: 3,
        span: 2.6,
        gap: 5.6,
    },
    LaneCfg {
        speed: -3.2,
        count: 3,
        span: 2.4,
        gap: 5.8,
    },
    LaneCfg {
        speed: 3.6,
        count: 2,
        span: 3.0,
        gap: 7.4,
    },
    LaneCfg {
        speed: -2.9,
        count: 3,
        span: 2.5,
        gap: 5.7,
    },
    LaneCfg {
        speed: 3.9,
        count: 2,
        span: 2.8,
        gap: 7.6,
    },
    LaneCfg {
        speed: -6.8,
        count: 1,
        span: 3.6,
        gap: 16.0,
    },
    LaneCfg {
        speed: 0.0,
        count: 0,
        span: 0.0,
        gap: 0.0,
    },
];

/// Deterministic pure-Rust 3D Neon Lane-Hopper simulation.
pub struct CrossGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    stage: u8,
    rng: SplitMix64,
    time_s: f32,
    world_t: f32,
    px: f32,
    row: usize,
    max_row: usize,
    hop_t: f32,
    face_yaw: f32,
    gem_mask: u8,
    score: i64,
    lives: i32,
    freeze_t: f32,
    bridge_t: f32,
    shield_t: f32,
    mut_cd: f32,
    flash_t: f32,
    last_actions: u32,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
    game_over: bool,
    victory: bool,
    cvd_safe: bool,
    reduced_motion: bool,
    caption: &'static str,
}

impl<W: WorldPack> CrossGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, flags: u32) -> Self {
        let s = stage % MAX_STAGE;
        let seed =
            (u64::from(utc_day) << 16) ^ (u64::from(s) * 0x9E37_79B9_7F4A_7C15) ^ 0x4352_4F53;
        Self {
            world,
            utc_day,
            stage: s,
            rng: SplitMix64::new(seed),
            time_s: 0.0,
            world_t: 0.0,
            px: 0.0,
            row: 0,
            max_row: 0,
            hop_t: 0.0,
            face_yaw: PI,
            gem_mask: 0,
            score: 0,
            lives: START_LIVES,
            freeze_t: 0.0,
            bridge_t: 0.0,
            shield_t: 0.0,
            mut_cd: 0.0,
            flash_t: 0.0,
            last_actions: 0,
            sparks: Vec::with_capacity(MAX_SPARKS),
            rings: Vec::with_capacity(12),
            game_over: false,
            victory: false,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            caption: world.cross_caption_start(),
        }
    }

    fn row_z(r: usize) -> f32 {
        -(r as f32) * LANE_Z
    }

    fn is_river(r: usize) -> bool {
        (7..=11).contains(&r)
    }

    fn is_traffic(r: usize) -> bool {
        (1..=5).contains(&r) || r == 12
    }

    fn lane_speed(&self, r: usize) -> f32 {
        LANES[r].speed * (1.0 + f32::from(self.stage) * 0.22)
    }

    fn entity_x(&self, r: usize, idx: usize) -> f32 {
        let cfg = LANES[r];
        let wrap = (HALF_W + cfg.span) * 2.0;
        let phase = (idx as f32) * cfg.gap + (r as f32) * 1.9;
        let raw = phase + self.world_t * self.lane_speed(r);
        raw.rem_euclid(wrap) - (HALF_W + cfg.span)
    }

    fn palette(&self) -> [[f32; 3]; 4] {
        if self.cvd_safe {
            [
                [0.0, 0.62, 0.88],
                [0.95, 0.62, 0.05],
                [0.85, 0.35, 0.65],
                [0.10, 0.72, 0.55],
            ]
        } else {
            [
                [0.22, 0.92, 1.0],
                [1.0, 0.48, 0.06],
                [1.0, 0.10, 0.15],
                [0.76, 0.95, 1.0],
            ]
        }
    }

    fn spawn_sparks(&mut self, pos: [f32; 3], rgb: [f32; 3], n: usize) {
        if self.reduced_motion {
            return;
        }
        for _ in 0..n {
            if self.sparks.len() >= MAX_SPARKS {
                break;
            }
            let ang = self.rng.next_f32() * core::f32::consts::TAU;
            let spd = 2.0 + self.rng.next_f32() * 4.2;
            let (s, c) = ang.sin_cos();
            self.sparks.push((
                pos,
                [c * spd, 2.2 + self.rng.next_f32() * 2.8, s * spd],
                0.35 + self.rng.next_f32() * 0.25,
                rgb,
            ));
        }
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 {
            return;
        }
        let pal = self.palette();
        match self.world.cross_mutator() {
            CrossMutator::CedarFreeze => {
                self.freeze_t = 1.8;
                self.mut_cd = 4.2;
                self.score += 20;
                self.caption = "Cedar Freeze active: traffic halted!";
                audio.push(AudioCue::BoardOn as u8);
            }
            CrossMutator::SlagBridge => {
                self.bridge_t = 2.2;
                self.mut_cd = 3.8;
                self.score += 20;
                self.caption = "Slag Bridge deployed across plasma river!";
                audio.push(AudioCue::BoardOn as u8);
            }
            CrossMutator::PrismBlink => {
                self.row = (self.row + 2).min(ROWS - 1);
                if self.row > self.max_row {
                    self.score += ((self.row - self.max_row) as i64) * 20;
                    self.max_row = self.row;
                }
                self.shield_t = 0.45;
                self.mut_cd = 3.2;
                self.hop_t = 0.16;
                self.score += 25;
                self.caption = "Prism Blink jumped 2 lanes safely!";
                audio.push(AudioCue::Jump as u8);
            }
        }
        self.spawn_sparks([self.px, 0.5, Self::row_z(self.row)], pal[0], 10);
        push_ring(
            &mut self.rings,
            [self.px, 0.04, Self::row_z(self.row)],
            pal[0],
            12,
            self.reduced_motion,
        );
    }

    fn hurt(&mut self, msg: &'static str, audio: &mut Vec<u8>) {
        let pal = self.palette();
        self.spawn_sparks([self.px, 0.5, Self::row_z(self.row)], pal[2], 14);
        push_ring(
            &mut self.rings,
            [self.px, 0.04, Self::row_z(self.row)],
            pal[2],
            12,
            self.reduced_motion,
        );
        self.lives -= 1;
        self.flash_t = 0.35;
        audio.push(AudioCue::Crash as u8);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Crossing failed! Press R or Restart.";
        } else {
            self.px = 0.0;
            self.row = 0;
            self.hop_t = 0.0;
            self.caption = msg;
        }
    }

    pub fn row(&self) -> usize {
        self.row
    }

    pub fn score(&self) -> i64 {
        self.score
    }

    pub fn stage(&self) -> u8 {
        self.stage
    }
}

impl<W: WorldPack> FlagshipGame for CrossGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        if (input.options & OPT_RESTART) != 0 {
            *self = Self::new(self.world, self.utc_day, 0, input.options);
            return;
        }
        let rising = input.actions & !self.last_actions;
        self.last_actions = input.actions;
        if (rising & IN_STAGE_NEXT) != 0 {
            let next = (self.stage + 1) % MAX_STAGE;
            *self = Self::new(self.world, self.utc_day, next, input.options);
            return;
        }
        if self.game_over || self.victory {
            return;
        }

        self.time_s += dt_s;
        self.flash_t = (self.flash_t - dt_s).max(0.0);
        self.freeze_t = (self.freeze_t - dt_s).max(0.0);
        self.bridge_t = (self.bridge_t - dt_s).max(0.0);
        self.shield_t = (self.shield_t - dt_s).max(0.0);
        self.mut_cd = (self.mut_cd - dt_s).max(0.0);
        self.hop_t = (self.hop_t - dt_s).max(0.0);
        step_sparks(&mut self.sparks, dt_s, 10.0);
        step_rings(&mut self.rings, dt_s, 0.42);

        if self.freeze_t <= 0.0 {
            self.world_t += dt_s;
        }

        let mut moved = false;
        if (rising & IN_LEFT) != 0 {
            self.px = (self.px - 1.35).clamp(-6.4, 6.4);
            self.face_yaw = -FRAC_PI_2;
            moved = true;
        } else if (rising & IN_RIGHT) != 0 {
            self.px = (self.px + 1.35).clamp(-6.4, 6.4);
            self.face_yaw = FRAC_PI_2;
            moved = true;
        }
        if (rising & IN_JUMP) != 0 && self.row + 1 < ROWS {
            self.row += 1;
            self.face_yaw = PI;
            if self.row > self.max_row {
                self.score += 20;
                self.max_row = self.row;
            }
            moved = true;
        } else if (rising & IN_ROLL) != 0 && self.row > 0 {
            self.row -= 1;
            self.face_yaw = 0.0;
            moved = true;
        }
        if moved {
            self.hop_t = 0.16;
            audio.push(AudioCue::LaneShift as u8);
        }
        if (rising & (IN_SWAP | IN_BOARD)) != 0 {
            self.trigger_mutator(audio);
        }

        let pal = self.palette();
        // Safe median gems.
        if self.row == 6 {
            for (i, &gx) in [-4.0_f32, 0.0, 4.0].iter().enumerate() {
                if (self.gem_mask & (1 << i)) == 0 && (self.px - gx).abs() < 1.0 {
                    self.gem_mask |= 1 << i;
                    self.score += 100;
                    audio.push(AudioCue::Pickup as u8);
                    self.spawn_sparks([gx, 0.6, Self::row_z(6)], pal[1], 8);
                    push_ring(
                        &mut self.rings,
                        [gx, 0.04, Self::row_z(6)],
                        pal[1],
                        12,
                        self.reduced_motion,
                    );
                }
            }
        }

        // Traffic collision check.
        if Self::is_traffic(self.row) && self.shield_t <= 0.0 {
            let cfg = LANES[self.row];
            for idx in 0..cfg.count {
                let ex = self.entity_x(self.row, idx);
                if (self.px - ex).abs() < cfg.span * 0.5 + 0.34 {
                    self.hurt("Traffic impact! Back to start curb.", audio);
                    return;
                }
            }
        }

        // River raft riding & fall check.
        if Self::is_river(self.row) {
            if self.bridge_t > 0.0 {
                // Molten Slag Bridge covers center corridor.
                if self.px.abs() <= 2.2 {
                    return;
                }
            }
            let cfg = LANES[self.row];
            let mut on_raft = false;
            for idx in 0..cfg.count {
                let rx = self.entity_x(self.row, idx);
                if (self.px - rx).abs() <= cfg.span * 0.5 + 0.30 {
                    on_raft = true;
                    if self.freeze_t <= 0.0 {
                        self.px = (self.px + self.lane_speed(self.row) * dt_s).clamp(-6.8, 6.8);
                    }
                    break;
                }
            }
            if !on_raft && self.shield_t <= 0.0 && self.hop_t <= 0.02 {
                self.hurt("Plasma splash! Back to start curb.", audio);
                return;
            }
        }

        // Sanctuary clear.
        if self.row == ROWS - 1 {
            self.score += 300 + i64::from(self.lives) * 100;
            audio.push(AudioCue::StageClear as u8);
            self.spawn_sparks([self.px, 0.8, Self::row_z(self.row)], pal[3], 18);
            push_ring(
                &mut self.rings,
                [self.px, 0.06, Self::row_z(self.row)],
                pal[3],
                12,
                self.reduced_motion,
            );
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "All 3 crossings cleared! Highway mastered.";
            } else {
                self.stage += 1;
                self.px = 0.0;
                self.row = 0;
                self.max_row = 0;
                self.gem_mask = 0;
                self.caption = match self.stage {
                    1 => "PLASMA CONDUIT — faster currents!",
                    _ => "HYPER TRANSIT — final crossing!",
                };
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.palette();
        let pz = Self::row_z(self.row);
        frame.setup_top(
            self.time_s,
            0.0,
            [self.px * 0.5, 10.6, pz + 9.4],
            [self.px * 0.5, 0.2, pz - 3.2],
            0.70,
        );
        frame.set_env(
            self.world.runner_bg_fog(),
            0.009,
            self.world.runner_light(),
            [-0.34, 0.88, 0.36],
            0.72,
        );
        frame.ortho_light(
            [-12.0, 12.0, -12.0, 12.0, 0.5, 38.0],
            [-6.0, 15.0, pz + 8.0],
            [0.0, 0.0, pz - 3.0],
        );
        frame.set_fx(self.reduced_motion, self.flash_t, false);
        frame.push_light([self.px, 1.4, pz], 8.5, pal[0], 2.0);
        frame.push_light([0.0, 1.8, Self::row_z(ROWS - 1)], 10.0, pal[3], 2.0);

        for (r, &cfg) in LANES.iter().enumerate() {
            let rz = Self::row_z(r);
            let (col, mat, em) = if Self::is_river(r) {
                ([0.012, 0.055, 0.12], MAT_ASPHALT_WET, 0.08)
            } else if Self::is_traffic(r) {
                ([0.022, 0.028, 0.044], MAT_ASPHALT_WET, 0.0)
            } else if r == ROWS - 1 {
                (pal[3], MAT_BRUSHED_STEEL, 0.18)
            } else {
                ([0.032, 0.042, 0.062], MAT_CARBON, 0.0)
            };
            frame.mat_trs(
                MeshId::Slab,
                [0.0, -0.10, rz],
                [(HALF_W * 2.0) / 9.6, 1.0, (LANE_Z * 0.96) / 8.4],
                col,
                em,
                mat,
            );
            if Self::is_river(r) && self.bridge_t > 0.0 {
                frame.mat_trs(
                    MeshId::BevelCube,
                    [0.0, 0.02, rz],
                    [4.2, 0.16, LANE_Z * 0.92],
                    pal[1],
                    0.85,
                    MAT_ENERGY,
                );
            }
            for idx in 0..cfg.count {
                let ex = self.entity_x(r, idx);
                if Self::is_river(r) {
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [ex, -0.02, rz],
                        [cfg.span * 0.96, 0.16, 0.92],
                        [0.038, 0.048, 0.072],
                        0.0,
                        MAT_CARBON,
                    );
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [ex, 0.075, rz],
                        [cfg.span * 0.84, 0.045, 0.10],
                        pal[1],
                        0.95,
                        MAT_ENERGY,
                    );
                } else {
                    let mesh = if r == 12 {
                        MeshId::TrainCar
                    } else {
                        MeshId::DriftCar
                    };
                    let dir = if cfg.speed >= 0.0 { 1.0_f32 } else { -1.0_f32 };
                    let yaw = dir * FRAC_PI_2;
                    let accent = if self.freeze_t > 0.0 { pal[0] } else { pal[2] };
                    frame.instances.push(InstanceDraw::contact_shadow(
                        [ex, -0.086, rz],
                        cfg.span * 1.15,
                        0.86,
                        [0.02, 0.03, 0.05],
                        0.80,
                    ));
                    frame.mat_trrs(
                        mesh,
                        [ex, -0.06, rz],
                        [yaw, 0.0, 0.0],
                        [0.44, 0.44, cfg.span * 0.45],
                        if self.freeze_t > 0.0 {
                            pal[0]
                        } else {
                            [0.026, 0.032, 0.048]
                        },
                        if self.freeze_t > 0.0 { 0.45 } else { 0.0 },
                        MAT_LACQUER,
                    );
                    if r != 12 {
                        frame.mat_trrs(
                            MeshId::BevelCube,
                            [ex, 0.24, rz],
                            [yaw, 0.0, 0.0],
                            [0.36, 0.12, cfg.span * 0.42],
                            [0.014, 0.020, 0.034],
                            0.0,
                            MAT_LACQUER,
                        );
                        frame.mat_trrs(
                            MeshId::BevelCube,
                            [ex, 0.31, rz],
                            [yaw, 0.0, 0.0],
                            [0.08, 0.04, cfg.span * 0.46],
                            accent,
                            1.15,
                            MAT_ENERGY,
                        );
                        for (off, col) in [
                            (dir * cfg.span * 0.68, [0.90, 0.98, 1.0]),
                            (-dir * cfg.span * 0.68, [1.0, 0.10, 0.15]),
                        ] {
                            frame.mat_trrs(
                                MeshId::BevelCube,
                                [ex + off, 0.08, rz],
                                [yaw, 0.0, 0.0],
                                [0.46, 0.07, 0.07],
                                col,
                                1.45,
                                MAT_ENERGY,
                            );
                        }
                    }
                }
            }
        }
        // Refractive median data-gems + floor halos.
        for (i, &gx) in [-4.0_f32, 0.0, 4.0].iter().enumerate() {
            if (self.gem_mask & (1 << i)) == 0 {
                let gz = Self::row_z(6);
                frame.mat_trs(
                    MeshId::Ring,
                    [gx, -0.082, gz],
                    [0.48, 0.10, 0.48],
                    pal[1],
                    0.85,
                    MAT_ENERGY,
                );
                frame.gem_trrs(
                    MeshId::OctaGem,
                    [gx, 0.55 + (self.time_s * 3.0 + i as f32).sin() * 0.12, gz],
                    [self.time_s * 2.0, 0.0, 0.0],
                    [0.42, 0.54, 0.42],
                    pal[1],
                    0.94,
                );
            }
        }
        // Goal beacon ring.
        frame.mat_trrs(
            MeshId::Ring,
            [0.0, 0.9, Self::row_z(ROWS - 1)],
            [self.time_s * 1.8, 0.0, 0.0],
            [1.6, 1.6, 0.42],
            pal[3],
            1.2,
            MAT_ENERGY,
        );
        // Articulated 6-part exo-hopper rig + grounded contact shadow.
        let arc = (self.hop_t / 0.16).clamp(0.0, 1.0);
        let hop_s = (arc * PI).sin();
        let py = hop_s * 0.85;
        let stretch = 1.0 + hop_s * 0.20;
        let sq = 1.0 / stretch.sqrt();
        let (fx, fz) = self.face_yaw.sin_cos();
        let (rx, rz_v) = (fz, -fx);
        let sr = (0.44 - py * 0.16).max(0.24);
        let on_river = Self::is_river(self.row) && self.bridge_t <= 0.0;
        let sy = if on_river { 0.08 } else { -0.086 };
        let by = (if on_river { 0.08 } else { -0.08 }) + py;
        let body_mat = if self.shield_t > 0.0 {
            MAT_CHROME
        } else {
            MAT_CARBON
        };
        let body_col = if self.shield_t > 0.0 {
            pal[0]
        } else {
            [0.028, 0.038, 0.062]
        };
        let body_em = if self.shield_t > 0.0 { 1.15 } else { 0.04 };
        frame.instances.push(InstanceDraw::contact_shadow(
            [self.px, sy, pz],
            sr,
            sr,
            [0.02, 0.03, 0.05],
            0.80,
        ));
        // Twin hopping legs.
        for side in [-0.14_f32, 0.14_f32] {
            frame.mat_trrs(
                MeshId::CapsuleLimb,
                [
                    self.px + rx * side,
                    by + 0.15 + hop_s * 0.09,
                    pz + rz_v * side,
                ],
                [self.face_yaw, -hop_s * 0.35, 0.0],
                [0.24, 0.32, 0.24],
                [0.08, 0.11, 0.17],
                0.0,
                MAT_BRUSHED_STEEL,
            );
        }
        // Sculpted obsidian Light-Suit torso + glowing identity ring.
        frame.mat_trrs(
            MeshId::BevelCube,
            [self.px, by + 0.44, pz],
            [self.face_yaw, 0.0, 0.0],
            [0.38 * sq, 0.40 * stretch, 0.30 * sq],
            body_col,
            body_em,
            body_mat,
        );
        frame.mat_trrs(
            MeshId::BevelCube,
            [self.px + fx * 0.15, by + 0.46, pz + fz * 0.15],
            [self.face_yaw, 0.0, 0.0],
            [0.22, 0.06, 0.05],
            pal[0],
            1.45,
            MAT_ENERGY,
        );
        // Thruster backpack + glowing core.
        frame.mat_trrs(
            MeshId::BevelCube,
            [self.px - fx * 0.18, by + 0.44, pz - fz * 0.18],
            [self.face_yaw, 0.0, 0.0],
            [0.26, 0.28, 0.14],
            [0.06, 0.08, 0.12],
            0.0,
            MAT_BRUSHED_STEEL,
        );
        frame.mat_trs(
            MeshId::Orb,
            [self.px - fx * 0.25, by + 0.40, pz - fz * 0.25],
            [0.15, 0.15, 0.15],
            pal[0],
            1.35,
            MAT_ENERGY,
        );
        // Helmeted head + glowing forward visor.
        frame.mat_trs(
            MeshId::Orb,
            [self.px, by + 0.74, pz],
            [0.36 * sq, 0.34 * stretch, 0.36 * sq],
            body_col,
            body_em * 0.9,
            body_mat,
        );
        frame.mat_trrs(
            MeshId::BevelCube,
            [self.px + fx * 0.17, by + 0.75, pz + fz * 0.17],
            [self.face_yaw, 0.0, 0.0],
            [0.25, 0.08, 0.07],
            [0.90, 0.99, 1.0],
            1.65,
            MAT_ENERGY,
        );
        if self.shield_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                [self.px, by + 0.48, pz],
                [0.72, 0.10, 0.72],
                pal[0],
                1.25,
                MAT_ENERGY,
            );
        }
        frame.emit_streaks(&self.sparks, 0.09, 0.42, 1.5);
        frame.emit_rings(&self.rings, 0.42, 0.40, 1.90);
    }

    fn hud(&self) -> HudSnapshot {
        let (a, b) = (("Row", self.row as i64), ("Lives", i64::from(self.lives)));
        let f = [
            self.game_over,
            self.victory,
            self.freeze_t > 0.0 || self.bridge_t > 0.0,
            self.shield_t > 0.0,
        ];
        let ex = format!(
            "Row {}/{} | Lives {} | S{}",
            self.row,
            ROWS - 1,
            self.lives,
            self.stage + 1
        );
        HudSnapshot::make(
            self.world.cross_title(),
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
        pack_header_flags(
            true,
            go,
            vi,
            rm,
            self.freeze_t > 0.0 || self.bridge_t > 0.0,
            self.shield_t > 0.0,
        )
    }
}
