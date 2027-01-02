//! Pure-Rust 3D Neon Push Sokoban Grid (`gid = 50`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, PushMutator, WorldPack};

const MAX_STAGE: u8 = 3;
const GRID: usize = 7;
const CELLS: usize = GRID * GRID;
const MUT_CD: f32 = 8.0;
const MAX_SPARKS: usize = 64;
const MAX_RINGS: usize = 12;

const WALL: u8 = 1;
const DOCK: u8 = 2;
const BOX: u8 = 4;

#[derive(Clone, Copy)]
struct Snap(usize, usize, u32, [u8; CELLS]);

/// Deterministic 3D Sokoban crate-docking puzzle.
pub struct PushGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    cvd_safe: bool,
    reduced_motion: bool,
    stage: u8,
    score: u32,
    moves: u32,
    px: usize,
    py: usize,
    dx: i32,
    dy: i32,
    boxes: u32,
    docked: u32,
    cells: [u8; CELLS],
    undo: Option<Snap>,
    time_s: f32,
    mut_cd: f32,
    mut_t: f32,
    prev_actions: u32,
    victory: bool,
    caption: &'static str,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> PushGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0x919E_0050;
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(seed.max(1)),
            cvd_safe: (opt_flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (opt_flags & OPT_REDUCED_MOTION) != 0,
            stage: stage.min(MAX_STAGE - 1),
            score: 0,
            moves: 0,
            px: 1,
            py: 3,
            dx: 1,
            dy: 0,
            boxes: 0,
            docked: 0,
            cells: [0; CELLS],
            undo: None,
            time_s: 0.0,
            mut_cd: 0.0,
            mut_t: 0.0,
            prev_actions: 0,
            victory: false,
            caption: world.push_caption_start(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        let s = g.stage;
        g.load_stage(s);
        g
    }

    pub fn grid_size(&self) -> usize {
        GRID
    }

    pub fn docked_count(&self) -> u32 {
        self.docked
    }

    pub fn crate_count(&self) -> u32 {
        self.boxes
    }

    pub fn moves(&self) -> u32 {
        self.moves
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0
    }

    fn idx(x: usize, y: usize) -> usize {
        y * GRID + x
    }

    fn world_pos(x: usize, y: usize) -> [f32; 3] {
        let s = (GRID - 1) as f32 * 0.5;
        [(x as f32 - s) * 2.1, 0.0, (y as f32 - s) * 2.1]
    }

    fn push_audio(&self, audio: &mut Vec<u8>, cue: AudioCue) {
        if audio.len() < 32 {
            audio.push(cue as u8);
        }
    }

    fn recount(&mut self) {
        self.boxes = self.cells.iter().filter(|&&c| (c & BOX) != 0).count() as u32;
        self.docked = self
            .cells
            .iter()
            .filter(|&&c| (c & (BOX | DOCK)) == (BOX | DOCK))
            .count() as u32;
    }

    fn load_stage(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        self.cells = [0; CELLS];
        for i in 0..GRID {
            self.cells[Self::idx(i, 0)] = WALL;
            self.cells[Self::idx(i, GRID - 1)] = WALL;
            self.cells[Self::idx(0, i)] = WALL;
            self.cells[Self::idx(GRID - 1, i)] = WALL;
        }
        let (px, py) = match self.stage {
            0 => {
                self.cells[Self::idx(5, 3)] |= DOCK;
                self.cells[Self::idx(3, 5)] |= DOCK;
                self.cells[Self::idx(2, 3)] |= BOX;
                self.cells[Self::idx(3, 2)] |= BOX;
                (1, 3)
            }
            1 => {
                self.cells[Self::idx(3, 4)] |= WALL;
                self.cells[Self::idx(5, 2)] |= DOCK;
                self.cells[Self::idx(4, 5)] |= DOCK;
                self.cells[Self::idx(2, 2)] |= BOX;
                self.cells[Self::idx(4, 3)] |= BOX;
                (1, 2)
            }
            _ => {
                self.cells[Self::idx(1, 4)] |= WALL;
                self.cells[Self::idx(5, 2)] |= DOCK;
                self.cells[Self::idx(3, 5)] |= DOCK;
                self.cells[Self::idx(4, 5)] |= DOCK;
                self.cells[Self::idx(2, 2)] |= BOX;
                self.cells[Self::idx(3, 3)] |= BOX;
                self.cells[Self::idx(4, 2)] |= BOX;
                (1, 1)
            }
        };
        (self.px, self.py, self.dx, self.dy) = (px, py, 1, 0);
        (self.moves, self.undo, self.mut_t) = (0, None, 0.0);
        self.recount();
    }

    fn try_move(&mut self, dx: i32, dy: i32, audio: &mut Vec<u8>) {
        (self.dx, self.dy) = (dx, dy);
        let (nx, ny) = (self.px as i32 + dx, self.py as i32 + dy);
        if !(0..GRID as i32).contains(&nx) || !(0..GRID as i32).contains(&ny) {
            return;
        }
        let (ux, uy) = (nx as usize, ny as usize);
        let ni = Self::idx(ux, uy);
        if (self.cells[ni] & WALL) != 0 {
            return self.push_audio(audio, AudioCue::Crash);
        }
        if (self.cells[ni] & BOX) != 0 {
            let (bx, by) = (nx + dx, ny + dy);
            if !(0..GRID as i32).contains(&bx) || !(0..GRID as i32).contains(&by) {
                return;
            }
            let bi = Self::idx(bx as usize, by as usize);
            if (self.cells[bi] & (WALL | BOX)) != 0 {
                return self.push_audio(audio, AudioCue::Crash);
            }
            self.undo = Some(Snap(self.px, self.py, self.moves, self.cells));
            self.cells[ni] &= !BOX;
            self.cells[bi] |= BOX;
            self.score += 25;
            if (self.cells[bi] & DOCK) != 0 {
                let p = Self::world_pos(bx as usize, by as usize);
                emit_sparks(
                    &mut self.sparks,
                    &mut self.rng,
                    self.reduced_motion,
                    MAX_SPARKS,
                    p,
                    [0.22, 0.96, 0.72],
                    10,
                );
                self.score += 100;
            }
        } else {
            self.undo = Some(Snap(self.px, self.py, self.moves, self.cells));
        }
        (self.px, self.py) = (ux, uy);
        self.moves += 1;
        self.recount();
        self.push_audio(audio, AudioCue::Step);
    }

    fn snap_one_crate(&mut self) {
        let src = (0..CELLS).find(|&i| (self.cells[i] & BOX) != 0 && (self.cells[i] & DOCK) == 0);
        let dst = (0..CELLS).find(|&i| (self.cells[i] & DOCK) != 0 && (self.cells[i] & BOX) == 0);
        if let (Some(s), Some(d)) = (src, dst) {
            self.cells[s] &= !BOX;
            self.cells[d] |= BOX;
            self.recount();
        }
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        (self.mut_cd, self.mut_t) = (MUT_CD, 3.0);
        let p = Self::world_pos(self.px, self.py);
        push_ring(
            &mut self.rings,
            p,
            [0.22, 0.94, 1.0],
            MAX_RINGS,
            self.reduced_motion,
        );
        if self.world.push_mutator() == PushMutator::PrismSlide {
            let (mut bx, mut by) = (self.px as i32 + self.dx, self.py as i32 + self.dy);
            let mut slid = false;
            if (0..GRID as i32).contains(&bx)
                && (0..GRID as i32).contains(&by)
                && (self.cells[Self::idx(bx as usize, by as usize)] & BOX) != 0
            {
                loop {
                    let (tx, ty) = (bx + self.dx, by + self.dy);
                    if !(0..GRID as i32).contains(&tx) || !(0..GRID as i32).contains(&ty) {
                        break;
                    }
                    let ti = Self::idx(tx as usize, ty as usize);
                    if (self.cells[ti] & (WALL | BOX)) != 0 {
                        break;
                    }
                    self.cells[Self::idx(bx as usize, by as usize)] &= !BOX;
                    self.cells[ti] |= BOX;
                    (bx, by, slid) = (tx, ty, true);
                }
                self.recount();
            }
            if !slid {
                self.snap_one_crate();
            }
            self.caption = "Prism Slide propelled a crate into dock alignment!";
        } else {
            self.snap_one_crate();
            self.caption = "Magnetic hoist docked one loose crate!";
        }
        self.score += 150;
        self.push_audio(audio, AudioCue::StageClear);
    }
}

impl<W: WorldPack> FlagshipGame for PushGame<W> {
    fn tick(&mut self, dt: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt = dt.clamp(0.0, 0.05);
        self.time_s += dt;
        step_sparks(&mut self.sparks, dt, 0.0);
        step_rings(&mut self.rings, dt, 0.6);
        let fresh = input.actions & !self.prev_actions;
        self.prev_actions = input.actions;
        if (input.options & OPT_RESTART) != 0 {
            (self.score, self.mut_cd, self.victory) = (0, 0.0, false);
            return self.load_stage(0);
        }
        if (fresh & IN_STAGE_NEXT) != 0 && self.stage + 1 < MAX_STAGE {
            return self.load_stage(self.stage + 1);
        }
        if self.victory {
            return;
        }
        (self.mut_cd, self.mut_t) = ((self.mut_cd - dt).max(0.0), (self.mut_t - dt).max(0.0));
        if (fresh & IN_LEFT) != 0 {
            self.try_move(-1, 0, audio);
        } else if (fresh & IN_RIGHT) != 0 {
            self.try_move(1, 0, audio);
        } else if (fresh & IN_JUMP) != 0 {
            self.try_move(0, -1, audio);
        } else if (fresh & IN_ROLL) != 0 {
            self.try_move(0, 1, audio);
        }
        if (fresh & IN_SWAP) != 0
            && let Some(Snap(px, py, mv, cells)) = self.undo.take()
        {
            (self.px, self.py, self.moves, self.cells) = (px, py, mv, cells);
            self.recount();
            self.push_audio(audio, AudioCue::LaneShift);
        }
        if (fresh & IN_BOARD) != 0 && self.mut_cd <= 0.0 {
            self.trigger_mutator(audio);
        }
        if self.boxes > 0 && self.docked >= self.boxes {
            self.score += 500;
            self.push_audio(audio, AudioCue::StageClear);
            if self.stage + 1 < MAX_STAGE {
                let next = self.stage + 1;
                self.load_stage(next);
                self.caption = "Warehouse docked! Advancing floor.";
            } else {
                self.victory = true;
                self.caption = "All 3 warehouses docked! Master loader victory.";
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let o = self.world.optics(self.cvd_safe);
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [0.0, 17.5, 11.5], [0.0, 0.0, 0.0], 0.56);
        frame.set_env(
            [0.012, 0.016, 0.036],
            0.01,
            [0.86, 0.94, 1.0],
            o.primary,
            0.14,
        );
        for y in 0..GRID {
            for x in 0..GRID {
                let (p, c) = (Self::world_pos(x, y), self.cells[Self::idx(x, y)]);
                let col = if (c & DOCK) != 0 {
                    o.primary
                } else {
                    [0.08, 0.12, 0.21]
                };
                frame.mat_trs(
                    MeshId::Slab,
                    [p[0], 0.08, p[2]],
                    [1.85, 0.16, 1.85],
                    col,
                    if (c & DOCK) != 0 { 0.65 } else { 0.15 },
                    MAT_LACQUER,
                );
                if (c & WALL) != 0 {
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [p[0], 0.72, p[2]],
                        [1.65, 1.15, 1.65],
                        [0.16, 0.21, 0.34],
                        0.22,
                        MAT_CHROME,
                    );
                } else if (c & BOX) != 0 {
                    let bc = if (c & DOCK) != 0 {
                        [0.22, 0.96, 0.72]
                    } else {
                        [0.98, 0.72, 0.22]
                    };
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [p[0], 0.72, p[2]],
                        [1.32, 1.05, 1.32],
                        bc,
                        0.85,
                        MAT_ENERGY,
                    );
                }
            }
        }
        let wp = Self::world_pos(self.px, self.py);
        frame.mat_trs(
            MeshId::Orb,
            [wp[0], 0.78, wp[2]],
            [0.58, 0.58, 0.58],
            o.iso,
            1.2,
            MAT_ENERGY,
        );
        frame.emit_rings(&self.rings, 0.24, 0.24, 1.4);
        frame.emit_streaks(&self.sparks, 0.08, 0.34, 1.3);
    }

    fn hud(&self) -> HudSnapshot {
        let ex = format!(
            "Floor {}/{MAX_STAGE} | Moves {}",
            self.stage + 1,
            self.moves
        );
        HudSnapshot::make(
            self.world.push_title(),
            self.utc_day,
            i64::from(self.score),
            ("Docked", i64::from(self.docked)),
            ("Goal", i64::from(self.boxes)),
            self.caption,
            [false, self.victory, self.mutator_active(), false],
            ex,
        )
    }

    fn header_flags(&self) -> u32 {
        pack_header_flags(
            true,
            false,
            self.victory,
            self.reduced_motion,
            self.mutator_active(),
            false,
        )
    }
}
