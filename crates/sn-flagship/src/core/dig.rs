//! Pure-Rust 3D Neon Subterranean Dig / Tunneler (`gid = 26`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{DigMutator, FlagshipGame, WorldPack};

const COLS: usize = 13;
const ROWS: usize = 14;
const CELL: f32 = 1.0;
const HALF_W: f32 = (COLS as f32) * CELL * 0.5;
const TOP_Y: f32 = (ROWS as f32) * CELL * 0.5;
const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const MAX_SPARKS: usize = 72;
const MAX_RINGS: usize = 14;
const MUT_CD: f32 = 8.0;

#[inline]
fn cell_x(col: usize) -> f32 {
    -HALF_W + (col as f32 + 0.5) * CELL
}

#[inline]
fn cell_y(row: usize) -> f32 {
    TOP_Y - (row as f32 + 0.5) * CELL
}

#[inline]
fn idx(col: usize, row: usize) -> usize {
    row * COLS + col
}

#[inline]
fn pos_to_col(x: f32) -> usize {
    ((x + HALF_W) / CELL).floor().clamp(0.0, (COLS - 1) as f32) as usize
}

#[inline]
fn pos_to_row(y: f32) -> usize {
    ((TOP_Y - y) / CELL).floor().clamp(0.0, (ROWS - 1) as f32) as usize
}

fn crush_bonus(n: u32) -> i64 {
    match n {
        0 => 0,
        1 => 1_000,
        2 => 2_500,
        3 => 4_000,
        _ => 6_000,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FoeKind {
    Pooka,
    Fygar,
}

#[derive(Clone, Copy)]
struct Foe {
    kind: FoeKind,
    x: f32,
    y: f32,
    dir: (f32, f32),
    inflate: u8,
    deflate_t: f32,
    stun_t: f32,
    ghost_t: f32,
    ghost: bool,
    flame_t: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum BoulderState {
    Idle,
    Wobble(f32),
    Falling(u32),
}

#[derive(Clone, Copy)]
struct Boulder {
    col: usize,
    y: f32,
    state: BoulderState,
}

/// Deterministic pure-Rust 3D Neon Subterranean Dig simulation.
pub struct DigGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    stage: u8,
    score: i64,
    lives: i32,
    px: f32,
    py: f32,
    facing: (i32, i32),
    pump_t: f32,
    pump_cd: f32,
    carved: [bool; COLS * ROWS],
    foes: Vec<Foe>,
    boulders: Vec<Boulder>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
    mut_t: f32,
    mut_cd: f32,
    prev_actions: u32,
    time_s: f32,
    flash_t: f32,
    cvd_safe: bool,
    reduced_motion: bool,
    game_over: bool,
    victory: bool,
    caption: &'static str,
}

impl<W: WorldPack> DigGame<W> {
    pub fn new(world: W, utc_day: u32, start_stage: u8, flags: u32) -> Self {
        let stage = start_stage.min(MAX_STAGE - 1);
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(u64::from(utc_day).wrapping_mul(0x9E37_79B9) ^ 0x4449_475F),
            stage,
            score: 0,
            lives: START_LIVES,
            px: cell_x(COLS / 2),
            py: cell_y(0),
            facing: (1, 0),
            pump_t: 0.0,
            pump_cd: 0.0,
            carved: [false; COLS * ROWS],
            foes: Vec::with_capacity(12),
            boulders: Vec::with_capacity(6),
            sparks: Vec::with_capacity(MAX_SPARKS),
            rings: Vec::with_capacity(MAX_RINGS),
            mut_t: 0.0,
            mut_cd: 0.0,
            prev_actions: 0,
            time_s: 0.0,
            flash_t: 0.0,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            game_over: false,
            victory: false,
            caption: world.dig_caption_start(),
        };
        g.load_sector(stage);
        g
    }

    pub fn foe_count(&self) -> usize {
        self.foes.len()
    }

    pub fn pumping(&self) -> bool {
        self.pump_t > 0.0
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0
    }

    fn load_sector(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        self.carved = [false; COLS * ROWS];
        // Open sky row 0 and central entry shaft.
        for c in 0..COLS {
            self.carved[idx(c, 0)] = true;
        }
        for r in 0..=6 {
            self.carved[idx(COLS / 2, r)] = true;
        }
        self.px = cell_x(COLS / 2);
        self.py = cell_y(6);
        self.facing = (1, 0);
        self.pump_t = 0.0;
        self.pump_cd = 0.0;
        self.foes.clear();
        self.boulders.clear();

        // Carve monster pockets and spawn Pookas/Fygars.
        let pocket_defs = [
            (2usize, 4usize, true, FoeKind::Pooka),
            (9usize, 5usize, false, FoeKind::Fygar),
            (3usize, 10usize, false, FoeKind::Fygar),
            (9usize, 11usize, true, FoeKind::Pooka),
            (6usize, 12usize, true, FoeKind::Fygar),
        ];
        let count = (3 + usize::from(self.stage)).min(pocket_defs.len());
        for &(pc, pr, horiz, kind) in pocket_defs.iter().take(count) {
            if horiz {
                for dc in 0..3 {
                    let c = (pc + dc).min(COLS - 1);
                    self.carved[idx(c, pr)] = true;
                }
            } else {
                for dr in 0..3 {
                    let r = (pr + dr).min(ROWS - 1);
                    self.carved[idx(pc, r)] = true;
                }
            }
            self.foes.push(Foe {
                kind,
                x: cell_x(pc),
                y: cell_y(pr),
                dir: if horiz { (1.0, 0.0) } else { (0.0, -1.0) },
                inflate: 0,
                deflate_t: 0.0,
                stun_t: 0.0,
                ghost_t: 7.0 + (self.rng.next_u64() % 5) as f32,
                ghost: false,
                flame_t: 0.0,
            });
        }

        // Place boulders in solid dirt above mid strata.
        let rock_coords = [(2usize, 2usize), (10usize, 3usize), (5usize, 8usize)];
        let rock_n = (2 + usize::from(self.stage)).min(rock_coords.len());
        for &(rc, rr) in rock_coords.iter().take(rock_n) {
            self.boulders.push(Boulder {
                col: rc,
                y: cell_y(rr),
                state: BoulderState::Idle,
            });
        }
        self.caption = self.world.dig_caption_start();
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
        self.load_sector(0);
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
        let pos = [self.px, self.py, 0.0];
        match self.world.dig_mutator() {
            DigMutator::CedarSeismic => {
                self.mut_t = 3.0;
                for f in &mut self.foes {
                    f.stun_t = 3.0;
                }
                for b in &mut self.boulders {
                    if b.state == BoulderState::Idle {
                        b.state = BoulderState::Wobble(0.45);
                    }
                }
                push_ring(&mut self.rings, pos, pal[2], MAX_RINGS, self.reduced_motion);
                self.caption = "Cedar Seismic stunned foes and loosened boulders!";
            }
            DigMutator::SlagDrill => {
                self.mut_t = 3.6;
                push_ring(&mut self.rings, pos, pal[1], MAX_RINGS, self.reduced_motion);
                self.caption = "Slag Drill active — turbo carve and instant pop!";
            }
            DigMutator::PrismPulse => {
                self.mut_t = 3.8;
                push_ring(&mut self.rings, pos, pal[0], MAX_RINGS, self.reduced_motion);
                self.caption = "Prism Pulse active — 4-way harpoon engaged!";
            }
        }
        self.mut_cd = MUT_CD;
        audio.push(AudioCue::BoardOn as u8);
    }

    fn fire_pump(&mut self, audio: &mut Vec<u8>) {
        if self.pump_cd > 0.0 {
            return;
        }
        self.pump_t = 0.22;
        self.pump_cd = 0.24;
        let pal = self.palette();
        let omni = self.mut_t > 0.0 && self.world.dig_mutator() == DigMutator::PrismPulse;
        let instant = self.mut_t > 0.0 && self.world.dig_mutator() == DigMutator::SlagDrill;
        let dirs: &[(i32, i32)] = if omni {
            &[(1, 0), (-1, 0), (0, 1), (0, -1)]
        } else {
            std::slice::from_ref(&self.facing)
        };
        let reach = 2.45;
        let mut i = 0;
        let mut hit_any = false;
        while i < self.foes.len() {
            let f = self.foes[i];
            let dx = f.x - self.px;
            let dy = f.y - self.py;
            let in_beam = dirs.iter().any(|&(fx, fy)| {
                let along = dx * fx as f32 + dy * fy as f32;
                let perp = (dx * fy as f32 - dy * fx as f32).abs();
                along > 0.0 && along <= reach && perp <= 0.68
            });
            if in_beam {
                hit_any = true;
                self.foes[i].inflate =
                    self.foes[i]
                        .inflate
                        .saturating_add(if instant { 3 } else { 1 });
                self.foes[i].deflate_t = 1.65;
                self.foes[i].stun_t = 0.9;
                if self.foes[i].inflate >= 3 {
                    let row = pos_to_row(f.y);
                    let tier = 200 + ((row * 4) / ROWS) as i64 * 100;
                    let kind_mul = if f.kind == FoeKind::Fygar { 2 } else { 1 };
                    self.score += tier * kind_mul;
                    emit_sparks(
                        &mut self.sparks,
                        &mut self.rng,
                        self.reduced_motion,
                        MAX_SPARKS,
                        [f.x, f.y, 0.2],
                        pal[1],
                        14,
                    );
                    push_ring(
                        &mut self.rings,
                        [f.x, f.y, 0.2],
                        pal[0],
                        MAX_RINGS,
                        self.reduced_motion,
                    );
                    self.foes.swap_remove(i);
                    audio.push(AudioCue::SpecialBlast as u8);
                    continue;
                }
                audio.push(AudioCue::GemMatch as u8);
            }
            i += 1;
        }
        if !hit_any {
            audio.push(AudioCue::Jump as u8);
        }
    }

    fn lose_life(&mut self, audio: &mut Vec<u8>) {
        let pal = self.palette();
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [self.px, self.py, 0.2],
            pal[1],
            18,
        );
        push_ring(
            &mut self.rings,
            [self.px, self.py, 0.2],
            pal[1],
            MAX_RINGS,
            self.reduced_motion,
        );
        self.flash_t = 0.25;
        self.lives -= 1;
        audio.push(AudioCue::Crash as u8);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Driller lost! Press R to restart.";
        } else {
            self.px = cell_x(COLS / 2);
            self.py = cell_y(0);
            self.caption = "Hit! Respawned at surface.";
        }
    }
}

impl<W: WorldPack> FlagshipGame for DigGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        self.flash_t = (self.flash_t - dt).max(0.0);
        self.pump_t = (self.pump_t - dt).max(0.0);
        self.pump_cd = (self.pump_cd - dt).max(0.0);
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
            self.load_sector(next);
            return;
        }
        if self.game_over || self.victory {
            return;
        }
        if (rising & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }

        // Player movement and tunnel carving.
        let mut mx = 0.0f32;
        let mut my = 0.0f32;
        if (input.actions & IN_LEFT) != 0 {
            mx = -1.0;
            self.facing = (-1, 0);
        } else if (input.actions & IN_RIGHT) != 0 {
            mx = 1.0;
            self.facing = (1, 0);
        } else if (input.actions & IN_JUMP) != 0 {
            my = 1.0;
            self.facing = (0, 1);
        } else if (input.actions & IN_ROLL) != 0 {
            my = -1.0;
            self.facing = (0, -1);
        }
        let turbo = self.mut_t > 0.0 && self.world.dig_mutator() == DigMutator::SlagDrill;
        let speed = if turbo { 5.8 } else { 3.7 };
        self.px = (self.px + mx * speed * dt).clamp(-HALF_W + 0.45, HALF_W - 0.45);
        self.py = (self.py + my * speed * dt).clamp(-TOP_Y + 0.45, TOP_Y - 0.45);
        let pcol = pos_to_col(self.px);
        let prow = pos_to_row(self.py);
        if !self.carved[idx(pcol, prow)] {
            self.carved[idx(pcol, prow)] = true;
            self.score += 10;
        }

        if (input.actions & IN_SWAP) != 0 {
            self.fire_pump(audio);
        }

        // Step boulders.
        let pal = self.palette();
        let mut bi = 0;
        let mut hit_player = false;
        while bi < self.boulders.len() {
            let mut drop_done = false;
            match self.boulders[bi].state {
                BoulderState::Idle => {
                    let row = pos_to_row(self.boulders[bi].y);
                    if row + 1 < ROWS && self.carved[idx(self.boulders[bi].col, row + 1)] {
                        self.boulders[bi].state = BoulderState::Wobble(0.65);
                    }
                }
                BoulderState::Wobble(t) => {
                    if t <= dt {
                        self.boulders[bi].state = BoulderState::Falling(0);
                    } else {
                        self.boulders[bi].state = BoulderState::Wobble(t - dt);
                    }
                }
                BoulderState::Falling(mut crushed) => {
                    self.boulders[bi].y -= 6.8 * dt;
                    let bx = cell_x(self.boulders[bi].col);
                    let by = self.boulders[bi].y;
                    let row = pos_to_row(by);
                    self.carved[idx(self.boulders[bi].col, row)] = true;
                    let mut fi = 0;
                    while fi < self.foes.len() {
                        if (self.foes[fi].x - bx).abs() < 0.72
                            && (self.foes[fi].y - by).abs() < 0.72
                        {
                            crushed += 1;
                            self.foes.swap_remove(fi);
                        } else {
                            fi += 1;
                        }
                    }
                    if (self.px - bx).abs() < 0.62 && (self.py - by).abs() < 0.62 {
                        hit_player = true;
                    }
                    if row + 1 >= ROWS || !self.carved[idx(self.boulders[bi].col, row + 1)] {
                        self.score += crush_bonus(crushed);
                        emit_sparks(
                            &mut self.sparks,
                            &mut self.rng,
                            self.reduced_motion,
                            MAX_SPARKS,
                            [bx, by, 0.2],
                            pal[3],
                            12,
                        );
                        push_ring(
                            &mut self.rings,
                            [bx, by, 0.2],
                            pal[2],
                            MAX_RINGS,
                            self.reduced_motion,
                        );
                        drop_done = true;
                    } else {
                        self.boulders[bi].state = BoulderState::Falling(crushed);
                    }
                }
            }
            if drop_done {
                self.boulders.swap_remove(bi);
            } else {
                bi += 1;
            }
        }

        // Step foes.
        for f in &mut self.foes {
            f.stun_t = (f.stun_t - dt).max(0.0);
            f.flame_t = (f.flame_t - dt).max(0.0);
            if f.inflate > 0 {
                f.deflate_t -= dt;
                if f.deflate_t <= 0.0 {
                    f.inflate -= 1;
                    f.deflate_t = 1.25;
                }
                continue;
            }
            if f.stun_t > 0.0 {
                continue;
            }
            f.ghost_t -= dt;
            if f.ghost_t <= 0.0 {
                f.ghost = !f.ghost;
                f.ghost_t = if f.ghost { 3.2 } else { 7.5 };
            }
            let sp = 1.75 + f32::from(self.stage) * 0.28;
            if f.ghost {
                let dx = self.px - f.x;
                let dy = self.py - f.y;
                let d = (dx * dx + dy * dy).sqrt().max(0.01);
                f.x += (dx / d) * sp * 0.72 * dt;
                f.y += (dy / d) * sp * 0.72 * dt;
            } else {
                let nx = (f.x + f.dir.0 * sp * dt).clamp(-HALF_W + 0.45, HALF_W - 0.45);
                let ny = (f.y + f.dir.1 * sp * dt).clamp(-TOP_Y + 0.45, TOP_Y - 0.45);
                if self.carved[idx(pos_to_col(nx), pos_to_row(ny))] {
                    f.x = nx;
                    f.y = ny;
                } else {
                    f.dir = (-f.dir.0, -f.dir.1);
                }
                if f.kind == FoeKind::Fygar && (f.y - self.py).abs() < 0.55 && f.flame_t <= 0.0 {
                    f.flame_t = 0.65;
                }
            }
            if (f.x - self.px).abs() < 0.62 && (f.y - self.py).abs() < 0.62 {
                hit_player = true;
            }
            if f.flame_t > 0.25 && (f.y - self.py).abs() < 0.48 && (f.x - self.px).abs() < 1.85 {
                hit_player = true;
            }
        }

        if hit_player {
            self.lose_life(audio);
            return;
        }

        if self.foes.is_empty() {
            self.score += 500 * i64::from(self.stage + 1);
            audio.push(AudioCue::StageClear as u8);
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "All 3 Strata cleared! Press R to replay.";
            } else {
                self.load_sector(self.stage + 1);
                self.caption = "Strata cleared! Descending deeper.";
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.palette();
        frame.clear();
        frame.setup_top(self.time_s, 2.0, [0.0, 3.4, 18.4], [0.0, -0.6, 0.0], 0.70);
        frame.set_env(
            [0.014, 0.018, 0.032],
            0.015,
            [0.85, 0.90, 1.0],
            [0.2, 0.88, 0.4],
            0.14,
        );
        frame.set_fx(self.reduced_motion, self.flash_t, false);
        frame.ortho_light(
            [-9.5, 9.5, -9.5, 9.5, 1.0, 32.0],
            [3.0, 7.0, 14.0],
            [0.0, 0.0, 0.0],
        );
        frame.push_light([self.px, self.py, 2.2], 8.5, pal[0], 2.3);
        for f in self.foes.iter().take(3) {
            let fc = if f.ghost {
                [0.92, 0.94, 1.0]
            } else if f.kind == FoeKind::Fygar {
                pal[2]
            } else {
                pal[1]
            };
            frame.push_light([f.x, f.y, 1.8], 6.2, fc, 1.65);
        }

        // Dark obsidian backwall (vertical BevelCube, not horizontal Slab).
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, 0.0, -0.68],
            [COLS as f32 + 0.8, ROWS as f32 + 0.8, 0.24],
            [0.012, 0.016, 0.026],
            0.0,
            MAT_LACQUER,
        );
        // Volcanic obsidian-basalt strata blocks with glowing mineral veins.
        for r in 1..ROWS {
            let band = ((r - 1) * 4) / (ROWS - 1);
            let vein = pal[band.min(3)];
            for c in 0..COLS {
                if !self.carved[idx(c, r)] {
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [cell_x(c), cell_y(r), 0.0],
                        [0.98, 0.98, 0.72],
                        [0.022, 0.028, 0.044],
                        0.0,
                        MAT_LACQUER,
                    );
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [cell_x(c), cell_y(r), 0.37],
                        [0.82, 0.08, 0.05],
                        vein,
                        0.78,
                        MAT_ENERGY,
                    );
                }
            }
        }
        // Boulders.
        for b in &self.boulders {
            let shake = if let BoulderState::Wobble(_) = b.state {
                (self.time_s * 42.0).sin() * 0.07
            } else {
                0.0
            };
            frame.mat_trs(
                MeshId::OctaGem,
                [cell_x(b.col) + shake, b.y, 0.22],
                [0.44, 0.44, 0.44],
                [0.64, 0.68, 0.74],
                0.15,
                MAT_CHROME,
            );
        }
        // Foes.
        for f in &self.foes {
            let s = 0.46 + f32::from(f.inflate) * 0.12;
            let rgb = if f.ghost {
                [0.92, 0.94, 1.0]
            } else if f.kind == FoeKind::Fygar {
                pal[2]
            } else {
                pal[1]
            };
            frame.mat_trs(
                if f.kind == FoeKind::Fygar {
                    MeshId::HexPrismGem
                } else {
                    MeshId::Orb
                },
                [f.x, f.y, 0.26],
                [s; 3],
                [0.028, 0.036, 0.056],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::Orb,
                [f.x, f.y, 0.26 + s * 0.45],
                [s * 0.56; 3],
                rgb,
                if f.inflate > 0 { 1.6 } else { 1.15 },
                MAT_ENERGY,
            );
            if f.flame_t > 0.25 {
                frame.mat_trs(
                    MeshId::CapsuleLimb,
                    [f.x + f.dir.0.signum() * 0.95, f.y, 0.28],
                    [1.2, 0.22, 0.22],
                    [1.0, 0.65, 0.18],
                    1.9,
                    MAT_ENERGY,
                );
            }
        }
        // Player Light-Driller rig & harpoon beam.
        frame.mat_trs(
            MeshId::Turret,
            [self.px, self.py, 0.28],
            [0.54, 0.54, 0.46],
            [0.024, 0.032, 0.050],
            0.0,
            MAT_LACQUER,
        );
        frame.mat_trs(
            MeshId::Orb,
            [self.px, self.py, 0.52],
            [0.24, 0.24, 0.24],
            pal[0],
            1.45,
            MAT_ENERGY,
        );
        if self.pump_t > 0.0 {
            let omni = self.mut_t > 0.0 && self.world.dig_mutator() == DigMutator::PrismPulse;
            let dirs: &[(i32, i32)] = if omni {
                &[(1, 0), (-1, 0), (0, 1), (0, -1)]
            } else {
                std::slice::from_ref(&self.facing)
            };
            for &(fx, fy) in dirs {
                frame.mat_trs(
                    MeshId::CapsuleLimb,
                    [self.px + fx as f32 * 1.15, self.py + fy as f32 * 1.15, 0.3],
                    [
                        if fx != 0 { 1.9 } else { 0.12 },
                        if fy != 0 { 1.9 } else { 0.12 },
                        0.12,
                    ],
                    [1.0, 0.96, 0.4],
                    2.0,
                    MAT_ENERGY,
                );
            }
        }
        if self.mut_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                [self.px, self.py, 0.32],
                [0.85, 0.85, 0.14],
                pal[2],
                1.45,
                MAT_ENERGY,
            );
        }
        frame.emit_rings(&self.rings, 0.35, 0.32, 1.8);
        frame.emit_streaks(&self.sparks, 0.08, 0.42, 1.4);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [
            self.game_over,
            self.victory,
            self.mut_t > 0.0,
            self.pump_t > 0.0,
        ];
        let ex = format!(
            "Sector {}/{MAX_STAGE} | Foes {} | Lives {}",
            self.stage + 1,
            self.foes.len(),
            self.lives
        );
        HudSnapshot::make(
            self.world.dig_title(),
            self.utc_day,
            self.score,
            ("Sector", i64::from(self.stage + 1)),
            ("Foes", self.foes.len() as i64),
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
            self.pump_t > 0.0,
        )
    }
}
