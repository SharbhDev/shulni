//! Pure-Rust 3D Neon Abyss Rescue (`gid = 41`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{DiveMutator, FlagshipGame, WorldPack};

const MAX_STAGE: u8 = 3;
const MAX_CREW: u32 = 6;
const MIN_X: f32 = -13.5;
const MAX_X: f32 = 13.5;
const MIN_Y: f32 = 0.7;
const MAX_Y: f32 = 9.4;
const SURFACE_Y: f32 = 8.9;
const MUT_CD: f32 = 8.5;
const MAX_SPARKS: usize = 64;
const MAX_RINGS: usize = 12;

#[derive(Debug, Clone, Copy)]
struct Bolt {
    x: f32,
    y: f32,
    vx: f32,
    friendly: bool,
}

#[derive(Debug, Clone, Copy)]
struct Diver {
    x: f32,
    y: f32,
    vx: f32,
}

#[derive(Debug, Clone, Copy)]
struct Hazard {
    x: f32,
    y: f32,
    vx: f32,
    is_sub: bool,
    cd: f32,
}

/// Deterministic 3D deep-sea submarine rescue game (`Seaquest` homage).
pub struct DiveGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    cvd_safe: bool,
    reduced_motion: bool,
    stage: u8,
    score: u32,
    lives: i32,
    x: f32,
    y: f32,
    facing: f32,
    o2: f32,
    crew: u32,
    rescued: u32,
    target_rescues: u32,
    time_s: f32,
    fire_cd: f32,
    mut_cd: f32,
    mut_t: f32,
    prev_actions: u32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    bolts: Vec<Bolt>,
    divers: Vec<Diver>,
    hazards: Vec<Hazard>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> DiveGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0xD17E_0041;
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(seed.max(1)),
            cvd_safe: (opt_flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (opt_flags & OPT_REDUCED_MOTION) != 0,
            stage: stage.min(MAX_STAGE - 1),
            score: 0,
            lives: 3,
            x: 0.0,
            y: 7.2,
            facing: 1.0,
            o2: 100.0,
            crew: 0,
            rescued: 0,
            target_rescues: 6,
            time_s: 0.0,
            fire_cd: 0.0,
            mut_cd: 0.0,
            mut_t: 0.0,
            prev_actions: 0,
            game_over: false,
            victory: false,
            caption: world.dive_caption_start(),
            bolts: Vec::new(),
            divers: Vec::new(),
            hazards: Vec::new(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        g.load_stage(g.stage);
        g
    }

    pub fn crew_count(&self) -> u32 {
        self.crew
    }

    pub fn rescued_count(&self) -> u32 {
        self.rescued
    }

    pub fn oxygen_pct(&self) -> u32 {
        self.o2.clamp(0.0, 100.0) as u32
    }

    pub fn bolt_count(&self) -> usize {
        self.bolts.len()
    }

    pub fn hazard_count(&self) -> usize {
        self.hazards.len()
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
        self.x = 0.0;
        self.y = 7.2;
        self.facing = 1.0;
        self.o2 = 100.0;
        self.crew = 0;
        self.rescued = 0;
        self.target_rescues = 6 + u32::from(self.stage) * 2;
        self.fire_cd = 0.0;
        self.mut_t = 0.0;
        self.bolts.clear();
        self.divers.clear();
        self.hazards.clear();
        self.sparks.clear();
        self.rings.clear();
        let nh = 5 + usize::from(self.stage) * 2;
        for i in 0..nh {
            let from_left = i % 2 == 0;
            let row = (i % 4) as f32;
            self.hazards.push(Hazard {
                x: if from_left { -11.5 } else { 11.5 },
                y: 1.8 + row * 1.9,
                vx: (if from_left { 1.0 } else { -1.0 }) * (3.0 + f32::from(self.stage) * 0.6),
                is_sub: i % 3 == 0,
                cd: 1.5 + (i as f32) * 0.4,
            });
        }
        for i in 0..4usize {
            let from_left = i % 2 == 1;
            self.divers.push(Diver {
                x: if from_left { -9.5 } else { 9.5 },
                y: 2.0 + (i as f32) * 1.7,
                vx: if from_left { 1.7 } else { -1.7 },
            });
        }
        self.caption = self.world.dive_caption_start();
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 || self.game_over || self.victory {
            return;
        }
        self.mut_cd = MUT_CD;
        let (sx, sy) = (self.x, self.y);
        match self.world.dive_mutator() {
            DiveMutator::CedarSonar => {
                self.mut_t = 3.5;
                self.score += 150;
                self.o2 = (self.o2 + 35.0).min(100.0);
                self.bolts.retain(|b| b.friendly);
                self.caption = "Cedar Sonar: enemy torpedoes cleared and O2 topped up.";
            }
            DiveMutator::SlagTorpedo => {
                self.mut_t = 3.0;
                self.score += 180;
                self.hazards
                    .retain(|h| (h.x - sx).abs() > 10.0 || (h.y - sy).abs() > 3.5);
                self.caption = "Slag Torpedo: depth barrage cleared nearby hazards.";
            }
            DiveMutator::PrismBubble => {
                self.mut_t = 3.0;
                self.score += 200;
                let mut i = 0;
                while i < self.divers.len() && self.crew < MAX_CREW {
                    if (self.divers[i].x - sx).abs() < 8.5 && (self.divers[i].y - sy).abs() < 5.0 {
                        self.divers.swap_remove(i);
                        self.crew += 1;
                    } else {
                        i += 1;
                    }
                }
                self.caption = "Prism Bubble: dive bell shielded hull and boarded divers.";
            }
        }
        let o = self.world.optics(self.cvd_safe);
        push_ring(
            &mut self.rings,
            [self.x, self.y, 0.0],
            o.primary,
            MAX_RINGS,
            self.reduced_motion,
        );
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [self.x, self.y, 0.0],
            o.secondary,
            10,
        );
        self.push_audio(audio, AudioCue::SpecialBlast);
    }

    fn lose_life(&mut self, msg: &'static str, audio: &mut Vec<u8>) {
        self.lives -= 1;
        self.push_audio(audio, AudioCue::Crash);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Submarine lost. Press R to launch fresh patrol.";
        } else {
            self.x = 0.0;
            self.y = 7.2;
            self.o2 = 100.0;
            self.crew = self.crew.saturating_sub(1);
            self.bolts.retain(|b| b.friendly);
            self.caption = msg;
        }
    }
}

impl<W: WorldPack> FlagshipGame for DiveGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        let act = input.actions;
        let fresh = act & !self.prev_actions;
        self.prev_actions = act;
        if (input.options & OPT_RESTART) != 0 {
            *self = Self::new(self.world, self.utc_day, 0, input.options);
            return;
        }
        if self.victory && (fresh & IN_STAGE_NEXT) != 0 {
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
        self.fire_cd = (self.fire_cd - dt).max(0.0);
        self.mut_cd = (self.mut_cd - dt).max(0.0);
        self.mut_t = (self.mut_t - dt).max(0.0);
        step_sparks(&mut self.sparks, dt, 8.0);
        step_rings(&mut self.rings, dt, 0.55);
        let dx: f32 = if (act & IN_LEFT) != 0 {
            -1.0
        } else if (act & IN_RIGHT) != 0 {
            1.0
        } else {
            0.0
        };
        let dy: f32 = if (act & IN_JUMP) != 0 {
            1.0
        } else if (act & IN_ROLL) != 0 {
            -1.0
        } else {
            0.0
        };
        if dx != 0.0 {
            self.facing = dx;
            self.x = (self.x + dx * 9.0 * dt).clamp(MIN_X, MAX_X);
        }
        if dy != 0.0 {
            self.y = (self.y + dy * 6.4 * dt).clamp(MIN_Y, MAX_Y);
        }
        if self.y >= SURFACE_Y {
            self.o2 = 100.0;
            if self.crew > 0 {
                let bonus = if self.crew >= MAX_CREW { 1_000 } else { 0 };
                self.score += self.crew * 250 + bonus;
                self.rescued += self.crew;
                self.crew = 0;
                self.caption = "Divers delivered safely to surface ship!";
                self.push_audio(audio, AudioCue::StageClear);
                if self.rescued >= self.target_rescues {
                    if self.stage + 1 < MAX_STAGE {
                        self.score += 1_000;
                        self.load_stage(self.stage + 1);
                    } else {
                        self.victory = true;
                        self.caption = "Abyss rescue complete! Fleet victory.";
                    }
                    return;
                }
            }
        } else {
            self.o2 = (self.o2 - 3.6 * dt).max(0.0);
            if self.o2 <= 0.0 {
                self.lose_life("Oxygen depleted! Surfacing replacement sub.", audio);
                return;
            }
        }
        if (fresh & IN_SWAP) != 0 || ((act & IN_SWAP) != 0 && self.fire_cd <= 0.0) {
            self.fire_cd = 0.18;
            self.bolts.push(Bolt {
                x: self.x + self.facing * 1.1,
                y: self.y,
                vx: self.facing * 20.0,
                friendly: true,
            });
            self.push_audio(audio, AudioCue::Jump);
        }
        if (fresh & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }
        let stun = self.mut_t > 0.0 && self.world.dive_mutator() == DiveMutator::CedarSonar;
        let shield = self.mut_t > 0.0 && self.world.dive_mutator() == DiveMutator::PrismBubble;
        let mut di = 0;
        while di < self.divers.len() {
            self.divers[di].x += self.divers[di].vx * dt;
            if self.divers[di].x < MIN_X + 0.5 || self.divers[di].x > MAX_X - 0.5 {
                self.divers[di].vx = -self.divers[di].vx;
            }
            if self.crew < MAX_CREW
                && (self.divers[di].x - self.x).abs() < 1.3
                && (self.divers[di].y - self.y).abs() < 0.9
            {
                self.divers.swap_remove(di);
                self.crew += 1;
                self.score += 100;
                self.push_audio(audio, AudioCue::GemMatch);
                continue;
            }
            di += 1;
        }
        let mut bi = 0;
        while bi < self.bolts.len() {
            self.bolts[bi].x += self.bolts[bi].vx * dt;
            let b = self.bolts[bi];
            if b.x < MIN_X - 2.0 || b.x > MAX_X + 2.0 {
                self.bolts.swap_remove(bi);
                continue;
            }
            if b.friendly {
                if let Some(hi) = self
                    .hazards
                    .iter()
                    .position(|h| (h.x - b.x).abs() < 1.1 && (h.y - b.y).abs() < 0.8)
                {
                    let (hx, hy) = (self.hazards[hi].x, self.hazards[hi].y);
                    self.bolts.swap_remove(bi);
                    self.hazards.swap_remove(hi);
                    self.score += 150;
                    self.push_audio(audio, AudioCue::GemMatch);
                    let rgb = self.world.optics(self.cvd_safe).secondary;
                    emit_sparks(
                        &mut self.sparks,
                        &mut self.rng,
                        self.reduced_motion,
                        MAX_SPARKS,
                        [hx, hy, 0.0],
                        rgb,
                        6,
                    );
                    continue;
                }
            } else if !shield && (b.x - self.x).abs() < 0.9 && (b.y - self.y).abs() < 0.65 {
                self.lose_life("Hit by enemy torpedo! Deploying reserve sub.", audio);
                return;
            }
            bi += 1;
        }
        for h in &mut self.hazards {
            if !stun {
                h.x += h.vx * dt;
                if h.x < MIN_X + 0.4 || h.x > MAX_X - 0.4 {
                    h.vx = -h.vx;
                }
                if h.is_sub {
                    h.cd -= dt;
                    if h.cd <= 0.0 && (h.y - self.y).abs() < 1.4 && self.bolts.len() < 20 {
                        h.cd = 2.6;
                        let bv = if self.x >= h.x { 11.0 } else { -11.0 };
                        self.bolts.push(Bolt {
                            x: h.x,
                            y: h.y,
                            vx: bv,
                            friendly: false,
                        });
                    }
                }
                if !shield && (h.x - self.x).abs() < 1.1 && (h.y - self.y).abs() < 0.7 {
                    self.lose_life("Hull breached! Deploying reserve sub.", audio);
                    return;
                }
            }
        }
        if self.hazards.len() < 3 {
            let from_left = self.rng.next_u64() & 1 == 0;
            let row = (self.rng.next_u64() % 4) as f32;
            self.hazards.push(Hazard {
                x: if from_left { MIN_X + 0.6 } else { MAX_X - 0.6 },
                y: 1.8 + row * 1.9,
                vx: (if from_left { 1.0 } else { -1.0 }) * (3.2 + f32::from(self.stage) * 0.5),
                is_sub: self.rng.next_u64().is_multiple_of(3),
                cd: 1.8,
            });
        }
        if self.divers.len() < 2 {
            let from_left = self.rng.next_u64() & 1 == 0;
            let row = (self.rng.next_u64() % 4) as f32;
            self.divers.push(Diver {
                x: if from_left { MIN_X + 1.0 } else { MAX_X - 1.0 },
                y: 2.0 + row * 1.7,
                vx: if from_left { 1.8 } else { -1.8 },
            });
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let o = self.world.optics(self.cvd_safe);
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [0.0, 5.4, 24.0], [0.0, 4.9, 0.0], 0.56);
        frame.set_env(
            [0.008, 0.022, 0.048],
            0.014,
            [0.85, 0.96, 1.0],
            o.primary,
            0.16,
        );
        frame.mat_trs(
            MeshId::Slab,
            [0.0, 0.0, 0.0],
            [30.0, 0.6, 3.6],
            [0.04, 0.08, 0.14],
            0.0,
            MAT_LACQUER,
        );
        frame.mat_trs(
            MeshId::Slab,
            [0.0, SURFACE_Y + 0.65, 0.0],
            [30.0, 0.2, 3.6],
            o.primary,
            0.7,
            MAT_ENERGY,
        );
        for d in &self.divers {
            frame.mat_trs(
                MeshId::Orb,
                [d.x, d.y, 0.0],
                [0.32, 0.68, 0.32],
                o.iso,
                1.3,
                MAT_ENERGY,
            );
        }
        for h in &self.hazards {
            let col = if h.is_sub { o.hazard } else { o.secondary };
            frame.mat_trs(
                MeshId::Starfighter,
                [h.x, h.y, 0.0],
                [1.4, 0.52, 0.85],
                col,
                0.85,
                MAT_CHROME,
            );
        }
        for b in &self.bolts {
            frame.mat_trs(
                MeshId::Orb,
                [b.x, b.y, 0.0],
                [0.22, 0.22, 0.22],
                if b.friendly { o.iso } else { o.hazard },
                1.6,
                MAT_ENERGY,
            );
        }
        frame.mat_trs(
            MeshId::DriftCar,
            [self.x, self.y, 0.0],
            [1.9, 0.7, 0.95],
            if self.mut_t > 0.0 { o.iso } else { o.primary },
            1.1,
            MAT_CHROME,
        );
        frame.emit_rings(&self.rings, 0.26, 0.26, 1.4);
        frame.emit_streaks(&self.sparks, 0.08, 0.36, 1.3);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [self.game_over, self.victory, self.mutator_active(), false];
        let o2 = self.oxygen_pct();
        let ex = format!(
            "Depth {}/{MAX_STAGE} | O2 {o2}% | Crew {}/{MAX_CREW} | Saved {}/{} | Lives {}",
            self.stage + 1,
            self.crew,
            self.rescued,
            self.target_rescues,
            self.lives
        );
        HudSnapshot::make(
            self.world.dive_title(),
            self.utc_day,
            i64::from(self.score),
            ("O2", i64::from(o2)),
            ("Crew", i64::from(self.crew)),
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
