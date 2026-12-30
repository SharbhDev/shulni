//! Pure-Rust 3D Neon Territory Slice (`gid = 31`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, SliceMutator, WorldPack};

const GRID_W: usize = 24;
const GRID_H: usize = 14;
const CELLS: usize = GRID_W * GRID_H;
const INTERIOR_TOTAL: u32 = ((GRID_W - 2) * (GRID_H - 2)) as u32;
const TARGET_PCT: u32 = 75;
const CELL_SZ: f32 = 0.84;
const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const MAX_FX_SPARKS: usize = 72;
const MAX_RINGS: usize = 14;
const MUT_CD: f32 = 9.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cell {
    Open,
    Claimed,
    Trail,
}

#[derive(Clone, Copy)]
struct Sparx {
    idx: usize,
    cw: bool,
}

#[inline]
fn cell_idx(x: usize, y: usize) -> usize {
    y * GRID_W + x
}

#[inline]
fn world_xy(x: f32, y: f32) -> (f32, f32) {
    let wx = (x - (GRID_W - 1) as f32 * 0.5) * CELL_SZ;
    let wy = (y - (GRID_H - 1) as f32 * 0.5) * CELL_SZ;
    (wx, wy)
}

#[inline]
fn perimeter_len() -> usize {
    2 * (GRID_W - 1) + 2 * (GRID_H - 1)
}

fn perimeter_xy(idx: usize) -> (usize, usize) {
    let p = perimeter_len();
    let i = idx % p;
    let w1 = GRID_W - 1;
    let h1 = GRID_H - 1;
    if i < w1 {
        (i, h1)
    } else if i < w1 + h1 {
        (w1, h1 - (i - w1))
    } else if i < 2 * w1 + h1 {
        (w1 - (i - w1 - h1), 0)
    } else {
        (0, i - 2 * w1 - h1)
    }
}

/// Deterministic pure-Rust 3D Neon Territory Slice simulation.
pub struct SliceGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    stage: u8,
    score: i64,
    lives: i32,
    cells: [Cell; CELLS],
    gx: usize,
    gy: usize,
    drawing: bool,
    slow_draw: bool,
    move_cd: f32,
    sparx_cd: f32,
    qx: f32,
    qy: f32,
    qvx: f32,
    qvy: f32,
    sparx: Vec<Sparx>,
    shield_t: f32,
    mut_t: f32,
    mut_cd: f32,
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

impl<W: WorldPack> SliceGame<W> {
    pub fn new(world: W, utc_day: u32, start_stage: u8, flags: u32) -> Self {
        let stage = start_stage.min(MAX_STAGE - 1);
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(u64::from(utc_day).wrapping_mul(0x9E37_79B9) ^ 0x534C_4943),
            stage,
            score: 0,
            lives: START_LIVES,
            cells: [Cell::Open; CELLS],
            gx: GRID_W / 2,
            gy: 0,
            drawing: false,
            slow_draw: false,
            move_cd: 0.0,
            sparx_cd: 0.0,
            qx: GRID_W as f32 * 0.5,
            qy: GRID_H as f32 * 0.55,
            qvx: 4.2,
            qvy: 3.1,
            sparx: Vec::with_capacity(4),
            shield_t: 1.2,
            mut_t: 0.0,
            mut_cd: 0.0,
            sparks: Vec::with_capacity(MAX_FX_SPARKS),
            rings: Vec::with_capacity(MAX_RINGS),
            prev_actions: 0,
            time_s: 0.0,
            flash_t: 0.0,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            game_over: false,
            victory: false,
            caption: world.slice_caption_start(),
        };
        g.load_stage(stage);
        g
    }

    pub fn claimed_pct(&self) -> u32 {
        let mut claimed = 0u32;
        for y in 1..GRID_H - 1 {
            for x in 1..GRID_W - 1 {
                if self.cells[cell_idx(x, y)] == Cell::Claimed {
                    claimed += 1;
                }
            }
        }
        (claimed * 100) / INTERIOR_TOTAL.max(1)
    }

    pub fn sparx_count(&self) -> usize {
        self.sparx.len()
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0
    }

    pub fn is_drawing(&self) -> bool {
        self.drawing
    }

    fn palette(&self) -> [[f32; 3]; 4] {
        let o = self.world.optics(self.cvd_safe);
        [o.primary, o.secondary, o.hazard, o.iso]
    }

    fn load_stage(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        for y in 0..GRID_H {
            for x in 0..GRID_W {
                let border = x == 0 || x == GRID_W - 1 || y == 0 || y == GRID_H - 1;
                self.cells[cell_idx(x, y)] = if border { Cell::Claimed } else { Cell::Open };
            }
        }
        // Seed a small starter corner wedge so frame 0 reads clearly as carved territory.
        for x in 1..=3 {
            self.cells[cell_idx(x, 1)] = Cell::Claimed;
        }
        self.gx = GRID_W / 2;
        self.gy = 0;
        self.drawing = false;
        self.slow_draw = false;
        self.move_cd = 0.0;
        self.sparx_cd = 0.25;
        self.qx = GRID_W as f32 * 0.5;
        self.qy = GRID_H as f32 * 0.58;
        let spd = 1.0 + f32::from(self.stage) * 0.28;
        self.qvx = 4.1 * spd;
        self.qvy = 3.0 * spd;
        self.shield_t = 1.4;
        self.sparx.clear();
        let perim = perimeter_len();
        let count = 1 + usize::from(self.stage + 1);
        for i in 0..count {
            self.sparx.push(Sparx {
                idx: (perim / 4 + i * (perim / count)) % perim,
                cw: i % 2 == 0,
            });
        }
        self.caption = self.world.slice_caption_start();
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
        self.load_stage(0);
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 || self.mut_t > 0.0 {
            return;
        }
        let pal = self.palette();
        let (wx, wy) = world_xy(self.gx as f32, self.gy as f32);
        match self.world.slice_mutator() {
            SliceMutator::CedarFreeze => {
                self.mut_t = 3.5;
                self.shield_t = self.shield_t.max(3.5);
                push_ring(
                    &mut self.rings,
                    [wx, wy, 0.35],
                    pal[0],
                    MAX_RINGS,
                    self.reduced_motion,
                );
                self.caption = "Cedar Freeze active — Qix and Sparx halted!";
            }
            SliceMutator::SlagShield => {
                self.mut_t = 3.8;
                self.shield_t = self.shield_t.max(3.8);
                push_ring(
                    &mut self.rings,
                    [wx, wy, 0.35],
                    pal[1],
                    MAX_RINGS,
                    self.reduced_motion,
                );
                self.caption = "Slag Shield active — armored trail + 2x capture!";
            }
            SliceMutator::PrismCut => {
                self.mut_t = 3.4;
                self.shield_t = self.shield_t.max(3.4);
                push_ring(
                    &mut self.rings,
                    [wx, wy, 0.35],
                    pal[2],
                    MAX_RINGS,
                    self.reduced_motion,
                );
                self.caption = "Prism Cut active — turbo carve and Qix repel!";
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
        let (wx, wy) = world_xy(self.gx as f32, self.gy as f32);
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_FX_SPARKS,
            [wx, wy, 0.35],
            pal[2],
            16,
        );
        push_ring(
            &mut self.rings,
            [wx, wy, 0.35],
            pal[2],
            MAX_RINGS,
            self.reduced_motion,
        );
        for c in &mut self.cells {
            if *c == Cell::Trail {
                *c = Cell::Open;
            }
        }
        self.drawing = false;
        self.flash_t = 0.25;
        self.lives -= 1;
        self.gx = GRID_W / 2;
        self.gy = 0;
        self.shield_t = 2.0;
        audio.push(AudioCue::Crash as u8);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Trail severed! Press R to restart.";
        } else {
            self.caption = "Trail severed! Respawned with brief shield.";
        }
    }

    fn close_capture(&mut self, audio: &mut Vec<u8>) {
        let mut reachable = [false; CELLS];
        let sx = (self.qx.round() as isize).clamp(1, (GRID_W - 2) as isize) as usize;
        let sy = (self.qy.round() as isize).clamp(1, (GRID_H - 2) as isize) as usize;
        let start = if self.cells[cell_idx(sx, sy)] == Cell::Open {
            Some((sx, sy))
        } else {
            (0..CELLS)
                .find(|&i| self.cells[i] == Cell::Open)
                .map(|i| (i % GRID_W, i / GRID_W))
        };

        if let Some((ox, oy)) = start {
            let mut stack = Vec::with_capacity(CELLS);
            reachable[cell_idx(ox, oy)] = true;
            stack.push((ox, oy));
            while let Some((cx, cy)) = stack.pop() {
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx < GRID_W && ny < GRID_H {
                        let ni = cell_idx(nx, ny);
                        if !reachable[ni] && self.cells[ni] == Cell::Open {
                            reachable[ni] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
        }

        let mut gained = 0i64;
        for (i, c) in self.cells.iter_mut().enumerate() {
            if *c == Cell::Trail || (*c == Cell::Open && !reachable[i]) {
                *c = Cell::Claimed;
                gained += 1;
            }
        }
        let slow_mult = if self.slow_draw { 2 } else { 1 };
        let mut_mult =
            if self.mut_t > 0.0 && matches!(self.world.slice_mutator(), SliceMutator::SlagShield) {
                2
            } else {
                1
            };
        self.score += gained * 20 * slow_mult * mut_mult;
        self.drawing = false;

        let pal = self.palette();
        let (wx, wy) = world_xy(self.gx as f32, self.gy as f32);
        push_ring(
            &mut self.rings,
            [wx, wy, 0.35],
            pal[3],
            MAX_RINGS,
            self.reduced_motion,
        );
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_FX_SPARKS,
            [wx, wy, 0.35],
            pal[0],
            12,
        );
        audio.push(AudioCue::SpecialBlast as u8);

        if self.claimed_pct() >= TARGET_PCT {
            self.score += 1_000 * i64::from(self.stage + 1);
            audio.push(AudioCue::StageClear as u8);
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "All 3 Territory Slice sectors captured! Press R to replay.";
            } else {
                self.load_stage(self.stage + 1);
                self.caption = "Sector captured! Next grid faster.";
            }
        }
    }
}

impl<W: WorldPack> FlagshipGame for SliceGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        self.flash_t = (self.flash_t - dt).max(0.0);
        self.move_cd = (self.move_cd - dt).max(0.0);
        self.sparx_cd = (self.sparx_cd - dt).max(0.0);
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
            self.load_stage(next);
            return;
        }
        if self.game_over || self.victory {
            return;
        }
        if (rising & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }
        if (rising & IN_SWAP) != 0 {
            self.slow_draw = !self.slow_draw;
            audio.push(AudioCue::LaneShift as u8);
        }

        let mut dx = 0isize;
        let mut dy = 0isize;
        if (input.actions & IN_LEFT) != 0 {
            dx = -1;
        } else if (input.actions & IN_RIGHT) != 0 {
            dx = 1;
        } else if (input.actions & IN_JUMP) != 0 {
            dy = 1;
        } else if (input.actions & IN_ROLL) != 0 {
            dy = -1;
        }
        if (dx != 0 || dy != 0) && self.move_cd <= 0.0 {
            let nx = (self.gx as isize + dx).clamp(0, (GRID_W - 1) as isize) as usize;
            let ny = (self.gy as isize + dy).clamp(0, (GRID_H - 1) as isize) as usize;
            if nx != self.gx || ny != self.gy {
                let target = self.cells[cell_idx(nx, ny)];
                if target != Cell::Trail {
                    if target == Cell::Open {
                        if !self.drawing {
                            self.drawing = true;
                        }
                        self.cells[cell_idx(nx, ny)] = Cell::Trail;
                        self.gx = nx;
                        self.gy = ny;
                        audio.push(AudioCue::Step as u8);
                    } else {
                        self.gx = nx;
                        self.gy = ny;
                        if self.drawing {
                            self.close_capture(audio);
                            if self.victory {
                                return;
                            }
                        }
                    }
                    let prism = self.mut_t > 0.0
                        && matches!(self.world.slice_mutator(), SliceMutator::PrismCut);
                    self.move_cd = if prism {
                        0.055
                    } else if self.slow_draw && self.drawing {
                        0.135
                    } else {
                        0.085
                    };
                }
            }
        }

        let frozen =
            self.mut_t > 0.0 && matches!(self.world.slice_mutator(), SliceMutator::CedarFreeze);
        let repel =
            self.mut_t > 0.0 && matches!(self.world.slice_mutator(), SliceMutator::PrismCut);

        if !frozen {
            let mut nqx = self.qx + self.qvx * dt;
            let mut nqy = self.qy + self.qvy * dt;
            if repel {
                let rdx = self.qx - self.gx as f32;
                let rdy = self.qy - self.gy as f32;
                let d = rdx.hypot(rdy).max(0.1);
                if d < 5.0 {
                    nqx += (rdx / d) * 3.0 * dt;
                    nqy += (rdy / d) * 3.0 * dt;
                }
            }
            let cx = (nqx.round() as isize).clamp(0, (GRID_W - 1) as isize) as usize;
            let cy = (nqy.round() as isize).clamp(0, (GRID_H - 1) as isize) as usize;
            if self.cells[cell_idx(cx, self.qy.round().clamp(0.0, (GRID_H - 1) as f32) as usize)]
                == Cell::Claimed
            {
                self.qvx = -self.qvx;
            } else {
                self.qx = nqx.clamp(1.0, (GRID_W - 2) as f32);
            }
            if self.cells[cell_idx(self.qx.round().clamp(0.0, (GRID_W - 1) as f32) as usize, cy)]
                == Cell::Claimed
            {
                self.qvy = -self.qvy;
            } else {
                self.qy = nqy.clamp(1.0, (GRID_H - 2) as f32);
            }

            let qix_x = self.qx.round().clamp(0.0, (GRID_W - 1) as f32) as usize;
            let qix_y = self.qy.round().clamp(0.0, (GRID_H - 1) as f32) as usize;
            if self.drawing && self.cells[cell_idx(qix_x, qix_y)] == Cell::Trail {
                self.lose_life(audio);
                if self.game_over {
                    return;
                }
            }

            if self.sparx_cd <= 0.0 {
                let perim = perimeter_len();
                for i in 0..self.sparx.len() {
                    let s = &mut self.sparx[i];
                    s.idx = if s.cw {
                        (s.idx + 1) % perim
                    } else {
                        (s.idx + perim - 1) % perim
                    };
                    let (sx, sy) = perimeter_xy(s.idx);
                    if sx == self.gx && sy == self.gy {
                        self.lose_life(audio);
                        break;
                    }
                }
                if self.game_over {
                    return;
                }
                self.sparx_cd = (0.28 - f32::from(self.stage) * 0.04).max(0.16);
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.palette();
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [0.0, 0.0, 22.8], [0.0, 0.0, 0.0], 0.56);
        frame.set_env(
            [0.03, 0.04, 0.10],
            0.011,
            [0.95, 0.92, 1.0],
            [0.2, 0.85, 0.45],
            0.16,
        );
        frame.set_fx(self.reduced_motion, self.flash_t, false);
        frame.ortho_light(
            [-13.0, 13.0, -8.0, 8.0, 1.0, 32.0],
            [2.0, 6.0, 16.0],
            [0.0, 0.0, 0.0],
        );
        let (pxw, pyw) = world_xy(self.gx as f32, self.gy as f32);
        let (qxw, qyw) = world_xy(self.qx, self.qy);
        frame.push_light([pxw, pyw, 2.4], 7.4, pal[0], 1.5);
        frame.push_light([qxw, qyw, 2.2], 6.4, pal[2], 1.4);

        // Obsidian glass deck.
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, 0.0, -0.45],
            [
                GRID_W as f32 * CELL_SZ + 0.5,
                GRID_H as f32 * CELL_SZ + 0.5,
                0.24,
            ],
            [0.022, 0.030, 0.052],
            0.0,
            MAT_LACQUER,
        );

        // Claimed territory and glowing neon laser trail.
        for y in 0..GRID_H {
            for x in 0..GRID_W {
                let c = self.cells[cell_idx(x, y)];
                if c == Cell::Open {
                    continue;
                }
                let (wx, wy) = world_xy(x as f32, y as f32);
                match c {
                    Cell::Claimed => {
                        let border = x == 0 || x == GRID_W - 1 || y == 0 || y == GRID_H - 1;
                        let col = if border { pal[0] } else { [0.08, 0.22, 0.36] };
                        let em = if border { 0.72 } else { 0.25 };
                        frame.mat_trs(
                            MeshId::BevelCube,
                            [wx, wy, 0.05],
                            [
                                CELL_SZ * 0.94,
                                CELL_SZ * 0.94,
                                if border { 0.38 } else { 0.22 },
                            ],
                            col,
                            em,
                            MAT_LACQUER,
                        );
                    }
                    Cell::Trail => {
                        frame.mat_trs(
                            MeshId::BevelCube,
                            [wx, wy, 0.16],
                            [CELL_SZ * 0.52, CELL_SZ * 0.52, 0.28],
                            pal[3],
                            1.5,
                            MAT_ENERGY,
                        );
                    }
                    Cell::Open => {}
                }
            }
        }

        // Bouncing Qix Core diamond.
        frame.mat_trs(
            MeshId::CutDiamond,
            [qxw, qyw, 0.56],
            [0.72, 0.72, 0.92],
            pal[2],
            1.7,
            MAT_ENERGY,
        );
        // Perimeter Sparx sentinels.
        for s in &self.sparx {
            let (sx, sy) = perimeter_xy(s.idx);
            let (wx, wy) = world_xy(sx as f32, sy as f32);
            frame.mat_trs(
                MeshId::StarFacet,
                [wx, wy, 0.48],
                [0.42, 0.42, 0.42],
                pal[1],
                1.5,
                MAT_CHROME,
            );
        }
        // Player cursor.
        frame.mat_trs(
            MeshId::OctaGem,
            [pxw, pyw, 0.54],
            [0.48, 0.48, 0.48],
            pal[0],
            1.4,
            MAT_LACQUER,
        );
        if self.mut_t > 0.0 || self.shield_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                [pxw, pyw, 0.54],
                [0.86, 0.86, 0.16],
                pal[0],
                1.6,
                MAT_ENERGY,
            );
        }
        frame.emit_rings(&self.rings, 0.35, 0.34, 1.8);
        frame.emit_streaks(&self.sparks, 0.08, 0.42, 1.4);
    }

    fn hud(&self) -> HudSnapshot {
        let pct = self.claimed_pct();
        let f = [
            self.game_over,
            self.victory,
            self.mut_t > 0.0,
            self.shield_t > 0.0,
        ];
        let mode = if self.slow_draw { "2x" } else { "1x" };
        let ex = format!(
            "Grid {}/{MAX_STAGE} | Claimed {pct}%/{TARGET_PCT}% | Draw {mode} | Lives {}",
            self.stage + 1,
            self.lives
        );
        HudSnapshot::make(
            self.world.slice_title(),
            self.utc_day,
            self.score,
            ("Lives", i64::from(self.lives)),
            ("Claim%", i64::from(pct)),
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
