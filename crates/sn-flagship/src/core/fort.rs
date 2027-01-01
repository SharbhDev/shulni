//! Pure-Rust 3D Neon Fortress Trench Assault (`gid = 43`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, FortMutator, WorldPack};

const MAX_STAGE: u8 = 3;
const MIN_X: f32 = -8.5;
const MAX_X: f32 = 8.5;
const MIN_ALT: f32 = 0.8;
const MAX_ALT: f32 = 6.4;
const MUT_CD: f32 = 8.5;
const MAX_SPARKS: usize = 64;
const MAX_RINGS: usize = 12;

#[derive(Debug, Clone, Copy)]
struct Bolt {
    x: f32,
    y: f32,
    z: f32,
    vz: f32,
    friendly: bool,
}

#[derive(Debug, Clone, Copy)]
struct Target {
    x: f32,
    alt: f32,
    z: f32,
    is_silo: bool,
    cd: f32,
}

#[derive(Debug, Clone, Copy)]
struct Gate {
    z: f32,
    gap_low: f32,
    gap_high: f32,
}

/// Deterministic 3D isometric fortress trench assault (`Zaxxon` homage).
pub struct FortGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    cvd_safe: bool,
    reduced_motion: bool,
    stage: u8,
    score: u32,
    lives: i32,
    x: f32,
    alt: f32,
    fuel: f32,
    dist: f32,
    target_dist: f32,
    fire_cd: f32,
    time_s: f32,
    mut_cd: f32,
    mut_t: f32,
    prev_actions: u32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    bolts: Vec<Bolt>,
    targets: Vec<Target>,
    gates: Vec<Gate>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> FortGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0xF027_0043;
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
            alt: 2.8,
            fuel: 100.0,
            dist: 0.0,
            target_dist: 180.0,
            fire_cd: 0.0,
            time_s: 0.0,
            mut_cd: 0.0,
            mut_t: 0.0,
            prev_actions: 0,
            game_over: false,
            victory: false,
            caption: world.fort_caption_start(),
            bolts: Vec::new(),
            targets: Vec::new(),
            gates: Vec::new(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        g.load_stage(g.stage);
        g
    }

    pub fn target_count(&self) -> usize {
        self.targets.len()
    }

    pub fn gate_count(&self) -> usize {
        self.gates.len()
    }

    pub fn fuel_pct(&self) -> u32 {
        self.fuel.round().clamp(0.0, 100.0) as u32
    }

    pub fn bolt_count(&self) -> usize {
        self.bolts.len()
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
        self.alt = 2.8;
        self.fuel = 100.0;
        self.dist = 0.0;
        self.target_dist = 180.0 + f32::from(self.stage) * 60.0;
        self.fire_cd = 0.0;
        self.mut_t = 0.0;
        self.bolts.clear();
        self.targets.clear();
        self.gates.clear();
        self.sparks.clear();
        self.rings.clear();
        for i in 0..6usize {
            let is_silo = i.is_multiple_of(3);
            let tx = -6.0 + ((i % 4) as f32) * 4.0;
            let tz = -18.0 - (i as f32) * 8.5;
            self.targets.push(Target {
                x: tx,
                alt: if is_silo {
                    1.1
                } else {
                    1.3 + ((i % 3) as f32) * 1.4
                },
                z: tz,
                is_silo,
                cd: 1.4 + (i as f32) * 0.35,
            });
        }
        for i in 0..3usize {
            let low = 1.2 + ((i % 2) as f32) * 1.8;
            self.gates.push(Gate {
                z: -24.0 - (i as f32) * 19.0,
                gap_low: low,
                gap_high: low + 2.3,
            });
        }
        self.caption = self.world.fort_caption_start();
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 || self.game_over || self.victory {
            return;
        }
        self.mut_cd = MUT_CD;
        self.mut_t = 3.0;
        let o = self.world.optics(self.cvd_safe);
        push_ring(
            &mut self.rings,
            [self.x, self.alt, 0.0],
            o.primary,
            MAX_RINGS,
            self.reduced_motion,
        );
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [self.x, self.alt, 0.0],
            o.secondary,
            10,
        );
        match self.world.fort_mutator() {
            FortMutator::CedarPhase => {
                self.fuel = (self.fuel + 30.0).min(100.0);
                self.bolts.retain(|b| b.friendly);
                self.score += 150;
                self.caption = "Cedar Phase active: gates phased, enemy bolts cleared, +30% fuel.";
            }
            FortMutator::SlagSalvo => {
                let hit = self.targets.len().min(3) as u32;
                self.targets.retain(|t| t.z < -36.0);
                self.bolts.retain(|b| b.friendly);
                self.score += hit * 120 + 140;
                self.caption = "Slag Salvo active: near trench turrets leveled.";
            }
            FortMutator::PrismShadow => {
                self.fuel = (self.fuel + 22.0).min(100.0);
                self.bolts.retain(|b| b.friendly);
                for dx in [-1.2f32, 0.0, 1.2] {
                    self.bolts.push(Bolt {
                        x: (self.x + dx).clamp(MIN_X, MAX_X),
                        y: self.alt,
                        z: -1.6,
                        vz: -36.0,
                        friendly: true,
                    });
                }
                self.caption = "Prism Shadow active: triple plasma salvo launched.";
            }
        }
        self.push_audio(audio, AudioCue::SpecialBlast);
    }

    fn lose_life(&mut self, msg: &'static str, audio: &mut Vec<u8>) {
        self.lives -= 1;
        self.push_audio(audio, AudioCue::Crash);
        let o = self.world.optics(self.cvd_safe);
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [self.x, self.alt, 0.0],
            o.hazard,
            12,
        );
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Craft lost in trench. Press R to restart assault.";
        } else {
            self.x = 0.0;
            self.alt = 2.8;
            self.fuel = 100.0;
            self.bolts.retain(|b| b.friendly);
            self.caption = msg;
        }
    }
}

impl<W: WorldPack> FlagshipGame for FortGame<W> {
    fn tick(&mut self, dt: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt = dt.clamp(0.0, 0.05);
        self.time_s += dt;
        step_sparks(&mut self.sparks, dt, 0.0);
        step_rings(&mut self.rings, dt, 0.6);
        let actions = input.actions;
        let fresh = actions & !self.prev_actions;
        self.prev_actions = actions;

        if (input.options & OPT_RESTART) != 0 {
            self.score = 0;
            self.lives = 3;
            self.mut_cd = 0.0;
            self.game_over = false;
            self.victory = false;
            self.load_stage(0);
            return;
        }
        if (fresh & IN_STAGE_NEXT) != 0 && self.stage + 1 < MAX_STAGE {
            self.load_stage(self.stage + 1);
            return;
        }
        if self.game_over || self.victory {
            return;
        }
        self.mut_cd = (self.mut_cd - dt).max(0.0);
        self.mut_t = (self.mut_t - dt).max(0.0);
        self.fire_cd = (self.fire_cd - dt).max(0.0);

        let dx = if (actions & IN_LEFT) != 0 {
            -1.0
        } else if (actions & IN_RIGHT) != 0 {
            1.0
        } else {
            0.0
        };
        self.x = (self.x + dx * 9.5 * dt).clamp(MIN_X, MAX_X);
        if (actions & IN_JUMP) != 0 {
            self.alt = (self.alt + 5.6 * dt).min(MAX_ALT);
        } else {
            self.alt = (self.alt - 1.9 * dt).max(MIN_ALT);
        }

        let scroll = 12.0 + f32::from(self.stage) * 2.5;
        self.dist += scroll * dt;
        self.fuel = (self.fuel - (3.4 + f32::from(self.stage) * 0.4) * dt).max(0.0);
        if self.fuel <= 0.0 {
            self.lose_life("Fuel exhausted! Launching reserve interceptor.", audio);
            return;
        }
        if self.dist >= self.target_dist {
            let bonus = self.fuel_pct() * 10;
            self.score += 750 + bonus;
            self.push_audio(audio, AudioCue::StageClear);
            if self.stage + 1 < MAX_STAGE {
                self.load_stage(self.stage + 1);
            } else {
                self.victory = true;
                self.caption = "Fortress trench cleared! Assault victory.";
            }
            return;
        }

        if (fresh & (IN_ROLL | IN_SWAP)) != 0 && self.fire_cd <= 0.0 {
            self.fire_cd = 0.16;
            self.bolts.push(Bolt {
                x: self.x,
                y: self.alt,
                z: -1.4,
                vz: -36.0,
                friendly: true,
            });
            self.push_audio(audio, AudioCue::GemSwap);
        }
        if (fresh & IN_BOARD) != 0 && self.mut_cd <= 0.0 {
            self.trigger_mutator(audio);
        }

        let phased = self.mut_t > 0.0;
        let mut bi = 0;
        while bi < self.bolts.len() {
            self.bolts[bi].z += self.bolts[bi].vz * dt;
            let b = self.bolts[bi];
            if b.z < -58.0 || b.z > 4.0 {
                self.bolts.swap_remove(bi);
                continue;
            }
            if b.friendly {
                if let Some(ti) = self.targets.iter().position(|t| {
                    (t.x - b.x).abs() < 1.5 && (t.alt - b.y).abs() < 1.4 && (t.z - b.z).abs() < 2.2
                }) {
                    let is_silo = self.targets[ti].is_silo;
                    self.bolts.swap_remove(bi);
                    self.targets.swap_remove(ti);
                    if is_silo {
                        self.fuel = (self.fuel + 24.0).min(100.0);
                        self.score += 180;
                    } else {
                        self.score += 140;
                    }
                    self.push_audio(audio, AudioCue::Pickup);
                    continue;
                }
            } else if !phased
                && (b.x - self.x).abs() < 1.1
                && (b.y - self.alt).abs() < 1.0
                && b.z.abs() < 1.3
            {
                self.lose_life("Turret plasma hit! Launching reserve interceptor.", audio);
                return;
            }
            bi += 1;
        }

        let mut hit_hazard = false;
        for t in &mut self.targets {
            t.z += scroll * dt;
            if !t.is_silo {
                t.cd -= dt;
                if t.cd <= 0.0 && t.z < -5.0 && t.z > -42.0 && self.bolts.len() < 20 {
                    t.cd = 2.6 - f32::from(self.stage) * 0.25;
                    self.bolts.push(Bolt {
                        x: t.x,
                        y: t.alt,
                        z: t.z + 1.0,
                        vz: 16.0,
                        friendly: false,
                    });
                }
            }
            if !phased
                && (t.x - self.x).abs() < 1.2
                && (t.alt - self.alt).abs() < 1.0
                && t.z.abs() < 1.2
            {
                hit_hazard = true;
            }
            if t.z > 4.0 {
                t.z = -48.0 - ((self.rng.next_u64() % 12) as f32);
                t.x = -6.5 + ((self.rng.next_u64() % 13) as f32);
            }
        }
        for gate in &mut self.gates {
            gate.z += scroll * dt;
            if !phased
                && gate.z.abs() < 0.85
                && (self.alt < gate.gap_low || self.alt > gate.gap_high)
            {
                hit_hazard = true;
            }
            if gate.z > 4.0 {
                gate.z = -52.0;
                let low = 1.1 + ((self.rng.next_u64() % 3) as f32) * 1.1;
                gate.gap_low = low;
                gate.gap_high = low + 2.3;
            }
        }
        if hit_hazard {
            self.lose_life("Barrier impact! Align altitude with gate window.", audio);
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let o = self.world.optics(self.cvd_safe);
        frame.clear();
        frame.setup_top(
            self.time_s,
            1.0,
            [11.0, 10.5, 13.5],
            [0.0, 2.2, -16.0],
            0.56,
        );
        frame.set_env(
            [0.01, 0.016, 0.036],
            0.012,
            [0.85, 0.94, 1.0],
            o.primary,
            0.14,
        );
        frame.mat_trs(
            MeshId::Slab,
            [0.0, -0.2, -22.0],
            [20.0, 0.4, 58.0],
            [0.05, 0.08, 0.14],
            0.0,
            MAT_LACQUER,
        );
        // Ground-projected altitude shadow
        frame.mat_trs(
            MeshId::Slab,
            [self.x, 0.05, 0.0],
            [1.6, 0.06, 1.4],
            [0.02, 0.04, 0.08],
            0.0,
            MAT_LACQUER,
        );
        for g in &self.gates {
            if g.gap_low > 0.3 {
                frame.mat_trs(
                    MeshId::Slab,
                    [0.0, g.gap_low * 0.5, g.z],
                    [18.0, g.gap_low, 0.5],
                    o.hazard,
                    0.85,
                    MAT_ENERGY,
                );
            }
            let top_h = (7.4 - g.gap_high).max(0.0);
            if top_h > 0.3 {
                frame.mat_trs(
                    MeshId::Slab,
                    [0.0, g.gap_high + top_h * 0.5, g.z],
                    [18.0, top_h, 0.5],
                    o.hazard,
                    0.85,
                    MAT_ENERGY,
                );
            }
        }
        for t in &self.targets {
            let col = if t.is_silo { o.iso } else { o.secondary };
            frame.mat_trs(
                MeshId::Slab,
                [t.x, t.alt, t.z],
                [1.3, 1.3, 1.3],
                col,
                0.9,
                MAT_CHROME,
            );
        }
        for b in &self.bolts {
            frame.mat_trs(
                MeshId::Orb,
                [b.x, b.y, b.z],
                [0.24, 0.24, 0.45],
                if b.friendly { o.iso } else { o.hazard },
                1.6,
                MAT_ENERGY,
            );
        }
        frame.mat_trs(
            MeshId::Starfighter,
            [self.x, self.alt, 0.0],
            [1.1, 0.55, 1.4],
            if self.mut_t > 0.0 { o.iso } else { o.primary },
            1.15,
            MAT_CHROME,
        );
        frame.emit_rings(&self.rings, 0.26, 0.26, 1.4);
        frame.emit_streaks(&self.sparks, 0.08, 0.36, 1.3);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [self.game_over, self.victory, self.mutator_active(), false];
        let fuel = i64::from(self.fuel_pct());
        let alt = (self.alt * 10.0).round() as i64;
        let ex = format!(
            "Sector {}/{MAX_STAGE} | Alt {alt} | Fuel {fuel}% | Lives {}",
            self.stage + 1,
            self.lives
        );
        HudSnapshot::make(
            self.world.fort_title(),
            self.utc_day,
            i64::from(self.score),
            ("Fuel", fuel),
            ("Alt", alt),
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
