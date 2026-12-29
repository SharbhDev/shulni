//! Pure-Rust 3D Neon Marble Sky-Run (`gid = 15`) across the Sharbh Trinity.

use crate::core::math::{Mat4, SplitMix64};
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_ASPHALT_WET, MAT_BALL_STRIPE, MAT_BRUSHED_STEEL, MAT_CHROME,
    MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, pack_header_flags, push_ring,
    step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, RollMutator, WorldPack};

const MARBLE_R: f32 = 0.42;
const GRAVITY: f32 = 22.0;
const FALL_Y: f32 = -3.8;
const START_LIVES: i32 = 3;
const MAX_STAGE: u8 = 3;
const MAX_SPARKS: usize = 48;

#[derive(Debug, Clone, Copy)]
struct SlabSpec {
    cx: f32,
    cz: f32,
    hx: f32,
    hz: f32,
    amp_x: f32,
    freq: f32,
}

impl SlabSpec {
    const fn fixed(cx: f32, cz: f32, hx: f32, hz: f32) -> Self {
        Self {
            cx,
            cz,
            hx,
            hz,
            amp_x: 0.0,
            freq: 0.0,
        }
    }

    const fn moving(cx: f32, cz: f32, hx: f32, hz: f32, amp_x: f32, freq: f32) -> Self {
        Self {
            cx,
            cz,
            hx,
            hz,
            amp_x,
            freq,
        }
    }

    fn center_x(&self, t: f32) -> f32 {
        if self.amp_x > 0.0 {
            self.cx + (t * self.freq).sin() * self.amp_x
        } else {
            self.cx
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct StageDef {
    name: &'static str,
    slabs: &'static [SlabSpec],
    bumpers: &'static [(f32, f32, f32)],
    boosts: &'static [(f32, f32)],
    gems: &'static [(f32, f32)],
    goal: (f32, f32),
}

const S0_SLABS: &[SlabSpec] = &[
    SlabSpec::fixed(0.0, -3.0, 3.0, 6.0),
    SlabSpec::fixed(0.0, -14.0, 2.1, 6.0),
    SlabSpec::moving(0.0, -24.5, 2.0, 4.5, 1.4, 1.15),
    SlabSpec::fixed(0.0, -34.0, 3.2, 5.5),
];
const S0_BUMPERS: &[(f32, f32, f32)] = &[(-1.2, -13.0, 0.55), (1.2, -16.5, 0.55)];
const S0_BOOSTS: &[(f32, f32)] = &[(0.0, -5.5), (0.0, -30.5)];
const S0_GEMS: &[(f32, f32)] = &[
    (0.0, -2.5),
    (-1.4, -7.0),
    (1.4, -10.5),
    (0.0, -14.5),
    (0.0, -24.5),
    (0.0, -32.0),
];

const S1_SLABS: &[SlabSpec] = &[
    SlabSpec::fixed(0.0, -2.5, 2.8, 5.0),
    SlabSpec::fixed(-2.2, -12.0, 2.0, 5.5),
    SlabSpec::moving(0.0, -21.5, 1.9, 4.2, 2.4, 1.35),
    SlabSpec::fixed(2.2, -31.0, 2.0, 5.5),
    SlabSpec::fixed(0.0, -40.5, 3.0, 4.8),
];
const S1_BUMPERS: &[(f32, f32, f32)] =
    &[(-2.2, -11.5, 0.58), (2.2, -30.5, 0.58), (0.0, -38.0, 0.52)];
const S1_BOOSTS: &[(f32, f32)] = &[(0.0, -4.5), (-2.2, -14.5), (2.2, -33.5)];
const S1_GEMS: &[(f32, f32)] = &[
    (0.0, -2.0),
    (-2.2, -9.5),
    (-2.2, -14.0),
    (0.0, -21.5),
    (2.2, -28.5),
    (2.2, -33.0),
    (0.0, -39.0),
];

const S2_SLABS: &[SlabSpec] = &[
    SlabSpec::fixed(0.0, -2.5, 2.6, 4.8),
    SlabSpec::moving(-1.0, -11.5, 1.7, 4.4, 2.0, 1.55),
    SlabSpec::fixed(0.0, -21.0, 1.6, 5.8),
    SlabSpec::moving(1.0, -31.0, 1.7, 4.4, 2.2, 1.75),
    SlabSpec::fixed(0.0, -41.5, 2.8, 6.0),
];
const S2_BUMPERS: &[(f32, f32, f32)] = &[
    (-0.9, -19.0, 0.52),
    (0.9, -23.0, 0.52),
    (-1.4, -39.0, 0.58),
    (1.4, -39.0, 0.58),
];
const S2_BOOSTS: &[(f32, f32)] = &[(0.0, -4.2), (0.0, -20.5), (0.0, -37.2)];
const S2_GEMS: &[(f32, f32)] = &[
    (0.0, -2.0),
    (-1.0, -11.5),
    (0.0, -17.5),
    (0.0, -22.5),
    (1.0, -31.0),
    (-1.2, -37.5),
    (1.2, -37.5),
    (0.0, -41.0),
];

const STAGES: [StageDef; 3] = [
    StageDef {
        name: "NEON VIADUCT",
        slabs: S0_SLABS,
        bumpers: S0_BUMPERS,
        boosts: S0_BOOSTS,
        gems: S0_GEMS,
        goal: (0.0, -36.5),
    },
    StageDef {
        name: "TWIN BRIDGE",
        slabs: S1_SLABS,
        bumpers: S1_BUMPERS,
        boosts: S1_BOOSTS,
        gems: S1_GEMS,
        goal: (0.0, -43.0),
    },
    StageDef {
        name: "SKY GAUNTLET",
        slabs: S2_SLABS,
        bumpers: S2_BUMPERS,
        boosts: S2_BOOSTS,
        gems: S2_GEMS,
        goal: (0.0, -44.5),
    },
];

/// Deterministic pure-Rust 3D Neon Marble Sky-Run simulation.
pub struct RollGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    stage: u8,
    rng: SplitMix64,
    time_s: f32,
    score: i64,
    lives: i32,
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    roll_x: f32,
    roll_z: f32,
    grounded: bool,
    gem_mask: u16,
    mut_t: f32,
    mut_cd: f32,
    boost_cd: f32,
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

impl<W: WorldPack> RollGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, flags: u32) -> Self {
        let s = stage % MAX_STAGE;
        let seed =
            (u64::from(utc_day) << 16) ^ (u64::from(s) * 0x9E37_79B9_7F4A_7C15) ^ 0x524F_4C4C;
        Self {
            world,
            utc_day,
            stage: s,
            rng: SplitMix64::new(seed),
            time_s: 0.0,
            score: 0,
            lives: START_LIVES,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
            roll_x: 0.0,
            roll_z: 0.0,
            grounded: true,
            gem_mask: 0,
            mut_t: 0.0,
            mut_cd: 0.0,
            boost_cd: 0.0,
            flash_t: 0.0,
            last_actions: 0,
            sparks: Vec::with_capacity(MAX_SPARKS),
            rings: Vec::with_capacity(12),
            game_over: false,
            victory: false,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            caption: world.roll_caption_start(),
        }
    }

    fn stage_def(&self) -> &'static StageDef {
        &STAGES[usize::from(self.stage)]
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
                [0.08, 0.86, 1.0],
                [1.0, 0.56, 0.08],
                [1.0, 0.18, 0.52],
                [0.16, 0.96, 0.62],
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
            let spd = 2.0 + self.rng.next_f32() * 4.5;
            let (s, c) = ang.sin_cos();
            self.sparks.push((
                pos,
                [c * spd, 2.2 + self.rng.next_f32() * 3.0, s * spd],
                0.35 + self.rng.next_f32() * 0.3,
                rgb,
            ));
        }
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 {
            return;
        }
        let pal = self.palette();
        match self.world.roll_mutator() {
            RollMutator::CedarMagnet => {
                self.mut_t = 1.6;
                self.mut_cd = 4.0;
                self.caption = "Cedar Magnet active: rails guarded & gems pulled.";
            }
            RollMutator::SlagAnchor => {
                self.mut_t = 1.6;
                self.mut_cd = 3.5;
                self.vx *= 0.45;
                self.vz *= 0.55;
                self.caption = "Slag Anchor active: molten grip stabilized.";
            }
            RollMutator::PrismHop => {
                if !self.grounded {
                    return;
                }
                self.vy = 8.2;
                self.grounded = false;
                self.mut_t = 0.5;
                self.mut_cd = 1.8;
                self.caption = "Prism Hop triggered!";
            }
        }
        audio.push(AudioCue::Jump as u8);
        self.spawn_sparks([self.x, self.y + MARBLE_R, self.z], pal[0], 10);
        push_ring(
            &mut self.rings,
            [self.x, self.y + 0.04, self.z],
            pal[0],
            12,
            self.reduced_motion,
        );
    }

    fn respawn_stage(&mut self) {
        self.x = 0.0;
        self.y = 0.0;
        self.z = 0.0;
        self.vx = 0.0;
        self.vy = 0.0;
        self.vz = 0.0;
        self.grounded = true;
        self.mut_t = 0.0;
    }

    fn support_slab(&self) -> Option<&'static SlabSpec> {
        let margin = if self.mut_t > 0.0 && self.world.roll_mutator() == RollMutator::CedarMagnet {
            MARBLE_R + 0.35
        } else {
            MARBLE_R * 0.55
        };
        self.stage_def().slabs.iter().find(|s| {
            let cx = s.center_x(self.time_s);
            (self.x - cx).abs() <= s.hx + margin && (self.z - s.cz).abs() <= s.hz + margin
        })
    }

    pub fn score(&self) -> i64 {
        self.score
    }

    pub fn stage(&self) -> u8 {
        self.stage
    }

    pub fn marble_pos(&self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    pub fn gems_collected(&self) -> u32 {
        self.gem_mask.count_ones()
    }
}

impl<W: WorldPack> FlagshipGame for RollGame<W> {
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
        self.mut_t = (self.mut_t - dt_s).max(0.0);
        self.mut_cd = (self.mut_cd - dt_s).max(0.0);
        self.boost_cd = (self.boost_cd - dt_s).max(0.0);
        step_sparks(&mut self.sparks, dt_s, 11.0);
        step_rings(&mut self.rings, dt_s, 0.44);

        if (rising & (IN_SWAP | IN_BOARD)) != 0 {
            self.trigger_mutator(audio);
        }

        let mut ax = 0.0_f32;
        let mut az = 0.0_f32;
        if (input.actions & IN_LEFT) != 0 {
            ax -= 1.0;
        }
        if (input.actions & IN_RIGHT) != 0 {
            ax += 1.0;
        }
        if (input.actions & IN_JUMP) != 0 {
            az -= 1.0;
        }
        if (input.actions & IN_ROLL) != 0 {
            az += 1.0;
        }
        let mag = (ax * ax + az * az).sqrt();
        if mag > 1.0 {
            ax /= mag;
            az /= mag;
        }
        let anchor = self.mut_t > 0.0 && self.world.roll_mutator() == RollMutator::SlagAnchor;
        let accel = if anchor { 24.0 } else { 18.5 };
        let drag = if anchor { 0.88_f32 } else { 0.965_f32 };
        self.vx = (self.vx + ax * accel * dt_s) * drag.powf(dt_s * 60.0);
        self.vz = (self.vz + az * accel * dt_s) * drag.powf(dt_s * 60.0);
        self.vx = self.vx.clamp(-14.0, 14.0);
        self.vz = self.vz.clamp(-16.0, 14.0);

        self.x += self.vx * dt_s;
        self.z += self.vz * dt_s;
        self.roll_x += (self.vz / MARBLE_R) * dt_s;
        self.roll_z -= (self.vx / MARBLE_R) * dt_s;

        // Vertical slab support + CedarMagnet rail-guard clamp.
        if let Some(slab) = self.support_slab() {
            if self.y <= 0.05 && self.vy <= 0.0 {
                self.y = 0.0;
                self.vy = 0.0;
                self.grounded = true;
                if self.mut_t > 0.0 && self.world.roll_mutator() == RollMutator::CedarMagnet {
                    let cx = slab.center_x(self.time_s);
                    let edge = (slab.hx - 0.12).max(0.5);
                    self.x = self.x.clamp(cx - edge, cx + edge);
                }
            } else {
                self.vy -= GRAVITY * dt_s;
                self.y += self.vy * dt_s;
                self.grounded = false;
            }
        } else {
            self.vy -= GRAVITY * dt_s;
            self.y += self.vy * dt_s;
            self.grounded = false;
        }

        if self.y < FALL_Y {
            self.lives -= 1;
            self.flash_t = 0.35;
            audio.push(AudioCue::Crash as u8);
            if self.lives <= 0 {
                self.game_over = true;
                self.caption = "Off the skyway! Press R or Restart.";
            } else {
                self.respawn_stage();
                self.caption = "Respawned at start pad. Keep rolling.";
            }
            return;
        }

        let pal = self.palette();
        let def = self.stage_def();

        // Elastic bumpers.
        for &(bx, bz, br) in def.bumpers {
            let (dx, dz) = (self.x - bx, self.z - bz);
            let d = (dx * dx + dz * dz).sqrt();
            let min_d = MARBLE_R + br;
            if self.y < 1.1 && d < min_d && d > 1e-4 {
                let (nx, nz) = (dx / d, dz / d);
                self.x = bx + nx * min_d;
                self.z = bz + nz * min_d;
                self.vx = nx * 9.5;
                self.vz = nz * 9.5;
                self.score += 25;
                audio.push(AudioCue::Stumble as u8);
                self.spawn_sparks([bx, 0.5, bz], pal[2], 8);
                push_ring(
                    &mut self.rings,
                    [bx, 0.14, bz],
                    pal[2],
                    12,
                    self.reduced_motion,
                );
            }
        }

        // Boost chevron pads.
        if self.boost_cd <= 0.0 && self.grounded {
            for &(px, pz) in def.boosts {
                if (self.x - px).abs() < 1.15 && (self.z - pz).abs() < 1.15 {
                    self.vz -= 9.5;
                    self.boost_cd = 0.55;
                    self.score += 50;
                    audio.push(AudioCue::LaneShift as u8);
                    self.spawn_sparks([self.x, 0.25, self.z], pal[3], 8);
                    push_ring(
                        &mut self.rings,
                        [self.x, -0.06, self.z],
                        pal[3],
                        12,
                        self.reduced_motion,
                    );
                    break;
                }
            }
        }

        // Collectible data-gems (with CedarMagnet pull).
        let magnet = self.mut_t > 0.0 && self.world.roll_mutator() == RollMutator::CedarMagnet;
        let pick_r = if magnet { 2.6 } else { 0.92 };
        for (idx, &(gx, gz)) in def.gems.iter().enumerate() {
            if (self.gem_mask & (1 << idx)) != 0 {
                continue;
            }
            let (dx, dz) = (self.x - gx, self.z - gz);
            if self.y < 1.6 && dx * dx + dz * dz <= pick_r * pick_r {
                self.gem_mask |= 1 << idx;
                self.score += 100 + i64::from(self.stage) * 25;
                audio.push(AudioCue::Pickup as u8);
                self.spawn_sparks([gx, 0.65, gz], pal[1], 10);
                push_ring(
                    &mut self.rings,
                    [gx, -0.06, gz],
                    pal[1],
                    12,
                    self.reduced_motion,
                );
            }
        }

        // Goal vortex ring.
        let (dx, dz) = (self.x - def.goal.0, self.z - def.goal.1);
        if self.y > -0.5 && dx * dx + dz * dz <= 1.85 * 1.85 {
            self.score += 350 + i64::from(self.lives) * 100;
            audio.push(AudioCue::StageClear as u8);
            self.spawn_sparks([def.goal.0, 0.8, def.goal.1], pal[3], 18);
            push_ring(
                &mut self.rings,
                [def.goal.0, 0.04, def.goal.1],
                pal[3],
                12,
                self.reduced_motion,
            );
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "Sky-Run mastered! All 3 courses cleared.";
            } else {
                self.stage += 1;
                self.gem_mask = 0;
                self.respawn_stage();
                self.caption = self.stage_def().name;
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let opt = self.world.optics(self.cvd_safe);
        let pal = self.palette();
        let def = self.stage_def();
        frame.setup_top(
            self.time_s,
            1.0,
            [self.x * 0.72, 6.2 + self.y.max(0.0) * 0.4, self.z + 8.6],
            [self.x * 0.8, 0.25, self.z - 4.2],
            0.74,
        );
        frame.set_env(
            self.world.runner_bg_fog(),
            0.011,
            self.world.runner_light(),
            [-0.36, 0.85, 0.42],
            0.82,
        );
        frame.ortho_light(
            [-12.0, 12.0, -12.0, 12.0, 0.5, 42.0],
            [self.x - 6.0, 15.0, self.z + 10.0],
            [self.x, 0.0, self.z - 4.0],
        );
        frame.set_fx(self.reduced_motion, self.flash_t, false);
        frame.mirror_floor_y = Some(-0.14);
        frame.push_light([self.x, self.y + 1.4, self.z], 9.0, pal[0], 2.0);
        frame.push_light([def.goal.0, 1.8, def.goal.1], 11.0, pal[3], 2.2);

        // Skyway deck slabs.
        for s in def.slabs {
            let cx = s.center_x(self.time_s);
            frame.mat_trs(
                MeshId::Slab,
                [cx, -0.14, s.cz],
                [(s.hx * 2.0) / 9.6, 1.0, (s.hz * 2.0) / 8.4],
                if s.amp_x > 0.0 {
                    [0.032, 0.044, 0.070]
                } else {
                    [0.016, 0.022, 0.036]
                },
                0.0,
                MAT_ASPHALT_WET,
            );
            for side in [-1.0_f32, 1.0_f32] {
                frame.mat_trs(
                    MeshId::Rail,
                    [cx + side * (s.hx + 0.08), 0.06, s.cz],
                    [0.7, 0.7, (s.hz * 2.0) / 4.2],
                    if s.amp_x > 0.0 { pal[1] } else { pal[0] },
                    0.55,
                    MAT_BRUSHED_STEEL,
                );
            }
        }

        // Grounded bumpers (chrome dome + neon collar) & flush boost pads.
        for &(bx, bz, br) in def.bumpers {
            frame.mat_trs(
                MeshId::BevelCube,
                [bx, 0.27, bz],
                [br * 1.4, 0.85, br * 1.4],
                pal[2],
                0.78,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::Ring,
                [bx, 0.32, bz],
                [br * 1.9, 0.16, br * 1.9],
                pal[2],
                1.15,
                MAT_ENERGY,
            );
            frame.mat_trs(
                MeshId::Orb,
                [bx, 0.72, bz],
                [br * 1.4, 0.36, br * 1.4],
                [0.84, 0.88, 0.94],
                0.15,
                MAT_CHROME,
            );
        }
        for &(px, pz) in def.boosts {
            frame.mat_trs(
                MeshId::BevelCube,
                [px, -0.11, pz],
                [1.8, 0.06, 1.4],
                pal[3],
                0.95,
                MAT_ENERGY,
            );
            for side in [-0.82_f32, 0.82_f32] {
                frame.mat_trs(
                    MeshId::BevelCube,
                    [px + side, -0.07, pz],
                    [0.14, 0.08, 1.45],
                    pal[0],
                    1.15,
                    MAT_ENERGY,
                );
            }
        }

        // Refractive collectible data-gems + deck halos.
        for (idx, &(gx, gz)) in def.gems.iter().enumerate() {
            if (self.gem_mask & (1 << idx)) != 0 {
                continue;
            }
            let bob = 0.56 + (self.time_s * 3.2 + idx as f32).sin() * 0.14;
            frame.mat_trs(
                MeshId::Ring,
                [gx, -0.115, gz],
                [0.48, 0.10, 0.48],
                pal[1],
                0.85,
                MAT_ENERGY,
            );
            frame.gem_trrs(
                MeshId::OctaGem,
                [gx, bob, gz],
                [self.time_s * 2.1 + idx as f32, 0.0, 0.0],
                [0.44, 0.56, 0.44],
                pal[1],
                0.94,
            );
        }

        // Goal vortex ring.
        frame.mat_trrs(
            MeshId::Ring,
            [def.goal.0, 0.92, def.goal.1],
            [self.time_s * 1.6, 0.0, 0.0],
            [1.6, 1.6, 0.45],
            pal[3],
            1.25,
            MAT_ENERGY,
        );

        // Grounded marble contact shadow + patterned 3D rolling sphere + speed trail.
        if self.support_slab().is_some() && self.y >= -0.2 {
            let fade = (0.72 - self.y * 0.18).clamp(0.18, 0.72);
            let r = (MARBLE_R * (2.05 - self.y * 0.12)).max(0.45);
            frame.instances.push(InstanceDraw::contact_shadow(
                [self.x, -0.126, self.z],
                r,
                r,
                [0.06, 0.08, 0.13],
                fade,
            ));
        }
        frame.instances.push(InstanceDraw::with_mat(
            MeshId::Orb,
            Mat4::trrs(
                [self.x, self.y + 0.22, self.z],
                0.0,
                self.roll_x,
                self.roll_z,
                [MARBLE_R * 2.0; 3],
            ),
            [pal[0][0], pal[0][1], pal[0][2]],
            if self.mut_t > 0.0 { 0.85 } else { 0.35 },
            MAT_BALL_STRIPE,
        ));
        if self.vx * self.vx + self.vz * self.vz > 25.0 && !self.reduced_motion {
            frame.streak_v3(
                [self.x, self.y + 0.22, self.z],
                [-self.vx * 0.15, 0.0, -self.vz * 0.15],
                0.12,
                pal[0],
                1.15,
            );
        }
        frame.emit_streaks(&self.sparks, 0.09, 0.42, 1.5);
        frame.emit_rings(&self.rings, 0.44, 0.45, 2.0);
        frame.emit_rain(
            [self.x, 0.0, self.z],
            self.time_s,
            opt.rain,
            self.reduced_motion,
        );
    }

    fn hud(&self) -> HudSnapshot {
        let gems = self.gems_collected() as i64;
        let total = self.stage_def().gems.len() as i64;
        let (a, b) = (("Gems", gems), ("Lives", i64::from(self.lives)));
        let f = [self.game_over, self.victory, self.mut_t > 0.0, false];
        let ex = format!(
            "Gems {gems}/{total} | Lives {} | S{}",
            self.lives,
            self.stage + 1
        );
        HudSnapshot::make(
            self.world.roll_title(),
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
        pack_header_flags(true, go, vi, rm, self.mut_t > 0.0, false)
    }
}
