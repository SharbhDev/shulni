//! Pure-Rust 3D Neon Sky Joust (`gid = 28`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, JoustMutator, WorldPack};

const HALF_W: f32 = 11.5;
const WORLD_W: f32 = 23.0;
const SKY_Y: f32 = 5.6;
const LAVA_Y: f32 = -5.4;
const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const MAX_SPARKS: usize = 72;
const MAX_RINGS: usize = 14;
const MUT_CD: f32 = 8.5;

const PLATFORMS: [(f32, f32, f32); 5] = [
    (0.0, -3.5, 4.4),
    (-7.2, -0.9, 2.9),
    (7.2, -0.9, 2.9),
    (0.0, 1.35, 3.0),
    (-6.8, 3.1, 2.4),
];

#[inline]
fn wrap_x(x: f32) -> f32 {
    (x + HALF_W).rem_euclid(WORLD_W) - HALF_W
}

#[inline]
fn egg_points(streak: u32) -> i64 {
    match streak {
        0 => 0,
        1 => 250,
        2 => 500,
        3 => 750,
        _ => 1_000,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KnightTier {
    Bounder,
    Hunter,
    Shadow,
}

#[derive(Clone, Copy)]
struct Knight {
    tier: KnightTier,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    flap_cd: f32,
}

#[derive(Clone, Copy)]
struct Egg {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    hatch_t: f32,
    tier: KnightTier,
}

/// Deterministic pure-Rust 3D Neon Sky Joust simulation.
pub struct JoustGame<W: WorldPack> {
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
    facing: f32,
    flap_cd: f32,
    shield_t: f32,
    mut_t: f32,
    mut_cd: f32,
    knights: Vec<Knight>,
    eggs: Vec<Egg>,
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

impl<W: WorldPack> JoustGame<W> {
    pub fn new(world: W, utc_day: u32, start_stage: u8, flags: u32) -> Self {
        let stage = start_stage.min(MAX_STAGE - 1);
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(u64::from(utc_day).wrapping_mul(0x9E37_79B9) ^ 0x4A4F_5553),
            stage,
            score: 0,
            lives: START_LIVES,
            streak: 0,
            px: 0.0,
            py: -2.4,
            vx: 0.0,
            vy: 0.0,
            facing: 1.0,
            flap_cd: 0.0,
            shield_t: 1.2,
            mut_t: 0.0,
            mut_cd: 0.0,
            knights: Vec::with_capacity(12),
            eggs: Vec::with_capacity(12),
            sparks: Vec::with_capacity(MAX_SPARKS),
            rings: Vec::with_capacity(MAX_RINGS),
            prev_actions: 0,
            time_s: 0.0,
            flash_t: 0.0,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            game_over: false,
            victory: false,
            caption: world.joust_caption_start(),
        };
        g.load_wave(stage);
        g
    }

    pub fn knight_count(&self) -> usize {
        self.knights.len()
    }

    pub fn vy(&self) -> f32 {
        self.vy
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0
    }

    fn load_wave(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        self.px = 0.0;
        self.py = -2.4;
        self.vx = 0.0;
        self.vy = 0.0;
        self.facing = 1.0;
        self.flap_cd = 0.0;
        self.shield_t = 1.2;
        self.streak = 0;
        self.knights.clear();
        self.eggs.clear();
        let n = 4 + usize::from(self.stage) * 2;
        for i in 0..n {
            let tier = match (self.stage, i % 3) {
                (2, 0) => KnightTier::Shadow,
                (1..=2, 1) => KnightTier::Hunter,
                _ => KnightTier::Bounder,
            };
            let px = wrap_x(-8.5 + i as f32 * 3.8);
            let py = 0.4 + (i % 3) as f32 * 1.4;
            let vx = if i & 1 == 0 { 2.8 } else { -2.8 };
            let cd = 0.25 + (self.rng.next_u64() % 4) as f32 * 0.1;
            self.knights.push(Knight {
                tier,
                x: px,
                y: py,
                vx,
                vy: 0.4,
                flap_cd: cd,
            });
        }
        self.caption = self.world.joust_caption_start();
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
        self.load_wave(0);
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
        let pos = [self.px, self.py, 0.25];
        match self.world.joust_mutator() {
            JoustMutator::CedarLance => {
                self.mut_t = 3.2;
                self.shield_t = self.shield_t.max(3.2);
                push_ring(&mut self.rings, pos, pal[0], MAX_RINGS, self.reduced_motion);
                self.caption = "Cedar Lance active — wins ties and attracts eggs!";
            }
            JoustMutator::SlagThermal => {
                self.mut_t = 3.6;
                self.vy = self.vy.max(3.8);
                push_ring(&mut self.rings, pos, pal[1], MAX_RINGS, self.reduced_motion);
                self.caption = "Slag Thermal active — updraft and 2x vaporize!";
            }
            JoustMutator::PrismDive => {
                self.mut_t = 3.4;
                self.shield_t = self.shield_t.max(3.4);
                push_ring(&mut self.rings, pos, pal[2], MAX_RINGS, self.reduced_motion);
                self.caption = "Prism Dive active — phase cloak and turbo thrust!";
            }
        }
        self.mut_cd = MUT_CD;
        audio.push(AudioCue::BoardOn as u8);
    }

    fn resolve_platforms(x: f32, y: &mut f32, vy: &mut f32) {
        if *vy > 0.0 {
            return;
        }
        for &(px, py, hw) in &PLATFORMS {
            let top = py + 0.52;
            if (x - px).abs() <= hw + 0.25 && *y >= top - 0.55 && *y <= top + 0.16 {
                *y = top;
                *vy = 0.0;
                return;
            }
        }
    }

    fn lose_life(&mut self, audio: &mut Vec<u8>) {
        if self.shield_t > 0.0 {
            return;
        }
        let pal = self.palette();
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [self.px, self.py, 0.25],
            pal[1],
            16,
        );
        push_ring(
            &mut self.rings,
            [self.px, self.py, 0.25],
            pal[1],
            MAX_RINGS,
            self.reduced_motion,
        );
        self.flash_t = 0.25;
        self.lives -= 1;
        self.px = 0.0;
        self.py = -2.4;
        self.vx = 0.0;
        self.vy = 0.0;
        self.shield_t = 2.0;
        self.streak = 0;
        audio.push(AudioCue::Crash as u8);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Unseated! Press R to restart.";
        } else {
            self.caption = "Unseated! Respawned with brief shield.";
        }
    }
}

impl<W: WorldPack> FlagshipGame for JoustGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        self.flash_t = (self.flash_t - dt).max(0.0);
        self.flap_cd = (self.flap_cd - dt).max(0.0);
        self.shield_t = (self.shield_t - dt).max(0.0);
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
            self.load_wave(next);
            return;
        }
        if self.game_over || self.victory {
            return;
        }
        if (rising & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }

        let mk = self.world.joust_mutator();
        let boost = if self.mut_t > 0.0 && mk == JoustMutator::PrismDive {
            1.45
        } else {
            1.0
        };
        let mut ax = 0.0f32;
        if (input.actions & IN_LEFT) != 0 {
            ax = -1.0;
            self.facing = -1.0;
        } else if (input.actions & IN_RIGHT) != 0 {
            ax = 1.0;
            self.facing = 1.0;
        }
        self.vx = (self.vx + ax * 18.0 * boost * dt) * (1.0 - 1.5 * dt).max(0.0);
        self.vx = self.vx.clamp(-9.5 * boost, 9.5 * boost);

        let flap_in = (input.actions & (IN_JUMP | IN_SWAP)) != 0;
        if flap_in && self.flap_cd <= 0.0 {
            self.vy = (self.vy + 4.8).min(6.4);
            self.flap_cd = 0.14;
            audio.push(AudioCue::Jump as u8);
        }
        let grav = if self.mut_t > 0.0 && mk == JoustMutator::SlagThermal {
            4.5
        } else if (input.actions & IN_ROLL) != 0 {
            16.0
        } else {
            8.2
        };
        self.vy = (self.vy - grav * dt).clamp(-9.0, 6.8);
        self.px = wrap_x(self.px + self.vx * dt);
        self.py = (self.py + self.vy * dt).min(SKY_Y);
        Self::resolve_platforms(self.px, &mut self.py, &mut self.vy);
        if self.py <= LAVA_Y {
            self.lose_life(audio);
            return;
        }

        // Update rival knights and resolve height-wins lance clashes.
        let pal = self.palette();
        let cedar_on = self.mut_t > 0.0 && mk == JoustMutator::CedarLance;
        let slag_on = self.mut_t > 0.0 && mk == JoustMutator::SlagThermal;
        let prism_on = self.mut_t > 0.0 && mk == JoustMutator::PrismDive;
        let mut i = 0;
        let mut unseated = false;
        while i < self.knights.len() {
            let mut k = self.knights[i];
            k.flap_cd -= dt;
            let sp = match k.tier {
                KnightTier::Bounder => 2.8,
                KnightTier::Hunter => 3.7,
                KnightTier::Shadow => 4.8,
            } + f32::from(self.stage) * 0.45;
            if k.tier != KnightTier::Bounder {
                let want_dir = (self.px - k.x).signum();
                if want_dir != 0.0 {
                    k.vx += want_dir * 4.0 * dt;
                }
            }
            k.vx = k.vx.clamp(-sp, sp);
            let target_y = if k.tier == KnightTier::Bounder {
                0.8 + (self.time_s * 1.4 + i as f32).sin() * 2.6
            } else {
                self.py + 0.6
            };
            if k.y < target_y && k.flap_cd <= 0.0 {
                k.vy = (k.vy + 4.1).min(5.2);
                k.flap_cd = 0.28;
            }
            k.vy = (k.vy - 7.6 * dt).clamp(-7.0, 5.6);
            k.x = wrap_x(k.x + k.vx * dt);
            k.y = (k.y + k.vy * dt).clamp(LAVA_Y + 0.6, SKY_Y);
            Self::resolve_platforms(k.x, &mut k.y, &mut k.vy);

            let dx = wrap_x(self.px - k.x);
            let dy = self.py - k.y;
            if dx.abs() < 0.92 && dy.abs() < 0.78 {
                let win = dy > 0.16 || (cedar_on && dy >= -0.18);
                let tie = dy.abs() <= 0.16 && !cedar_on;
                if win {
                    let base = match k.tier {
                        KnightTier::Bounder => 500,
                        KnightTier::Hunter => 750,
                        KnightTier::Shadow => 1_000,
                    };
                    self.score += if slag_on { base * 2 } else { base };
                    self.vy = 3.2;
                    emit_sparks(
                        &mut self.sparks,
                        &mut self.rng,
                        self.reduced_motion,
                        MAX_SPARKS,
                        [k.x, k.y, 0.25],
                        pal[1],
                        12,
                    );
                    push_ring(
                        &mut self.rings,
                        [k.x, k.y, 0.25],
                        pal[0],
                        MAX_RINGS,
                        self.reduced_motion,
                    );
                    if !slag_on {
                        self.eggs.push(Egg {
                            x: k.x,
                            y: k.y,
                            vx: k.vx * 0.5,
                            vy: 2.2,
                            hatch_t: 6.5,
                            tier: k.tier,
                        });
                    }
                    self.knights.swap_remove(i);
                    audio.push(AudioCue::SpecialBlast as u8);
                    continue;
                } else if tie || prism_on || self.shield_t > 0.0 {
                    self.vx = dx.signum() * 5.0;
                    k.vx = -dx.signum() * 5.0;
                    self.vy = 2.0;
                    push_ring(
                        &mut self.rings,
                        [self.px, self.py, 0.25],
                        pal[2],
                        MAX_RINGS,
                        self.reduced_motion,
                    );
                    audio.push(AudioCue::Stumble as u8);
                } else {
                    unseated = true;
                }
            }
            self.knights[i] = k;
            i += 1;
        }
        if unseated {
            self.lose_life(audio);
            return;
        }

        // Update eggs (collect or hatch).
        let mut ei = 0;
        while ei < self.eggs.len() {
            let mut e = self.eggs[ei];
            if cedar_on {
                let dx = wrap_x(self.px - e.x);
                let dy = self.py - e.y;
                if dx.hypot(dy) < 3.4 {
                    e.x = wrap_x(e.x + dx * 4.0 * dt);
                    e.y += dy * 4.0 * dt;
                }
            }
            e.vy = (e.vy - 7.5 * dt).max(-6.5);
            e.x = wrap_x(e.x + e.vx * dt);
            e.y = (e.y + e.vy * dt).max(LAVA_Y + 0.55);
            Self::resolve_platforms(e.x, &mut e.y, &mut e.vy);
            e.hatch_t -= dt;
            if wrap_x(self.px - e.x).abs() < 0.78 && (self.py - e.y).abs() < 0.78 {
                self.streak = self.streak.saturating_add(1);
                self.score += egg_points(self.streak);
                audio.push(AudioCue::Pickup as u8);
                self.eggs.swap_remove(ei);
                continue;
            }
            if e.hatch_t <= 0.0 {
                let next_tier = match e.tier {
                    KnightTier::Bounder => KnightTier::Hunter,
                    _ => KnightTier::Shadow,
                };
                self.knights.push(Knight {
                    tier: next_tier,
                    x: e.x,
                    y: e.y + 0.6,
                    vx: 3.4,
                    vy: 2.0,
                    flap_cd: 0.2,
                });
                self.eggs.swap_remove(ei);
                continue;
            }
            self.eggs[ei] = e;
            ei += 1;
        }

        if self.knights.is_empty() && self.eggs.is_empty() {
            self.score += 500 * i64::from(self.stage + 1);
            audio.push(AudioCue::StageClear as u8);
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "All 3 Sky Joust waves cleared! Press R to replay.";
            } else {
                self.load_wave(self.stage + 1);
                self.caption = "Wave cleared! Escalating knights inbound.";
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.palette();
        frame.clear();
        frame.setup_top(self.time_s, 0.34, [0.0, 0.6, 18.6], [0.0, -0.3, 0.0], 0.48);
        frame.set_env(
            [0.04, 0.04, 0.11],
            0.012,
            [0.95, 0.90, 1.0],
            [0.2, 0.9, 0.45],
            0.12,
        );
        frame.set_fx(self.reduced_motion, self.flash_t, false);
        frame.ortho_light(
            [-13.0, 13.0, -7.0, 7.0, 1.0, 32.0],
            [2.0, 7.0, 14.0],
            [0.0, 0.0, 0.0],
        );
        frame.push_light([self.px, self.py, 2.5], 7.0, pal[0], 1.5);
        frame.push_light([0.0, LAVA_Y + 0.8, 1.2], 12.0, pal[2], 1.6);

        // Obsidian backwall & molten plasma lava trench.
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, 0.0, -1.0],
            [WORLD_W + 3.0, 13.0, 0.24],
            [0.012, 0.016, 0.028],
            0.0,
            MAT_LACQUER,
        );
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, LAVA_Y - 0.55, 0.0],
            [WORLD_W + 2.0, 0.7, 1.4],
            [0.032, 0.010, 0.012],
            0.0,
            MAT_LACQUER,
        );
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, LAVA_Y - 0.18, 0.0],
            [WORLD_W + 2.0, 0.09, 1.32],
            pal[2],
            1.25,
            MAT_ENERGY,
        );
        for &(px, py, hw) in &PLATFORMS {
            frame.mat_trs(
                MeshId::BevelCube,
                [px, py, 0.0],
                [hw * 2.0, 0.42, 0.85],
                [0.022, 0.028, 0.044],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [px, py + 0.22, 0.0],
                [hw * 2.0, 0.05, 0.88],
                pal[0],
                0.95,
                MAT_ENERGY,
            );
        }
        for k in &self.knights {
            let (mesh, rgb) = match k.tier {
                KnightTier::Bounder => (MeshId::Turret, pal[2]),
                KnightTier::Hunter => (MeshId::OctaGem, pal[1]),
                KnightTier::Shadow => (MeshId::StarFacet, [1.0, 0.22, 0.36]),
            };
            frame.mat_trs(mesh, [k.x, k.y, 0.28], [0.48; 3], rgb, 1.0, MAT_CHROME);
        }
        for e in &self.eggs {
            frame.mat_trs(
                MeshId::Orb,
                [e.x, e.y, 0.26],
                [0.26, 0.32, 0.26],
                pal[3],
                1.35,
                MAT_ENERGY,
            );
        }
        frame.mat_trs(
            MeshId::Starfighter,
            [self.px, self.py, 0.32],
            [0.58, 0.36, 0.34],
            pal[0],
            0.85,
            MAT_LACQUER,
        );
        let lance_len = if self.mut_t > 0.0 { 1.15 } else { 0.68 };
        frame.mat_trs(
            MeshId::CapsuleLimb,
            [self.px + self.facing * (lance_len * 0.65), self.py, 0.32],
            [lance_len, 0.09, 0.09],
            [0.95, 1.0, 0.42],
            1.8,
            MAT_ENERGY,
        );
        if self.shield_t > 0.0 || self.mut_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                [self.px, self.py, 0.34],
                [0.9, 0.66, 0.16],
                pal[0],
                1.5,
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
            self.mut_t > 0.0,
            self.shield_t > 0.0,
        ];
        let ex = format!(
            "Wave {}/{MAX_STAGE} | Foes {} | Eggs {} | Lives {}",
            self.stage + 1,
            self.knights.len(),
            self.eggs.len(),
            self.lives
        );
        HudSnapshot::make(
            self.world.joust_title(),
            self.utc_day,
            self.score,
            ("Lives", i64::from(self.lives)),
            ("Foes", (self.knights.len() + self.eggs.len()) as i64),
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
            self.shield_t > 0.0,
        )
    }
}
