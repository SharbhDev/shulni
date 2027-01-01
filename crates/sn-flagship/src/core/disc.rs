//! Pure-Rust 3D Neon Disc Arena Duel (`gid = 44`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{DiscMutator, FlagshipGame, WorldPack};

const MAX_STAGE: u8 = 3;
const ARENA_HALF_X: f32 = 8.4;
const PLAYER_Z: f32 = 7.6;
const AI_Z: f32 = -8.4;
const MUT_CD: f32 = 8.0;
const MAX_SPARKS: usize = 64;
const MAX_RINGS: usize = 12;

#[derive(Debug, Clone, Copy)]
struct Disc {
    x: f32,
    z: f32,
    vx: f32,
    vz: f32,
    friendly: bool,
    bounces: u8,
    pierce: bool,
}

/// Deterministic 3D dual-court light-disc duel (`Discs of Tron` / `Windjammers` homage).
pub struct DiscGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    cvd_safe: bool,
    reduced_motion: bool,
    stage: u8,
    score: u32,
    lives: i32,
    px: f32,
    ai_x: f32,
    ai_dir: f32,
    player_shields: [bool; 3],
    ai_shields: [bool; 3],
    throw_cd: f32,
    parry_t: f32,
    ai_cd: f32,
    time_s: f32,
    mut_cd: f32,
    mut_t: f32,
    bounces_total: u32,
    parries_total: u32,
    prev_actions: u32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    discs: Vec<Disc>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> DiscGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0xD15C_0044;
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
            ai_x: 0.0,
            ai_dir: 1.0,
            player_shields: [true; 3],
            ai_shields: [true; 3],
            throw_cd: 0.0,
            parry_t: 0.0,
            ai_cd: 1.2,
            time_s: 0.0,
            mut_cd: 0.0,
            mut_t: 0.0,
            bounces_total: 0,
            parries_total: 0,
            prev_actions: 0,
            game_over: false,
            victory: false,
            caption: world.disc_caption_start(),
            discs: Vec::new(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        g.load_stage(g.stage);
        g
    }

    pub fn disc_count(&self) -> usize {
        self.discs.len()
    }

    pub fn ai_shields_left(&self) -> usize {
        self.ai_shields.iter().filter(|&&s| s).count()
    }

    pub fn player_shields_left(&self) -> usize {
        self.player_shields.iter().filter(|&&s| s).count()
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0
    }

    pub fn bank_bounces(&self) -> u32 {
        self.bounces_total
    }

    fn push_audio(&self, audio: &mut Vec<u8>, cue: AudioCue) {
        if audio.len() < 32 {
            audio.push(cue as u8);
        }
    }

    fn load_stage(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        self.px = 0.0;
        self.ai_x = 0.0;
        self.ai_dir = 1.0;
        self.player_shields = [true; 3];
        self.ai_shields = [true; 3];
        self.throw_cd = 0.0;
        self.parry_t = 0.0;
        self.ai_cd = (1.3 - f32::from(self.stage) * 0.2).max(0.7);
        self.mut_t = 0.0;
        self.discs.clear();
        self.sparks.clear();
        self.rings.clear();
        self.caption = self.world.disc_caption_start();
    }

    fn shield_slot(x: f32) -> usize {
        if x < -2.6 {
            0
        } else if x > 2.6 {
            2
        } else {
            1
        }
    }

    fn throw_disc(&mut self, vx_bias: f32, pierce: bool, extra_bounces: u8) {
        self.discs.push(Disc {
            x: self.px,
            z: PLAYER_Z - 1.0,
            vx: vx_bias,
            vz: -18.5 - f32::from(self.stage) * 1.5,
            friendly: true,
            bounces: 3 + extra_bounces,
            pierce,
        });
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
            [self.px, 0.9, PLAYER_Z],
            o.primary,
            MAX_RINGS,
            self.reduced_motion,
        );
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [self.px, 0.9, PLAYER_Z],
            o.secondary,
            10,
        );
        match self.world.disc_mutator() {
            DiscMutator::CedarRicochet => {
                self.parry_t = 4.0;
                self.throw_disc(6.5, false, 2);
                self.score += 120;
                self.caption = "Cedar Ricochet active: +2 wall bounces and wide parry window.";
            }
            DiscMutator::SlagSplit => {
                self.throw_disc(-5.5, true, 1);
                self.throw_disc(5.5, true, 1);
                self.score += 140;
                self.caption = "Slag Split active: twin piercing counter discs launched.";
            }
            DiscMutator::PrismDeflect => {
                self.parry_t = 4.0;
                for d in &mut self.discs {
                    if !d.friendly {
                        d.friendly = true;
                        d.vz = d.vz.abs() * -1.4;
                        d.vx = -d.vx * 1.4;
                        d.pierce = true;
                        self.parries_total += 1;
                        self.score += 100;
                    }
                }
                self.caption = "Prism Deflect active: full-court refractive barrier engaged.";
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
            [self.px, 0.9, PLAYER_Z],
            o.hazard,
            12,
        );
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Champion swept the deck. Press R to restart duel.";
        } else {
            self.discs.retain(|d| d.friendly);
            self.player_shields = [true; 3];
            self.caption = msg;
        }
    }

    fn advance_stage(&mut self, audio: &mut Vec<u8>) {
        self.score += 650 + (self.player_shields_left() as u32) * 150;
        self.push_audio(audio, AudioCue::StageClear);
        if self.stage + 1 < MAX_STAGE {
            self.load_stage(self.stage + 1);
            self.caption = "Champion defeated! Advancing to next arena tier.";
        } else {
            self.victory = true;
            self.caption = "Arena Champion defeated! Disc duel victory.";
        }
    }
}

impl<W: WorldPack> FlagshipGame for DiscGame<W> {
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
            self.bounces_total = 0;
            self.parries_total = 0;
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
        self.throw_cd = (self.throw_cd - dt).max(0.0);
        self.parry_t = (self.parry_t - dt).max(0.0);

        let dx = if (actions & IN_LEFT) != 0 {
            -1.0
        } else if (actions & IN_RIGHT) != 0 {
            1.0
        } else {
            0.0
        };
        self.px = (self.px + dx * 10.5 * dt).clamp(-ARENA_HALF_X + 1.0, ARENA_HALF_X - 1.0);

        if (fresh & (IN_JUMP | IN_SWAP)) != 0 && self.throw_cd <= 0.0 {
            self.throw_cd = 0.28;
            let spin = dx * 8.0 + ((self.rng.next_u64() % 5) as f32 - 2.0) * 0.8;
            let extra = u8::from(
                self.mut_t > 0.0 && self.world.disc_mutator() == DiscMutator::CedarRicochet,
            ) * 2;
            let pierce = self.mut_t > 0.0 && self.world.disc_mutator() == DiscMutator::SlagSplit;
            self.throw_disc(spin, pierce, extra);
            self.push_audio(audio, AudioCue::GemSwap);
        }
        if (fresh & IN_ROLL) != 0 {
            self.parry_t = 0.42;
            self.push_audio(audio, AudioCue::Roll);
        }
        if (fresh & IN_BOARD) != 0 && self.mut_cd <= 0.0 {
            self.trigger_mutator(audio);
        }

        let ai_speed = 4.5 + f32::from(self.stage) * 1.3;
        self.ai_x += self.ai_dir * ai_speed * dt;
        if self.ai_x > ARENA_HALF_X - 1.4 {
            self.ai_x = ARENA_HALF_X - 1.4;
            self.ai_dir = -1.0;
        } else if self.ai_x < -ARENA_HALF_X + 1.4 {
            self.ai_x = -ARENA_HALF_X + 1.4;
            self.ai_dir = 1.0;
        }
        self.ai_cd -= dt;
        if self.ai_cd <= 0.0 && self.discs.len() < 12 {
            self.ai_cd = (1.6 - f32::from(self.stage) * 0.22).max(0.8);
            let aim = (self.px - self.ai_x).clamp(-9.0, 9.0);
            self.discs.push(Disc {
                x: self.ai_x,
                z: AI_Z + 1.0,
                vx: aim,
                vz: 14.5 + f32::from(self.stage) * 2.0,
                friendly: false,
                bounces: 2,
                pierce: false,
            });
        }

        let wide_parry = self.mut_t > 0.0
            && matches!(
                self.world.disc_mutator(),
                DiscMutator::CedarRicochet | DiscMutator::PrismDeflect
            );
        let parry_reach = if wide_parry { 3.6 } else { 2.0 };
        let mut o = self.world.optics(self.cvd_safe);
        let mut stage_cleared = false;
        let mut hit_player = false;
        let mut i = 0;
        while i < self.discs.len() {
            let mut d = self.discs[i];
            d.x += d.vx * dt;
            d.z += d.vz * dt;
            if d.x <= -ARENA_HALF_X || d.x >= ARENA_HALF_X {
                d.x = d.x.clamp(-ARENA_HALF_X, ARENA_HALF_X);
                d.vx = -d.vx;
                if d.friendly {
                    self.bounces_total += 1;
                    self.score += 35;
                }
                if d.bounces == 0 {
                    self.discs.swap_remove(i);
                    continue;
                }
                d.bounces -= 1;
                if d.friendly
                    && self.mut_t > 0.0
                    && self.world.disc_mutator() == DiscMutator::CedarRicochet
                {
                    d.vx += (self.ai_x - d.x).signum() * 3.0;
                }
                emit_sparks(
                    &mut self.sparks,
                    &mut self.rng,
                    self.reduced_motion,
                    MAX_SPARKS,
                    [d.x, 0.9, d.z],
                    o.secondary,
                    4,
                );
            }
            if d.friendly && d.z <= AI_Z + 0.8 {
                let slot = Self::shield_slot(d.x);
                if self.ai_shields[slot] && !d.pierce {
                    self.ai_shields[slot] = false;
                    self.score += 180;
                    push_ring(
                        &mut self.rings,
                        [d.x, 1.0, AI_Z],
                        o.iso,
                        MAX_RINGS,
                        self.reduced_motion,
                    );
                    self.push_audio(audio, AudioCue::Pickup);
                    if self.ai_shields_left() == 0 {
                        stage_cleared = true;
                    }
                    self.discs.swap_remove(i);
                    continue;
                }
                if (d.x - self.ai_x).abs() < 1.8 || self.ai_shields_left() == 0 {
                    self.score += 250;
                    stage_cleared = true;
                    self.discs.swap_remove(i);
                    continue;
                }
                self.discs.swap_remove(i);
                continue;
            }
            if !d.friendly && d.z >= PLAYER_Z - 0.8 {
                let in_parry = self.parry_t > 0.0
                    && ((d.x - self.px).abs() < parry_reach
                        || (self.mut_t > 0.0
                            && self.world.disc_mutator() == DiscMutator::PrismDeflect));
                if in_parry {
                    d.friendly = true;
                    d.vz = -d.vz.abs() * 1.4;
                    d.vx = -d.vx * 1.15;
                    self.parries_total += 1;
                    self.score += 150;
                    self.discs[i] = d;
                    self.push_audio(audio, AudioCue::GemMatch);
                    i += 1;
                    continue;
                }
                let slot = Self::shield_slot(d.x);
                if self.player_shields[slot] {
                    self.player_shields[slot] = false;
                    self.discs.swap_remove(i);
                    self.push_audio(audio, AudioCue::Stumble);
                    continue;
                }
                if (d.x - self.px).abs() < 1.6 || d.z > PLAYER_Z + 1.2 {
                    hit_player = true;
                }
                self.discs.swap_remove(i);
                continue;
            }
            if d.z < AI_Z - 4.0 || d.z > PLAYER_Z + 4.0 {
                self.discs.swap_remove(i);
                continue;
            }
            self.discs[i] = d;
            i += 1;
        }
        let _ = &mut o;
        if stage_cleared {
            self.advance_stage(audio);
        } else if hit_player {
            self.lose_life("Player deck breached! Shields restored.", audio);
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let o = self.world.optics(self.cvd_safe);
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [0.0, 14.5, 19.5], [0.0, 0.8, 0.0], 0.58);
        frame.set_env(
            [0.01, 0.016, 0.036],
            0.012,
            [0.85, 0.94, 1.0],
            o.primary,
            0.14,
        );
        // Arena floor and bank walls
        frame.mat_trs(
            MeshId::Slab,
            [0.0, -0.25, 0.0],
            [ARENA_HALF_X * 2.1, 0.5, 20.0],
            [0.05, 0.08, 0.14],
            0.0,
            MAT_LACQUER,
        );
        for side in [-1.0f32, 1.0] {
            frame.mat_trs(
                MeshId::Slab,
                [side * (ARENA_HALF_X + 0.35), 0.75, 0.0],
                [0.45, 1.5, 20.0],
                o.secondary,
                0.7,
                MAT_ENERGY,
            );
        }
        // Barrier panels for AI and player decks
        for slot in 0..3usize {
            let sx = (slot as f32 - 1.0) * 5.2;
            if self.ai_shields[slot] {
                frame.mat_trs(
                    MeshId::Slab,
                    [sx, 0.9, AI_Z + 0.6],
                    [4.2, 1.4, 0.35],
                    o.hazard,
                    0.85,
                    MAT_ENERGY,
                );
            }
            if self.player_shields[slot] {
                frame.mat_trs(
                    MeshId::Slab,
                    [sx, 0.9, PLAYER_Z - 0.6],
                    [4.2, 1.4, 0.35],
                    o.primary,
                    0.75,
                    MAT_ENERGY,
                );
            }
        }
        // Champion and player avatars
        frame.mat_trs(
            MeshId::Starfighter,
            [self.ai_x, 0.95, AI_Z],
            [1.3, 0.7, 1.3],
            o.hazard,
            1.1,
            MAT_CHROME,
        );
        frame.mat_trs(
            MeshId::Starfighter,
            [self.px, 0.95, PLAYER_Z],
            [1.3, 0.7, 1.3],
            if self.parry_t > 0.0 || self.mut_t > 0.0 {
                o.iso
            } else {
                o.primary
            },
            1.15,
            MAT_CHROME,
        );
        for d in &self.discs {
            frame.mat_trs(
                MeshId::Orb,
                [d.x, 0.95, d.z],
                [0.75, 0.16, 0.75],
                if d.friendly { o.iso } else { o.hazard },
                1.6,
                MAT_ENERGY,
            );
        }
        frame.emit_rings(&self.rings, 0.28, 0.28, 1.4);
        frame.emit_streaks(&self.sparks, 0.08, 0.38, 1.3);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [self.game_over, self.victory, self.mutator_active(), false];
        let shields = self.ai_shields_left() as i64;
        let parries = i64::from(self.parries_total);
        let ex = format!(
            "Tier {}/{MAX_STAGE} | AI Shields {shields}/3 | Bounces {} | Lives {}",
            self.stage + 1,
            self.bounces_total,
            self.lives
        );
        HudSnapshot::make(
            self.world.disc_title(),
            self.utc_day,
            i64::from(self.score),
            ("Shields", shields),
            ("Parries", parries),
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
