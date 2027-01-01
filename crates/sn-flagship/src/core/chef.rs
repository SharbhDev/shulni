//! Pure-Rust 3D Neon Chef Slab-Cascade Platformer (`gid = 45`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{ChefMutator, FlagshipGame, WorldPack};

const MAX_STAGE: u8 = 3;
const FLOORS: usize = 4;
const COLS: usize = 3;
const COL_X: [f32; COLS] = [-5.6, 0.0, 5.6];
const LADDER_X: [f32; 4] = [-8.4, -2.8, 2.8, 8.4];
const FLOOR_Y: [f32; FLOORS] = [0.6, 2.8, 5.0, 7.2];
const MUT_CD: f32 = 8.5;
const MAX_SPARKS: usize = 64;
const MAX_RINGS: usize = 12;

#[derive(Debug, Clone, Copy)]
struct Slab {
    col: usize,
    floor: u8, // 0 = bottom tray, 1..=4 = elevated layers (seated when target_floor == 0 and landed)
    layer: u8, // 0..=3 within burger column
    segs: [bool; 3],
    seated: bool,
    y: f32,
    vy: f32,
}

#[derive(Debug, Clone, Copy)]
struct Drone {
    x: f32,
    floor: usize,
    stun_t: f32,
}

/// Deterministic 3D multi-floor girder kitchen slab-cascade platformer (`BurgerTime` homage).
pub struct ChefGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    cvd_safe: bool,
    reduced_motion: bool,
    stage: u8,
    score: u32,
    lives: i32,
    px: f32,
    p_floor: usize,
    pepper: u32,
    pepper_t: f32,
    time_s: f32,
    mut_cd: f32,
    mut_t: f32,
    prev_actions: u32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    slabs: Vec<Slab>,
    drones: Vec<Drone>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> ChefGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0xC4EF_0045;
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(seed.max(1)),
            cvd_safe: (opt_flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (opt_flags & OPT_REDUCED_MOTION) != 0,
            stage: stage.min(MAX_STAGE - 1),
            score: 0,
            lives: 3,
            px: 0.0,
            p_floor: 1,
            pepper: 4,
            pepper_t: 0.0,
            time_s: 0.0,
            mut_cd: 0.0,
            mut_t: 0.0,
            prev_actions: 0,
            game_over: false,
            victory: false,
            caption: world.chef_caption_start(),
            slabs: Vec::new(),
            drones: Vec::new(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        g.load_stage(g.stage);
        g
    }

    pub fn slab_count(&self) -> usize {
        self.slabs.len()
    }

    pub fn seated_count(&self) -> usize {
        self.slabs.iter().filter(|s| s.seated).count()
    }

    pub fn pepper_charges(&self) -> u32 {
        self.pepper
    }

    pub fn drone_count(&self) -> usize {
        self.drones.len()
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
        self.px = 0.0;
        self.p_floor = 0;
        self.pepper = 4;
        self.pepper_t = 0.0;
        self.mut_t = 0.0;
        self.slabs.clear();
        self.drones.clear();
        self.sparks.clear();
        self.rings.clear();
        for col in 0..COLS {
            for layer in 0..4u8 {
                let floor = layer;
                let y = FLOOR_Y[usize::from(floor)] + 0.35;
                self.slabs.push(Slab {
                    col,
                    floor,
                    layer,
                    segs: [false; 3],
                    seated: false,
                    y,
                    vy: 0.0,
                });
            }
        }
        let n_drones = 2 + usize::from(self.stage);
        for i in 0..n_drones {
            self.drones.push(Drone {
                x: if i.is_multiple_of(2) { -8.0 } else { 8.0 },
                floor: (i + 1) % FLOORS,
                stun_t: 0.0,
            });
        }
        self.caption = self.world.chef_caption_start();
    }

    fn drop_slab_at(&mut self, idx: usize, audio: &mut Vec<u8>) {
        let col = self.slabs[idx].col;
        let from_floor = self.slabs[idx].floor;
        self.slabs[idx].segs = [false; 3];
        if from_floor == 0 {
            self.slabs[idx].seated = true;
            self.slabs[idx].y = FLOOR_Y[0] - 0.9 + f32::from(self.slabs[idx].layer) * 0.28;
            self.slabs[idx].vy = 0.0;
            self.score += 120;
            self.push_audio(audio, AudioCue::Pickup);
            return;
        }
        let next_floor = from_floor - 1;
        self.slabs[idx].floor = next_floor;
        self.slabs[idx].vy = -9.0;
        self.score += 100;
        let mut crushed = 0u32;
        for d in &mut self.drones {
            if (d.x - COL_X[col]).abs() < 2.2
                && d.floor <= usize::from(from_floor)
                && d.floor >= usize::from(next_floor)
            {
                d.stun_t = 3.0;
                d.floor = (d.floor + 2) % FLOORS;
                crushed += 1;
            }
        }
        if crushed > 0 {
            self.score += crushed * 250;
            self.push_audio(audio, AudioCue::Cascade);
        } else {
            self.push_audio(audio, AudioCue::GemMatch);
        }
        let below = self
            .slabs
            .iter()
            .position(|s| !s.seated && s.col == col && s.floor == next_floor && s.vy == 0.0);
        if let Some(b_idx) = below
            && b_idx != idx
        {
            self.drop_slab_at(b_idx, audio);
        }
    }

    fn spray_pepper(&mut self, reach: f32, stun_secs: f32, audio: &mut Vec<u8>) {
        if self.pepper == 0 {
            self.push_audio(audio, AudioCue::GemReject);
            return;
        }
        self.pepper -= 1;
        self.pepper_t = 0.45;
        let o = self.world.optics(self.cvd_safe);
        push_ring(
            &mut self.rings,
            [self.px, FLOOR_Y[self.p_floor] + 0.8, 0.0],
            o.iso,
            MAX_RINGS,
            self.reduced_motion,
        );
        for d in &mut self.drones {
            if d.floor == self.p_floor && (d.x - self.px).abs() <= reach {
                d.stun_t = stun_secs;
                self.score += 75;
            }
        }
        self.push_audio(audio, AudioCue::GemSwap);
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 || self.game_over || self.victory {
            return;
        }
        self.mut_cd = MUT_CD;
        self.mut_t = 4.0;
        let o = self.world.optics(self.cvd_safe);
        push_ring(
            &mut self.rings,
            [self.px, FLOOR_Y[self.p_floor] + 0.8, 0.0],
            o.primary,
            MAX_RINGS,
            self.reduced_motion,
        );
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [self.px, FLOOR_Y[self.p_floor] + 0.8, 0.0],
            o.secondary,
            10,
        );
        match self.world.chef_mutator() {
            ChefMutator::CedarPepper => {
                for d in &mut self.drones {
                    d.stun_t = 3.5;
                }
                if let Some(idx) = self.slabs.iter().position(|s| {
                    !s.seated
                        && usize::from(s.floor) == self.p_floor
                        && (COL_X[s.col] - self.px).abs() < 3.0
                }) {
                    self.drop_slab_at(idx, audio);
                }
                self.score += 120;
                self.caption = "Cedar Pepper active: drones stunned and near slab dropped.";
            }
            ChefMutator::SlagDrop => {
                if let Some(idx) = self
                    .slabs
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| !s.seated)
                    .max_by_key(|(_, s)| s.floor)
                    .map(|(i, _)| i)
                {
                    self.drop_slab_at(idx, audio);
                }
                self.score += 140;
                self.caption = "Slag Drop active: highest layer triggered thermal cascade.";
            }
            ChefMutator::PrismSpice => {
                self.pepper += 1;
                for d in &mut self.drones {
                    d.stun_t = 3.0;
                }
                self.score += 110;
                self.caption = "Prism Spice active: +1 pepper charge and refractive stun.";
            }
        }
        self.push_audio(audio, AudioCue::SpecialBlast);
    }

    fn lose_life(&mut self, audio: &mut Vec<u8>) {
        self.lives -= 1;
        self.push_audio(audio, AudioCue::Crash);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Out of lives! Press R to reopen the kitchen.";
        } else {
            self.px = 0.0;
            self.p_floor = 0;
            for d in &mut self.drones {
                d.stun_t = 1.5;
            }
            self.caption = "Caught by kitchen drone! Brief invulnerability active.";
        }
    }
}

impl<W: WorldPack> FlagshipGame for ChefGame<W> {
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
        self.pepper_t = (self.pepper_t - dt).max(0.0);

        let dx = if (actions & IN_LEFT) != 0 {
            -1.0
        } else if (actions & IN_RIGHT) != 0 {
            1.0
        } else {
            0.0
        };
        self.px = (self.px + dx * 6.8 * dt).clamp(-9.0, 9.0);

        let near_ladder = LADDER_X.iter().any(|&lx| (self.px - lx).abs() < 1.15);
        if near_ladder {
            if (fresh & IN_JUMP) != 0 && self.p_floor + 1 < FLOORS {
                self.p_floor += 1;
                self.push_audio(audio, AudioCue::Jump);
            } else if (fresh & IN_ROLL) != 0 && self.p_floor > 0 {
                self.p_floor -= 1;
                self.push_audio(audio, AudioCue::Step);
            }
        }
        if (fresh & IN_SWAP) != 0 {
            let reach = if self.mut_t > 0.0 { 5.2 } else { 3.4 };
            self.spray_pepper(reach, 2.5, audio);
        }
        if (fresh & IN_BOARD) != 0 && self.mut_cd <= 0.0 {
            self.trigger_mutator(audio);
        }

        let mut to_drop = Vec::new();
        for (i, s) in self.slabs.iter_mut().enumerate() {
            if s.seated {
                continue;
            }
            if s.vy < 0.0 {
                let target_y = FLOOR_Y[usize::from(s.floor)] + 0.35;
                s.y = (s.y + s.vy * dt).max(target_y);
                if (s.y - target_y).abs() < 0.01 {
                    s.vy = 0.0;
                }
                continue;
            }
            if usize::from(s.floor) == self.p_floor {
                let rel = self.px - COL_X[s.col];
                if rel.abs() <= 1.8 {
                    let seg = if rel < -0.6 {
                        0
                    } else if rel > 0.6 {
                        2
                    } else {
                        1
                    };
                    if !s.segs[seg] {
                        s.segs[seg] = true;
                        self.score += 15;
                        if s.segs.iter().all(|&b| b) {
                            to_drop.push(i);
                        }
                    }
                }
            }
        }
        for idx in to_drop {
            self.drop_slab_at(idx, audio);
        }

        let d_speed = 2.4 + f32::from(self.stage) * 0.55;
        let mut hit_player = false;
        for d in &mut self.drones {
            if d.stun_t > 0.0 {
                d.stun_t = (d.stun_t - dt).max(0.0);
                continue;
            }
            let dir = (self.px - d.x).signum();
            d.x = (d.x + dir * d_speed * dt).clamp(-9.0, 9.0);
            if d.floor != self.p_floor
                && (d.x - self.px).abs() < 1.2
                && self.rng.next_u64().is_multiple_of(90)
            {
                d.floor = if d.floor < self.p_floor {
                    d.floor + 1
                } else {
                    d.floor - 1
                };
            }
            if self.mut_t <= 0.0 && d.floor == self.p_floor && (d.x - self.px).abs() < 0.85 {
                hit_player = true;
            }
        }
        if hit_player {
            self.lose_life(audio);
        }

        if self.seated_count() == self.slabs.len() {
            self.score += 600 + self.pepper * 100;
            self.push_audio(audio, AudioCue::StageClear);
            if self.stage + 1 < MAX_STAGE {
                self.load_stage(self.stage + 1);
                self.caption = "Kitchen cleared! Advancing to next service rush.";
            } else {
                self.victory = true;
                self.caption = "All 3 burger stacks complete! Master chef victory.";
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let o = self.world.optics(self.cvd_safe);
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [0.0, 6.2, 20.5], [0.0, 3.8, 0.0], 0.56);
        frame.set_env(
            [0.01, 0.016, 0.036],
            0.011,
            [0.85, 0.94, 1.0],
            o.primary,
            0.14,
        );
        // 4 girder floors
        for &fy in &FLOOR_Y {
            frame.mat_trs(
                MeshId::Slab,
                [0.0, fy, 0.0],
                [19.6, 0.28, 2.2],
                [0.08, 0.12, 0.20],
                0.2,
                MAT_LACQUER,
            );
        }
        // Bottom burger trays
        for &cx in &COL_X {
            frame.mat_trs(
                MeshId::Slab,
                [cx, FLOOR_Y[0] - 1.15, 0.0],
                [4.0, 0.22, 2.2],
                o.secondary,
                0.7,
                MAT_CHROME,
            );
        }
        // Vertical ladders
        for &lx in &LADDER_X {
            frame.mat_trs(
                MeshId::Slab,
                [lx, 3.9, -0.45],
                [0.45, 7.0, 0.22],
                o.secondary,
                0.65,
                MAT_ENERGY,
            );
        }
        // Ingredient slabs
        for s in &self.slabs {
            let col = if s.seated {
                o.iso
            } else if s.layer == 0 || s.layer == 3 {
                [0.95, 0.72, 0.28]
            } else if s.layer == 1 {
                [0.85, 0.30, 0.22]
            } else {
                [0.26, 0.88, 0.44]
            };
            frame.mat_trs(
                MeshId::Slab,
                [COL_X[s.col], s.y, 0.15],
                [3.4, 0.32, 1.5],
                col,
                0.8,
                MAT_CHROME,
            );
        }
        // Pepper cloud pulse
        if self.pepper_t > 0.0 {
            frame.mat_trs(
                MeshId::Orb,
                [self.px, FLOOR_Y[self.p_floor] + 0.85, 0.3],
                [1.8, 0.9, 1.0],
                o.iso,
                1.4,
                MAT_ENERGY,
            );
        }
        // Drones & player chef
        for d in &self.drones {
            frame.mat_trs(
                MeshId::Orb,
                [d.x, FLOOR_Y[d.floor] + 0.8, 0.2],
                [0.7, 0.7, 0.7],
                if d.stun_t > 0.0 { o.iso } else { o.hazard },
                1.2,
                MAT_ENERGY,
            );
        }
        frame.mat_trs(
            MeshId::Starfighter,
            [self.px, FLOOR_Y[self.p_floor] + 0.85, 0.3],
            [0.95, 1.0, 0.95],
            if self.mut_t > 0.0 { o.iso } else { o.primary },
            1.15,
            MAT_CHROME,
        );
        frame.emit_rings(&self.rings, 0.26, 0.26, 1.4);
        frame.emit_streaks(&self.sparks, 0.08, 0.34, 1.3);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [self.game_over, self.victory, self.mutator_active(), false];
        let seated = self.seated_count() as i64;
        let pep = i64::from(self.pepper);
        let ex = format!(
            "Service {}/{MAX_STAGE} | Seated {seated}/{} | Pepper {pep} | Lives {}",
            self.stage + 1,
            self.slabs.len(),
            self.lives
        );
        HudSnapshot::make(
            self.world.chef_title(),
            self.utc_day,
            i64::from(self.score),
            ("Seated", seated),
            ("Pepper", pep),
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
