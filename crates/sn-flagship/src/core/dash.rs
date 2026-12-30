//! Pure-Rust 3D Neon Gem Dash (`gid = 33`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{DashMutator, FlagshipGame, WorldPack};

const COLS: usize = 18;
const ROWS: usize = 12;
const CELLS: usize = COLS * ROWS;
const TILE_S: f32 = 0.88;
const BOARD_W: f32 = (COLS as f32) * TILE_S;
const BOARD_H: f32 = (ROWS as f32) * TILE_S;
const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const MOVE_CD: f32 = 0.14;
const GRAV_CD: f32 = 0.22;
const FLY_CD: f32 = 0.30;
const MUT_CD: f32 = 8.0;
const MAX_SPARKS: usize = 72;
const MAX_RINGS: usize = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tile {
    Empty,
    Dirt,
    Wall,
    Boulder,
    Gem,
    Exit,
}

#[derive(Debug, Clone, Copy)]
struct Firefly {
    x: usize,
    y: usize,
    dir: u8, // 0=R, 1=D, 2=L, 3=U
}

#[inline]
fn cell_idx(x: usize, y: usize) -> usize {
    y * COLS + x
}

#[inline]
fn cell_xy(x: usize, y: usize) -> (f32, f32) {
    let wx = -BOARD_W * 0.5 + (x as f32 + 0.5) * TILE_S;
    let wy = BOARD_H * 0.5 - (y as f32 + 0.5) * TILE_S;
    (wx, wy)
}

#[inline]
fn is_rounded(t: Tile) -> bool {
    matches!(t, Tile::Boulder | Tile::Gem)
}

/// Deterministic 3D Boulder Dash-style subterranean cavern game.
pub struct DashGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    cvd_safe: bool,
    reduced_motion: bool,
    stage: u8,
    score: u32,
    lives: i32,
    gems: u32,
    quota: u32,
    mx: usize,
    my: usize,
    grid: [Tile; CELLS],
    falling: [bool; CELLS],
    flies: Vec<Firefly>,
    exit_pos: (usize, usize),
    exit_open: bool,
    time_s: f32,
    move_cd: f32,
    grav_cd: f32,
    fly_cd: f32,
    mut_cd: f32,
    stasis_t: f32,
    blast_flash_t: f32,
    prev_actions: u32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> DashGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0xD454_CAFE;
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(seed.max(1)),
            cvd_safe: (opt_flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (opt_flags & OPT_REDUCED_MOTION) != 0,
            stage: stage.min(MAX_STAGE - 1),
            score: 0,
            lives: START_LIVES,
            gems: 0,
            quota: 8,
            mx: 2,
            my: 2,
            grid: [Tile::Dirt; CELLS],
            falling: [false; CELLS],
            flies: Vec::new(),
            exit_pos: (COLS - 2, ROWS - 2),
            exit_open: false,
            time_s: 0.0,
            move_cd: 0.0,
            grav_cd: GRAV_CD,
            fly_cd: FLY_CD,
            mut_cd: 0.0,
            stasis_t: 0.0,
            blast_flash_t: 0.0,
            prev_actions: 0,
            game_over: false,
            victory: false,
            caption: world.dash_caption_start(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        g.load_stage(g.stage);
        g
    }

    pub fn gem_count(&self) -> u32 {
        self.gems
    }

    pub fn boulder_count(&self) -> usize {
        self.grid.iter().filter(|&&t| t == Tile::Boulder).count()
    }

    pub fn mutator_active(&self) -> bool {
        self.stasis_t > 0.0 || self.blast_flash_t > 0.0
    }

    pub fn exit_open(&self) -> bool {
        self.exit_open
    }

    fn push_audio(&self, audio: &mut Vec<u8>, cue: AudioCue) {
        if audio.len() < 32 {
            audio.push(cue as u8);
        }
    }

    fn load_stage(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        self.grid = [Tile::Dirt; CELLS];
        self.falling = [false; CELLS];
        self.flies.clear();
        self.gems = 0;
        self.exit_open = false;
        self.move_cd = 0.0;
        self.grav_cd = GRAV_CD;
        self.fly_cd = FLY_CD;
        self.stasis_t = 0.0;
        self.blast_flash_t = 0.0;
        self.quota = 8 + u32::from(self.stage) * 3;
        self.exit_pos = (COLS - 2, ROWS - 2);

        for x in 0..COLS {
            self.grid[cell_idx(x, 0)] = Tile::Wall;
            self.grid[cell_idx(x, ROWS - 1)] = Tile::Wall;
        }
        for y in 0..ROWS {
            self.grid[cell_idx(0, y)] = Tile::Wall;
            self.grid[cell_idx(COLS - 1, y)] = Tile::Wall;
        }
        // Internal containment ribs.
        for x in 3..8 {
            self.grid[cell_idx(x, 4)] = Tile::Wall;
        }
        for x in 10..15 {
            self.grid[cell_idx(x, 7)] = Tile::Wall;
        }

        // Seed deterministic boulders & gems.
        let mut boulders = 0usize;
        let mut gems = 0u32;
        for y in 1..(ROWS - 1) {
            for x in 1..(COLS - 1) {
                if (x <= 3 && y <= 3) || (x, y) == self.exit_pos {
                    continue;
                }
                if self.grid[cell_idx(x, y)] == Tile::Wall {
                    continue;
                }
                let r = self.rng.next_u64() % 100;
                if r < 15 && y < ROWS - 2 {
                    self.grid[cell_idx(x, y)] = Tile::Boulder;
                    boulders += 1;
                } else if r < 27 {
                    self.grid[cell_idx(x, y)] = Tile::Gem;
                    gems += 1;
                } else if r < 34 {
                    self.grid[cell_idx(x, y)] = Tile::Empty;
                }
            }
        }
        // Guarantee ample gems and boulders.
        if gems < self.quota + 4 {
            for y in 2..(ROWS - 1) {
                for x in 4..(COLS - 1) {
                    if self.grid[cell_idx(x, y)] == Tile::Dirt && gems < self.quota + 4 {
                        self.grid[cell_idx(x, y)] = Tile::Gem;
                        gems += 1;
                    }
                }
            }
        }
        if boulders < 8 {
            for x in (4..COLS - 2).step_by(2) {
                if self.grid[cell_idx(x, 2)] == Tile::Dirt {
                    self.grid[cell_idx(x, 2)] = Tile::Boulder;
                }
            }
        }

        // Safe miner spawn + adjacent boulder for immediate push/dig testability.
        self.mx = 2;
        self.my = 2;
        self.grid[cell_idx(2, 2)] = Tile::Empty;
        self.grid[cell_idx(3, 2)] = Tile::Empty;
        self.grid[cell_idx(2, 1)] = Tile::Dirt;
        self.grid[cell_idx(4, 2)] = Tile::Boulder;
        self.grid[cell_idx(5, 2)] = Tile::Empty;
        self.grid[cell_idx(1, 2)] = Tile::Gem;
        self.grid[cell_idx(self.exit_pos.0, self.exit_pos.1)] = Tile::Wall;

        // Open patrol pockets for fireflies.
        let fly_spawns = [(12usize, 3usize), (6usize, 9usize), (14usize, 9usize)];
        let count = (2 + usize::from(self.stage)).min(fly_spawns.len());
        for &(fx, fy) in &fly_spawns[..count] {
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    let nx = (fx as isize + dx).clamp(1, (COLS - 2) as isize) as usize;
                    let ny = (fy as isize + dy).clamp(1, (ROWS - 2) as isize) as usize;
                    if self.grid[cell_idx(nx, ny)] != Tile::Wall && (nx, ny) != self.exit_pos {
                        self.grid[cell_idx(nx, ny)] = Tile::Empty;
                    }
                }
            }
            self.flies.push(Firefly {
                x: fx,
                y: fy,
                dir: 0,
            });
        }
        self.caption = self.world.dash_caption_start();
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 || self.game_over || self.victory {
            return;
        }
        self.mut_cd = MUT_CD;
        let (wx, wy) = cell_xy(self.mx, self.my);
        match self.world.dash_mutator() {
            DashMutator::CedarAnchor => {
                self.stasis_t = 3.5;
                self.falling = [false; CELLS];
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        let nx = self.mx as isize + dx;
                        let ny = self.my as isize + dy;
                        if nx >= 1
                            && nx < (COLS - 1) as isize
                            && ny >= 1
                            && ny < (ROWS - 1) as isize
                        {
                            let idx = cell_idx(nx as usize, ny as usize);
                            if self.grid[idx] == Tile::Dirt {
                                self.grid[idx] = Tile::Empty;
                            }
                        }
                    }
                }
                self.caption = "Cedar Anchor: boulder gravity frozen for 3.5s.";
            }
            DashMutator::SlagBlast => {
                self.blast_flash_t = 0.8;
                let mut converted = 0u32;
                for y in 1..(ROWS - 1) {
                    for x in 1..(COLS - 1) {
                        let dist = x.abs_diff(self.mx) + y.abs_diff(self.my);
                        let idx = cell_idx(x, y);
                        if dist <= 2 && self.grid[idx] == Tile::Boulder {
                            self.grid[idx] = Tile::Gem;
                            self.falling[idx] = false;
                            converted += 1;
                        }
                    }
                }
                self.score += converted * 75;
                self.caption = "Slag Blast: nearby boulders shattered into gems.";
            }
            DashMutator::PrismShift => {
                self.blast_flash_t = 0.8;
                let mut shifted = 0u32;
                for x in 1..(COLS - 1) {
                    let idx = cell_idx(x, self.my);
                    if self.grid[idx] == Tile::Dirt {
                        self.grid[idx] = Tile::Gem;
                        shifted += 1;
                    }
                }
                self.score += shifted * 25;
                self.caption = "Prism Shift: cavern row dirt crystallized into gems.";
            }
        }
        push_ring(
            &mut self.rings,
            [wx, wy, 0.5],
            self.world.optics(self.cvd_safe).primary,
            MAX_RINGS,
            self.reduced_motion,
        );
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            16,
            self.world.optics(self.cvd_safe).secondary,
            [wx, wy, 0.45],
            MAX_SPARKS,
        );
        self.push_audio(audio, AudioCue::SpecialBlast);
    }

    fn lose_life(&mut self, audio: &mut Vec<u8>) {
        self.lives -= 1;
        let (wx, wy) = cell_xy(self.mx, self.my);
        push_ring(
            &mut self.rings,
            [wx, wy, 0.55],
            self.world.optics(self.cvd_safe).hazard,
            MAX_RINGS,
            self.reduced_motion,
        );
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            18,
            self.world.optics(self.cvd_safe).hazard,
            [wx, wy, 0.4],
            MAX_SPARKS,
        );
        self.push_audio(audio, AudioCue::Crash);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Cavern collapse. Press Restart to dig again.";
        } else {
            self.load_stage(self.stage);
        }
    }

    fn collect_gem(&mut self, x: usize, y: usize, audio: &mut Vec<u8>) {
        self.gems += 1;
        self.score += 100;
        let (wx, wy) = cell_xy(x, y);
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            10,
            self.world.optics(self.cvd_safe).primary,
            [wx, wy, 0.4],
            MAX_SPARKS,
        );
        self.push_audio(audio, AudioCue::Pickup);
        if !self.exit_open && self.gems >= self.quota {
            self.exit_open = true;
            self.grid[cell_idx(self.exit_pos.0, self.exit_pos.1)] = Tile::Exit;
            let (ex, ey) = cell_xy(self.exit_pos.0, self.exit_pos.1);
            push_ring(
                &mut self.rings,
                [ex, ey, 0.6],
                self.world.optics(self.cvd_safe).iso,
                MAX_RINGS,
                self.reduced_motion,
            );
            self.push_audio(audio, AudioCue::GemMatch);
            self.caption = "Quota met! Reach the glowing exit portal.";
        }
    }

    fn try_move(&mut self, dx: isize, dy: isize, audio: &mut Vec<u8>) {
        let nx = self.mx as isize + dx;
        let ny = self.my as isize + dy;
        if nx < 0 || ny < 0 || nx >= COLS as isize || ny >= ROWS as isize {
            return;
        }
        let (ux, uy) = (nx as usize, ny as usize);
        let idx = cell_idx(ux, uy);
        match self.grid[idx] {
            Tile::Empty => {
                self.mx = ux;
                self.my = uy;
                self.push_audio(audio, AudioCue::Step);
            }
            Tile::Dirt => {
                self.grid[idx] = Tile::Empty;
                self.mx = ux;
                self.my = uy;
                self.score += 10;
                self.push_audio(audio, AudioCue::Step);
            }
            Tile::Gem => {
                self.grid[idx] = Tile::Empty;
                self.falling[idx] = false;
                self.mx = ux;
                self.my = uy;
                self.collect_gem(ux, uy, audio);
            }
            Tile::Boulder if dy == 0 => {
                let bx = nx + dx;
                if bx >= 1 && bx < (COLS - 1) as isize {
                    let bidx = cell_idx(bx as usize, uy);
                    if self.grid[bidx] == Tile::Empty && !self.falling[idx] {
                        self.grid[bidx] = Tile::Boulder;
                        self.grid[idx] = Tile::Empty;
                        self.mx = ux;
                        self.my = uy;
                        self.push_audio(audio, AudioCue::LaneShift);
                    }
                }
            }
            Tile::Exit if self.exit_open => {
                self.score += 500;
                self.push_audio(audio, AudioCue::StageClear);
                if self.stage + 1 < MAX_STAGE {
                    self.load_stage(self.stage + 1);
                } else {
                    self.victory = true;
                    self.caption = "All caverns cleared! Cyber Dash victory.";
                }
            }
            _ => {}
        }
    }

    fn crush_fly(&mut self, fx: usize, fy: usize, audio: &mut Vec<u8>) {
        self.score += 250;
        let (wx, wy) = cell_xy(fx, fy);
        push_ring(
            &mut self.rings,
            [wx, wy, 0.5],
            self.world.optics(self.cvd_safe).primary,
            MAX_RINGS,
            self.reduced_motion,
        );
        for dy in -1isize..=1 {
            for dx in -1isize..=1 {
                let nx = (fx as isize + dx).clamp(1, (COLS - 2) as isize) as usize;
                let ny = (fy as isize + dy).clamp(1, (ROWS - 2) as isize) as usize;
                let nidx = cell_idx(nx, ny);
                if self.grid[nidx] != Tile::Wall && (nx, ny) != self.exit_pos {
                    self.grid[nidx] = Tile::Gem;
                    self.falling[nidx] = false;
                }
            }
        }
        self.push_audio(audio, AudioCue::SpecialBlast);
    }

    fn step_gravity(&mut self, audio: &mut Vec<u8>) {
        let mut next_fall = [false; CELLS];
        let mut hit_miner = false;
        let mut crushed = Vec::new();
        for y in (1..(ROWS - 1)).rev() {
            for x in 1..(COLS - 1) {
                let idx = cell_idx(x, y);
                let tile = self.grid[idx];
                if !is_rounded(tile) {
                    continue;
                }
                let below_idx = cell_idx(x, y + 1);
                let below = self.grid[below_idx];
                let below_miner = x == self.mx && y + 1 == self.my;
                let below_fly = self.flies.iter().position(|f| f.x == x && f.y == y + 1);

                if below == Tile::Empty && !below_miner && below_fly.is_none() {
                    self.grid[below_idx] = tile;
                    self.grid[idx] = Tile::Empty;
                    next_fall[below_idx] = true;
                } else if self.falling[idx] && below_miner {
                    hit_miner = true;
                } else if self.falling[idx]
                    && let Some(fi) = below_fly
                {
                    crushed.push(fi);
                    self.grid[idx] = Tile::Empty;
                } else if is_rounded(below) {
                    let dl = self.grid[cell_idx(x - 1, y)] == Tile::Empty
                        && self.grid[cell_idx(x - 1, y + 1)] == Tile::Empty
                        && !(x - 1 == self.mx && (y == self.my || y + 1 == self.my));
                    let dr = self.grid[cell_idx(x + 1, y)] == Tile::Empty
                        && self.grid[cell_idx(x + 1, y + 1)] == Tile::Empty
                        && !(x + 1 == self.mx && (y == self.my || y + 1 == self.my));
                    if dl {
                        let dest = cell_idx(x - 1, y + 1);
                        self.grid[dest] = tile;
                        self.grid[idx] = Tile::Empty;
                        next_fall[dest] = true;
                    } else if dr {
                        let dest = cell_idx(x + 1, y + 1);
                        self.grid[dest] = tile;
                        self.grid[idx] = Tile::Empty;
                        next_fall[dest] = true;
                    }
                }
            }
        }
        self.falling = next_fall;
        if !crushed.is_empty() {
            crushed.sort_unstable();
            crushed.dedup();
            for fi in crushed.into_iter().rev() {
                let f = self.flies.swap_remove(fi);
                self.crush_fly(f.x, f.y, audio);
            }
        }
        if hit_miner {
            self.lose_life(audio);
        }
    }

    fn step_fireflies(&mut self, audio: &mut Vec<u8>) {
        let dirs: [(isize, isize); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
        let mut hit_miner = false;
        for f in &mut self.flies {
            let mut moved = false;
            for turn in [3usize, 0, 1, 2] {
                let nd = (usize::from(f.dir) + turn) % 4;
                let (dx, dy) = dirs[nd];
                let nx = f.x as isize + dx;
                let ny = f.y as isize + dy;
                if nx >= 1
                    && nx < (COLS - 1) as isize
                    && ny >= 1
                    && ny < (ROWS - 1) as isize
                    && self.grid[cell_idx(nx as usize, ny as usize)] == Tile::Empty
                {
                    f.x = nx as usize;
                    f.y = ny as usize;
                    f.dir = nd as u8;
                    moved = true;
                    break;
                }
            }
            if !moved {
                f.dir = (f.dir + 2) % 4;
            }
            if f.x == self.mx && f.y == self.my {
                hit_miner = true;
            }
        }
        if hit_miner {
            self.lose_life(audio);
        }
    }
}

impl<W: WorldPack> FlagshipGame for DashGame<W> {
    fn tick(&mut self, dt: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt = dt.clamp(0.0, 0.05);
        self.time_s += dt;
        step_sparks(&mut self.sparks, dt, -9.0);
        step_rings(&mut self.rings, dt, 0.45);
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;

        let edges = input.actions & !self.prev_actions;
        self.prev_actions = input.actions;
        if (input.options & OPT_RESTART) != 0 {
            *self = Self::new(self.world, self.utc_day, 0, input.options);
            return;
        }
        if (edges & IN_STAGE_NEXT) != 0 && self.stage + 1 < MAX_STAGE {
            self.load_stage(self.stage + 1);
            return;
        }
        if self.game_over || self.victory {
            return;
        }
        if self.mut_cd > 0.0 {
            self.mut_cd = (self.mut_cd - dt).max(0.0);
        }
        if self.stasis_t > 0.0 {
            self.stasis_t = (self.stasis_t - dt).max(0.0);
        }
        if self.blast_flash_t > 0.0 {
            self.blast_flash_t = (self.blast_flash_t - dt).max(0.0);
        }
        if (edges & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }

        self.move_cd = (self.move_cd - dt).max(0.0);
        if self.move_cd <= 0.0 {
            let (dx, dy) = if (input.actions & IN_LEFT) != 0 {
                (-1, 0)
            } else if (input.actions & IN_RIGHT) != 0 {
                (1, 0)
            } else if (input.actions & IN_JUMP) != 0 || (input.actions & IN_SWAP) != 0 {
                (0, -1)
            } else if (input.actions & IN_ROLL) != 0 {
                (0, 1)
            } else {
                (0, 0)
            };
            if dx != 0 || dy != 0 {
                self.try_move(dx, dy, audio);
                self.move_cd = MOVE_CD;
            }
        }

        if self.stasis_t <= 0.0 {
            self.grav_cd -= dt;
            if self.grav_cd <= 0.0 {
                self.grav_cd = GRAV_CD;
                self.step_gravity(audio);
            }
        }
        self.fly_cd -= dt;
        if self.fly_cd <= 0.0 {
            self.fly_cd = FLY_CD;
            self.step_fireflies(audio);
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let o = self.world.optics(self.cvd_safe);
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [0.0, -0.6, 19.5], [0.0, 0.0, 0.0], 0.54);
        frame.set_env(
            [0.020, 0.026, 0.056],
            0.012,
            [0.92, 0.96, 1.0],
            o.primary,
            0.16,
        );
        frame.mat_trs(
            MeshId::Slab,
            [0.0, 0.0, -0.62],
            [BOARD_W + 0.6, BOARD_H + 0.6, 0.24],
            [0.020, 0.026, 0.050],
            0.0,
            MAT_LACQUER,
        );
        for y in 0..ROWS {
            for x in 0..COLS {
                let (wx, wy) = cell_xy(x, y);
                match self.grid[cell_idx(x, y)] {
                    Tile::Empty => {}
                    Tile::Dirt => frame.mat_trs(
                        MeshId::BevelCube,
                        [wx, wy, 0.0],
                        [TILE_S * 0.92, TILE_S * 0.92, 0.34],
                        [0.14, 0.11, 0.18],
                        0.08,
                        MAT_LACQUER,
                    ),
                    Tile::Wall => frame.mat_trs(
                        MeshId::BevelCube,
                        [wx, wy, 0.22],
                        [TILE_S * 0.95, TILE_S * 0.95, 0.62],
                        o.iso,
                        0.32,
                        MAT_CHROME,
                    ),
                    Tile::Boulder => frame.mat_trs(
                        MeshId::Orb,
                        [wx, wy, 0.28],
                        [TILE_S * 0.44, TILE_S * 0.44, TILE_S * 0.44],
                        if self.stasis_t > 0.0 {
                            o.primary
                        } else {
                            [0.54, 0.58, 0.68]
                        },
                        if self.stasis_t > 0.0 { 0.85 } else { 0.25 },
                        MAT_CHROME,
                    ),
                    Tile::Gem => frame.mat_trs(
                        MeshId::CutDiamond,
                        [wx, wy, 0.30],
                        [TILE_S * 0.36, TILE_S * 0.36, TILE_S * 0.46],
                        o.primary,
                        0.92,
                        MAT_ENERGY,
                    ),
                    Tile::Exit => frame.mat_trs(
                        MeshId::Ring,
                        [wx, wy, 0.36],
                        [TILE_S * 0.52, TILE_S * 0.52, 0.24],
                        o.secondary,
                        1.2,
                        MAT_ENERGY,
                    ),
                }
            }
        }
        // Miner avatar.
        let (mx, my) = cell_xy(self.mx, self.my);
        frame.mat_trs(
            MeshId::OctaGem,
            [mx, my, 0.40],
            [TILE_S * 0.38, TILE_S * 0.38, TILE_S * 0.52],
            o.secondary,
            0.95,
            MAT_ENERGY,
        );
        if self.stasis_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                [mx, my, 0.46],
                [TILE_S * 0.72, TILE_S * 0.72, 0.14],
                o.primary,
                1.0,
                MAT_ENERGY,
            );
        }
        // Firefly patrols.
        for f in &self.flies {
            let (fx, fy) = cell_xy(f.x, f.y);
            frame.mat_trs(
                MeshId::StarFacet,
                [fx, fy, 0.36],
                [TILE_S * 0.36, TILE_S * 0.36, TILE_S * 0.36],
                o.hazard,
                1.1,
                MAT_ENERGY,
            );
        }
        frame.emit_rings(&self.rings, 0.32, 0.30, 1.8);
        frame.emit_streaks(&self.sparks, 0.08, 0.40, 1.4);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [
            self.game_over,
            self.victory,
            self.mutator_active(),
            self.exit_open,
        ];
        let ex = format!(
            "Cavern {}/{MAX_STAGE} | Gems {}/{} | Boulders {} | Exit {}",
            self.stage + 1,
            self.gems,
            self.quota,
            self.boulder_count(),
            if self.exit_open { "OPEN" } else { "LOCK" }
        );
        HudSnapshot::make(
            self.world.dash_title(),
            self.utc_day,
            i64::from(self.score),
            ("Lives", i64::from(self.lives)),
            ("Gems", i64::from(self.gems)),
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
            self.exit_open,
        )
    }
}
