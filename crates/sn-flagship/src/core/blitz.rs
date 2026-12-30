//! Pure-Rust 3D Neon Arena Blitz (`gid = 30`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_BRUSHED_STEEL, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing,
    Spark, emit_sparks, pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{BlitzMutator, FlagshipGame, WorldPack};

const HALF_W: f32 = 10.4;
const HALF_H: f32 = 5.6;
const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const MAX_BOLTS: usize = 36;
const MAX_FX_SPARKS: usize = 80;
const MAX_RINGS: usize = 16;
const MUT_CD: f32 = 9.0;
const FIRE_CD: f32 = 0.14;
const BOLT_SPEED: f32 = 17.5;

#[inline]
fn rescue_chain_score(rescued: u32) -> i64 {
    match rescued {
        0 => 0,
        1 => 500,
        2 => 1_000,
        3 => 1_500,
        _ => 2_000,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FoeKind {
    Grunt,
    Hulk,
    Electrode,
}

#[derive(Clone, Copy)]
struct Foe {
    kind: FoeKind,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
}

#[derive(Clone, Copy)]
struct Ally {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
}

#[derive(Clone, Copy)]
struct Bolt {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    ttl: f32,
    pierce: bool,
}

/// Deterministic pure-Rust 3D Neon Arena Blitz simulation.
pub struct BlitzGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    stage: u8,
    score: i64,
    lives: i32,
    rescued: u32,
    px: f32,
    py: f32,
    aim_x: f32,
    aim_y: f32,
    fire_cd: f32,
    shield_t: f32,
    mut_t: f32,
    mut_cd: f32,
    foes: Vec<Foe>,
    allies: Vec<Ally>,
    bolts: Vec<Bolt>,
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

impl<W: WorldPack> BlitzGame<W> {
    pub fn new(world: W, utc_day: u32, start_stage: u8, flags: u32) -> Self {
        let stage = start_stage.min(MAX_STAGE - 1);
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(u64::from(utc_day).wrapping_mul(0x9E37_79B9) ^ 0x424C_4954),
            stage,
            score: 0,
            lives: START_LIVES,
            rescued: 0,
            px: 0.0,
            py: 0.0,
            aim_x: 1.0,
            aim_y: 0.0,
            fire_cd: 0.0,
            shield_t: 1.2,
            mut_t: 0.0,
            mut_cd: 0.0,
            foes: Vec::with_capacity(28),
            allies: Vec::with_capacity(8),
            bolts: Vec::with_capacity(MAX_BOLTS),
            sparks: Vec::with_capacity(MAX_FX_SPARKS),
            rings: Vec::with_capacity(MAX_RINGS),
            prev_actions: 0,
            time_s: 0.0,
            flash_t: 0.0,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            game_over: false,
            victory: false,
            caption: world.blitz_caption_start(),
        };
        g.load_wave(stage);
        g
    }

    pub fn bolt_count(&self) -> usize {
        self.bolts.len()
    }

    pub fn foe_count(&self) -> usize {
        self.foes.len()
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0
    }

    fn rand_unit(&mut self) -> f32 {
        ((self.rng.next_u64() & 0xFFFF) as f32 / 65535.0) * 2.0 - 1.0
    }

    fn spawn_safe_xy(&mut self, min_dist: f32) -> (f32, f32) {
        for _ in 0..16 {
            let x = self.rand_unit() * (HALF_W - 1.2);
            let y = self.rand_unit() * (HALF_H - 0.9);
            if (x - self.px).hypot(y - self.py) >= min_dist {
                return (x, y);
            }
        }
        (HALF_W - 1.5, HALF_H - 1.2)
    }

    fn load_wave(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        self.px = 0.0;
        self.py = 0.0;
        self.aim_x = 1.0;
        self.aim_y = 0.0;
        self.fire_cd = 0.0;
        self.shield_t = 1.4;
        self.rescued = 0;
        self.foes.clear();
        self.allies.clear();
        self.bolts.clear();

        let grunts = 6 + usize::from(self.stage) * 3;
        let hulks = 1 + usize::from(self.stage);
        let electrodes = 3 + usize::from(self.stage);
        let allies = 3 + usize::from(self.stage);

        for _ in 0..grunts {
            let (x, y) = self.spawn_safe_xy(3.6);
            self.foes.push(Foe {
                kind: FoeKind::Grunt,
                x,
                y,
                vx: 0.0,
                vy: 0.0,
            });
        }
        for _ in 0..hulks {
            let (x, y) = self.spawn_safe_xy(4.8);
            self.foes.push(Foe {
                kind: FoeKind::Hulk,
                x,
                y,
                vx: 0.0,
                vy: 0.0,
            });
        }
        for _ in 0..electrodes {
            let (x, y) = self.spawn_safe_xy(3.2);
            self.foes.push(Foe {
                kind: FoeKind::Electrode,
                x,
                y,
                vx: 0.0,
                vy: 0.0,
            });
        }
        for _ in 0..allies {
            let (x, y) = self.spawn_safe_xy(2.6);
            let vx = self.rand_unit() * 0.9;
            let vy = self.rand_unit() * 0.9;
            self.allies.push(Ally { x, y, vx, vy });
        }
        self.caption = self.world.blitz_caption_start();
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
        let pos = [self.px, self.py, 0.35];
        match self.world.blitz_mutator() {
            BlitzMutator::CedarNova => {
                self.mut_t = 3.6;
                self.shield_t = self.shield_t.max(3.6);
                let px = self.px;
                let py = self.py;
                let before = self.foes.len();
                self.foes
                    .retain(|f| f.kind == FoeKind::Hulk || (f.x - px).hypot(f.y - py) > 4.8);
                let cleared = before.saturating_sub(self.foes.len());
                self.score += (cleared as i64) * 120;
                push_ring(&mut self.rings, pos, pal[0], MAX_RINGS, self.reduced_motion);
                self.caption = "Cedar Nova active — blast clear + 3-way spread!";
            }
            BlitzMutator::SlagSweep => {
                self.mut_t = 3.8;
                self.shield_t = self.shield_t.max(3.8);
                push_ring(&mut self.rings, pos, pal[1], MAX_RINGS, self.reduced_motion);
                self.caption = "Slag Sweep active — piercing bolts + 2x rescue!";
            }
            BlitzMutator::PrismOrbit => {
                self.mut_t = 3.5;
                self.shield_t = self.shield_t.max(3.5);
                push_ring(&mut self.rings, pos, pal[2], MAX_RINGS, self.reduced_motion);
                self.caption = "Prism Orbit active — orbiting blades + speed boost!";
            }
        }
        self.mut_cd = MUT_CD;
        audio.push(AudioCue::BoardOn as u8);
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
            MAX_FX_SPARKS,
            [self.px, self.py, 0.35],
            pal[1],
            18,
        );
        push_ring(
            &mut self.rings,
            [self.px, self.py, 0.35],
            pal[1],
            MAX_RINGS,
            self.reduced_motion,
        );
        self.flash_t = 0.25;
        self.lives -= 1;
        self.px = 0.0;
        self.py = 0.0;
        self.shield_t = 2.0;
        audio.push(AudioCue::Crash as u8);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Overrun in the arena! Press R to restart.";
        } else {
            self.caption = "Hit! Respawned with brief shield.";
        }
    }

    fn fire_bolts(&mut self, audio: &mut Vec<u8>) {
        let mut_kind = self.world.blitz_mutator();
        let pierce = self.mut_t > 0.0 && mut_kind == BlitzMutator::SlagSweep;
        let spread = self.mut_t > 0.0 && mut_kind == BlitzMutator::CedarNova;
        let base_ang = self.aim_y.atan2(self.aim_x);
        let angles: &[f32] = if spread {
            &[-0.22, 0.0, 0.22]
        } else if pierce {
            &[-0.08, 0.08]
        } else {
            &[0.0]
        };
        for &da in angles {
            if self.bolts.len() >= MAX_BOLTS {
                break;
            }
            let a = base_ang + da;
            self.bolts.push(Bolt {
                x: self.px + a.cos() * 0.65,
                y: self.py + a.sin() * 0.65,
                vx: a.cos() * BOLT_SPEED,
                vy: a.sin() * BOLT_SPEED,
                ttl: 1.1,
                pierce,
            });
        }
        self.fire_cd = FIRE_CD;
        audio.push(AudioCue::Jump as u8);
    }

    fn grunts_remaining(&self) -> usize {
        self.foes
            .iter()
            .filter(|f| f.kind == FoeKind::Grunt)
            .count()
    }
}

impl<W: WorldPack> FlagshipGame for BlitzGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        self.flash_t = (self.flash_t - dt).max(0.0);
        self.fire_cd = (self.fire_cd - dt).max(0.0);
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

        let mut mx = 0.0f32;
        let mut my = 0.0f32;
        if (input.actions & IN_LEFT) != 0 {
            mx -= 1.0;
        }
        if (input.actions & IN_RIGHT) != 0 {
            mx += 1.0;
        }
        if (input.actions & IN_JUMP) != 0 {
            my += 1.0;
        }
        if (input.actions & IN_ROLL) != 0 {
            my -= 1.0;
        }
        let mlen = mx.hypot(my);
        if mlen > 0.01 {
            mx /= mlen;
            my /= mlen;
            self.aim_x = mx;
            self.aim_y = my;
        }
        let orbit_boost =
            self.mut_t > 0.0 && matches!(self.world.blitz_mutator(), BlitzMutator::PrismOrbit);
        let spd = if orbit_boost { 7.6 } else { 5.8 };
        self.px = (self.px + mx * spd * dt).clamp(-(HALF_W - 0.55), HALF_W - 0.55);
        self.py = (self.py + my * spd * dt).clamp(-(HALF_H - 0.55), HALF_H - 0.55);

        if (input.actions & IN_SWAP) != 0 && self.fire_cd <= 0.0 {
            self.fire_bolts(audio);
        }

        // Advance bolts and resolve hits.
        let pal = self.palette();
        let mut bi = 0;
        while bi < self.bolts.len() {
            let mut b = self.bolts[bi];
            b.x += b.vx * dt;
            b.y += b.vy * dt;
            b.ttl -= dt;
            if b.ttl <= 0.0 || b.x.abs() > HALF_W || b.y.abs() > HALF_H {
                self.bolts.swap_remove(bi);
                continue;
            }
            let mut consumed = false;
            let mut fi = 0;
            while fi < self.foes.len() {
                let mut f = self.foes[fi];
                if (f.x - b.x).hypot(f.y - b.y) < 0.72 {
                    match f.kind {
                        FoeKind::Grunt => {
                            self.score += 100;
                            emit_sparks(
                                &mut self.sparks,
                                &mut self.rng,
                                self.reduced_motion,
                                MAX_FX_SPARKS,
                                [f.x, f.y, 0.3],
                                pal[2],
                                8,
                            );
                            audio.push(AudioCue::SpecialBlast as u8);
                            self.foes.swap_remove(fi);
                            if !b.pierce {
                                consumed = true;
                                break;
                            }
                            continue;
                        }
                        FoeKind::Electrode => {
                            self.score += 50;
                            self.foes.swap_remove(fi);
                            if !b.pierce {
                                consumed = true;
                                break;
                            }
                            continue;
                        }
                        FoeKind::Hulk => {
                            // Indestructible juggernaut: knock back along bolt vector.
                            f.x = (f.x + b.vx * 0.045).clamp(-(HALF_W - 0.7), HALF_W - 0.7);
                            f.y = (f.y + b.vy * 0.045).clamp(-(HALF_H - 0.7), HALF_H - 0.7);
                            self.foes[fi] = f;
                            consumed = true;
                            break;
                        }
                    }
                }
                fi += 1;
            }
            if consumed {
                self.bolts.swap_remove(bi);
            } else {
                self.bolts[bi] = b;
                bi += 1;
            }
        }

        // Orbiting Prism blades destroy adjacent Grunts/Electrodes.
        if orbit_boost {
            for k in 0..3 {
                let ang = self.time_s * 6.5 + (k as f32) * std::f32::consts::TAU / 3.0;
                let ox = self.px + ang.cos() * 1.65;
                let oy = self.py + ang.sin() * 1.65;
                let before = self.foes.len();
                self.foes
                    .retain(|f| f.kind == FoeKind::Hulk || (f.x - ox).hypot(f.y - oy) > 0.75);
                let hits = before.saturating_sub(self.foes.len());
                if hits > 0 {
                    self.score += (hits as i64) * 100;
                    audio.push(AudioCue::SpecialBlast as u8);
                }
            }
        }

        // Update foes.
        let grunt_spd = 2.0 + f32::from(self.stage) * 0.45;
        let hulk_spd = 1.05 + f32::from(self.stage) * 0.2;
        for f in &mut self.foes {
            let dx = self.px - f.x;
            let dy = self.py - f.y;
            let d = dx.hypot(dy).max(0.01);
            match f.kind {
                FoeKind::Grunt => {
                    f.vx = (dx / d) * grunt_spd;
                    f.vy = (dy / d) * grunt_spd;
                    f.x = (f.x + f.vx * dt).clamp(-(HALF_W - 0.6), HALF_W - 0.6);
                    f.y = (f.y + f.vy * dt).clamp(-(HALF_H - 0.6), HALF_H - 0.6);
                }
                FoeKind::Hulk => {
                    f.vx = (dx / d) * hulk_spd;
                    f.vy = (dy / d) * hulk_spd;
                    f.x = (f.x + f.vx * dt).clamp(-(HALF_W - 0.7), HALF_W - 0.7);
                    f.y = (f.y + f.vy * dt).clamp(-(HALF_H - 0.7), HALF_H - 0.7);
                }
                FoeKind::Electrode => {}
            }
        }
        if self
            .foes
            .iter()
            .any(|f| (f.x - self.px).hypot(f.y - self.py) < 0.74)
        {
            self.lose_life(audio);
            if self.game_over {
                return;
            }
        }

        // Update rescuable allies.
        let mult =
            if self.mut_t > 0.0 && matches!(self.world.blitz_mutator(), BlitzMutator::SlagSweep) {
                2
            } else {
                1
            };
        let mut ai = 0;
        while ai < self.allies.len() {
            let mut a = self.allies[ai];
            a.x += a.vx * dt;
            a.y += a.vy * dt;
            if a.x.abs() > HALF_W - 0.9 {
                a.x = a.x.clamp(-(HALF_W - 0.9), HALF_W - 0.9);
                a.vx = -a.vx;
            }
            if a.y.abs() > HALF_H - 0.9 {
                a.y = a.y.clamp(-(HALF_H - 0.9), HALF_H - 0.9);
                a.vy = -a.vy;
            }
            if (a.x - self.px).hypot(a.y - self.py) < 0.85 {
                self.rescued = self.rescued.saturating_add(1);
                self.score += rescue_chain_score(self.rescued) * mult;
                push_ring(
                    &mut self.rings,
                    [a.x, a.y, 0.3],
                    pal[3],
                    MAX_RINGS,
                    self.reduced_motion,
                );
                audio.push(AudioCue::Pickup as u8);
                self.allies.swap_remove(ai);
                continue;
            }
            self.allies[ai] = a;
            ai += 1;
        }

        // Wave clears when all Grunts are destroyed.
        if self.grunts_remaining() == 0 {
            self.score += 750 * i64::from(self.stage + 1);
            audio.push(AudioCue::StageClear as u8);
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "All 3 Arena Blitz waves cleared! Press R to replay.";
            } else {
                self.load_wave(self.stage + 1);
                self.caption = "Arena cleared! Next wave incoming.";
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.palette();
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [0.0, 0.0, 23.6], [0.0, 0.0, 0.0], 0.56);
        frame.set_env(
            [0.03, 0.04, 0.10],
            0.011,
            [0.95, 0.92, 1.0],
            [0.2, 0.85, 0.45],
            0.16,
        );
        frame.set_fx(self.reduced_motion, self.flash_t, false);
        frame.ortho_light(
            [-13.0, 13.0, -7.0, 7.0, 1.0, 32.0],
            [2.0, 6.0, 15.0],
            [0.0, 0.0, 0.0],
        );
        frame.push_light([self.px, self.py, 2.6], 7.8, pal[0], 1.6);

        // Obsidian arena floor and dark perimeter walls with glowing neon trim.
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, 0.0, -0.5],
            [HALF_W * 2.0 + 0.6, HALF_H * 2.0 + 0.6, 0.2],
            [0.022, 0.030, 0.050],
            0.0,
            MAT_LACQUER,
        );
        // Subtle tactical obsidian deck light-lines.
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, 0.0, -0.37],
            [HALF_W * 1.94, 0.05, 0.04],
            pal[0],
            0.38,
            MAT_ENERGY,
        );
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, 0.0, -0.37],
            [0.05, HALF_H * 1.94, 0.04],
            pal[0],
            0.38,
            MAT_ENERGY,
        );
        for side in [-1.0f32, 1.0f32] {
            frame.mat_trs(
                MeshId::BevelCube,
                [side * HALF_W * 0.5, 0.0, -0.37],
                [0.04, HALF_H * 1.94, 0.04],
                pal[0],
                0.38,
                MAT_ENERGY,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [side * HALF_W, 0.0, 0.15],
                [0.28, HALF_H * 2.0 + 0.4, 0.55],
                [0.014, 0.018, 0.030],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [side * (HALF_W - 0.12), 0.0, 0.44],
                [0.12, HALF_H * 2.0 + 0.4, 0.12],
                pal[0],
                1.15,
                MAT_ENERGY,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [0.0, side * HALF_H, 0.15],
                [HALF_W * 2.0 + 0.4, 0.28, 0.55],
                [0.014, 0.018, 0.030],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [0.0, side * (HALF_H - 0.12), 0.44],
                [HALF_W * 2.0 + 0.4, 0.12, 0.12],
                pal[0],
                1.15,
                MAT_ENERGY,
            );
        }

        for f in &self.foes {
            match f.kind {
                FoeKind::Grunt => frame.mat_trs(
                    MeshId::OctaGem,
                    [f.x, f.y, 0.34],
                    [0.42, 0.42, 0.42],
                    [1.0, 0.26, 0.34],
                    1.2,
                    MAT_CHROME,
                ),
                FoeKind::Hulk => frame.mat_trs(
                    MeshId::BevelCube,
                    [f.x, f.y, 0.42],
                    [0.72, 0.72, 0.72],
                    [0.34, 0.96, 0.38],
                    0.9,
                    MAT_BRUSHED_STEEL,
                ),
                FoeKind::Electrode => frame.mat_trs(
                    MeshId::StarFacet,
                    [f.x, f.y, 0.32],
                    [0.36, 0.36, 0.48],
                    pal[1],
                    1.5,
                    MAT_ENERGY,
                ),
            }
        }
        for a in &self.allies {
            frame.mat_trs(
                MeshId::CutDiamond,
                [a.x, a.y, 0.36],
                [0.34, 0.46, 0.34],
                pal[3],
                1.4,
                MAT_ENERGY,
            );
        }
        for b in &self.bolts {
            frame.mat_trs(
                MeshId::Orb,
                [b.x, b.y, 0.36],
                [0.2, 0.2, 0.2],
                [0.95, 1.0, 0.48],
                1.9,
                MAT_ENERGY,
            );
        }

        // Player runner + aim pip + mutator ring/orbiters.
        frame.mat_trs(
            MeshId::Starfighter,
            [self.px, self.py, 0.4],
            [0.52, 0.52, 0.36],
            pal[0],
            1.0,
            MAT_LACQUER,
        );
        frame.mat_trs(
            MeshId::Orb,
            [
                self.px + self.aim_x * 0.72,
                self.py + self.aim_y * 0.72,
                0.42,
            ],
            [0.14, 0.14, 0.14],
            [1.0, 1.0, 1.0],
            1.8,
            MAT_ENERGY,
        );
        if self.mut_t > 0.0 || self.shield_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                [self.px, self.py, 0.42],
                [0.92, 0.92, 0.16],
                pal[0],
                1.6,
                MAT_ENERGY,
            );
        }
        if self.mut_t > 0.0 && matches!(self.world.blitz_mutator(), BlitzMutator::PrismOrbit) {
            for k in 0..3 {
                let ang = self.time_s * 6.5 + (k as f32) * std::f32::consts::TAU / 3.0;
                frame.mat_trs(
                    MeshId::OctaGem,
                    [self.px + ang.cos() * 1.65, self.py + ang.sin() * 1.65, 0.42],
                    [0.28, 0.28, 0.28],
                    pal[2],
                    1.7,
                    MAT_ENERGY,
                );
            }
        }
        frame.emit_rings(&self.rings, 0.35, 0.34, 1.8);
        frame.emit_streaks(&self.sparks, 0.08, 0.42, 1.4);
    }

    fn hud(&self) -> HudSnapshot {
        let grunts = self.grunts_remaining();
        let f = [
            self.game_over,
            self.victory,
            self.mut_t > 0.0,
            self.shield_t > 0.0,
        ];
        let ex = format!(
            "Wave {}/{MAX_STAGE} | Grunts {grunts} | Allies {} | Lives {}",
            self.stage + 1,
            self.allies.len(),
            self.lives
        );
        HudSnapshot::make(
            self.world.blitz_title(),
            self.utc_day,
            self.score,
            ("Lives", i64::from(self.lives)),
            ("Grunts", grunts as i64),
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
