//! Pure-Rust 3D Neon Lunar Patrol (`gid = 38`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_STAGE_NEXT, IN_SWAP, InputState, MeshId,
    OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, RoverMutator, WorldPack};

const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const BASE_SPEED: f32 = 8.0;
const JUMP_VY: f32 = 10.5;
const GRAVITY: f32 = 24.0;
const VIEW_AHEAD: f32 = 20.0;
const MUT_CD: f32 = 8.5;
const MAX_SPARKS: usize = 64;
const MAX_RINGS: usize = 12;

#[derive(Debug, Clone, Copy)]
struct Bolt {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
}

#[derive(Debug, Clone, Copy)]
struct Crater {
    x: f32,
    w: f32,
}

#[derive(Debug, Clone, Copy)]
struct Boulder {
    x: f32,
}

#[derive(Debug, Clone, Copy)]
struct Ufo {
    x: f32,
    y: f32,
    vx: f32,
}

#[inline]
fn sector_len(stage: u8) -> f32 {
    120.0 + f32::from(stage) * 30.0
}

/// Deterministic 3D Lunar Patrol buggy game.
pub struct RoverGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    cvd_safe: bool,
    reduced_motion: bool,
    stage: u8,
    score: u32,
    lives: i32,
    dist: f32,
    ry: f32,
    vy: f32,
    speed: f32,
    time_s: f32,
    mut_cd: f32,
    mut_t: f32,
    prev_actions: u32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    bolts: Vec<Bolt>,
    craters: Vec<Crater>,
    boulders: Vec<Boulder>,
    ufos: Vec<Ufo>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> RoverGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0xB07E_0038;
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(seed.max(1)),
            cvd_safe: (opt_flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (opt_flags & OPT_REDUCED_MOTION) != 0,
            stage: stage.min(MAX_STAGE - 1),
            score: 0,
            lives: START_LIVES,
            dist: 0.0,
            ry: 0.0,
            vy: 0.0,
            speed: BASE_SPEED,
            time_s: 0.0,
            mut_cd: 0.0,
            mut_t: 0.0,
            prev_actions: 0,
            game_over: false,
            victory: false,
            caption: world.rover_caption_start(),
            bolts: Vec::new(),
            craters: Vec::new(),
            boulders: Vec::new(),
            ufos: Vec::new(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        g.load_stage(g.stage);
        g
    }

    pub fn bolt_count(&self) -> usize {
        self.bolts.len()
    }

    pub fn hazard_count(&self) -> usize {
        self.craters.len() + self.boulders.len() + self.ufos.len()
    }

    pub fn jumping(&self) -> bool {
        self.ry > 0.0 || self.vy > 0.0
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0
    }

    fn push_audio(&self, audio: &mut Vec<u8>, cue: AudioCue) {
        if audio.len() < 32 {
            audio.push(cue as u8);
        }
    }

    fn load_stage(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        self.dist = 0.0;
        self.ry = 0.0;
        self.vy = 0.0;
        self.speed = BASE_SPEED + f32::from(self.stage) * 1.2;
        self.mut_t = 0.0;
        self.bolts.clear();
        self.craters.clear();
        self.boulders.clear();
        self.ufos.clear();
        self.sparks.clear();
        self.rings.clear();
        let len = sector_len(self.stage);
        let mut x = 14.0f32;
        let mut k = 0u32;
        while x < len - 10.0 {
            let jitter = ((self.rng.next_u64() % 100) as f32) * 0.03;
            if k.is_multiple_of(3) {
                self.craters.push(Crater {
                    x: x + jitter,
                    w: 1.9 + f32::from(self.stage) * 0.25,
                });
            } else {
                self.boulders.push(Boulder { x: x + jitter });
            }
            if k.is_multiple_of(2) {
                self.ufos.push(Ufo {
                    x: x + 2.0,
                    y: 4.8 + ((k % 3) as f32) * 0.9,
                    vx: if k.is_multiple_of(4) { 2.2 } else { -2.2 },
                });
            }
            x += 9.5;
            k += 1;
        }
        self.caption = self.world.rover_caption_start();
    }

    fn fire_dual(&mut self, audio: &mut Vec<u8>) {
        self.bolts.push(Bolt {
            x: self.dist + 0.9,
            y: self.ry + 0.45,
            vx: self.speed + 20.0,
            vy: 0.0,
        });
        self.bolts.push(Bolt {
            x: self.dist,
            y: self.ry + 0.9,
            vx: self.speed * 0.25,
            vy: 16.0,
        });
        self.push_audio(audio, AudioCue::Jump);
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 || self.game_over || self.victory {
            return;
        }
        self.mut_cd = MUT_CD;
        let ahead = self.dist + VIEW_AHEAD;
        match self.world.rover_mutator() {
            RoverMutator::CedarShield => {
                self.mut_t = 3.5;
                self.score += 150;
                self.boulders.retain(|b| b.x < self.dist || b.x > ahead);
                self.caption = "Cedar Shield: dome active and boulders cleared (3.5s).";
            }
            RoverMutator::SlagTurbo => {
                self.mut_t = 3.0;
                self.score += 150;
                self.boulders.retain(|b| b.x < self.dist || b.x > ahead);
                self.caption = "Slag Turbo: overdrive surge and shockwave (3.0s).";
            }
            RoverMutator::PrismBeam => {
                self.mut_t = 2.5;
                self.score += 200;
                self.boulders.retain(|b| b.x < self.dist || b.x > ahead);
                self.ufos.retain(|u| u.x < self.dist || u.x > ahead);
                self.caption = "Prism Beam: dual laser swept boulders and saucers.";
            }
        }
        let rgb = self.world.optics(self.cvd_safe).primary;
        push_ring(
            &mut self.rings,
            [0.0, self.ry + 0.6, 0.0],
            rgb,
            MAX_RINGS,
            self.reduced_motion,
        );
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [0.0, self.ry + 0.6, 0.0],
            self.world.optics(self.cvd_safe).secondary,
            10,
        );
        self.push_audio(audio, AudioCue::SpecialBlast);
    }

    fn lose_life(&mut self, msg: &'static str, audio: &mut Vec<u8>) {
        self.lives -= 1;
        self.push_audio(audio, AudioCue::Crash);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Rover lost. Press R to restart patrol.";
        } else {
            self.load_stage(self.stage);
            self.caption = msg;
        }
    }
}

impl<W: WorldPack> FlagshipGame for RoverGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        if (input.options & OPT_RESTART) != 0 {
            self.score = 0;
            self.lives = START_LIVES;
            self.game_over = false;
            self.victory = false;
            self.mut_cd = 0.0;
            self.prev_actions = 0;
            self.load_stage(0);
            return;
        }
        let edges = input.actions & !self.prev_actions;
        self.prev_actions = input.actions;
        if (edges & IN_STAGE_NEXT) != 0 && self.victory {
            self.stage = (self.stage + 1) % MAX_STAGE;
            self.victory = false;
            self.load_stage(self.stage);
            return;
        }
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        step_sparks(&mut self.sparks, dt, 8.0);
        step_rings(&mut self.rings, dt, 0.55);
        if self.game_over || self.victory {
            return;
        }
        self.mut_cd = (self.mut_cd - dt).max(0.0);
        self.mut_t = (self.mut_t - dt).max(0.0);
        if (edges & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }
        if (edges & IN_SWAP) != 0 {
            self.fire_dual(audio);
        }
        if (edges & IN_JUMP) != 0 && self.ry <= 0.001 {
            self.vy = JUMP_VY;
            self.push_audio(audio, AudioCue::Jump);
        }
        let base = BASE_SPEED + f32::from(self.stage) * 1.2;
        let boost = if self.mut_t > 0.0 && self.world.rover_mutator() == RoverMutator::SlagTurbo {
            4.5
        } else {
            0.0
        };
        self.speed = if (input.actions & IN_RIGHT) != 0 {
            base + 4.0 + boost
        } else if (input.actions & IN_LEFT) != 0 {
            (base - 3.5).max(3.5)
        } else {
            base + boost
        };
        self.dist += self.speed * dt;
        if self.ry > 0.0 || self.vy > 0.0 {
            self.ry += self.vy * dt;
            self.vy -= GRAVITY * dt;
            if self.ry <= 0.0 {
                self.ry = 0.0;
                self.vy = 0.0;
            }
        }
        for b in &mut self.bolts {
            b.x += b.vx * dt;
            b.y += b.vy * dt;
        }
        self.bolts
            .retain(|b| b.x < self.dist + VIEW_AHEAD + 4.0 && b.y < 12.0);
        let mut bi = 0;
        while bi < self.boulders.len() {
            let bx = self.boulders[bi].x;
            if let Some(pos) = self
                .bolts
                .iter()
                .position(|b| (b.x - bx).abs() < 0.85 && b.y < 1.35)
            {
                self.bolts.swap_remove(pos);
                self.boulders.swap_remove(bi);
                self.score += 100;
                emit_sparks(
                    &mut self.sparks,
                    &mut self.rng,
                    self.reduced_motion,
                    MAX_SPARKS,
                    [bx - self.dist, 0.5, 0.0],
                    self.world.optics(self.cvd_safe).primary,
                    6,
                );
                self.push_audio(audio, AudioCue::GemMatch);
                continue;
            }
            if (bx - self.dist).abs() < 0.75 && self.ry < 0.85 && self.mut_t <= 0.0 {
                self.lose_life("Struck boulder! Retrying sector.", audio);
                return;
            }
            bi += 1;
        }
        let mut ui = 0;
        while ui < self.ufos.len() {
            let u = &mut self.ufos[ui];
            u.x += u.vx * dt;
            if (u.x - (self.dist + 8.0)).abs() > 14.0 {
                u.vx = -u.vx;
            }
            let (ux, uy) = (u.x, u.y);
            if let Some(pos) = self
                .bolts
                .iter()
                .position(|b| (b.x - ux).abs() < 1.0 && (b.y - uy).abs() < 0.85)
            {
                self.bolts.swap_remove(pos);
                self.ufos.swap_remove(ui);
                self.score += 200;
                self.push_audio(audio, AudioCue::GemMatch);
                continue;
            }
            ui += 1;
        }
        if self.ry <= 0.05
            && self.mut_t <= 0.0
            && self
                .craters
                .iter()
                .any(|c| self.dist >= c.x && self.dist <= c.x + c.w)
        {
            self.lose_life("Fell into lunar crater! Retrying sector.", audio);
            return;
        }
        if self.dist >= sector_len(self.stage) {
            self.score += 1_000;
            self.push_audio(audio, AudioCue::StageClear);
            if self.stage + 1 < MAX_STAGE {
                self.load_stage(self.stage + 1);
            } else {
                self.victory = true;
                self.caption = "All lunar sectors cleared! Patrol victory.";
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let o = self.world.optics(self.cvd_safe);
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [4.5, 4.2, 16.5], [4.5, 1.8, 0.0], 0.56);
        frame.set_env(
            [0.012, 0.018, 0.042],
            0.012,
            [0.92, 0.96, 1.0],
            o.primary,
            0.14,
        );
        frame.mat_trs(
            MeshId::Slab,
            [6.0, -0.35, 0.0],
            [36.0, 0.5, 3.8],
            [0.06, 0.08, 0.14],
            0.0,
            MAT_LACQUER,
        );
        for c in &self.craters {
            let rx = c.x - self.dist + c.w * 0.5;
            if !(-6.0..=VIEW_AHEAD + 4.0).contains(&rx) {
                continue;
            }
            frame.mat_trs(
                MeshId::Slab,
                [rx, -0.06, 0.0],
                [c.w, 0.18, 2.2],
                [0.01, 0.01, 0.02],
                0.0,
                MAT_LACQUER,
            );
        }
        for b in &self.boulders {
            let rx = b.x - self.dist;
            if !(-6.0..=VIEW_AHEAD + 4.0).contains(&rx) {
                continue;
            }
            frame.mat_trs(
                MeshId::BevelCube,
                [rx, 0.45, 0.0],
                [0.92, 0.92, 0.92],
                o.hazard,
                0.65,
                MAT_CHROME,
            );
        }
        for u in &self.ufos {
            let rx = u.x - self.dist;
            if !(-6.0..=VIEW_AHEAD + 4.0).contains(&rx) {
                continue;
            }
            frame.mat_trs(
                MeshId::Starfighter,
                [rx, u.y, 0.0],
                [1.35, 0.45, 0.9],
                o.secondary,
                1.0,
                MAT_ENERGY,
            );
        }
        for b in &self.bolts {
            frame.mat_trs(
                MeshId::Orb,
                [b.x - self.dist, b.y, 0.0],
                [0.24, 0.24, 0.24],
                o.iso,
                1.6,
                MAT_ENERGY,
            );
        }
        frame.mat_trs(
            MeshId::DriftCar,
            [0.0, self.ry + 0.45, 0.0],
            [1.6, 0.65, 1.0],
            if self.mut_t > 0.0 { o.iso } else { o.primary },
            1.1,
            MAT_CHROME,
        );
        frame.emit_rings(&self.rings, 0.26, 0.26, 1.4);
        frame.emit_streaks(&self.sparks, 0.08, 0.36, 1.3);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [self.game_over, self.victory, self.mutator_active(), false];
        let pct = ((self.dist / sector_len(self.stage)) * 100.0).clamp(0.0, 100.0) as u32;
        let ex = format!(
            "Sector {}/{MAX_STAGE} | Progress {pct}% | Lives {} | Hazards {}",
            self.stage + 1,
            self.lives,
            self.hazard_count()
        );
        HudSnapshot::make(
            self.world.rover_title(),
            self.utc_day,
            i64::from(self.score),
            ("Dist", i64::from(pct)),
            ("Lives", i64::from(self.lives)),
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
            self.mutator_active(),
            false,
        )
    }
}
