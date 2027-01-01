//! Pure-Rust 3D Neon Star Castle (`gid = 42`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{DomeMutator, FlagshipGame, WorldPack};

const MAX_STAGE: u8 = 3;
const RINGS: usize = 3;
const SECTORS: usize = 12;
const RING_RADII: [f32; RINGS] = [3.1, 4.4, 5.7];
const RING_SPEEDS: [f32; RINGS] = [0.65, -0.48, 0.36];
const ARENA_X: f32 = 12.6;
const ARENA_Y: f32 = 9.0;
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
    pierce: bool,
}

#[derive(Debug, Clone, Copy)]
struct Mine {
    x: f32,
    y: f32,
}

/// Deterministic 3D orbital ring siege (`Star Castle` homage).
pub struct DomeGame<W: WorldPack> {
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
    angle: f32,
    ring_rot: [f32; RINGS],
    ring_alive: [[bool; SECTORS]; RINGS],
    core_cd: f32,
    mine_cd: f32,
    fire_cd: f32,
    time_s: f32,
    mut_cd: f32,
    mut_t: f32,
    prev_actions: u32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    bolts: Vec<Bolt>,
    mines: Vec<Mine>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> DomeGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0xD03E_0042;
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
            y: -8.0,
            vx: 0.0,
            vy: 0.0,
            angle: std::f32::consts::FRAC_PI_2,
            ring_rot: [0.0; RINGS],
            ring_alive: [[true; SECTORS]; RINGS],
            core_cd: 2.2,
            mine_cd: 3.5,
            fire_cd: 0.0,
            time_s: 0.0,
            mut_cd: 0.0,
            mut_t: 0.0,
            prev_actions: 0,
            game_over: false,
            victory: false,
            caption: world.dome_caption_start(),
            bolts: Vec::new(),
            mines: Vec::new(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        g.load_stage(g.stage);
        g
    }

    pub fn ring_segments_alive(&self) -> usize {
        self.ring_alive
            .iter()
            .flat_map(|r| r.iter())
            .filter(|&&a| a)
            .count()
    }

    pub fn mine_count(&self) -> usize {
        self.mines.len()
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
        self.y = -8.0;
        self.vx = 0.0;
        self.vy = 0.0;
        self.angle = std::f32::consts::FRAC_PI_2;
        self.ring_rot = [0.0; RINGS];
        self.ring_alive = [[true; SECTORS]; RINGS];
        self.core_cd = 2.1 - f32::from(self.stage) * 0.25;
        self.mine_cd = 3.2 - f32::from(self.stage) * 0.35;
        self.fire_cd = 0.0;
        self.mut_t = 0.0;
        self.bolts.clear();
        self.mines.clear();
        self.sparks.clear();
        self.rings.clear();
        self.caption = self.world.dome_caption_start();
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
        match self.world.dome_mutator() {
            DomeMutator::CedarLance => {
                self.mines.clear();
                self.bolts.retain(|b| b.friendly);
                self.strip_outer_segment();
                self.bolts.push(Bolt {
                    x: self.x,
                    y: self.y,
                    vx: self.angle.cos() * 21.0,
                    vy: self.angle.sin() * 21.0,
                    friendly: true,
                    pierce: true,
                });
                self.caption = "Cedar Lance active: piercing bolt and mines cleared.";
            }
            DomeMutator::SlagNova => {
                let cleared = self.mines.len() as u32;
                self.mines.clear();
                self.bolts.retain(|b| b.friendly);
                self.strip_outer_segment();
                self.score += cleared * 120 + 150;
                self.caption = "Slag Nova active: outer ring breached and mines purged.";
            }
            DomeMutator::PrismOrbit => {
                self.bolts.retain(|b| b.friendly);
                let spread = 0.14f32;
                for sign in [-1.0f32, 1.0f32] {
                    let a = self.angle + sign * spread;
                    self.bolts.push(Bolt {
                        x: self.x,
                        y: self.y,
                        vx: a.cos() * 19.0,
                        vy: a.sin() * 19.0,
                        friendly: true,
                        pierce: false,
                    });
                }
                self.caption = "Prism Orbit active: hull shielded and twin bolts fired.";
            }
        }
        self.push_audio(audio, AudioCue::SpecialBlast);
    }

    fn strip_outer_segment(&mut self) {
        for r in (0..RINGS).rev() {
            if let Some(seg) = self.ring_alive[r].iter_mut().find(|a| **a) {
                *seg = false;
                self.score += 100;
                break;
            }
        }
    }

    fn sector_hit_check(angle: f32, rot: f32) -> usize {
        let tau = std::f32::consts::TAU;
        let rel = (angle - rot).rem_euclid(tau);
        (((rel / tau) * (SECTORS as f32)) as usize).min(SECTORS - 1)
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
            [self.x, self.y, 0.0],
            o.hazard,
            12,
        );
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Fighter lost! Press R to restart siege.";
        } else {
            self.x = 0.0;
            self.y = -8.0;
            self.vx = 0.0;
            self.vy = 0.0;
            self.angle = std::f32::consts::FRAC_PI_2;
            self.bolts.retain(|b| b.friendly);
            self.mines.clear();
            self.caption = msg;
        }
    }
}

impl<W: WorldPack> FlagshipGame for DomeGame<W> {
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

        let rot_dir = if (actions & IN_LEFT) != 0 {
            1.0
        } else if (actions & IN_RIGHT) != 0 {
            -1.0
        } else {
            0.0
        };
        self.angle += rot_dir * 3.4 * dt;
        if (actions & IN_JUMP) != 0 {
            self.vx += self.angle.cos() * 14.5 * dt;
            self.vy += self.angle.sin() * 14.5 * dt;
        }
        let damp = (1.0 - 1.6 * dt).max(0.0);
        self.vx *= damp;
        self.vy *= damp;
        self.x = (self.x + self.vx * dt).clamp(-ARENA_X, ARENA_X);
        self.y = (self.y + self.vy * dt).clamp(-ARENA_Y, ARENA_Y);

        for (r, rot) in self.ring_rot.iter_mut().enumerate() {
            let speed_scale = 1.0 + f32::from(self.stage) * 0.16;
            *rot = (*rot + RING_SPEEDS[r] * speed_scale * dt).rem_euclid(std::f32::consts::TAU);
            if r == RINGS - 1
                && self.ring_alive[r].iter().all(|&a| !a)
                && self.ring_alive[0].iter().any(|&a| a)
            {
                self.ring_alive[r] = [true; SECTORS];
            }
        }

        if (fresh & (IN_ROLL | IN_SWAP)) != 0 && self.fire_cd <= 0.0 {
            self.fire_cd = if self.mut_t > 0.0 { 0.11 } else { 0.18 };
            self.bolts.push(Bolt {
                x: self.x + self.angle.cos() * 0.85,
                y: self.y + self.angle.sin() * 0.85,
                vx: self.angle.cos() * 18.0,
                vy: self.angle.sin() * 18.0,
                friendly: true,
                pierce: self.mut_t > 0.0
                    && matches!(self.world.dome_mutator(), DomeMutator::CedarLance),
            });
            self.push_audio(audio, AudioCue::GemSwap);
        }

        if (fresh & IN_BOARD) != 0 && self.mut_cd <= 0.0 {
            self.trigger_mutator(audio);
        }

        self.core_cd -= dt;
        if self.core_cd <= 0.0 && self.bolts.len() < 24 {
            self.core_cd = 2.4 - f32::from(self.stage) * 0.25;
            let aim = self.y.atan2(self.x);
            self.bolts.push(Bolt {
                x: aim.cos() * 1.4,
                y: aim.sin() * 1.4,
                vx: aim.cos() * (8.5 + f32::from(self.stage)),
                vy: aim.sin() * (8.5 + f32::from(self.stage)),
                friendly: false,
                pierce: false,
            });
        }

        self.mine_cd -= dt;
        if self.mine_cd <= 0.0 && self.mines.len() < 3 + usize::from(self.stage) {
            self.mine_cd = 3.6 - f32::from(self.stage) * 0.35;
            let ang = (self.rng.next_u64() % 360) as f32 * (std::f32::consts::TAU / 360.0);
            self.mines.push(Mine {
                x: ang.cos() * 2.1,
                y: ang.sin() * 2.1,
            });
        }

        let shield = self.mut_t > 0.0;
        let mut bi = 0;
        while bi < self.bolts.len() {
            self.bolts[bi].x += self.bolts[bi].vx * dt;
            self.bolts[bi].y += self.bolts[bi].vy * dt;
            let b = self.bolts[bi];
            if b.x.abs() > ARENA_X + 1.5 || b.y.abs() > ARENA_Y + 1.5 {
                self.bolts.swap_remove(bi);
                continue;
            }
            if b.friendly {
                let dist = (b.x * b.x + b.y * b.y).sqrt();
                let mut consumed = false;
                if let Some(mi) = self
                    .mines
                    .iter()
                    .position(|m| (m.x - b.x).abs() < 0.75 && (m.y - b.y).abs() < 0.75)
                {
                    self.mines.swap_remove(mi);
                    self.score += 120;
                    self.push_audio(audio, AudioCue::Pickup);
                    consumed = !b.pierce;
                }
                if !consumed {
                    let ang = b.y.atan2(b.x);
                    for (r, &rad) in RING_RADII.iter().enumerate() {
                        if (dist - rad).abs() < 0.55 {
                            let seg = Self::sector_hit_check(ang, self.ring_rot[r]);
                            if self.ring_alive[r][seg] {
                                self.ring_alive[r][seg] = false;
                                self.score += 60 + (RINGS - r) as u32 * 20;
                                self.push_audio(audio, AudioCue::Pickup);
                                consumed = !b.pierce;
                                break;
                            }
                        }
                    }
                }
                if !consumed && dist < 1.35 {
                    let intact = self.ring_segments_alive() as u32;
                    self.score += 800 + intact * 25;
                    self.push_audio(audio, AudioCue::StageClear);
                    let o = self.world.optics(self.cvd_safe);
                    push_ring(
                        &mut self.rings,
                        [0.0, 0.0, 0.0],
                        o.iso,
                        MAX_RINGS,
                        self.reduced_motion,
                    );
                    if self.stage + 1 < MAX_STAGE {
                        self.load_stage(self.stage + 1);
                    } else {
                        self.victory = true;
                        self.caption = "All star castles breached! Orbital victory.";
                    }
                    return;
                }
                if consumed {
                    self.bolts.swap_remove(bi);
                    continue;
                }
            } else if !shield && (b.x - self.x).abs() < 0.75 && (b.y - self.y).abs() < 0.75 {
                self.lose_life("Core plasma hit! Respawning outer orbit.", audio);
                return;
            }
            bi += 1;
        }

        let m_speed = 2.1 + f32::from(self.stage) * 0.35;
        let mut hit_mine = false;
        for m in &mut self.mines {
            let dx = self.x - m.x;
            let dy = self.y - m.y;
            let len = (dx * dx + dy * dy).sqrt().max(0.001);
            m.x += (dx / len) * m_speed * dt;
            m.y += (dy / len) * m_speed * dt;
            if !shield && len < 0.85 {
                hit_mine = true;
            }
        }
        if hit_mine {
            self.lose_life("Homing mine impact! Respawning outer orbit.", audio);
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let o = self.world.optics(self.cvd_safe);
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [0.0, 0.0, 25.5], [0.0, 0.0, 0.0], 0.56);
        frame.set_env(
            [0.01, 0.014, 0.032],
            0.012,
            [0.85, 0.94, 1.0],
            o.primary,
            0.14,
        );
        frame.mat_trs(
            MeshId::Orb,
            [0.0, 0.0, 0.0],
            [1.15, 1.15, 1.15],
            o.hazard,
            1.4,
            MAT_ENERGY,
        );
        let step_a = std::f32::consts::TAU / (SECTORS as f32);
        for (r, &rad) in RING_RADII.iter().enumerate() {
            let col = if r == 0 {
                o.hazard
            } else if r == 1 {
                o.secondary
            } else {
                o.primary
            };
            for seg in 0..SECTORS {
                if !self.ring_alive[r][seg] {
                    continue;
                }
                let a = self.ring_rot[r] + (seg as f32 + 0.5) * step_a;
                let arc_w = rad * step_a * 0.78;
                frame.mat_trs(
                    MeshId::Slab,
                    [a.cos() * rad, a.sin() * rad, 0.0],
                    [0.34, arc_w, 0.45],
                    col,
                    0.85,
                    MAT_LACQUER,
                );
            }
        }
        for m in &self.mines {
            frame.mat_trs(
                MeshId::Orb,
                [m.x, m.y, 0.1],
                [0.34, 0.34, 0.34],
                o.hazard,
                1.2,
                MAT_CHROME,
            );
        }
        for b in &self.bolts {
            frame.mat_trs(
                MeshId::Orb,
                [b.x, b.y, 0.15],
                [0.2, 0.2, if b.pierce { 0.48 } else { 0.2 }],
                if b.friendly { o.iso } else { o.hazard },
                1.7,
                MAT_ENERGY,
            );
        }
        frame.mat_trs(
            MeshId::Starfighter,
            [self.x, self.y, 0.2],
            [0.85, 0.85, 0.55],
            if self.mut_t > 0.0 { o.iso } else { o.primary },
            1.15,
            MAT_CHROME,
        );
        frame.emit_rings(&self.rings, 0.26, 0.26, 1.4);
        frame.emit_streaks(&self.sparks, 0.08, 0.36, 1.3);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [self.game_over, self.victory, self.mutator_active(), false];
        let segs = self.ring_segments_alive() as i64;
        let ex = format!(
            "Wave {}/{MAX_STAGE} | Segs {segs}/36 | Mines {} | Lives {}",
            self.stage + 1,
            self.mines.len(),
            self.lives
        );
        HudSnapshot::make(
            self.world.dome_title(),
            self.utc_day,
            i64::from(self.score),
            ("Segs", segs),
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
