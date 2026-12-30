//! Pure-Rust 3D Neon Girder Climb (`gid = 29`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{ClimbMutator, FlagshipGame, WorldPack};

const HALF_W: f32 = 10.2;
const TIER_COUNT: usize = 5;
const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const MAX_BARRELS: usize = 12;
const MAX_SPARKS_FOE: usize = 6;
const MAX_FX_SPARKS: usize = 72;
const MAX_RINGS: usize = 14;
const MUT_CD: f32 = 9.0;
const LADDER_SNAP_X: f32 = 0.72;
const GRAVITY: f32 = 19.5;
const JUMP_VY: f32 = 7.4;

/// Girder tier definitions: `(base_y, slope_dir, half_span)`.
const GIRDERS: [(f32, f32, f32); TIER_COUNT] = [
    (-4.4, 0.0, 10.0),
    (-2.2, 1.0, 9.4),
    (0.0, -1.0, 9.4),
    (2.2, 1.0, 9.4),
    (4.35, 0.0, 6.2),
];

/// Climbable ladders connecting `tier` -> `tier + 1`: `(tier, x, broken)`.
const LADDERS: [(usize, f32, bool); 9] = [
    (0, -6.8, false),
    (0, 1.2, true),
    (0, 6.9, false),
    (1, -5.6, false),
    (1, 0.4, false),
    (1, 6.4, false),
    (2, -6.4, false),
    (2, 5.8, false),
    (3, 0.0, false),
];

const HAMMER_SPOT: (usize, f32) = (2, -2.6);
const BOSS_POS: (f32, f32) = (-4.6, 5.15);
const CORE_POS: (f32, f32) = (4.6, 5.1);
const DRUM_POS: (f32, f32) = (-8.8, -3.75);

#[inline]
fn girder_y(tier: usize, x: f32) -> f32 {
    let (base_y, slope, half_span) = GIRDERS[tier.min(TIER_COUNT - 1)];
    let cx = x.clamp(-half_span, half_span);
    base_y + slope * cx * 0.045
}

#[inline]
fn jump_combo_score(streak: u32) -> i64 {
    match streak {
        0 => 0,
        1 => 100,
        2 => 300,
        3 => 500,
        _ => 800,
    }
}

#[derive(Clone, Copy)]
struct Barrel {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    tier: usize,
    descending: bool,
    jumped: bool,
    spin: f32,
}

#[derive(Clone, Copy)]
struct FlameFoe {
    x: f32,
    y: f32,
    vx: f32,
    tier: usize,
    phase: f32,
}

/// Deterministic pure-Rust 3D Neon Girder Climb simulation.
pub struct ClimbGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    stage: u8,
    score: i64,
    lives: i32,
    streak: u32,
    px: f32,
    py: f32,
    vx: f32,
    vy: f32,
    tier: usize,
    on_ladder: bool,
    grounded: bool,
    facing: f32,
    shield_t: f32,
    hammer_t: f32,
    hammer_taken: bool,
    mut_t: f32,
    mut_cd: f32,
    spawn_t: f32,
    barrels: Vec<Barrel>,
    flames: Vec<FlameFoe>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
    prev_actions: u32,
    time_s: f32,
    flash_t: f32,
    cvd_safe: bool,
    reduced_motion: bool,
    game_over: bool,
    victory: bool,
    caption: &'static str,
}

impl<W: WorldPack> ClimbGame<W> {
    pub fn new(world: W, utc_day: u32, start_stage: u8, flags: u32) -> Self {
        let stage = start_stage.min(MAX_STAGE - 1);
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(u64::from(utc_day).wrapping_mul(0x9E37_79B9) ^ 0x434C_494D),
            stage,
            score: 0,
            lives: START_LIVES,
            streak: 0,
            px: -2.0,
            py: girder_y(0, -2.0) + 0.45,
            vx: 0.0,
            vy: 0.0,
            tier: 0,
            on_ladder: false,
            grounded: true,
            facing: 1.0,
            shield_t: 1.2,
            hammer_t: 0.0,
            hammer_taken: false,
            mut_t: 0.0,
            mut_cd: 0.0,
            spawn_t: 0.85,
            barrels: Vec::with_capacity(MAX_BARRELS),
            flames: Vec::with_capacity(MAX_SPARKS_FOE),
            sparks: Vec::with_capacity(MAX_FX_SPARKS),
            rings: Vec::with_capacity(MAX_RINGS),
            prev_actions: 0,
            time_s: 0.0,
            flash_t: 0.0,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            game_over: false,
            victory: false,
            caption: world.climb_caption_start(),
        };
        g.load_stage(stage);
        g
    }

    pub fn py(&self) -> f32 {
        self.py
    }

    pub fn vy(&self) -> f32 {
        self.vy
    }

    pub fn barrel_count(&self) -> usize {
        self.barrels.len()
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0 || self.hammer_t > 0.0
    }

    fn load_stage(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        self.tier = 0;
        self.px = -2.0;
        self.py = girder_y(0, -2.0) + 0.45;
        self.vx = 0.0;
        self.vy = 0.0;
        self.on_ladder = false;
        self.grounded = true;
        self.facing = 1.0;
        self.shield_t = 1.2;
        self.hammer_t = 0.0;
        self.hammer_taken = false;
        self.streak = 0;
        self.spawn_t = 0.65;
        self.barrels.clear();
        self.flames.clear();
        // Seed two initial rolling barrels so frame 0 reads vividly.
        self.spawn_barrel_at(3, -1.6);
        self.spawn_barrel_at(2, 4.4);
        self.caption = self.world.climb_caption_start();
    }

    fn spawn_barrel_at(&mut self, tier: usize, x: f32) {
        if self.barrels.len() >= MAX_BARRELS {
            return;
        }
        let dir = if GIRDERS[tier].1 >= 0.0 { -1.0 } else { 1.0 };
        let speed = 3.0 + f32::from(self.stage) * 0.55;
        self.barrels.push(Barrel {
            x,
            y: girder_y(tier, x) + 0.42,
            vx: dir * speed,
            vy: 0.0,
            tier,
            descending: false,
            jumped: false,
            spin: 0.0,
        });
    }

    fn reset(&mut self) {
        self.score = 0;
        self.lives = START_LIVES;
        self.game_over = false;
        self.victory = false;
        self.mut_t = 0.0;
        self.mut_cd = 0.0;
        self.flash_t = 0.0;
        self.sparks.clear();
        self.rings.clear();
        self.load_stage(0);
    }

    fn palette(&self) -> [[f32; 3]; 4] {
        let o = self.world.optics(self.cvd_safe);
        [o.primary, o.secondary, o.hazard, o.iso]
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 || self.mut_t > 0.0 {
            return;
        }
        let pal = self.palette();
        let pos = [self.px, self.py, 0.35];
        match self.world.climb_mutator() {
            ClimbMutator::CedarHammer => {
                self.mut_t = 3.5;
                self.hammer_t = self.hammer_t.max(3.5);
                self.shield_t = self.shield_t.max(3.5);
                push_ring(&mut self.rings, pos, pal[0], MAX_RINGS, self.reduced_motion);
                self.caption = "Cedar Hammer active — smash barrels and sparks!";
            }
            ClimbMutator::SlagShield => {
                self.mut_t = 3.8;
                self.shield_t = self.shield_t.max(3.8);
                let px = self.px;
                let py = self.py;
                let before = self.barrels.len();
                self.barrels.retain(|b| (b.x - px).hypot(b.y - py) > 3.6);
                let cleared = before.saturating_sub(self.barrels.len());
                self.score += (cleared as i64) * 250;
                push_ring(&mut self.rings, pos, pal[1], MAX_RINGS, self.reduced_motion);
                self.caption = "Slag Shield active — vaporized nearby barrels!";
            }
            ClimbMutator::PrismLift => {
                self.mut_t = 3.4;
                self.shield_t = self.shield_t.max(3.4);
                push_ring(&mut self.rings, pos, pal[2], MAX_RINGS, self.reduced_motion);
                self.caption = "Prism Lift active — boosted jumps and fast climb!";
            }
        }
        self.mut_cd = MUT_CD;
        audio.push(AudioCue::BoardOn as u8);
    }

    fn lose_life(&mut self, audio: &mut Vec<u8>) {
        if self.shield_t > 0.0 || self.hammer_t > 0.0 {
            return;
        }
        let pal = self.palette();
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_FX_SPARKS,
            [self.px, self.py, 0.3],
            pal[1],
            16,
        );
        push_ring(
            &mut self.rings,
            [self.px, self.py, 0.3],
            pal[1],
            MAX_RINGS,
            self.reduced_motion,
        );
        self.flash_t = 0.25;
        self.lives -= 1;
        self.tier = 0;
        self.px = -2.0;
        self.py = girder_y(0, -2.0) + 0.45;
        self.vx = 0.0;
        self.vy = 0.0;
        self.on_ladder = false;
        self.grounded = true;
        self.shield_t = 2.0;
        self.streak = 0;
        audio.push(AudioCue::Crash as u8);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Knocked off the girders! Press R to restart.";
        } else {
            self.caption = "Hit by hazard! Respawned with brief shield.";
        }
    }

    fn find_ladder_near(&self, want_up: bool) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for (idx, &(t, lx, broken)) in LADDERS.iter().enumerate() {
            if broken {
                continue;
            }
            let valid_tier = if want_up {
                self.tier == t
            } else {
                self.tier == t + 1
            };
            let span_ok =
                self.py >= girder_y(t, lx) - 0.15 && self.py <= girder_y(t + 1, lx) + 0.85;
            if (!valid_tier && !span_ok) || (self.px - lx).abs() > LADDER_SNAP_X {
                continue;
            }
            let y0 = girder_y(t, lx) + 0.4;
            let y1 = girder_y(t + 1, lx) + 0.4;
            if want_up && self.py >= y1 - 0.05 {
                continue;
            }
            if !want_up && self.py <= y0 + 0.05 {
                continue;
            }
            let d = (self.px - lx).abs();
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((idx, d));
            }
        }
        best.map(|(i, _)| i)
    }

    fn nearest_tier(&self) -> usize {
        let mut best = 0;
        let mut best_d = f32::INFINITY;
        for t in 0..TIER_COUNT {
            let d = (self.py - (girder_y(t, self.px) + 0.45)).abs();
            if d < best_d {
                best_d = d;
                best = t;
            }
        }
        best
    }
}

impl<W: WorldPack> FlagshipGame for ClimbGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        self.flash_t = (self.flash_t - dt).max(0.0);
        self.shield_t = (self.shield_t - dt).max(0.0);
        self.hammer_t = (self.hammer_t - dt).max(0.0);
        self.mut_t = (self.mut_t - dt).max(0.0);
        self.mut_cd = (self.mut_cd - dt).max(0.0);
        step_rings(&mut self.rings, dt, 0.35);
        step_sparks(&mut self.sparks, dt, 3.0);

        let rising = input.actions & !self.prev_actions;
        self.prev_actions = input.actions;
        if (input.options & OPT_RESTART) != 0 {
            self.reset();
            return;
        }
        if (rising & IN_STAGE_NEXT) != 0 {
            let next = (self.stage + 1) % MAX_STAGE;
            self.game_over = false;
            self.victory = false;
            self.lives = START_LIVES;
            self.load_stage(next);
            return;
        }
        if self.game_over || self.victory {
            return;
        }
        if (rising & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }

        let prism_boost =
            matches!(self.world.climb_mutator(), ClimbMutator::PrismLift) && self.mut_t > 0.0;
        let move_left = (input.actions & IN_LEFT) != 0;
        let move_right = (input.actions & IN_RIGHT) != 0;
        let climb_up = (input.actions & IN_JUMP) != 0;
        let climb_down = (input.actions & IN_ROLL) != 0;
        let want_jump = (rising & IN_SWAP) != 0;

        // Ladder entry & climbing.
        let mut ladder_dir = 0.0f32;
        if climb_up {
            ladder_dir += 1.0;
        }
        if climb_down {
            ladder_dir -= 1.0;
        }
        if ladder_dir != 0.0 && (self.grounded || self.on_ladder) {
            if let Some(idx) = self.find_ladder_near(ladder_dir > 0.0) {
                let (t, lx, _) = LADDERS[idx];
                self.on_ladder = true;
                self.grounded = false;
                self.px = lx;
                self.vx = 0.0;
                self.vy = 0.0;
                let cspd = if prism_boost { 5.8 } else { 3.5 };
                self.py += ladder_dir * cspd * dt;
                let bot = girder_y(t, lx) + 0.45;
                let top = girder_y(t + 1, lx) + 0.45;
                if self.py >= top {
                    self.py = top;
                    self.tier = t + 1;
                    self.on_ladder = false;
                    self.grounded = true;
                } else if self.py <= bot {
                    self.py = bot;
                    self.tier = t;
                    self.on_ladder = false;
                    self.grounded = true;
                }
            } else if self.on_ladder && (move_left || move_right) {
                self.on_ladder = false;
            }
        }

        if !self.on_ladder {
            let dir = if move_left {
                -1.0
            } else if move_right {
                1.0
            } else {
                0.0
            };
            if dir != 0.0 {
                self.facing = dir;
            }
            let rspd = 5.1;
            self.vx = dir * rspd;
            let span = GIRDERS[self.tier].2;
            self.px = (self.px + self.vx * dt).clamp(-span.min(HALF_W), span.min(HALF_W));
            if want_jump && self.grounded {
                self.vy = if prism_boost { JUMP_VY * 1.24 } else { JUMP_VY };
                self.grounded = false;
                audio.push(AudioCue::Jump as u8);
            }
            if !self.grounded {
                self.vy -= GRAVITY * dt;
                self.py += self.vy * dt;
                let gy = girder_y(self.tier, self.px) + 0.45;
                if self.vy <= 0.0 && self.py <= gy {
                    self.py = gy;
                    self.vy = 0.0;
                    self.grounded = true;
                }
            } else {
                let gy = girder_y(self.tier, self.px) + 0.45;
                self.py = gy;
                self.tier = self.nearest_tier();
            }
        }

        // Collectible hammer pickup.
        if !self.hammer_taken {
            let hx = HAMMER_SPOT.1;
            let hy = girder_y(HAMMER_SPOT.0, hx) + 0.72;
            if (self.px - hx).hypot(self.py - hy) < 0.85 {
                self.hammer_taken = true;
                self.hammer_t = 3.5;
                self.score += 150;
                audio.push(AudioCue::Pickup as u8);
                let pal = self.palette();
                push_ring(
                    &mut self.rings,
                    [hx, hy, 0.3],
                    pal[3],
                    MAX_RINGS,
                    self.reduced_motion,
                );
                self.caption = "Neon Hammer grabbed! Smash barrels for +300!";
            }
        }

        // Spawn barrels from top-deck Sentinel Boss.
        self.spawn_t -= dt;
        if self.spawn_t <= 0.0 {
            let cadence = (2.35 - f32::from(self.stage) * 0.42).max(1.25);
            self.spawn_t = cadence;
            self.spawn_barrel_at(3, BOSS_POS.0 + 0.9);
        }

        // Update rolling barrels.
        let pal = self.palette();
        let hammer_up = self.hammer_t > 0.0;
        let mut bi = 0;
        while bi < self.barrels.len() {
            let mut b = self.barrels[bi];
            b.spin += dt * b.vx * 2.2;
            if b.descending {
                b.vy = -3.8;
                b.y += b.vy * dt;
                let gy = girder_y(b.tier, b.x) + 0.42;
                if b.y <= gy {
                    b.y = gy;
                    b.descending = false;
                    b.vy = 0.0;
                    let dir = if GIRDERS[b.tier].1 >= 0.0 { -1.0 } else { 1.0 };
                    let spd = 3.1 + f32::from(self.stage) * 0.55;
                    b.vx = dir * spd;
                }
            } else {
                b.x += b.vx * dt;
                let span = GIRDERS[b.tier].2;
                // Chance to descend a ladder aligned beneath this barrel.
                if b.tier > 0 && (self.rng.next_u64() % 100) < 4 {
                    for &(t, lx, broken) in &LADDERS {
                        if !broken && t + 1 == b.tier && (b.x - lx).abs() < 0.28 {
                            b.x = lx;
                            b.tier = t;
                            b.descending = true;
                            b.vx = 0.0;
                            break;
                        }
                    }
                }
                if !b.descending {
                    if b.x.abs() > span {
                        if b.tier > 0 {
                            b.tier -= 1;
                            b.x = b.x.clamp(-GIRDERS[b.tier].2, GIRDERS[b.tier].2);
                            b.descending = true;
                            b.vx = 0.0;
                        } else {
                            // Bottom oil drum spawns a plasma spark foe.
                            if self.flames.len() < MAX_SPARKS_FOE {
                                self.flames.push(FlameFoe {
                                    x: DRUM_POS.0 + 0.8,
                                    y: girder_y(0, DRUM_POS.0 + 0.8) + 0.45,
                                    vx: 2.0 + f32::from(self.stage) * 0.45,
                                    tier: 0,
                                    phase: 0.0,
                                });
                            }
                            self.barrels.swap_remove(bi);
                            continue;
                        }
                    } else {
                        b.y = girder_y(b.tier, b.x) + 0.42;
                    }
                }
            }

            // Player jump-over bonus.
            if !b.jumped
                && !self.grounded
                && self.py > b.y + 0.55
                && self.py < b.y + 2.35
                && (self.px - b.x).abs() < 0.72
            {
                b.jumped = true;
                self.streak = self.streak.saturating_add(1);
                let mult = if matches!(self.world.climb_mutator(), ClimbMutator::SlagShield)
                    && self.mut_t > 0.0
                {
                    2
                } else {
                    1
                };
                self.score += jump_combo_score(self.streak) * mult;
                audio.push(AudioCue::Pickup as u8);
            }

            // Contact check with player.
            let dist = (b.x - self.px).hypot(b.y - self.py);
            if dist < 0.78 {
                if hammer_up {
                    self.score += 300;
                    emit_sparks(
                        &mut self.sparks,
                        &mut self.rng,
                        self.reduced_motion,
                        MAX_FX_SPARKS,
                        [b.x, b.y, 0.3],
                        pal[3],
                        10,
                    );
                    audio.push(AudioCue::SpecialBlast as u8);
                    self.barrels.swap_remove(bi);
                    continue;
                } else if !prism_boost {
                    self.lose_life(audio);
                    if self.game_over {
                        return;
                    }
                }
            }
            self.barrels[bi] = b;
            bi += 1;
        }

        // Update bottom roaming plasma sparks.
        let mut fi = 0;
        while fi < self.flames.len() {
            let mut f = self.flames[fi];
            f.phase += dt * 6.0;
            f.x += f.vx * dt;
            let span = GIRDERS[f.tier].2 - 0.6;
            if f.x.abs() > span {
                f.x = f.x.clamp(-span, span);
                f.vx = -f.vx;
            }
            f.y = girder_y(f.tier, f.x) + 0.45 + f.phase.sin().abs() * 0.14;
            if (f.x - self.px).hypot(f.y - self.py) < 0.76 {
                if hammer_up {
                    self.score += 400;
                    audio.push(AudioCue::SpecialBlast as u8);
                    self.flames.swap_remove(fi);
                    continue;
                } else if !prism_boost {
                    self.lose_life(audio);
                    if self.game_over {
                        return;
                    }
                }
            }
            self.flames[fi] = f;
            fi += 1;
        }

        // Summit Beacon Core rescue advances the stage.
        if (self.px - CORE_POS.0).hypot(self.py - CORE_POS.1) < 1.1 {
            self.score += 1_000 * i64::from(self.stage + 1);
            audio.push(AudioCue::StageClear as u8);
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "All 3 Girder Climb towers cleared! Press R to replay.";
            } else {
                self.load_stage(self.stage + 1);
                self.caption = "Tower cleared! Next girder deck escalating.";
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.palette();
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [0.0, 0.3, 23.0], [0.0, 0.2, 0.0], 0.54);
        frame.set_env(
            [0.03, 0.04, 0.10],
            0.011,
            [0.95, 0.92, 1.0],
            [0.25, 0.85, 0.46],
            0.14,
        );
        frame.set_fx(self.reduced_motion, self.flash_t, false);
        frame.ortho_light(
            [-13.0, 13.0, -7.0, 7.0, 1.0, 32.0],
            [2.0, 8.0, 14.0],
            [0.0, 0.0, 0.0],
        );
        frame.push_light([self.px, self.py, 2.8], 7.4, pal[0], 1.5);
        frame.push_light([CORE_POS.0, CORE_POS.1, 2.2], 6.5, pal[3], 1.4);

        // Backdrop obsidian wall.
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, 0.2, -1.2],
            [24.0, 13.5, 0.24],
            [0.012, 0.016, 0.028],
            0.0,
            MAT_LACQUER,
        );

        // 5 segmented obsidian girders with slim glowing neon top edges.
        for (tier, &(_, _, half_span)) in GIRDERS.iter().enumerate() {
            let segs = 10;
            let seg_w = (half_span * 2.0) / segs as f32;
            let edge_col = if tier == TIER_COUNT - 1 {
                pal[0]
            } else {
                pal[2]
            };
            for s in 0..segs {
                let x = -half_span + (s as f32 + 0.5) * seg_w;
                let y = girder_y(tier, x);
                frame.mat_trs(
                    MeshId::BevelCube,
                    [x, y, 0.0],
                    [seg_w + 0.04, 0.36, 0.92],
                    [0.016, 0.022, 0.036],
                    0.0,
                    MAT_LACQUER,
                );
                frame.mat_trs(
                    MeshId::BevelCube,
                    [x, y + 0.19, 0.0],
                    [seg_w + 0.04, 0.05, 0.94],
                    edge_col,
                    0.90,
                    MAT_ENERGY,
                );
            }
        }

        // Plasma ladders (broken ladders render with a gap).
        for &(t, lx, broken) in &LADDERS {
            let y0 = girder_y(t, lx) + 0.2;
            let y1 = girder_y(t + 1, lx) - 0.15;
            let h = y1 - y0;
            let rail_col = if broken {
                [0.35, 0.38, 0.44]
            } else {
                [0.22, 0.88, 1.0]
            };
            for side in [-0.28f32, 0.28f32] {
                if broken {
                    frame.mat_trs(
                        MeshId::CapsuleLimb,
                        [lx + side, y0 + h * 0.2, 0.08],
                        [0.08, h * 0.36, 0.08],
                        rail_col,
                        0.45,
                        MAT_ENERGY,
                    );
                    frame.mat_trs(
                        MeshId::CapsuleLimb,
                        [lx + side, y1 - h * 0.18, 0.08],
                        [0.08, h * 0.32, 0.08],
                        rail_col,
                        0.45,
                        MAT_ENERGY,
                    );
                } else {
                    frame.mat_trs(
                        MeshId::CapsuleLimb,
                        [lx + side, y0 + h * 0.5, 0.08],
                        [0.08, h, 0.08],
                        rail_col,
                        0.95,
                        MAT_ENERGY,
                    );
                }
            }
        }

        // Plasma drum, Sentinel Boss, and Summit Beacon Core.
        frame.mat_trs(
            MeshId::BevelCube,
            [DRUM_POS.0, DRUM_POS.1, 0.24],
            [0.72, 1.05, 0.72],
            [0.02, 0.028, 0.045],
            0.0,
            MAT_LACQUER,
        );
        frame.mat_trs(
            MeshId::BevelCube,
            [DRUM_POS.0, DRUM_POS.1 + 0.18, 0.24],
            [0.78, 0.14, 0.78],
            pal[1],
            1.15,
            MAT_ENERGY,
        );
        frame.mat_trs(
            MeshId::Turret,
            [BOSS_POS.0, BOSS_POS.1, 0.32],
            [1.05, 1.05, 0.95],
            [1.0, 0.26, 0.36],
            1.1,
            MAT_CHROME,
        );
        let core_pulse = 0.55 + (self.time_s * 4.0).sin() * 0.06;
        frame.mat_trs(
            MeshId::CutDiamond,
            [CORE_POS.0, CORE_POS.1, 0.34],
            [core_pulse, core_pulse * 1.25, core_pulse],
            pal[3],
            1.8,
            MAT_ENERGY,
        );

        // Collectible Neon Hammer pickup.
        if !self.hammer_taken {
            let hx = HAMMER_SPOT.1;
            let hy = girder_y(HAMMER_SPOT.0, hx) + 0.72 + (self.time_s * 3.5).sin() * 0.08;
            frame.mat_trs(
                MeshId::OctaGem,
                [hx, hy, 0.32],
                [0.34, 0.34, 0.34],
                pal[3],
                1.6,
                MAT_ENERGY,
            );
        }

        // Rolling barrels & bottom flames.
        for b in &self.barrels {
            frame.mat_trs(
                MeshId::Orb,
                [b.x, b.y, 0.36],
                [0.34, 0.34, 0.38],
                [1.0, 0.56, 0.16],
                1.3,
                MAT_ENERGY,
            );
        }
        for f in &self.flames {
            frame.mat_trs(
                MeshId::StarFacet,
                [f.x, f.y, 0.36],
                [0.32, 0.42, 0.32],
                pal[1],
                1.6,
                MAT_ENERGY,
            );
        }

        // Player climber.
        frame.mat_trs(
            MeshId::BevelCube,
            [self.px, self.py, 0.38],
            [0.48, 0.76, 0.42],
            pal[0],
            0.9,
            MAT_LACQUER,
        );
        if self.hammer_t > 0.0 || self.mut_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                [self.px, self.py, 0.4],
                [0.92, 0.92, 0.18],
                pal[3],
                1.7,
                MAT_ENERGY,
            );
        } else if self.shield_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                [self.px, self.py, 0.4],
                [0.78, 0.78, 0.16],
                pal[0],
                1.4,
                MAT_ENERGY,
            );
        }
        frame.emit_rings(&self.rings, 0.35, 0.34, 1.8);
        frame.emit_streaks(&self.sparks, 0.08, 0.42, 1.4);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [
            self.game_over,
            self.victory,
            self.mut_t > 0.0 || self.hammer_t > 0.0,
            self.shield_t > 0.0,
        ];
        let ex = format!(
            "Tower {}/{MAX_STAGE} | Tier {}/{} | Barrels {} | Lives {}",
            self.stage + 1,
            self.tier + 1,
            TIER_COUNT,
            self.barrels.len(),
            self.lives
        );
        HudSnapshot::make(
            self.world.climb_title(),
            self.utc_day,
            self.score,
            ("Lives", i64::from(self.lives)),
            ("Barrels", (self.barrels.len() + self.flames.len()) as i64),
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
            self.mut_t > 0.0 || self.hammer_t > 0.0,
            self.shield_t > 0.0,
        )
    }
}
