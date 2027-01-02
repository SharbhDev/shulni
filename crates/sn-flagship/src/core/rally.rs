//! Pure-Rust 3D Neon Rally Maze-Chase Arcade (`gid = 47`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, RallyMutator, WorldPack};

const MAX_STAGE: u8 = 3;
const HALF_W: f32 = 9.0;
const HALF_H: f32 = 6.5;
const SMOKE_COST: u32 = 8;
const MUT_CD: f32 = 8.5;
const MAX_SPARKS: usize = 64;
const MAX_RINGS: usize = 12;

const BLOCKS: &[(f32, f32, f32, f32)] = &[
    (-4.8, -2.8, 2.2, 1.3),
    (4.8, -2.8, 2.2, 1.3),
    (-4.8, 2.8, 2.2, 1.3),
    (4.8, 2.8, 2.2, 1.3),
    (0.0, 0.0, 2.4, 1.2),
];

#[derive(Debug, Clone, Copy)]
struct Flag {
    x: f32,
    z: f32,
    special: bool,
    taken: bool,
}

#[derive(Debug, Clone, Copy)]
struct Smoke {
    x: f32,
    z: f32,
    ttl: f32,
}

#[derive(Debug, Clone, Copy)]
struct Chaser {
    x: f32,
    z: f32,
    stun_t: f32,
}

/// Deterministic 3D maze-chase flag-rally arcade (`Rally-X` homage).
pub struct RallyGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    cvd_safe: bool,
    reduced_motion: bool,
    stage: u8,
    score: u32,
    lives: i32,
    px: f32,
    pz: f32,
    vx: f32,
    vz: f32,
    fuel: f32,
    special_mul: bool,
    smoke_cd: f32,
    stuns: u32,
    time_s: f32,
    mut_cd: f32,
    mut_t: f32,
    prev_actions: u32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    flags: Vec<Flag>,
    smokes: Vec<Smoke>,
    chasers: Vec<Chaser>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> RallyGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0x4A11_0047;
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
            pz: 4.9,
            vx: 1.0,
            vz: 0.0,
            fuel: 100.0,
            special_mul: false,
            smoke_cd: 0.0,
            stuns: 0,
            time_s: 0.0,
            mut_cd: 0.0,
            mut_t: 0.0,
            prev_actions: 0,
            game_over: false,
            victory: false,
            caption: world.rally_caption_start(),
            flags: Vec::new(),
            smokes: Vec::new(),
            chasers: Vec::new(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        g.load_stage(g.stage);
        g
    }

    pub fn flag_count(&self) -> usize {
        self.flags.len()
    }

    pub fn collected_count(&self) -> usize {
        self.flags.iter().filter(|f| f.taken).count()
    }

    pub fn fuel_level(&self) -> u32 {
        self.fuel.clamp(0.0, 100.0) as u32
    }

    pub fn smoke_count(&self) -> usize {
        self.smokes.len()
    }

    pub fn chaser_count(&self) -> usize {
        self.chasers.len()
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
        self.pz = 4.9;
        self.vx = 1.0;
        self.vz = 0.0;
        self.fuel = 100.0;
        self.special_mul = false;
        self.smoke_cd = 0.0;
        self.mut_t = 0.0;
        self.flags.clear();
        self.smokes.clear();
        self.chasers.clear();
        self.sparks.clear();
        self.rings.clear();

        let spots: &[(f32, f32)] = &[
            (-7.6, -5.0),
            (0.0, -5.2),
            (7.6, -5.0),
            (-7.8, 0.0),
            (7.8, 0.0),
            (-7.6, 5.0),
            (7.6, 5.0),
            (-2.4, -2.8),
            (2.4, 2.8),
            (0.0, -2.6),
        ];
        let total = (8 + usize::from(self.stage)).min(spots.len());
        for (i, &(x, z)) in spots.iter().take(total).enumerate() {
            self.flags.push(Flag {
                x,
                z,
                special: i == 0,
                taken: false,
            });
        }
        let n_chasers = 2 + usize::from(self.stage);
        for i in 0..n_chasers {
            let x = if i.is_multiple_of(2) { -6.8 } else { 6.8 };
            let z = if i < 2 { -5.2 } else { 5.2 };
            self.chasers.push(Chaser { x, z, stun_t: 0.0 });
        }
        self.caption = self.world.rally_caption_start();
    }

    fn hits_block(x: f32, z: f32, pad: f32) -> bool {
        BLOCKS.iter().any(|&(bx, bz, bw, bd)| {
            (x - bx).abs() < bw * 0.5 + pad && (z - bz).abs() < bd * 0.5 + pad
        })
    }

    fn deploy_smoke(&mut self, audio: &mut Vec<u8>) {
        if self.fuel < SMOKE_COST as f32 || self.smokes.len() >= 12 {
            self.push_audio(audio, AudioCue::GemReject);
            return;
        }
        self.fuel = (self.fuel - SMOKE_COST as f32).max(0.0);
        self.smoke_cd = 0.25;
        let sx = (self.px - self.vx * 1.15).clamp(-HALF_W + 0.8, HALF_W - 0.8);
        let sz = (self.pz - self.vz * 1.15).clamp(-HALF_H + 0.8, HALF_H - 0.8);
        self.smokes.push(Smoke {
            x: sx,
            z: sz,
            ttl: 3.4,
        });
        let o = self.world.optics(self.cvd_safe);
        push_ring(
            &mut self.rings,
            [sx, 0.45, sz],
            o.iso,
            MAX_RINGS,
            self.reduced_motion,
        );
        self.push_audio(audio, AudioCue::GemSwap);
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 || self.game_over || self.victory {
            return;
        }
        self.mut_cd = MUT_CD;
        self.mut_t = 4.0;
        let o = self.world.optics(self.cvd_safe);
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [self.px, 0.6, self.pz],
            o.secondary,
            12,
        );
        push_ring(
            &mut self.rings,
            [self.px, 0.5, self.pz],
            o.primary,
            MAX_RINGS,
            self.reduced_motion,
        );
        match self.world.rally_mutator() {
            RallyMutator::CedarSmoke => {
                for c in &mut self.chasers {
                    c.stun_t = 3.2;
                }
                self.smokes.push(Smoke {
                    x: self.px,
                    z: self.pz,
                    ttl: 4.0,
                });
                self.score += 120;
                self.caption = "Cedar Smoke active: chasers spun out and fuel burn paused.";
            }
            RallyMutator::SlagTurbo => {
                self.fuel = (self.fuel + 25.0).min(100.0);
                for c in &mut self.chasers {
                    let dx = c.x - self.px;
                    let dz = c.z - self.pz;
                    c.x = (c.x + dx.signum() * 2.0).clamp(-HALF_W + 0.8, HALF_W - 0.8);
                    c.z = (c.z + dz.signum() * 1.4).clamp(-HALF_H + 0.8, HALF_H - 0.8);
                }
                self.score += 130;
                self.caption = "Slag Turbo active: +25 fuel and superheated speed boost.";
            }
            RallyMutator::PrismRadar => {
                self.score += 110;
                self.caption = "Prism Radar active: wide flag magnet and slowed pursuit.";
            }
        }
        self.push_audio(audio, AudioCue::SpecialBlast);
    }

    fn lose_life(&mut self, msg: &'static str, audio: &mut Vec<u8>) {
        self.lives -= 1;
        self.push_audio(audio, AudioCue::Crash);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Out of cars! Press R to restart the rally circuit.";
        } else {
            self.px = 0.0;
            self.pz = 4.9;
            self.fuel = 100.0;
            self.smokes.clear();
            for c in &mut self.chasers {
                c.stun_t = 1.5;
            }
            self.caption = msg;
        }
    }
}

impl<W: WorldPack> FlagshipGame for RallyGame<W> {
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
            self.stuns = 0;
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
        self.smoke_cd = (self.smoke_cd - dt).max(0.0);

        let mut mx = 0.0f32;
        let mut mz = 0.0f32;
        if (actions & IN_LEFT) != 0 {
            mx -= 1.0;
        }
        if (actions & IN_RIGHT) != 0 {
            mx += 1.0;
        }
        if (actions & IN_JUMP) != 0 {
            mz -= 1.0;
        }
        if (actions & IN_ROLL) != 0 {
            mz += 1.0;
        }
        let mag = (mx * mx + mz * mz).sqrt();
        if mag > 0.0 {
            self.vx = mx / mag;
            self.vz = mz / mag;
        }

        if (fresh & IN_SWAP) != 0 && self.smoke_cd <= 0.0 {
            self.deploy_smoke(audio);
        }
        if (fresh & IN_BOARD) != 0 && self.mut_cd <= 0.0 {
            self.trigger_mutator(audio);
        }

        let turbo = self.mut_t > 0.0 && self.world.rally_mutator() == RallyMutator::SlagTurbo;
        let speed = if turbo { 8.4 } else { 5.8 };
        let nx = (self.px + self.vx * speed * dt).clamp(-HALF_W + 0.65, HALF_W - 0.65);
        let nz = (self.pz + self.vz * speed * dt).clamp(-HALF_H + 0.65, HALF_H - 0.65);
        if !Self::hits_block(nx, self.pz, 0.52) {
            self.px = nx;
        }
        if !Self::hits_block(self.px, nz, 0.52) {
            self.pz = nz;
        }

        let cedar_pause =
            self.mut_t > 0.0 && self.world.rally_mutator() == RallyMutator::CedarSmoke;
        if !cedar_pause {
            self.fuel = (self.fuel - dt * 2.2).max(0.0);
        }

        let radar = self.mut_t > 0.0 && self.world.rally_mutator() == RallyMutator::PrismRadar;
        let grab_r = if radar { 2.4 } else { 1.15 };
        let mut picked_flag = false;
        for f in &mut self.flags {
            if !f.taken && (f.x - self.px).hypot(f.z - self.pz) <= grab_r {
                f.taken = true;
                if f.special {
                    self.special_mul = true;
                }
                let pts = if self.special_mul { 200 } else { 100 };
                self.score += pts;
                self.fuel = (self.fuel + 10.0).min(100.0);
                picked_flag = true;
            }
        }
        if picked_flag {
            self.push_audio(audio, AudioCue::Pickup);
        }

        let mut s_idx = 0;
        while s_idx < self.smokes.len() {
            self.smokes[s_idx].ttl -= dt;
            if self.smokes[s_idx].ttl <= 0.0 {
                self.smokes.swap_remove(s_idx);
                continue;
            }
            s_idx += 1;
        }

        let c_spd = (2.6 + f32::from(self.stage) * 0.45) * if radar { 0.5 } else { 1.0 };
        let mut crashed = false;
        let mut stunned_any = false;
        for c in &mut self.chasers {
            if c.stun_t > 0.0 {
                c.stun_t = (c.stun_t - dt).max(0.0);
                continue;
            }
            let in_smoke = self
                .smokes
                .iter()
                .any(|s| (c.x - s.x).hypot(c.z - s.z) < 1.35);
            if in_smoke {
                c.stun_t = 2.5;
                self.stuns += 1;
                self.score += 200;
                stunned_any = true;
                continue;
            }
            let dx = self.px - c.x;
            let dz = self.pz - c.z;
            let dist = dx.hypot(dz).max(0.001);
            let cx = (c.x + (dx / dist) * c_spd * dt).clamp(-HALF_W + 0.65, HALF_W - 0.65);
            let cz = (c.z + (dz / dist) * c_spd * dt).clamp(-HALF_H + 0.65, HALF_H - 0.65);
            if !Self::hits_block(cx, c.z, 0.5) {
                c.x = cx;
            }
            if !Self::hits_block(c.x, cz, 0.5) {
                c.z = cz;
            }
            if !cedar_pause && (c.x - self.px).hypot(c.z - self.pz) < 0.85 {
                crashed = true;
            }
        }
        if stunned_any {
            self.push_audio(audio, AudioCue::GemMatch);
        }

        if self.fuel <= 0.0 {
            self.lose_life("Out of fuel! Circuit reset.", audio);
            return;
        }
        if crashed {
            self.lose_life("Intercepted by chaser car! Resetting position.", audio);
            return;
        }
        if self.collected_count() == self.flags.len() {
            self.score += 400 + self.fuel_level() * 10 + self.stuns * 50;
            self.push_audio(audio, AudioCue::StageClear);
            if self.stage + 1 < MAX_STAGE {
                self.load_stage(self.stage + 1);
                self.caption = "Circuit cleared! Advancing to next rally stage.";
            } else {
                self.victory = true;
                self.caption = "All 3 rally circuits cleared! Champion driver victory.";
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let o = self.world.optics(self.cvd_safe);
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [0.0, 18.0, 12.8], [0.0, 0.0, 0.0], 0.56);
        frame.set_env(
            [0.012, 0.018, 0.036],
            0.01,
            [0.86, 0.94, 1.0],
            o.primary,
            0.14,
        );
        frame.mat_trs(
            MeshId::Slab,
            [0.0, -0.35, 0.0],
            [HALF_W * 2.0 + 0.8, 0.35, HALF_H * 2.0 + 0.8],
            [0.06, 0.09, 0.16],
            0.18,
            MAT_LACQUER,
        );
        for &(bx, bz, bw, bd) in BLOCKS {
            frame.mat_trs(
                MeshId::Slab,
                [bx, 0.45, bz],
                [bw, 0.9, bd],
                o.secondary,
                0.7,
                MAT_CHROME,
            );
        }
        for f in &self.flags {
            if f.taken {
                continue;
            }
            let col = if f.special { [0.98, 0.82, 0.24] } else { o.iso };
            frame.mat_trs(
                MeshId::Orb,
                [f.x, 0.65, f.z],
                [0.45, 0.85, 0.45],
                col,
                1.35,
                MAT_ENERGY,
            );
        }
        for s in &self.smokes {
            frame.mat_trs(
                MeshId::Orb,
                [s.x, 0.55, s.z],
                [1.1, 0.75, 1.1],
                [0.78, 0.86, 0.95],
                1.1,
                MAT_ENERGY,
            );
        }
        for c in &self.chasers {
            frame.mat_trs(
                MeshId::Starfighter,
                [c.x, 0.5, c.z],
                [0.85, 0.6, 0.85],
                if c.stun_t > 0.0 { o.iso } else { o.hazard },
                1.2,
                MAT_ENERGY,
            );
        }
        frame.mat_trs(
            MeshId::Starfighter,
            [self.px, 0.52, self.pz],
            [0.92, 0.62, 0.92],
            if self.mut_t > 0.0 { o.iso } else { o.primary },
            1.25,
            MAT_CHROME,
        );
        frame.emit_rings(&self.rings, 0.24, 0.24, 1.4);
        frame.emit_streaks(&self.sparks, 0.08, 0.34, 1.3);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [self.game_over, self.victory, self.mutator_active(), false];
        let got = self.collected_count() as i64;
        let fuel = i64::from(self.fuel_level());
        let ex = format!(
            "Stage {}/{MAX_STAGE} | Flags {got}/{} | Fuel {fuel}% | Lives {}",
            self.stage + 1,
            self.flags.len(),
            self.lives
        );
        HudSnapshot::make(
            self.world.rally_title(),
            self.utc_day,
            i64::from(self.score),
            ("Flags", got),
            ("Fuel", fuel),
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
