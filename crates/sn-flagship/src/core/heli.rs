//! Pure-Rust 3D Neon Choplifter (`gid = 39`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, HeliMutator, WorldPack};

const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const MAX_CABIN: u32 = 8;
const BASE_X: f32 = -13.5;
const WORLD_MIN_X: f32 = -19.0;
const WORLD_MAX_X: f32 = 54.0;
const MAX_Y: f32 = 11.0;
const MUT_CD: f32 = 8.5;
const MAX_SPARKS: usize = 64;
const MAX_RINGS: usize = 12;

#[derive(Debug, Clone, Copy)]
struct Bolt {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    friendly: bool,
}

#[derive(Debug, Clone, Copy)]
struct Bunker {
    x: f32,
    hp: u8,
}

#[derive(Debug, Clone, Copy)]
struct Hostage {
    x: f32,
    freed: bool,
}

#[derive(Debug, Clone, Copy)]
struct Unit {
    x: f32,
    y: f32,
    vx: f32,
    cd: f32,
}

/// Deterministic 3D rescue helicopter game (`Choplifter` homage).
pub struct HeliGame<W: WorldPack> {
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
    vx: f32,
    vy: f32,
    facing: f32,
    rotor: f32,
    cabin: u32,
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
    bunkers: Vec<Bunker>,
    hostages: Vec<Hostage>,
    tanks: Vec<Unit>,
    drones: Vec<Unit>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> HeliGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0x4E11_0039;
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(seed.max(1)),
            cvd_safe: (opt_flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (opt_flags & OPT_REDUCED_MOTION) != 0,
            stage: stage.min(MAX_STAGE - 1),
            score: 0,
            lives: START_LIVES,
            x: -16.0,
            y: 0.55,
            vx: 0.0,
            vy: 0.0,
            facing: 1.0,
            rotor: 0.0,
            cabin: 0,
            rescued: 0,
            target_rescues: 4,
            time_s: 0.0,
            fire_cd: 0.0,
            mut_cd: 0.0,
            mut_t: 0.0,
            prev_actions: 0,
            game_over: false,
            victory: false,
            caption: world.heli_caption_start(),
            bolts: Vec::new(),
            bunkers: Vec::new(),
            hostages: Vec::new(),
            tanks: Vec::new(),
            drones: Vec::new(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        g.load_stage(g.stage);
        g
    }

    pub fn cabin_count(&self) -> u32 {
        self.cabin
    }

    pub fn rescued_count(&self) -> u32 {
        self.rescued
    }

    pub fn bolt_count(&self) -> usize {
        self.bolts.len()
    }

    pub fn bunker_count(&self) -> usize {
        self.bunkers.len()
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
        self.x = -16.0;
        self.y = 0.55;
        self.vx = 0.0;
        self.vy = 0.0;
        self.facing = 1.0;
        self.cabin = 0;
        self.rescued = 0;
        let nb = 3 + usize::from(self.stage);
        self.target_rescues = (nb as u32) * 2;
        self.fire_cd = 0.0;
        self.mut_t = 0.0;
        self.bolts.clear();
        self.bunkers.clear();
        self.hostages.clear();
        self.tanks.clear();
        self.drones.clear();
        self.sparks.clear();
        self.rings.clear();
        for i in 0..nb {
            let bx = 4.0 + (i as f32) * 11.5;
            self.bunkers.push(Bunker { x: bx, hp: 2 });
            self.tanks.push(Unit {
                x: bx + 4.5,
                y: 0.45,
                vx: if i % 2 == 0 { 2.4 } else { -2.4 },
                cd: 1.6 + (i as f32) * 0.45,
            });
            self.drones.push(Unit {
                x: bx + 2.0,
                y: 5.5 + ((i % 3) as f32) * 1.4,
                vx: if i % 2 == 0 { -3.8 } else { 3.8 },
                cd: 2.0 + (i as f32) * 0.35,
            });
        }
        self.caption = self.world.heli_caption_start();
    }

    fn fire_cannon(&mut self, audio: &mut Vec<u8>) {
        self.bolts.push(Bolt {
            x: self.x + self.facing * 1.1,
            y: self.y - 0.1,
            vx: self.facing * 26.0,
            vy: -1.4,
            friendly: true,
        });
        self.fire_cd = 0.14;
        self.push_audio(audio, AudioCue::Jump);
    }

    fn crack_bunker(&mut self, idx: usize, audio: &mut Vec<u8>) {
        let bx = self.bunkers[idx].x;
        self.bunkers[idx].hp = self.bunkers[idx].hp.saturating_sub(1);
        if self.bunkers[idx].hp == 0 {
            self.bunkers.swap_remove(idx);
            self.score += 150;
            self.hostages.push(Hostage {
                x: bx - 0.6,
                freed: true,
            });
            self.hostages.push(Hostage {
                x: bx + 0.6,
                freed: true,
            });
            self.push_audio(audio, AudioCue::GemMatch);
            let rgb = self.world.optics(self.cvd_safe).secondary;
            emit_sparks(
                &mut self.sparks,
                &mut self.rng,
                self.reduced_motion,
                MAX_SPARKS,
                [bx, 1.0, 0.0],
                rgb,
                8,
            );
        }
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 || self.game_over || self.victory {
            return;
        }
        self.mut_cd = MUT_CD;
        let hx = self.x;
        match self.world.heli_mutator() {
            HeliMutator::CedarFlare => {
                self.mut_t = 3.5;
                self.score += 150;
                self.bolts.retain(|b| b.friendly);
                self.caption = "Cedar Flare: chaff cleared shells and stunned tanks (3.5s).";
            }
            HeliMutator::SlagRotor => {
                self.mut_t = 3.0;
                self.score += 180;
                self.tanks.retain(|t| (t.x - hx).abs() > 14.0);
                let mut i = 0;
                while i < self.bunkers.len() {
                    if (self.bunkers[i].x - hx).abs() < 12.0 {
                        let before = self.bunkers.len();
                        self.crack_bunker(i, audio);
                        if self.bunkers.len() == before {
                            i += 1;
                        }
                    } else {
                        i += 1;
                    }
                }
                self.caption = "Slag Rotor: overdrive blast cracked bunkers and tanks.";
            }
            HeliMutator::PrismLift => {
                self.mut_t = 3.0;
                self.score += 200;
                self.drones.retain(|d| (d.x - hx).abs() > 16.0);
                let mut i = 0;
                while i < self.hostages.len() && self.cabin < MAX_CABIN {
                    if self.hostages[i].freed && (self.hostages[i].x - hx).abs() < 10.0 {
                        self.hostages.swap_remove(i);
                        self.cabin += 1;
                    } else {
                        i += 1;
                    }
                }
                self.caption = "Prism Lift: tractor beam boarded hostages and swept drones.";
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
            self.caption = "Chopper lost. Press R to relaunch sortie.";
        } else {
            self.x = -16.0;
            self.y = 0.55;
            self.vx = 0.0;
            self.vy = 0.0;
            self.cabin = 0;
            self.bolts.retain(|b| b.friendly);
            self.caption = msg;
        }
    }
}

impl<W: WorldPack> FlagshipGame for HeliGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        self.rotor += dt * if self.mut_t > 0.0 { 42.0 } else { 26.0 };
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
        let ax: f32 = if (act & IN_LEFT) != 0 {
            -22.0
        } else if (act & IN_RIGHT) != 0 {
            22.0
        } else {
            0.0
        };
        if ax != 0.0 {
            self.facing = ax.signum();
        }
        let ay = if (act & IN_JUMP) != 0 {
            22.0
        } else if (act & IN_ROLL) != 0 {
            -18.0
        } else {
            0.0
        };
        self.vx = (self.vx + ax * dt).clamp(-14.0, 14.0) * (1.0 - 2.2 * dt).max(0.0);
        self.vy = (self.vy + ay * dt).clamp(-9.0, 9.0) * (1.0 - 2.6 * dt).max(0.0);
        self.x = (self.x + self.vx * dt).clamp(WORLD_MIN_X, WORLD_MAX_X);
        self.y = (self.y + self.vy * dt).clamp(0.55, MAX_Y);
        if (fresh & IN_SWAP) != 0 || ((act & IN_SWAP) != 0 && self.fire_cd <= 0.0) {
            self.fire_cannon(audio);
        }
        if (fresh & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }
        let landed = self.y <= 0.72;
        if landed && self.x <= BASE_X && self.cabin > 0 {
            let bonus = if self.cabin >= MAX_CABIN { 500 } else { 0 };
            self.score += self.cabin * 400 + bonus;
            self.rescued += self.cabin;
            self.cabin = 0;
            self.caption = "Hostages safe at Home Base!";
            self.push_audio(audio, AudioCue::StageClear);
            if self.rescued >= self.target_rescues {
                if self.stage + 1 < MAX_STAGE {
                    self.score += 1_000;
                    self.load_stage(self.stage + 1);
                } else {
                    self.victory = true;
                    self.caption = "All rescue sorties cleared! Airlift victory.";
                }
                return;
            }
        }
        let mut hi = 0;
        while hi < self.hostages.len() {
            let h = &mut self.hostages[hi];
            if h.freed && (h.x - self.x).abs() < 11.0 {
                h.x += (self.x - h.x).signum() * 3.0 * dt;
            }
            if h.freed && landed && self.cabin < MAX_CABIN && (h.x - self.x).abs() < 2.1 {
                self.hostages.swap_remove(hi);
                self.cabin += 1;
                self.score += 50;
                self.push_audio(audio, AudioCue::GemMatch);
                continue;
            }
            hi += 1;
        }
        let flare = self.mut_t > 0.0 && self.world.heli_mutator() == HeliMutator::CedarFlare;
        let mut bi = 0;
        while bi < self.bolts.len() {
            self.bolts[bi].x += self.bolts[bi].vx * dt;
            self.bolts[bi].y += self.bolts[bi].vy * dt;
            let b = self.bolts[bi];
            if b.y <= 0.0 || b.y > MAX_Y + 2.0 || b.x < WORLD_MIN_X - 2.0 || b.x > WORLD_MAX_X + 2.0
            {
                self.bolts.swap_remove(bi);
                continue;
            }
            if b.friendly {
                if let Some(k) = self
                    .bunkers
                    .iter()
                    .position(|k| (k.x - b.x).abs() < 1.3 && b.y < 1.8)
                {
                    self.bolts.swap_remove(bi);
                    self.crack_bunker(k, audio);
                    continue;
                }
                if let Some(t) = self
                    .tanks
                    .iter()
                    .position(|t| (t.x - b.x).abs() < 1.1 && b.y < 1.2)
                {
                    self.bolts.swap_remove(bi);
                    self.tanks.swap_remove(t);
                    self.score += 200;
                    self.push_audio(audio, AudioCue::GemMatch);
                    continue;
                }
                if let Some(d) = self
                    .drones
                    .iter()
                    .position(|d| (d.x - b.x).abs() < 1.1 && (d.y - b.y).abs() < 0.9)
                {
                    self.bolts.swap_remove(bi);
                    self.drones.swap_remove(d);
                    self.score += 250;
                    self.push_audio(audio, AudioCue::GemMatch);
                    continue;
                }
            } else if !flare && (b.x - self.x).abs() < 1.1 && (b.y - self.y).abs() < 0.7 {
                self.lose_life("Hit by AA shell! Relaunching at Home Base.", audio);
                return;
            }
            bi += 1;
        }
        for t in &mut self.tanks {
            if !flare {
                t.x += t.vx * dt;
                if t.x < -8.0 || t.x > WORLD_MAX_X - 1.0 {
                    t.vx = -t.vx;
                }
                t.cd -= dt;
                if t.cd <= 0.0 && (t.x - self.x).abs() < 20.0 && self.bolts.len() < 24 {
                    t.cd = 2.6;
                    let dx = (self.x - t.x).clamp(-10.0, 10.0);
                    self.bolts.push(Bolt {
                        x: t.x,
                        y: 0.9,
                        vx: dx * 0.9,
                        vy: 5.5,
                        friendly: false,
                    });
                }
            }
        }
        for d in &mut self.drones {
            d.x += d.vx * dt;
            if d.x < -10.0 || d.x > WORLD_MAX_X - 1.0 {
                d.vx = -d.vx;
            }
            if (d.x - self.x).abs() < 1.1 && (d.y - self.y).abs() < 0.8 && self.mut_t <= 0.0 {
                self.lose_life("Collided with interceptor! Relaunching.", audio);
                return;
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let o = self.world.optics(self.cvd_safe);
        let cam_x = self.x.clamp(-10.0, 44.0);
        frame.clear();
        frame.setup_top(
            self.time_s,
            1.0,
            [cam_x, 6.2, 22.0],
            [cam_x, 3.2, 0.0],
            0.56,
        );
        frame.set_env(
            [0.012, 0.018, 0.042],
            0.010,
            [0.92, 0.96, 1.0],
            o.primary,
            0.14,
        );
        frame.mat_trs(
            MeshId::Slab,
            [18.0, -0.35, 0.0],
            [78.0, 0.5, 4.4],
            [0.06, 0.08, 0.14],
            0.0,
            MAT_LACQUER,
        );
        frame.mat_trs(
            MeshId::Slab,
            [-16.0, 0.02, 0.0],
            [5.8, 0.16, 3.0],
            o.primary,
            0.9,
            MAT_ENERGY,
        );
        for b in &self.bunkers {
            frame.mat_trs(
                MeshId::BevelCube,
                [b.x, 0.75, 0.0],
                [2.2, 1.5, 1.8],
                if b.hp > 1 { o.secondary } else { o.hazard },
                0.5,
                MAT_CHROME,
            );
        }
        for h in &self.hostages {
            frame.mat_trs(
                MeshId::Orb,
                [h.x, 0.55, 0.0],
                [0.32, 0.65, 0.32],
                o.iso,
                1.2,
                MAT_ENERGY,
            );
        }
        for t in &self.tanks {
            frame.mat_trs(
                MeshId::DriftCar,
                [t.x, t.y, 0.0],
                [1.4, 0.55, 0.9],
                o.hazard,
                0.7,
                MAT_CHROME,
            );
        }
        for d in &self.drones {
            frame.mat_trs(
                MeshId::Starfighter,
                [d.x, d.y, 0.0],
                [1.2, 0.45, 0.8],
                o.secondary,
                1.0,
                MAT_ENERGY,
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
        let body_rgb = if self.mut_t > 0.0 { o.iso } else { o.primary };
        frame.mat_trs(
            MeshId::DriftCar,
            [self.x, self.y, 0.0],
            [1.9, 0.72, 1.0],
            body_rgb,
            1.1,
            MAT_CHROME,
        );
        let blade = 0.8 + (self.rotor.sin().abs()) * 2.2;
        frame.mat_trs(
            MeshId::Slab,
            [self.x, self.y + 0.55, 0.0],
            [blade, 0.08, 0.25],
            o.iso,
            1.4,
            MAT_ENERGY,
        );
        frame.emit_rings(&self.rings, 0.26, 0.26, 1.4);
        frame.emit_streaks(&self.sparks, 0.08, 0.36, 1.3);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [self.game_over, self.victory, self.mutator_active(), false];
        let ex = format!(
            "Sector {}/{MAX_STAGE} | Cabin {}/{MAX_CABIN} | Saved {}/{} | Lives {}",
            self.stage + 1,
            self.cabin,
            self.rescued,
            self.target_rescues,
            self.lives
        );
        HudSnapshot::make(
            self.world.heli_title(),
            self.utc_day,
            i64::from(self.score),
            ("Saved", i64::from(self.rescued)),
            ("Cabin", i64::from(self.cabin)),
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
