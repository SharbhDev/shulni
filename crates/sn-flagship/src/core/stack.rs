//! Pure-Rust 3D Tetromino Stacker (`gid = 12`) across the Sharbh Trinity.

use crate::core::math::Mat4;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_BRUSHED_STEEL, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing,
    Spark, pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, StackMutator, WorldPack};
use core::f32::consts::FRAC_PI_2;

const BOARD_W: usize = 10;
const BOARD_H: usize = 18;
const TARGET_LINES: u32 = 40;
const CELL: f32 = 0.52;
const MAX_SPARKS: usize = 48;

const SHAPES: [[[(i32, i32); 4]; 4]; 7] = [
    // I
    [
        [(0, 1), (1, 1), (2, 1), (3, 1)],
        [(2, 0), (2, 1), (2, 2), (2, 3)],
        [(0, 2), (1, 2), (2, 2), (3, 2)],
        [(1, 0), (1, 1), (1, 2), (1, 3)],
    ],
    // O
    [
        [(1, 0), (2, 0), (1, 1), (2, 1)],
        [(1, 0), (2, 0), (1, 1), (2, 1)],
        [(1, 0), (2, 0), (1, 1), (2, 1)],
        [(1, 0), (2, 0), (1, 1), (2, 1)],
    ],
    // T
    [
        [(1, 0), (0, 1), (1, 1), (2, 1)],
        [(1, 0), (1, 1), (2, 1), (1, 2)],
        [(0, 1), (1, 1), (2, 1), (1, 2)],
        [(1, 0), (0, 1), (1, 1), (1, 2)],
    ],
    // S
    [
        [(1, 0), (2, 0), (0, 1), (1, 1)],
        [(1, 0), (1, 1), (2, 1), (2, 2)],
        [(1, 1), (2, 1), (0, 2), (1, 2)],
        [(0, 0), (0, 1), (1, 1), (1, 2)],
    ],
    // Z
    [
        [(0, 0), (1, 0), (1, 1), (2, 1)],
        [(2, 0), (1, 1), (2, 1), (1, 2)],
        [(0, 1), (1, 1), (1, 2), (2, 2)],
        [(1, 0), (0, 1), (1, 1), (0, 2)],
    ],
    // J
    [
        [(0, 0), (0, 1), (1, 1), (2, 1)],
        [(1, 0), (2, 0), (1, 1), (1, 2)],
        [(0, 1), (1, 1), (2, 1), (2, 2)],
        [(1, 0), (1, 1), (0, 2), (1, 2)],
    ],
    // L
    [
        [(2, 0), (0, 1), (1, 1), (2, 1)],
        [(1, 0), (1, 1), (1, 2), (2, 2)],
        [(0, 1), (1, 1), (2, 1), (0, 2)],
        [(0, 0), (1, 0), (1, 1), (1, 2)],
    ],
];

const PIECE_RGB: [[f32; 3]; 7] = [
    [0.14, 0.88, 1.00], // I cyan
    [0.98, 0.82, 0.18], // O gold
    [0.74, 0.36, 0.98], // T violet
    [0.16, 0.86, 0.52], // S emerald
    [0.96, 0.28, 0.32], // Z ruby
    [0.24, 0.56, 0.98], // J cobalt
    [0.98, 0.52, 0.16], // L amber
];

pub struct StackGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    tier: u8,
    cvd_safe: bool,
    reduced_motion: bool,
    board: [u8; BOARD_W * BOARD_H],
    rng: u64,
    bag: [u8; 7],
    bag_idx: usize,
    kind: u8,
    rot: u8,
    px: i32,
    py: i32,
    next_kind: u8,
    purge_ready: bool,
    cascade: u32,
    lines: u32,
    level: u32,
    score: i64,
    fall_t: f32,
    flash_t: f32,
    time_s: f32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> StackGame<W> {
    pub fn new(world: W, utc_day: u32, tier: u8, flags: u32) -> Self {
        let mut g = Self {
            world,
            utc_day,
            tier: tier % 3,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            board: [0; BOARD_W * BOARD_H],
            rng: (u64::from(utc_day) ^ 0x5EED_CAFE).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            bag: [0, 1, 2, 3, 4, 5, 6],
            bag_idx: 7,
            kind: 0,
            rot: 0,
            px: 3,
            py: 0,
            next_kind: 1,
            purge_ready: true,
            cascade: 0,
            lines: 0,
            level: 1 + u32::from(tier % 3),
            score: 0,
            fall_t: 0.0,
            flash_t: 0.0,
            time_s: 0.0,
            game_over: false,
            victory: false,
            caption: world.stack_caption_start(),
            sparks: Vec::with_capacity(MAX_SPARKS),
            rings: Vec::with_capacity(12),
        };
        g.kind = g.draw_bag();
        g.next_kind = g.draw_bag();
        g
    }

    pub fn lines(&self) -> u32 {
        self.lines
    }

    pub fn score(&self) -> i64 {
        self.score
    }

    pub fn piece_xy(&self) -> (i32, i32) {
        (self.px, self.py)
    }

    pub fn fill_row_for_test(&mut self, row: usize) {
        if row < BOARD_H {
            for c in 0..BOARD_W {
                self.board[row * BOARD_W + c] = 1;
            }
        }
    }

    fn draw_bag(&mut self) -> u8 {
        if self.bag_idx >= 7 {
            self.bag = [0, 1, 2, 3, 4, 5, 6];
            for i in (1..7).rev() {
                self.rng ^= self.rng << 13;
                self.rng ^= self.rng >> 7;
                self.rng ^= self.rng << 17;
                let j = (self.rng as usize) % (i + 1);
                self.bag.swap(i, j);
            }
            self.bag_idx = 0;
        }
        let k = self.bag[self.bag_idx];
        self.bag_idx += 1;
        k
    }

    fn fits(&self, kind: u8, rot: u8, px: i32, py: i32) -> bool {
        for (ox, oy) in SHAPES[kind as usize][rot as usize] {
            let x = px + ox;
            let y = py + oy;
            if x < 0 || x >= BOARD_W as i32 || y >= BOARD_H as i32 {
                return false;
            }
            if y >= 0 && self.board[(y as usize) * BOARD_W + (x as usize)] != 0 {
                return false;
            }
        }
        true
    }

    fn ghost_y(&self) -> i32 {
        let mut gy = self.py;
        while self.fits(self.kind, self.rot, self.px, gy + 1) {
            gy += 1;
        }
        gy
    }

    fn cell_world(col: usize, row: usize) -> [f32; 3] {
        let x = (col as f32 - (BOARD_W as f32 - 1.0) * 0.5) * CELL;
        let y = (BOARD_H as f32 - 1.0 - row as f32) * CELL + 0.28;
        [x, y, 0.0]
    }

    fn burst_row(&mut self, row: usize, rgb: [f32; 3]) {
        if self.reduced_motion {
            return;
        }
        for c in (0..BOARD_W).step_by(2) {
            if self.sparks.len() >= MAX_SPARKS {
                break;
            }
            let pos = Self::cell_world(c, row);
            let dir = if c < BOARD_W / 2 { -1.8 } else { 1.8 };
            self.sparks.push((pos, [dir, 2.8, 1.4], 0.42, rgb));
        }
    }

    fn clear_full_rows(&mut self, audio: &mut Vec<u8>) {
        let mut cleared = 0u32;
        let mut dst = BOARD_H;
        let mut new_board = [0u8; BOARD_W * BOARD_H];
        for src in (0..BOARD_H).rev() {
            let full = (0..BOARD_W).all(|c| self.board[src * BOARD_W + c] != 0);
            if full {
                cleared += 1;
                let rcol = PIECE_RGB[(src + self.kind as usize) % 7];
                self.burst_row(src, rcol);
                let ry = Self::cell_world(BOARD_W / 2, src)[1];
                push_ring(
                    &mut self.rings,
                    [0.0, ry, 0.22],
                    rcol,
                    12,
                    self.reduced_motion,
                );
            } else {
                dst -= 1;
                new_board[dst * BOARD_W..(dst + 1) * BOARD_W]
                    .copy_from_slice(&self.board[src * BOARD_W..(src + 1) * BOARD_W]);
            }
        }
        if cleared > 0 {
            self.board = new_board;
            self.lines += cleared;
            self.cascade += 1;
            let base = match cleared {
                1 => 100,
                2 => 300,
                3 => 500,
                _ => 800,
            };
            let mut bonus = match self.world.stack_mutator() {
                StackMutator::MoltenRow if cleared >= 2 => (base * 45) / 100,
                StackMutator::ChromaticCascade if self.cascade >= 2 => 100 * self.cascade as i64,
                _ => 0,
            };
            if cleared == 4 {
                bonus += 200;
            }
            self.score += base * i64::from(self.level) + bonus;
            let new_lvl = 1 + u32::from(self.tier) + self.lines / 10;
            if new_lvl > self.level {
                self.level = new_lvl;
                self.purge_ready = true;
            }
            self.flash_t = 0.45;
            audio.push(if cleared >= 3 {
                AudioCue::StageClear as u8
            } else {
                AudioCue::GemMatch as u8
            });
            if self.lines >= TARGET_LINES {
                self.victory = true;
                self.caption = "STACK CLEARED! 40 lines complete. Press R to replay.";
            } else {
                self.caption = "LINE CLEAR! Keep chaining combos.";
            }
        } else {
            self.cascade = 0;
        }
    }

    fn lock_and_spawn(&mut self, audio: &mut Vec<u8>) {
        for (ox, oy) in SHAPES[self.kind as usize][self.rot as usize] {
            let x = self.px + ox;
            let y = self.py + oy;
            if x >= 0 && x < BOARD_W as i32 && y >= 0 && y < BOARD_H as i32 {
                self.board[(y as usize) * BOARD_W + (x as usize)] = self.kind + 1;
            }
        }
        audio.push(AudioCue::Pickup as u8);
        self.clear_full_rows(audio);
        if self.victory {
            return;
        }
        self.kind = self.next_kind;
        self.next_kind = self.draw_bag();
        self.rot = 0;
        self.px = 3;
        self.py = 0;
        self.fall_t = 0.0;
        if !self.fits(self.kind, self.rot, self.px, self.py) {
            self.game_over = true;
            self.caption = "Well topped out. Press R to restart.";
            audio.push(AudioCue::Crash as u8);
        }
    }

    fn trigger_mutator_purge(&mut self, audio: &mut Vec<u8>) {
        if !self.purge_ready || self.victory || self.game_over {
            return;
        }
        self.purge_ready = false;
        let row = BOARD_H - 1;
        let accent = self.world.runner_courier_visor();
        self.burst_row(row, accent);
        let ry = Self::cell_world(BOARD_W / 2, row)[1];
        push_ring(
            &mut self.rings,
            [0.0, ry, 0.22],
            accent,
            12,
            self.reduced_motion,
        );
        self.board.copy_within(0..row * BOARD_W, BOARD_W);
        self.board[0..BOARD_W].fill(0);
        self.lines += 1;
        self.score += match self.world.stack_mutator() {
            StackMutator::LockClear => 150,
            StackMutator::MoltenRow => 180,
            StackMutator::ChromaticCascade => 200,
        };
        self.flash_t = 0.40;
        self.caption = match self.world.stack_mutator() {
            StackMutator::LockClear => "Cedar Lock purged bottom row (+150)!",
            StackMutator::MoltenRow => "Molten Row melted bottom line (+180)!",
            StackMutator::ChromaticCascade => "Chromatic Surge cleared bottom row (+200)!",
        };
        audio.push(AudioCue::SpecialBlast as u8);
    }

    fn palette_rgb(&self, kind: usize) -> [f32; 3] {
        if self.cvd_safe {
            self.world.match3_gem_palette(true)[kind % 6]
        } else {
            PIECE_RGB[kind % 7]
        }
    }
}

impl<W: WorldPack> FlagshipGame for StackGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        self.flash_t = (self.flash_t - dt).max(0.0);
        step_sparks(&mut self.sparks, dt, 6.2);
        step_rings(&mut self.rings, dt, 0.42);

        if (input.options & OPT_RESTART) != 0 {
            *self = Self::new(
                self.world,
                self.utc_day,
                self.tier,
                (u32::from(self.cvd_safe) * OPT_CVD_SAFE)
                    | (u32::from(self.reduced_motion) * OPT_REDUCED_MOTION),
            );
            return;
        }
        if (input.actions & IN_STAGE_NEXT) != 0 {
            self.tier = (self.tier + 1) % 3;
            self.level = self.level.max(1 + u32::from(self.tier));
            self.caption = "Speed tier increased.";
        }
        if (input.actions & IN_BOARD) != 0 {
            self.trigger_mutator_purge(audio);
        }
        if self.victory || self.game_over {
            return;
        }

        if (input.actions & IN_LEFT) != 0 && self.fits(self.kind, self.rot, self.px - 1, self.py) {
            self.px -= 1;
            audio.push(AudioCue::LaneShift as u8);
        }
        if (input.actions & IN_RIGHT) != 0 && self.fits(self.kind, self.rot, self.px + 1, self.py) {
            self.px += 1;
            audio.push(AudioCue::LaneShift as u8);
        }
        if (input.actions & IN_JUMP) != 0 {
            let nrot = (self.rot + 1) % 4;
            for kick in [0, -1, 1, -2, 2] {
                if self.fits(self.kind, nrot, self.px + kick, self.py) {
                    self.rot = nrot;
                    self.px += kick;
                    audio.push(AudioCue::Jump as u8);
                    break;
                }
            }
        }
        if (input.actions & IN_SWAP) != 0 {
            let gy = self.ghost_y();
            self.score += i64::from((gy - self.py).max(0)) * 2;
            self.py = gy;
            let p = Self::cell_world(
                (self.px + 1).clamp(0, BOARD_W as i32 - 1) as usize,
                (gy + 1).clamp(0, BOARD_H as i32 - 1) as usize,
            );
            let acol = self.palette_rgb(self.kind as usize);
            push_ring(
                &mut self.rings,
                [p[0], p[1], 0.18],
                acol,
                12,
                self.reduced_motion,
            );
            self.lock_and_spawn(audio);
            return;
        }

        let step = if (input.actions & IN_ROLL) != 0 {
            0.055
        } else {
            (0.68 - (self.level as f32 - 1.0) * 0.08).max(0.12)
        };
        self.fall_t += dt;
        if self.fall_t >= step {
            self.fall_t = 0.0;
            if self.fits(self.kind, self.rot, self.px, self.py + 1) {
                self.py += 1;
                if (input.actions & IN_ROLL) != 0 {
                    self.score += 1;
                }
            } else {
                self.lock_and_spawn(audio);
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let opt = self.world.optics(self.cvd_safe);
        let accent = match self.world.stack_mutator() {
            StackMutator::LockClear => opt.primary,
            StackMutator::MoltenRow => opt.secondary,
            StackMutator::ChromaticCascade => opt.iso,
        };
        let well_h = (BOARD_H as f32) * CELL;
        let well_w = (BOARD_W as f32) * CELL;
        let active_col = self.palette_rgb(self.kind as usize);
        let gy = self.ghost_y();
        let light_pos = Self::cell_world(
            (self.px + 1).clamp(0, BOARD_W as i32 - 1) as usize,
            (self.py + 1).clamp(0, BOARD_H as i32 - 1) as usize,
        );

        frame.setup_top(
            self.time_s,
            1.0,
            [0.6, well_h * 0.50, 15.8],
            [0.2, well_h * 0.50, 0.0],
            0.66,
        );
        frame.set_env(
            self.world.runner_bg_fog(),
            0.010,
            self.world.runner_light(),
            [-0.34, 0.86, 0.38],
            0.36,
        );
        frame.ortho_light(
            [-7.5, 7.5, -6.0, 12.0, 0.5, 30.0],
            [-4.5, 11.0, 8.0],
            [0.0, 4.5, 0.0],
        );
        frame.set_fx(self.reduced_motion, self.flash_t * 0.25, false);
        frame.push_light([light_pos[0], light_pos[1], 1.8], 6.0, active_col, 1.25);
        frame.push_light([0.0, well_h + 0.8, 1.2], 7.0, accent, 0.95);

        // Obsidian well frame, inner neon laser rails, chrome corner caps & floor/top strips.
        for s in [-1.0_f32, 1.0_f32] {
            let fx = s * (well_w * 0.5 + 0.20);
            frame.mat_trs(
                MeshId::BevelCube,
                [fx, well_h * 0.5, 0.0],
                [0.24, well_h + 0.3, 0.72],
                [0.016, 0.022, 0.036],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [s * (well_w * 0.5 + 0.06), well_h * 0.5, 0.28],
                [0.06, well_h + 0.26, 0.08],
                accent,
                1.05,
                MAT_ENERGY,
            );
            for cy in [-0.04_f32, well_h + 0.16] {
                frame.mat_trs(
                    MeshId::Orb,
                    [fx, cy, 0.0],
                    [0.36, 0.36, 0.36],
                    [0.82, 0.88, 0.94],
                    0.18,
                    MAT_CHROME,
                );
            }
        }
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, -0.04, 0.0],
            [well_w + 0.64, 0.22, 0.78],
            accent,
            0.92,
            MAT_ENERGY,
        );
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, well_h + 0.16, 0.0],
            [well_w + 0.56, 0.08, 0.24],
            accent,
            0.78,
            MAT_ENERGY,
        );
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, well_h * 0.5, -0.58],
            [well_w + 0.20, well_h + 0.20, 0.18],
            [0.012, 0.016, 0.028],
            0.0,
            MAT_LACQUER,
        );

        // Locked stack blocks.
        for r in 0..BOARD_H {
            for c in 0..BOARD_W {
                let v = self.board[r * BOARD_W + c];
                if v == 0 {
                    continue;
                }
                let p = Self::cell_world(c, r);
                let col = self.palette_rgb((v - 1) as usize);
                frame.mat_trs(
                    MeshId::BevelCube,
                    p,
                    [CELL * 0.92, CELL * 0.92, CELL * 0.88],
                    col,
                    0.26,
                    MAT_LACQUER,
                );
            }
        }

        // Ghost landing preview.
        if !self.game_over && !self.victory {
            for (ox, oy) in SHAPES[self.kind as usize][self.rot as usize] {
                let x = self.px + ox;
                let y = gy + oy;
                if (0..BOARD_W as i32).contains(&x) && (0..BOARD_H as i32).contains(&y) {
                    let p = Self::cell_world(x as usize, y as usize);
                    frame.mat_trrs(
                        MeshId::Ring,
                        [p[0], p[1], p[2] + 0.14],
                        [0.0, FRAC_PI_2, 0.0],
                        [CELL * 0.72, 0.14, CELL * 0.72],
                        active_col,
                        0.82,
                        MAT_ENERGY,
                    );
                }
            }
            // Active falling piece with backlit refractive crystal core.
            for (ox, oy) in SHAPES[self.kind as usize][self.rot as usize] {
                let x = self.px + ox;
                let y = self.py + oy;
                if (0..BOARD_W as i32).contains(&x) && (0..BOARD_H as i32).contains(&y) {
                    let p = Self::cell_world(x as usize, y as usize);
                    frame.mat_trs(
                        MeshId::BevelCube,
                        p,
                        [CELL * 0.94, CELL * 0.94, CELL * 0.94],
                        active_col,
                        0.54,
                        MAT_LACQUER,
                    );
                    frame.gem_trrs(
                        MeshId::CutDiamond,
                        [p[0], p[1], p[2] + 0.26],
                        [self.time_s * 2.2, 0.0, 0.0],
                        [CELL * 0.46; 3],
                        active_col,
                        0.92,
                    );
                }
            }
        }

        // Next piece preview column (right side) with brushed-steel pedestal bar.
        let ncol = self.palette_rgb(self.next_kind as usize);
        frame.mat_trs(
            MeshId::BevelCube,
            [well_w * 0.5 + 1.65, well_h - 3.35, 0.0],
            [1.65, 0.16, 0.54],
            [0.22, 0.28, 0.36],
            0.16,
            MAT_BRUSHED_STEEL,
        );
        for (ox, oy) in SHAPES[self.next_kind as usize][0] {
            frame.mat_trs(
                MeshId::BevelCube,
                [
                    well_w * 0.5 + 1.2 + ox as f32 * 0.36,
                    well_h - 1.2 - oy as f32 * 0.36,
                    0.0,
                ],
                [0.32, 0.32, 0.32],
                ncol,
                0.42,
                MAT_LACQUER,
            );
        }
        frame.gem(
            MeshId::CutDiamond,
            Mat4::trrs(
                [well_w * 0.5 + 1.65, well_h - 2.9, 0.0],
                self.time_s * 1.5,
                0.0,
                0.0,
                [0.34; 3],
            ),
            accent,
            0.94,
        );

        frame.emit_streaks(&self.sparks, 0.10, 0.42, 0.96);
        frame.emit_rings(&self.rings, 0.42, 0.55, 2.4);
    }

    fn hud(&self) -> HudSnapshot {
        let (a, b) = (
            ("Lines", i64::from(self.lines)),
            ("Level", i64::from(self.level)),
        );
        let f = [
            self.game_over,
            self.victory,
            self.purge_ready,
            self.cascade >= 2,
        ];
        let ex = format!("Lines {}/{TARGET_LINES} | Lv {}", self.lines, self.level);
        HudSnapshot::make(
            self.world.stack_title(),
            self.utc_day,
            self.score,
            a,
            b,
            self.caption,
            f,
            ex,
        )
    }

    fn header_flags(&self) -> u32 {
        let (go, vi, rm) = (self.game_over, self.victory, self.reduced_motion);
        pack_header_flags(true, go, vi, rm, self.purge_ready, self.cascade >= 2)
    }
}
