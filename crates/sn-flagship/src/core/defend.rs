//! Pure-Rust 3D Neon Horizon Defender (`gid = 27`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_BRUSHED_STEEL, MAT_CARBON, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame,
    ShockRing, Spark, emit_sparks, pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{DefendMutator, FlagshipGame, WorldPack};

const WORLD_W: f32 = 64.0;
const HALF_VIEW: f32 = 12.5;
const SKY_TOP: f32 = 5.4;
const BASE_Y: f32 = -4.2;
const MAX_STAGE: u8 = 3;
const START_HULLS: i32 = 3;
const COLONISTS: usize = 6;
const MAX_SPARKS: usize = 72;
const MAX_RINGS: usize = 14;
const MUT_CD: f32 = 9.0;

#[inline]
fn wrap_x(x: f32) -> f32 {
    x.rem_euclid(WORLD_W)
}

#[inline]
fn shortest_wrap_dx(from_x: f32, to_x: f32) -> f32 {
    let raw = (to_x - from_x).rem_euclid(WORLD_W);
    if raw >= WORLD_W * 0.5 {
        raw - WORLD_W
    } else {
        raw
    }
}

#[inline]
fn terrain_y(x: f32) -> f32 {
    let w = wrap_x(x) / WORLD_W * core::f32::consts::TAU;
    BASE_Y + 1.15 * (w * 3.0).sin().abs() + 0.45 * (w * 7.0 + 0.6).cos()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColState {
    Ground,
    Abducted,
    Falling,
    Carried,
    Lost,
}

#[derive(Clone, Copy)]
struct Colonist {
    x: f32,
    y: f32,
    vy: f32,
    fall_peak: f32,
    dir: f32,
    state: ColState,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FoeKind {
    Lander,
    Mutant,
    Bomber,
}

#[derive(Clone, Copy)]
struct Foe {
    kind: FoeKind,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    target_col: Option<usize>,
    fire_cd: f32,
}

#[derive(Clone, Copy)]
struct Bolt {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    ttl: f32,
    enemy: bool,
    pierce: bool,
}

/// Deterministic pure-Rust 3D Neon Horizon Defender simulation.
pub struct DefendGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    stage: u8,
    score: i64,
    hulls: i32,
    px: f32,
    py: f32,
    vx: f32,
    facing: f32,
    fire_cd: f32,
    shield_t: f32,
    mut_t: f32,
    mut_cd: f32,
    cols: [Colonist; COLONISTS],
    foes: Vec<Foe>,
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

impl<W: WorldPack> DefendGame<W> {
    pub fn new(world: W, utc_day: u32, start_stage: u8, flags: u32) -> Self {
        let stage = start_stage.min(MAX_STAGE - 1);
        let blank = Colonist {
            x: 0.0,
            y: BASE_Y,
            vy: 0.0,
            fall_peak: BASE_Y,
            dir: 1.0,
            state: ColState::Ground,
        };
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(u64::from(utc_day).wrapping_mul(0x9E37_79B9) ^ 0x4445_464E),
            stage,
            score: 0,
            hulls: START_HULLS,
            px: WORLD_W * 0.5,
            py: 0.5,
            vx: 0.0,
            facing: 1.0,
            fire_cd: 0.0,
            shield_t: 1.2,
            mut_t: 0.0,
            mut_cd: 0.0,
            cols: [blank; COLONISTS],
            foes: Vec::with_capacity(20),
            bolts: Vec::with_capacity(48),
            sparks: Vec::with_capacity(MAX_SPARKS),
            rings: Vec::with_capacity(MAX_RINGS),
            prev_actions: 0,
            time_s: 0.0,
            flash_t: 0.0,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            game_over: false,
            victory: false,
            caption: world.defend_caption_start(),
        };
        g.load_sector(stage);
        g
    }

    pub fn bolt_count(&self) -> usize {
        self.bolts.len()
    }

    pub fn foe_count(&self) -> usize {
        self.foes.len()
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0 || self.shield_t > 1.5
    }

    fn intact_colonists(&self) -> usize {
        self.cols
            .iter()
            .filter(|c| c.state != ColState::Lost)
            .count()
    }

    fn load_sector(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        self.px = WORLD_W * 0.5;
        self.py = 0.6;
        self.vx = 0.0;
        self.facing = 1.0;
        self.fire_cd = 0.0;
        self.shield_t = 1.2;
        self.bolts.clear();
        self.foes.clear();
        for (i, c) in self.cols.iter_mut().enumerate() {
            let x = wrap_x(6.0 + i as f32 * (WORLD_W / COLONISTS as f32));
            *c = Colonist {
                x,
                y: terrain_y(x) + 0.35,
                vy: 0.0,
                fall_peak: BASE_Y,
                dir: if i & 1 == 0 { 1.0 } else { -1.0 },
                state: ColState::Ground,
            };
        }
        let landers = 6 + usize::from(self.stage) * 3;
        for i in 0..landers {
            let fx = wrap_x(self.px + 11.0 + i as f32 * (WORLD_W / landers as f32));
            let fy = 1.4 + (self.rng.next_u64() % 30) as f32 * 0.12;
            let cd = 1.4 + (self.rng.next_u64() % 25) as f32 * 0.1;
            self.foes.push(Foe {
                kind: FoeKind::Lander,
                x: fx,
                y: fy.min(SKY_TOP - 0.6),
                vx: if i & 1 == 0 { 1.6 } else { -1.6 },
                vy: -0.55 - f32::from(self.stage) * 0.12,
                target_col: Some(i % COLONISTS),
                fire_cd: cd,
            });
        }
        let bombers = usize::from(self.stage) + 1;
        for i in 0..bombers {
            let fx = wrap_x(self.px + 18.0 + i as f32 * 13.0);
            self.foes.push(Foe {
                kind: FoeKind::Bomber,
                x: fx,
                y: 2.2 - (i as f32 % 3.0) * 1.1,
                vx: if i & 1 == 0 { 1.1 } else { -1.1 },
                vy: 0.5,
                target_col: None,
                fire_cd: 2.6,
            });
        }
        self.caption = self.world.defend_caption_start();
    }

    fn reset(&mut self) {
        self.score = 0;
        self.hulls = START_HULLS;
        self.game_over = false;
        self.victory = false;
        self.mut_t = 0.0;
        self.mut_cd = 0.0;
        self.flash_t = 0.0;
        self.sparks.clear();
        self.rings.clear();
        self.load_sector(0);
    }

    fn free_abducted(&mut self, col_idx: usize) {
        let c = &mut self.cols[col_idx];
        if c.state == ColState::Abducted {
            c.state = ColState::Falling;
            c.vy = 0.0;
            c.fall_peak = c.y;
        }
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
        let pos = [0.0, self.py, 0.25];
        match self.world.defend_mutator() {
            DefendMutator::CedarSmart => {
                self.mut_t = 2.6;
                self.shield_t = 2.6;
                let mut i = 0;
                while i < self.foes.len() {
                    let f = self.foes[i];
                    let dx = shortest_wrap_dx(self.px, f.x);
                    if dx.abs() <= HALF_VIEW {
                        if let Some(ci) = f.target_col {
                            self.free_abducted(ci);
                        }
                        self.score += match f.kind {
                            FoeKind::Lander => 150,
                            FoeKind::Mutant => 250,
                            FoeKind::Bomber => 200,
                        };
                        emit_sparks(
                            &mut self.sparks,
                            &mut self.rng,
                            self.reduced_motion,
                            MAX_SPARKS,
                            [dx, f.y, 0.2],
                            pal[1],
                            10,
                        );
                        self.foes.swap_remove(i);
                    } else {
                        i += 1;
                    }
                }
                self.bolts.retain(|b| !b.enemy);
                push_ring(&mut self.rings, pos, pal[0], MAX_RINGS, self.reduced_motion);
                self.flash_t = 0.22;
                self.caption = "Cedar Smart Bomb cleared the horizon!";
            }
            DefendMutator::SlagBeam => {
                self.mut_t = 3.8;
                push_ring(&mut self.rings, pos, pal[1], MAX_RINGS, self.reduced_motion);
                self.caption = "Slag Beam active — twin piercing rails!";
            }
            DefendMutator::PrismWarp => {
                self.mut_t = 3.6;
                self.shield_t = self.shield_t.max(1.8);
                push_ring(&mut self.rings, pos, pal[2], MAX_RINGS, self.reduced_motion);
                self.caption = "Prism Warp active — dual bi-beam and boost!";
            }
        }
        self.mut_cd = MUT_CD;
        audio.push(AudioCue::BoardOn as u8);
    }

    fn fire_blaster(&mut self, audio: &mut Vec<u8>) {
        if self.fire_cd > 0.0 || self.bolts.len() >= 40 {
            return;
        }
        let mut_kind = self.world.defend_mutator();
        let slag = self.mut_t > 0.0 && mut_kind == DefendMutator::SlagBeam;
        let prism = self.mut_t > 0.0 && mut_kind == DefendMutator::PrismWarp;
        self.fire_cd = if slag { 0.11 } else { 0.16 };
        let sp = 28.0;
        let emit = |bolts: &mut Vec<Bolt>, x: f32, y: f32, vx: f32, pierce: bool| {
            bolts.push(Bolt {
                x: wrap_x(x),
                y,
                vx,
                vy: 0.0,
                ttl: 0.65,
                enemy: false,
                pierce,
            });
        };
        if slag {
            emit(
                &mut self.bolts,
                self.px + self.facing * 0.8,
                self.py + 0.18,
                self.facing * sp,
                true,
            );
            emit(
                &mut self.bolts,
                self.px + self.facing * 0.8,
                self.py - 0.18,
                self.facing * sp,
                true,
            );
        } else {
            emit(
                &mut self.bolts,
                self.px + self.facing * 0.8,
                self.py,
                self.facing * sp,
                false,
            );
            if prism {
                emit(
                    &mut self.bolts,
                    self.px - self.facing * 0.8,
                    self.py,
                    -self.facing * sp,
                    false,
                );
            }
        }
        audio.push(AudioCue::Jump as u8);
    }

    fn lose_hull(&mut self, audio: &mut Vec<u8>) {
        if self.shield_t > 0.0 {
            return;
        }
        let pal = self.palette();
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [0.0, self.py, 0.2],
            pal[1],
            18,
        );
        push_ring(
            &mut self.rings,
            [0.0, self.py, 0.2],
            pal[1],
            MAX_RINGS,
            self.reduced_motion,
        );
        self.flash_t = 0.28;
        self.hulls -= 1;
        self.shield_t = 2.0;
        for c in &mut self.cols {
            if c.state == ColState::Carried {
                c.state = ColState::Falling;
                c.fall_peak = c.y;
                c.vy = 0.0;
            }
        }
        audio.push(AudioCue::Crash as u8);
        if self.hulls <= 0 {
            self.game_over = true;
            self.caption = "All hulls lost! Press R to restart.";
        } else {
            self.caption = "Hull breached! Aegis shield engaged.";
        }
    }
}

impl<W: WorldPack> FlagshipGame for DefendGame<W> {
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
            self.hulls = START_HULLS;
            self.load_sector(next);
            return;
        }
        if self.game_over || self.victory {
            return;
        }
        if (rising & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }

        let boost = if self.mut_t > 0.0 && self.world.defend_mutator() == DefendMutator::PrismWarp {
            1.45
        } else {
            1.0
        };
        let mut ax = 0.0f32;
        if (input.actions & IN_LEFT) != 0 {
            ax = -1.0;
            self.facing = -1.0;
        } else if (input.actions & IN_RIGHT) != 0 {
            ax = 1.0;
            self.facing = 1.0;
        }
        self.vx = (self.vx + ax * 28.0 * dt) * (1.0 - 2.4 * dt).max(0.0);
        self.vx = self.vx.clamp(-14.5 * boost, 14.5 * boost);
        self.px = wrap_x(self.px + self.vx * dt);
        let vy = if (input.actions & IN_JUMP) != 0 {
            7.2
        } else if (input.actions & IN_ROLL) != 0 {
            -7.2
        } else {
            0.0
        };
        let floor = terrain_y(self.px) + 0.6;
        self.py = (self.py + vy * dt).clamp(floor, SKY_TOP - 0.65);

        if (input.actions & IN_SWAP) != 0 {
            self.fire_blaster(audio);
        }

        // Update colonists.
        for c in &mut self.cols {
            let gy = terrain_y(c.x) + 0.35;
            match c.state {
                ColState::Ground => {
                    c.x = wrap_x(c.x + c.dir * 0.7 * dt);
                    c.y = terrain_y(c.x) + 0.35;
                }
                ColState::Falling => {
                    c.vy -= 4.2 * dt;
                    c.y += c.vy * dt;
                    let dx = shortest_wrap_dx(self.px, c.x);
                    if dx.abs() < 0.85 && (c.y - self.py).abs() < 0.85 {
                        c.state = ColState::Carried;
                        self.score += 500;
                        self.caption = "Colonist caught mid-air! (+500) Set down gently.";
                        audio.push(AudioCue::Pickup as u8);
                    } else if c.y <= gy {
                        if c.fall_peak - gy > 2.4 {
                            c.state = ColState::Lost;
                            self.caption = "Colonist lost on impact!";
                        } else {
                            c.state = ColState::Ground;
                            c.y = gy;
                            self.score += 250;
                        }
                    }
                }
                ColState::Carried => {
                    c.x = self.px;
                    c.y = self.py - 0.62;
                    if c.y <= terrain_y(c.x) + 0.55 {
                        c.state = ColState::Ground;
                        c.y = terrain_y(c.x) + 0.35;
                        self.score += 500;
                        self.caption = "Colonist returned safely! (+500)";
                        audio.push(AudioCue::StageClear as u8);
                    }
                }
                ColState::Abducted | ColState::Lost => {}
            }
        }

        // Update bolts and resolve hits.
        let pal = self.palette();
        let mut bi = 0;
        let mut hull_hit = false;
        while bi < self.bolts.len() {
            self.bolts[bi].x = wrap_x(self.bolts[bi].x + self.bolts[bi].vx * dt);
            self.bolts[bi].y += self.bolts[bi].vy * dt;
            self.bolts[bi].ttl -= dt;
            let b = self.bolts[bi];
            if b.ttl <= 0.0 || b.y > SKY_TOP + 0.5 || b.y < BASE_Y - 1.0 {
                self.bolts.swap_remove(bi);
                continue;
            }
            if b.enemy {
                let dx = shortest_wrap_dx(self.px, b.x);
                if dx.abs() < 0.68 && (b.y - self.py).abs() < 0.48 {
                    hull_hit = true;
                    self.bolts.swap_remove(bi);
                    continue;
                }
                bi += 1;
                continue;
            }
            let mut hit = false;
            let mut fi = 0;
            while fi < self.foes.len() {
                let f = self.foes[fi];
                let dx = shortest_wrap_dx(b.x, f.x);
                if dx.abs() < 0.72 && (b.y - f.y).abs() < 0.65 {
                    hit = true;
                    if let Some(ci) = f.target_col {
                        self.free_abducted(ci);
                    }
                    self.score += match f.kind {
                        FoeKind::Lander => 150,
                        FoeKind::Mutant => 250,
                        FoeKind::Bomber => 200,
                    };
                    let rx = shortest_wrap_dx(self.px, f.x);
                    emit_sparks(
                        &mut self.sparks,
                        &mut self.rng,
                        self.reduced_motion,
                        MAX_SPARKS,
                        [rx, f.y, 0.2],
                        pal[1],
                        10,
                    );
                    self.foes.swap_remove(fi);
                    audio.push(AudioCue::SpecialBlast as u8);
                    if !b.pierce {
                        break;
                    }
                } else {
                    fi += 1;
                }
            }
            if hit && !b.pierce {
                self.bolts.swap_remove(bi);
            } else {
                bi += 1;
            }
        }

        // Update foes.
        for fi in 0..self.foes.len() {
            let mut f = self.foes[fi];
            match f.kind {
                FoeKind::Lander => {
                    if let Some(ci) = f.target_col {
                        let c = self.cols[ci];
                        if c.state == ColState::Abducted {
                            f.y += 1.45 * dt;
                            self.cols[ci].x = f.x;
                            self.cols[ci].y = f.y - 0.65;
                            if f.y >= SKY_TOP - 0.3 {
                                self.cols[ci].state = ColState::Lost;
                                f.target_col = None;
                                f.kind = FoeKind::Mutant;
                                self.caption = "Colonist lost — Mutant spawned!";
                            }
                        } else if c.state == ColState::Ground {
                            let dx = shortest_wrap_dx(f.x, c.x);
                            f.x = wrap_x(f.x + dx.signum() * 1.9 * dt);
                            let gy = terrain_y(c.x) + 0.95;
                            let dy = gy - f.y;
                            f.y += dy.signum() * 1.4 * dt;
                            if dx.abs() < 0.5 && (f.y - gy).abs() < 0.45 {
                                self.cols[ci].state = ColState::Abducted;
                            }
                        } else {
                            f.target_col = None;
                            f.x = wrap_x(f.x + f.vx * dt);
                            f.y = (f.y + f.vy * dt).clamp(terrain_y(f.x) + 1.2, SKY_TOP - 0.6);
                        }
                    } else {
                        f.x = wrap_x(f.x + f.vx * dt);
                        f.y = (f.y + (self.time_s * 1.3 + fi as f32).sin() * 0.8 * dt)
                            .clamp(terrain_y(f.x) + 1.2, SKY_TOP - 0.6);
                    }
                }
                FoeKind::Mutant => {
                    let dx = shortest_wrap_dx(f.x, self.px);
                    let dy = self.py - f.y;
                    f.x = wrap_x(f.x + dx.signum() * (4.6 + f32::from(self.stage) * 0.6) * dt);
                    f.y = (f.y + (dy.signum() * 2.2 + (self.time_s * 7.0).sin() * 2.4) * dt)
                        .clamp(terrain_y(f.x) + 0.9, SKY_TOP - 0.5);
                }
                FoeKind::Bomber => {
                    f.x = wrap_x(f.x + f.vx * dt);
                    f.y = (f.y + (self.time_s * 1.8 + fi as f32).sin() * 1.2 * dt)
                        .clamp(terrain_y(f.x) + 1.5, SKY_TOP - 0.7);
                }
            }
            f.fire_cd -= dt;
            let pdx = shortest_wrap_dx(self.px, f.x);
            if f.fire_cd <= 0.0 && pdx.abs() < HALF_VIEW && self.bolts.len() < 46 {
                f.fire_cd = if f.kind == FoeKind::Mutant { 1.4 } else { 2.8 };
                let dy = self.py - f.y;
                let len = pdx.hypot(dy).max(0.5);
                self.bolts.push(Bolt {
                    x: f.x,
                    y: f.y,
                    vx: (-pdx / len) * 6.8,
                    vy: (dy / len) * 6.8,
                    ttl: 2.2,
                    enemy: true,
                    pierce: false,
                });
            }
            if pdx.abs() < 0.72 && (f.y - self.py).abs() < 0.58 {
                hull_hit = true;
            }
            self.foes[fi] = f;
        }

        if hull_hit {
            self.lose_hull(audio);
            return;
        }
        if self.foes.is_empty() {
            self.score += self.intact_colonists() as i64 * 100;
            audio.push(AudioCue::StageClear as u8);
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "All 3 Sectors defended! Press R to replay.";
            } else {
                self.load_sector(self.stage + 1);
                self.caption = "Sector secured! Intact colonists awarded bonus.";
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.palette();
        frame.clear();
        frame.setup_top(self.time_s, 0.34, [0.0, 1.0, 18.8], [0.0, 0.1, 0.0], 0.52);
        frame.set_env(
            [0.03, 0.04, 0.10],
            0.012,
            [0.95, 0.92, 1.0],
            [0.2, 0.9, 0.45],
            0.12,
        );
        frame.set_fx(self.reduced_motion, self.flash_t, false);
        frame.ortho_light(
            [-14.0, 14.0, -7.0, 7.0, 1.0, 32.0],
            [2.0, 7.0, 14.0],
            [0.0, 0.0, 0.0],
        );
        frame.push_light([0.0, self.py, 2.8], 8.0, pal[0], 1.6);

        // Wrap-around neon mountain horizon facets.
        for s in -14..=14 {
            let sx = s as f32 * 0.95;
            let hy = terrain_y(self.px + sx);
            let h = (hy - (BASE_Y - 1.5)).max(0.4);
            frame.mat_trs(
                MeshId::BevelCube,
                [sx, BASE_Y - 1.5 + h * 0.5, -0.35],
                [0.92, h, 0.65],
                [0.14, 0.24, 0.42],
                0.24,
                MAT_BRUSHED_STEEL,
            );
        }
        // Upper-sky 3D minimap scanner strip.
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, SKY_TOP + 0.65, 0.1],
            [11.2, 1.05, 0.14],
            [0.025, 0.036, 0.065],
            0.0,
            MAT_CARBON,
        );
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, SKY_TOP + 0.65, 0.25],
            [0.18, 0.18, 0.12],
            pal[0],
            1.6,
            MAT_ENERGY,
        );
        for c in &self.cols {
            if c.state == ColState::Lost {
                continue;
            }
            let dx = shortest_wrap_dx(self.px, c.x);
            let mx = (dx / (WORLD_W * 0.5)) * 5.2;
            frame.mat_trs(
                MeshId::Orb,
                [mx, SKY_TOP + 0.26, 0.24],
                [0.11; 3],
                pal[3],
                1.2,
                MAT_ENERGY,
            );
            if dx.abs() <= HALF_VIEW {
                frame.mat_trs(
                    MeshId::CapsuleLimb,
                    [dx, c.y, 0.22],
                    [0.2, 0.46, 0.2],
                    pal[3],
                    0.9,
                    MAT_LACQUER,
                );
            }
        }
        for f in &self.foes {
            let dx = shortest_wrap_dx(self.px, f.x);
            let mx = (dx / (WORLD_W * 0.5)) * 5.2;
            let my = SKY_TOP + 0.65 + (f.y / SKY_TOP) * 0.42;
            let rgb = match f.kind {
                FoeKind::Lander => pal[2],
                FoeKind::Mutant => pal[1],
                FoeKind::Bomber => [0.95, 0.9, 0.3],
            };
            frame.mat_trs(MeshId::Orb, [mx, my, 0.25], [0.12; 3], rgb, 1.3, MAT_ENERGY);
            if dx.abs() <= HALF_VIEW {
                let mesh = match f.kind {
                    FoeKind::Lander => MeshId::Turret,
                    FoeKind::Mutant => MeshId::StarFacet,
                    FoeKind::Bomber => MeshId::OctaGem,
                };
                frame.mat_trs(mesh, [dx, f.y, 0.28], [0.46; 3], rgb, 1.05, MAT_CHROME);
            }
        }
        for b in &self.bolts {
            let dx = shortest_wrap_dx(self.px, b.x);
            if dx.abs() <= HALF_VIEW {
                let sx = if b.enemy {
                    0.2
                } else if b.pierce {
                    1.4
                } else {
                    0.85
                };
                let rgb = if b.enemy { pal[1] } else { [1.0, 0.96, 0.42] };
                frame.mat_trs(
                    MeshId::CapsuleLimb,
                    [dx, b.y, 0.3],
                    [sx, 0.14, 0.14],
                    rgb,
                    2.0,
                    MAT_ENERGY,
                );
            }
        }
        // Player Defender interceptor + nose beam.
        frame.mat_trs(
            MeshId::Starfighter,
            [0.0, self.py, 0.32],
            [0.62, 0.34, 0.34],
            pal[0],
            0.85,
            MAT_LACQUER,
        );
        frame.mat_trs(
            MeshId::CapsuleLimb,
            [self.facing * 0.65, self.py, 0.32],
            [0.55, 0.1, 0.1],
            [0.9, 1.0, 1.0],
            1.7,
            MAT_ENERGY,
        );
        if self.shield_t > 0.0 || self.mut_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                [0.0, self.py, 0.34],
                [0.92, 0.62, 0.16],
                pal[0],
                1.5,
                MAT_ENERGY,
            );
        }
        frame.emit_rings(&self.rings, 0.35, 0.34, 1.8);
        frame.emit_streaks(&self.sparks, 0.08, 0.42, 1.4);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [
            self.game_over,
            self.victory,
            self.mut_t > 0.0,
            self.shield_t > 0.0,
        ];
        let ex = format!(
            "Sector {}/{MAX_STAGE} | Foes {} | Colonists {}",
            self.stage + 1,
            self.foes.len(),
            self.intact_colonists()
        );
        HudSnapshot::make(
            self.world.defend_title(),
            self.utc_day,
            self.score,
            ("Hulls", i64::from(self.hulls)),
            ("Colonists", self.intact_colonists() as i64),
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
