//! Pure-Rust 3D Neon Elevator Action (`gid = 40`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, LiftMutator, WorldPack};

const MAX_STAGE: u8 = 3;
const FLOORS: i32 = 5;
const FLOOR_H: f32 = 2.6;
const SHAFT_X: [f32; 2] = [-4.0, 4.0];
const MIN_X: f32 = -10.0;
const MAX_X: f32 = 10.0;
const ESCAPE_X: f32 = -8.2;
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
struct IntelDoor {
    floor: i32,
    x: f32,
    open: bool,
}

#[derive(Debug, Clone, Copy)]
struct Guard {
    floor: i32,
    x: f32,
    vx: f32,
    cd: f32,
}

/// Deterministic 3D skyscraper spy heist (`Elevator Action` homage).
pub struct LiftGame<W: WorldPack> {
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
    floor: i32,
    facing: f32,
    crouch: bool,
    cars: [f32; 2],
    time_s: f32,
    fire_cd: f32,
    mut_cd: f32,
    mut_t: f32,
    prev_actions: u32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    doors: Vec<IntelDoor>,
    guards: Vec<Guard>,
    bolts: Vec<Bolt>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> LiftGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0x11F7_0040;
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
            y: f32::from((FLOORS - 1) as u8) * FLOOR_H,
            floor: FLOORS - 1,
            facing: 1.0,
            crouch: false,
            cars: [f32::from((FLOORS - 1) as u8) * FLOOR_H, 2.0 * FLOOR_H],
            time_s: 0.0,
            fire_cd: 0.0,
            mut_cd: 0.0,
            mut_t: 0.0,
            prev_actions: 0,
            game_over: false,
            victory: false,
            caption: world.lift_caption_start(),
            doors: Vec::new(),
            guards: Vec::new(),
            bolts: Vec::new(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        g.load_stage(g.stage);
        g
    }

    pub fn intel_remaining(&self) -> usize {
        self.doors.iter().filter(|d| !d.open).count()
    }

    pub fn bolt_count(&self) -> usize {
        self.bolts.len()
    }

    pub fn guard_count(&self) -> usize {
        self.guards.len()
    }

    pub fn floor_index(&self) -> i32 {
        self.floor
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
        self.floor = FLOORS - 1;
        self.x = -4.0;
        self.y = (self.floor as f32) * FLOOR_H;
        self.facing = 1.0;
        self.crouch = false;
        self.cars = [(self.floor as f32) * FLOOR_H, 2.0 * FLOOR_H];
        self.fire_cd = 0.0;
        self.mut_t = 0.0;
        self.doors.clear();
        self.guards.clear();
        self.bolts.clear();
        self.sparks.clear();
        self.rings.clear();
        let slots = [-7.8f32, -1.2, 1.8, 7.6];
        for f in 1..FLOORS {
            let sx = slots[((f as usize) + usize::from(self.stage)) % slots.len()];
            self.doors.push(IntelDoor {
                floor: f,
                x: sx,
                open: false,
            });
            self.guards.push(Guard {
                floor: f,
                x: if sx > 0.0 { -7.0 } else { 7.0 },
                vx: if f % 2 == 0 { 2.6 } else { -2.6 },
                cd: 1.4 + (f as f32) * 0.3,
            });
        }
        self.guards.push(Guard {
            floor: 0,
            x: 6.5,
            vx: -3.0 - f32::from(self.stage) * 0.4,
            cd: 1.6,
        });
        self.caption = self.world.lift_caption_start();
    }

    fn collect_door(&mut self, idx: usize, audio: &mut Vec<u8>) {
        if !self.doors[idx].open {
            self.doors[idx].open = true;
            self.score += 350;
            let px = self.doors[idx].x;
            let py = (self.doors[idx].floor as f32) * FLOOR_H + 0.8;
            let rgb = self.world.optics(self.cvd_safe).iso;
            emit_sparks(
                &mut self.sparks,
                &mut self.rng,
                self.reduced_motion,
                MAX_SPARKS,
                [px, py, 0.0],
                rgb,
                8,
            );
            self.push_audio(audio, AudioCue::GemMatch);
            self.caption = if self.intel_remaining() == 0 {
                "All intel secured! Ride to basement left garage."
            } else {
                "Classified intel acquired!"
            };
        }
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 || self.game_over || self.victory {
            return;
        }
        self.mut_cd = MUT_CD;
        let cur_f = self.floor;
        match self.world.lift_mutator() {
            LiftMutator::CedarBlackout => {
                self.mut_t = 3.5;
                self.score += 150;
                self.bolts.retain(|b| b.friendly);
                self.caption = "Cedar Blackout: enemy fire cleared and guards stunned.";
            }
            LiftMutator::SlagDrop => {
                self.mut_t = 3.0;
                self.score += 180;
                self.guards.retain(|g| g.floor != cur_f);
                self.caption = "Slag Drop: counterweight cleared agents on current floor.";
            }
            LiftMutator::PrismCloak => {
                self.mut_t = 3.0;
                self.score += 200;
                let hx = self.x;
                for i in 0..self.doors.len() {
                    if !self.doors[i].open
                        && self.doors[i].floor == cur_f
                        && (self.doors[i].x - hx).abs() < 6.0
                    {
                        self.collect_door(i, audio);
                    }
                }
                self.caption = "Prism Cloak: stealth active and nearby intel secured.";
            }
        }
        let o = self.world.optics(self.cvd_safe);
        push_ring(
            &mut self.rings,
            [self.x, self.y + 0.7, 0.0],
            o.primary,
            MAX_RINGS,
            self.reduced_motion,
        );
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [self.x, self.y + 0.7, 0.0],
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
            self.caption = "Agent compromised. Press R to restart heist.";
        } else {
            self.x = -4.0;
            self.floor = FLOORS - 1;
            self.y = (self.floor as f32) * FLOOR_H;
            self.bolts.retain(|b| b.friendly);
            self.caption = msg;
        }
    }
}

impl<W: WorldPack> FlagshipGame for LiftGame<W> {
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
        let dir: f32 = if (act & IN_LEFT) != 0 {
            -1.0
        } else if (act & IN_RIGHT) != 0 {
            1.0
        } else {
            0.0
        };
        if dir != 0.0 {
            self.facing = dir;
            self.x = (self.x + dir * 7.2 * dt).clamp(MIN_X, MAX_X);
        }
        let shaft = SHAFT_X.iter().position(|&sx| (self.x - sx).abs() < 1.35);
        let move_up = (act & IN_JUMP) != 0;
        let move_dn = (act & IN_ROLL) != 0;
        self.crouch = move_dn && shaft.is_none();
        if let Some(si) = shaft {
            let max_y = ((FLOORS - 1) as f32) * FLOOR_H;
            if move_up {
                self.y = (self.y + 5.8 * dt).min(max_y);
            } else if move_dn {
                self.y = (self.y - 5.8 * dt).max(0.0);
            } else {
                let snapped = (self.y / FLOOR_H).round().clamp(0.0, (FLOORS - 1) as f32);
                self.y += (snapped * FLOOR_H - self.y) * (dt * 12.0).min(1.0);
            }
            self.cars[si] = self.y;
            self.floor = (self.y / FLOOR_H).round().clamp(0.0, (FLOORS - 1) as f32) as i32;
        } else {
            self.y = (self.floor as f32) * FLOOR_H;
        }
        if (fresh & IN_SWAP) != 0 || ((act & IN_SWAP) != 0 && self.fire_cd <= 0.0) {
            self.fire_cd = 0.2;
            self.bolts.push(Bolt {
                x: self.x + self.facing * 0.7,
                y: self.y + if self.crouch { 0.45 } else { 0.85 },
                vx: self.facing * 18.0,
                friendly: true,
            });
            self.push_audio(audio, AudioCue::Jump);
            for i in 0..self.doors.len() {
                if !self.doors[i].open
                    && self.doors[i].floor == self.floor
                    && (self.doors[i].x - self.x).abs() < 1.6
                {
                    self.collect_door(i, audio);
                }
            }
        }
        for i in 0..self.doors.len() {
            if !self.doors[i].open
                && self.doors[i].floor == self.floor
                && (self.doors[i].x - self.x).abs() < 0.9
            {
                self.collect_door(i, audio);
            }
        }
        if (fresh & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }
        if self.floor == 0 && self.x <= ESCAPE_X && self.intel_remaining() == 0 {
            self.score += 1_000;
            self.push_audio(audio, AudioCue::StageClear);
            if self.stage + 1 < MAX_STAGE {
                self.load_stage(self.stage + 1);
            } else {
                self.victory = true;
                self.caption = "All towers extracted! Spy heist victory.";
            }
            return;
        }
        let stun = self.mut_t > 0.0 && self.world.lift_mutator() == LiftMutator::CedarBlackout;
        let cloak = self.mut_t > 0.0 && self.world.lift_mutator() == LiftMutator::PrismCloak;
        let mut bi = 0;
        while bi < self.bolts.len() {
            self.bolts[bi].x += self.bolts[bi].vx * dt;
            let b = self.bolts[bi];
            if b.x < MIN_X - 1.5 || b.x > MAX_X + 1.5 {
                self.bolts.swap_remove(bi);
                continue;
            }
            if b.friendly {
                if let Some(gi) = self.guards.iter().position(|g| {
                    ((g.floor as f32) * FLOOR_H - b.y).abs() < 1.2 && (g.x - b.x).abs() < 0.9
                }) {
                    self.bolts.swap_remove(bi);
                    self.guards.swap_remove(gi);
                    self.score += 200;
                    self.push_audio(audio, AudioCue::GemMatch);
                    continue;
                }
            } else if !cloak
                && !self.crouch
                && (b.x - self.x).abs() < 0.7
                && (b.y - (self.y + 0.8)).abs() < 0.7
            {
                self.lose_life("Hit by security fire! Respawning at top floor.", audio);
                return;
            }
            bi += 1;
        }
        for g in &mut self.guards {
            if !stun {
                g.x += g.vx * dt;
                if g.x < MIN_X + 0.8 || g.x > MAX_X - 0.8 {
                    g.vx = -g.vx;
                }
                g.cd -= dt;
                if g.floor == self.floor && g.cd <= 0.0 && self.bolts.len() < 20 {
                    g.cd = 2.4;
                    let gv = if self.x >= g.x { 10.5 } else { -10.5 };
                    self.bolts.push(Bolt {
                        x: g.x,
                        y: (g.floor as f32) * FLOOR_H + 0.8,
                        vx: gv,
                        friendly: false,
                    });
                }
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let o = self.world.optics(self.cvd_safe);
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [0.0, 6.2, 23.0], [0.0, 5.2, 0.0], 0.56);
        frame.set_env(
            [0.012, 0.016, 0.036],
            0.008,
            [0.92, 0.96, 1.0],
            o.primary,
            0.14,
        );
        for f in 0..FLOORS {
            let fy = (f as f32) * FLOOR_H;
            frame.mat_trs(
                MeshId::Slab,
                [0.0, fy - 0.12, 0.0],
                [22.0, 0.24, 2.6],
                [0.08, 0.1, 0.18],
                0.0,
                MAT_LACQUER,
            );
        }
        frame.mat_trs(
            MeshId::Slab,
            [ESCAPE_X - 0.6, 0.4, 0.0],
            [2.4, 0.8, 2.0],
            o.primary,
            0.8,
            MAT_ENERGY,
        );
        for (i, &sx) in SHAFT_X.iter().enumerate() {
            frame.mat_trs(
                MeshId::Slab,
                [sx, 5.2, -0.8],
                [1.9, 12.6, 0.2],
                [0.04, 0.06, 0.1],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [sx, self.cars[i] + 0.8, 0.0],
                [1.8, 1.8, 1.5],
                o.secondary,
                0.5,
                MAT_CHROME,
            );
        }
        for d in &self.doors {
            let dy = (d.floor as f32) * FLOOR_H + 0.85;
            let col = if d.open { [0.1, 0.16, 0.2] } else { o.hazard };
            frame.mat_trs(
                MeshId::Slab,
                [d.x, dy, -0.5],
                [1.1, 1.7, 0.3],
                col,
                if d.open { 0.0 } else { 1.1 },
                MAT_ENERGY,
            );
        }
        for g in &self.guards {
            frame.mat_trs(
                MeshId::BevelCube,
                [g.x, (g.floor as f32) * FLOOR_H + 0.75, 0.0],
                [0.65, 1.4, 0.65],
                o.hazard,
                0.6,
                MAT_CHROME,
            );
        }
        for b in &self.bolts {
            frame.mat_trs(
                MeshId::Orb,
                [b.x, b.y, 0.0],
                [0.2, 0.2, 0.2],
                if b.friendly { o.iso } else { o.hazard },
                1.6,
                MAT_ENERGY,
            );
        }
        let ph = if self.crouch { 0.85 } else { 1.45 };
        frame.mat_trs(
            MeshId::BevelCube,
            [self.x, self.y + ph * 0.5, 0.0],
            [0.7, ph, 0.7],
            if self.mut_t > 0.0 { o.iso } else { o.primary },
            1.1,
            MAT_CHROME,
        );
        frame.emit_rings(&self.rings, 0.26, 0.26, 1.4);
        frame.emit_streaks(&self.sparks, 0.08, 0.36, 1.3);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [self.game_over, self.victory, self.mutator_active(), false];
        let ex = format!(
            "Tower {}/{MAX_STAGE} | Floor {}/{FLOORS} | Intel {} | Lives {}",
            self.stage + 1,
            self.floor + 1,
            self.intel_remaining(),
            self.lives
        );
        HudSnapshot::make(
            self.world.lift_title(),
            self.utc_day,
            i64::from(self.score),
            ("Intel", self.intel_remaining() as i64),
            ("Floor", i64::from(self.floor + 1)),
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
