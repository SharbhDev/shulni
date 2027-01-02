//! Pure-Rust 3D Neon Pipe Conduit Grid (`gid = 48`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, PipeMutator, WorldPack};

const MAX_STAGE: u8 = 3;
const GRID: usize = 7;
const SRC_X: usize = 0;
const SRC_Y: usize = 3;
const MUT_CD: f32 = 8.5;
const MAX_SPARKS: usize = 64;
const MAX_RINGS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PipeKind {
    H,
    V,
    Ne,
    Nw,
    Se,
    Sw,
    Cross,
}

impl PipeKind {
    fn from_idx(i: u64) -> Self {
        match i % 7 {
            0 => Self::H,
            1 => Self::V,
            2 => Self::Ne,
            3 => Self::Nw,
            4 => Self::Se,
            5 => Self::Sw,
            _ => Self::Cross,
        }
    }

    // Dirs: 0=N, 1=E, 2=S, 3=W (entry port on tile).
    fn exit_port(self, entry: u8) -> Option<u8> {
        match (self, entry) {
            (Self::H, 1) => Some(3),
            (Self::H, 3) => Some(1),
            (Self::V, 0) => Some(2),
            (Self::V, 2) => Some(0),
            (Self::Ne, 0) => Some(1),
            (Self::Ne, 1) => Some(0),
            (Self::Nw, 0) => Some(3),
            (Self::Nw, 3) => Some(0),
            (Self::Se, 2) => Some(1),
            (Self::Se, 1) => Some(2),
            (Self::Sw, 2) => Some(3),
            (Self::Sw, 3) => Some(2),
            (Self::Cross, d) if d < 4 => Some((d + 2) % 4),
            _ => None,
        }
    }

    fn ports(self) -> [bool; 4] {
        match self {
            Self::H => [false, true, false, true],
            Self::V => [true, false, true, false],
            Self::Ne => [true, true, false, false],
            Self::Nw => [true, false, false, true],
            Self::Se => [false, true, true, false],
            Self::Sw => [false, false, true, true],
            Self::Cross => [true, true, true, true],
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Cell {
    kind: Option<PipeKind>,
    fills: u8,
}

/// Deterministic 3D conduit routing puzzle (`Pipe Dream` homage).
pub struct PipeGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    cvd_safe: bool,
    reduced_motion: bool,
    stage: u8,
    score: u32,
    lives: i32,
    cx: usize,
    cy: usize,
    fx: usize,
    fy: usize,
    entry_dir: u8,
    grace_t: f32,
    flow_p: f32,
    flow_len: u32,
    goal_len: u32,
    queue: [PipeKind; 4],
    cells: [Cell; GRID * GRID],
    time_s: f32,
    mut_cd: f32,
    mut_t: f32,
    prev_actions: u32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> PipeGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0x919E_0048;
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(seed.max(1)),
            cvd_safe: (opt_flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (opt_flags & OPT_REDUCED_MOTION) != 0,
            stage: stage.min(MAX_STAGE - 1),
            score: 0,
            lives: 3,
            cx: 2,
            cy: SRC_Y,
            fx: SRC_X,
            fy: SRC_Y,
            entry_dir: 3,
            grace_t: 3.5,
            flow_p: 0.0,
            flow_len: 1,
            goal_len: 10,
            queue: [PipeKind::H, PipeKind::Cross, PipeKind::V, PipeKind::Ne],
            cells: [Cell {
                kind: None,
                fills: 0,
            }; GRID * GRID],
            time_s: 0.0,
            mut_cd: 0.0,
            mut_t: 0.0,
            prev_actions: 0,
            game_over: false,
            victory: false,
            caption: world.pipe_caption_start(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        g.load_stage(g.stage);
        g
    }

    pub fn grid_size(&self) -> usize {
        GRID
    }

    pub fn placed_count(&self) -> usize {
        self.cells.iter().filter(|c| c.kind.is_some()).count()
    }

    pub fn flow_len(&self) -> u32 {
        self.flow_len
    }

    pub fn goal_len(&self) -> u32 {
        self.goal_len
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0
    }

    fn idx(x: usize, y: usize) -> usize {
        y * GRID + x
    }

    fn world_pos(x: usize, y: usize) -> [f32; 3] {
        [(x as f32 - 3.0) * 2.1, 0.35, (y as f32 - 3.0) * 2.1]
    }

    fn push_audio(&self, audio: &mut Vec<u8>, cue: AudioCue) {
        if audio.len() < 32 {
            audio.push(cue as u8);
        }
    }

    fn step_cell(x: usize, y: usize, dir: u8) -> Option<(usize, usize)> {
        match dir {
            0 if y > 0 => Some((x, y - 1)),
            1 if x + 1 < GRID => Some((x + 1, y)),
            2 if y + 1 < GRID => Some((x, y + 1)),
            3 if x > 0 => Some((x - 1, y)),
            _ => None,
        }
    }

    fn load_stage(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        self.cx = 2;
        self.cy = SRC_Y;
        self.fx = SRC_X;
        self.fy = SRC_Y;
        self.entry_dir = 3;
        self.grace_t = 3.5;
        self.flow_p = 0.0;
        self.flow_len = 1;
        self.goal_len = 10 + u32::from(self.stage) * 4;
        self.mut_t = 0.0;
        self.cells = [Cell {
            kind: None,
            fills: 0,
        }; GRID * GRID];
        self.cells[Self::idx(SRC_X, SRC_Y)] = Cell {
            kind: Some(PipeKind::H),
            fills: 1,
        };
        for q in &mut self.queue {
            *q = PipeKind::from_idx(self.rng.next_u64());
        }
        self.queue[0] = PipeKind::H;
        self.sparks.clear();
        self.rings.clear();
        self.caption = self.world.pipe_caption_start();
    }

    fn place_at_cursor(&mut self, audio: &mut Vec<u8>) {
        if self.cx == SRC_X && self.cy == SRC_Y {
            self.push_audio(audio, AudioCue::GemReject);
            return;
        }
        let cell = &mut self.cells[Self::idx(self.cx, self.cy)];
        if cell.fills > 0 {
            self.push_audio(audio, AudioCue::GemReject);
            return;
        }
        let piece = self.queue[0];
        cell.kind = Some(piece);
        self.queue[0] = self.queue[1];
        self.queue[1] = self.queue[2];
        self.queue[2] = self.queue[3];
        self.queue[3] = PipeKind::from_idx(self.rng.next_u64());
        let o = self.world.optics(self.cvd_safe);
        push_ring(
            &mut self.rings,
            Self::world_pos(self.cx, self.cy),
            o.primary,
            MAX_RINGS,
            self.reduced_motion,
        );
        self.score += 15;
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
            Self::world_pos(self.fx, self.fy),
            o.secondary,
            12,
        );
        match self.world.pipe_mutator() {
            PipeMutator::CedarFreeze => {
                self.score += 100;
                self.caption = "Cedar Freeze active: plasma flow halted for 4 seconds.";
            }
            PipeMutator::SlagCross => {
                self.queue[0] = PipeKind::Cross;
                self.queue[1] = PipeKind::Cross;
                self.score += 120;
                self.caption = "Slag Cross active: next two tiles upgraded and flow slowed.";
            }
            PipeMutator::PrismFlush => {
                if let Some(kind) = self.cells[Self::idx(self.fx, self.fy)].kind
                    && let Some(out) = kind.exit_port(self.entry_dir)
                    && let Some((nx, ny)) = Self::step_cell(self.fx, self.fy, out)
                    && self.cells[Self::idx(nx, ny)].fills == 0
                {
                    self.cells[Self::idx(nx, ny)].kind = Some(PipeKind::Cross);
                }
                self.score += 110;
                self.caption = "Prism Flush active: cross conduit placed ahead of flow.";
            }
        }
        self.push_audio(audio, AudioCue::SpecialBlast);
    }

    fn advance_flow(&mut self, audio: &mut Vec<u8>) -> bool {
        let cur = self.cells[Self::idx(self.fx, self.fy)];
        let Some(kind) = cur.kind else {
            return false;
        };
        let Some(out_dir) = kind.exit_port(self.entry_dir) else {
            return false;
        };
        let Some((nx, ny)) = Self::step_cell(self.fx, self.fy, out_dir) else {
            return false;
        };
        let next_entry = (out_dir + 2) % 4;
        let next_cell = &mut self.cells[Self::idx(nx, ny)];
        let Some(next_kind) = next_cell.kind else {
            return false;
        };
        if next_kind.exit_port(next_entry).is_none() {
            return false;
        }
        let max_fills = if next_kind == PipeKind::Cross { 2 } else { 1 };
        if next_cell.fills >= max_fills {
            return false;
        }
        next_cell.fills += 1;
        let is_cross_bonus = next_cell.fills == 2;
        self.fx = nx;
        self.fy = ny;
        self.entry_dir = next_entry;
        self.flow_len += 1;
        let flush_mul = if self.mut_t > 0.0 && self.world.pipe_mutator() == PipeMutator::PrismFlush
        {
            2
        } else {
            1
        };
        self.score += (if is_cross_bonus { 250 } else { 100 }) * flush_mul;
        self.push_audio(
            audio,
            if is_cross_bonus {
                AudioCue::Cascade
            } else {
                AudioCue::Pickup
            },
        );
        true
    }
}

impl<W: WorldPack> FlagshipGame for PipeGame<W> {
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

        if (fresh & IN_LEFT) != 0 && self.cx > 0 {
            self.cx -= 1;
            self.push_audio(audio, AudioCue::Step);
        } else if (fresh & IN_RIGHT) != 0 && self.cx + 1 < GRID {
            self.cx += 1;
            self.push_audio(audio, AudioCue::Step);
        }
        if (fresh & IN_JUMP) != 0 && self.cy > 0 {
            self.cy -= 1;
            self.push_audio(audio, AudioCue::LaneShift);
        } else if (fresh & IN_ROLL) != 0 && self.cy + 1 < GRID {
            self.cy += 1;
            self.push_audio(audio, AudioCue::LaneShift);
        }
        if (fresh & IN_SWAP) != 0 {
            self.place_at_cursor(audio);
        }
        if (fresh & IN_BOARD) != 0 && self.mut_cd <= 0.0 {
            self.trigger_mutator(audio);
        }

        let frozen = self.mut_t > 0.0 && self.world.pipe_mutator() == PipeMutator::CedarFreeze;
        if !frozen {
            if self.grace_t > 0.0 {
                self.grace_t = (self.grace_t - dt).max(0.0);
            } else {
                let slow =
                    if self.mut_t > 0.0 && self.world.pipe_mutator() == PipeMutator::SlagCross {
                        0.5
                    } else {
                        1.0
                    };
                self.flow_p += dt * (0.48 + f32::from(self.stage) * 0.14) * slow;
                if self.flow_p >= 1.0 {
                    self.flow_p -= 1.0;
                    if !self.advance_flow(audio) {
                        self.lives -= 1;
                        self.push_audio(audio, AudioCue::Crash);
                        if self.lives <= 0 {
                            self.game_over = true;
                            self.caption = "Conduit breach! Press R to restart.";
                        } else {
                            let s = self.stage;
                            self.load_stage(s);
                            self.caption = "Fluid leaked! Resetting stage grid.";
                        }
                        return;
                    }
                }
            }
        }

        if self.flow_len >= self.goal_len {
            self.score += 500 + (self.flow_len - self.goal_len) * 150;
            self.push_audio(audio, AudioCue::StageClear);
            if self.stage + 1 < MAX_STAGE {
                self.load_stage(self.stage + 1);
                self.caption = "Line sealed! Advancing to next circuit.";
            } else {
                self.victory = true;
                self.caption = "All 3 conduit circuits sealed! Master engineer victory.";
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
                let p = Self::world_pos(x, y);
                let is_cur = x == self.cx && y == self.cy;
                let base_col = if is_cur { o.iso } else { [0.07, 0.11, 0.19] };
                frame.mat_trs(
                    MeshId::Slab,
                    [p[0], 0.0, p[2]],
                    [1.92, 0.22, 1.92],
                    base_col,
                    if is_cur { 0.85 } else { 0.16 },
                    MAT_LACQUER,
                );
                let cell = self.cells[Self::idx(x, y)];
                if let Some(kind) = cell.kind {
                    let col = if cell.fills > 0 {
                        o.primary
                    } else {
                        o.secondary
                    };
                    let ports = kind.ports();
                    frame.mat_trs(
                        MeshId::Orb,
                        [p[0], 0.48, p[2]],
                        [0.48, 0.36, 0.48],
                        col,
                        if cell.fills > 0 { 1.35 } else { 0.85 },
                        MAT_CHROME,
                    );
                    let offs = [(0.0, -0.52), (0.52, 0.0), (0.0, 0.52), (-0.52, 0.0)];
                    let szs = [(0.36, 0.95), (0.95, 0.36), (0.36, 0.95), (0.95, 0.36)];
                    for d in 0..4 {
                        if ports[d] {
                            frame.mat_trs(
                                MeshId::Slab,
                                [p[0] + offs[d].0, 0.44, p[2] + offs[d].1],
                                [szs[d].0, 0.3, szs[d].1],
                                col,
                                if cell.fills > 0 { 1.2 } else { 0.65 },
                                MAT_ENERGY,
                            );
                        }
                    }
                }
            }
        }
        let fp = Self::world_pos(self.fx, self.fy);
        frame.mat_trs(
            MeshId::Orb,
            [fp[0], 0.78, fp[2]],
            [0.52, 0.52, 0.52],
            if self.mut_t > 0.0 { o.iso } else { o.hazard },
            1.5,
            MAT_ENERGY,
        );
        frame.emit_rings(&self.rings, 0.24, 0.24, 1.4);
        frame.emit_streaks(&self.sparks, 0.08, 0.34, 1.3);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [self.game_over, self.victory, self.mutator_active(), false];
        let flow = i64::from(self.flow_len);
        let goal = i64::from(self.goal_len);
        let ex = format!(
            "Circuit {}/{MAX_STAGE} | Flow {flow}/{goal} | Lives {}",
            self.stage + 1,
            self.lives
        );
        HudSnapshot::make(
            self.world.pipe_title(),
            self.utc_day,
            i64::from(self.score),
            ("Flow", flow),
            ("Goal", goal),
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
