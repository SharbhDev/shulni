//! Pure-Rust 3D Neon Light-Cycles (`gid = 14`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_STAGE_NEXT, IN_SWAP, InputState, MeshId,
    OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_ASPHALT_WET, MAT_CARBON, MAT_CHROME, MAT_ENERGY, MAT_LACQUER,
    SceneFrame, ShockRing, Spark, pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{CycleMutator, FlagshipGame, WorldPack};
use core::f32::consts::FRAC_PI_2;

pub const GRID: usize = 32;
const CELLS: usize = GRID * GRID;
const CELL: f32 = 0.56;
const HALF: f32 = (GRID as f32) * 0.5;
const START_LIVES: i32 = 3;
const MAX_STAGE: u8 = 3;
const MAX_SPARKS: usize = 48;
const DIR_VEC: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

#[derive(Debug, Clone, Copy)]
struct CycleUnit {
    x: i32,
    z: i32,
    prev_x: i32,
    prev_z: i32,
    dir: u8,
    alive: bool,
    turn_q: i8,
}

impl CycleUnit {
    const fn new(x: i32, z: i32, dir: u8) -> Self {
        Self {
            x,
            z,
            prev_x: x,
            prev_z: z,
            dir,
            alive: true,
            turn_q: 0,
        }
    }
}

/// Deterministic pure-Rust 3D Neon Light-Cycles simulation.
pub struct CycleGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    stage: u8,
    rng: SplitMix64,
    time_s: f32,
    step_acc: f32,
    score: i64,
    lives: i32,
    grid: [u8; CELLS],
    units: [CycleUnit; 4],
    turbo: bool,
    phase_t: f32,
    mut_cd: f32,
    flash_t: f32,
    last_actions: u32,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
    game_over: bool,
    victory: bool,
    cvd_safe: bool,
    reduced_motion: bool,
    caption: &'static str,
}

impl<W: WorldPack> CycleGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, flags: u32) -> Self {
        let s = stage % MAX_STAGE;
        let seed =
            (u64::from(utc_day) << 16) ^ (u64::from(s) * 0x9E37_79B9_7F4A_7C15) ^ 0x4359_434C;
        let mut g = Self {
            world,
            utc_day,
            stage: s,
            rng: SplitMix64::new(seed),
            time_s: 0.0,
            step_acc: 0.0,
            score: 0,
            lives: START_LIVES,
            grid: [0; CELLS],
            units: [CycleUnit::new(16, 26, 0); 4],
            turbo: false,
            phase_t: 0.0,
            mut_cd: 0.0,
            flash_t: 0.0,
            last_actions: 0,
            sparks: Vec::with_capacity(MAX_SPARKS),
            rings: Vec::with_capacity(12),
            game_over: false,
            victory: false,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            caption: world.cycle_caption_start(),
        };
        g.reset_round();
        g
    }

    fn reset_round(&mut self) {
        self.grid = [0; CELLS];
        self.step_acc = 0.0;
        self.phase_t = 0.0;
        self.mut_cd = 0.0;
        self.units = [
            CycleUnit::new(16, 26, 0),
            CycleUnit::new(16, 5, 2),
            CycleUnit::new(5, 16, 1),
            CycleUnit::new(26, 16, 3),
        ];
        for (i, u) in self.units.iter().enumerate() {
            self.grid[Self::idx(u.x, u.z)] = (i + 1) as u8;
        }
    }

    #[inline]
    fn idx(x: i32, z: i32) -> usize {
        (z as usize) * GRID + (x as usize)
    }

    #[inline]
    fn in_bounds(x: i32, z: i32) -> bool {
        (0..GRID as i32).contains(&x) && (0..GRID as i32).contains(&z)
    }

    fn is_blocked(&self, x: i32, z: i32) -> bool {
        !Self::in_bounds(x, z) || self.grid[Self::idx(x, z)] != 0
    }

    fn world_xz(x: f32, z: f32) -> (f32, f32) {
        ((x - HALF + 0.5) * CELL, (z - HALF + 0.5) * CELL)
    }

    fn unit_palette(&self) -> [[f32; 3]; 4] {
        let opt = self.world.optics(self.cvd_safe);
        [opt.primary, opt.hazard, opt.secondary, opt.iso]
    }

    fn spawn_sparks(&mut self, x: i32, z: i32, rgb: [f32; 3], n: usize) {
        if self.reduced_motion {
            return;
        }
        let (wx, wz) = Self::world_xz(x as f32, z as f32);
        for _ in 0..n {
            if self.sparks.len() >= MAX_SPARKS {
                break;
            }
            let vx = (self.rng.next_f32() - 0.5) * 6.5;
            let vy = 1.6 + self.rng.next_f32() * 4.2;
            let vz = (self.rng.next_f32() - 0.5) * 6.5;
            self.sparks.push(([wx, 0.45, wz], [vx, vy, vz], 0.42, rgb));
        }
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 || !self.units[0].alive {
            return;
        }
        let u = self.units[0];
        let (dx, dz) = DIR_VEC[usize::from(u.dir)];
        let accent = self.unit_palette()[0];
        match self.world.cycle_mutator() {
            CycleMutator::CedarJump => {
                let (nx, nz) = (u.x + dx * 2, u.z + dz * 2);
                if Self::in_bounds(nx, nz) && self.grid[Self::idx(nx, nz)] == 0 {
                    self.units[0].prev_x = u.x;
                    self.units[0].prev_z = u.z;
                    self.units[0].x = nx;
                    self.units[0].z = nz;
                    self.grid[Self::idx(nx, nz)] = 1;
                    self.mut_cd = 2.4;
                    self.flash_t = 0.28;
                    self.score += 35;
                    self.caption = "Cedar Jump cleared a light-ribbon!";
                    self.spawn_sparks(nx, nz, accent, 10);
                    let (wx, wz) = Self::world_xz(nx as f32, nz as f32);
                    push_ring(
                        &mut self.rings,
                        [wx, 0.06, wz],
                        accent,
                        12,
                        self.reduced_motion,
                    );
                    audio.push(AudioCue::Jump as u8);
                }
            }
            CycleMutator::SlagBurn => {
                let mut melted = 0;
                for k in 1..=3 {
                    let (bx, bz) = (u.x + dx * k, u.z + dz * k);
                    if !Self::in_bounds(bx, bz) {
                        break;
                    }
                    let id = Self::idx(bx, bz);
                    if self.grid[id] > 1 {
                        self.grid[id] = 0;
                        melted += 1;
                        self.spawn_sparks(bx, bz, [1.0, 0.48, 0.14], 6);
                        let (wx, wz) = Self::world_xz(bx as f32, bz as f32);
                        push_ring(
                            &mut self.rings,
                            [wx, 0.06, wz],
                            [1.0, 0.48, 0.14],
                            12,
                            self.reduced_motion,
                        );
                    }
                }
                if melted > 0 {
                    self.mut_cd = 2.2;
                    self.flash_t = 0.26;
                    self.score += i64::from(melted) * 25;
                    self.caption = "Slag Burn melted enemy ribbon ahead!";
                    audio.push(AudioCue::SpecialBlast as u8);
                }
            }
            CycleMutator::PrismPhase => {
                self.phase_t = 0.6;
                self.mut_cd = 2.8;
                self.flash_t = 0.24;
                self.score += 20;
                self.caption = "Prism Phase active: pass through ribbons!";
                self.spawn_sparks(u.x, u.z, [0.78, 0.42, 1.0], 8);
                let (wx, wz) = Self::world_xz(u.x as f32, u.z as f32);
                push_ring(
                    &mut self.rings,
                    [wx, 0.06, wz],
                    [0.78, 0.42, 1.0],
                    12,
                    self.reduced_motion,
                );
                audio.push(AudioCue::BoardOn as u8);
            }
        }
    }

    fn lookahead(&self, x: i32, z: i32, dir: u8) -> i32 {
        let (dx, dz) = DIR_VEC[usize::from(dir)];
        let mut d = 0;
        for step in 1..=6 {
            if self.is_blocked(x + dx * step, z + dz * step) {
                break;
            }
            d += 1;
        }
        d
    }

    fn step_ai_dir(&mut self, i: usize) -> u8 {
        let u = self.units[i];
        let cand = [u.dir, (u.dir + 1) % 4, (u.dir + 3) % 4];
        let mut best_dir = u.dir;
        let mut best_score = -1i32;
        for d in cand {
            let clear = self.lookahead(u.x, u.z, d);
            let bias = if d == u.dir { 1 } else { 0 };
            let jitter = if clear >= 3 && (self.rng.next_u64() & 15) == 0 {
                2
            } else {
                0
            };
            let sc = clear * 4 + bias + jitter;
            if sc > best_score {
                best_score = sc;
                best_dir = d;
            }
        }
        best_dir
    }

    fn alive_rivals(&self) -> usize {
        self.units[1..].iter().filter(|u| u.alive).count()
    }

    fn step_sim(&mut self, audio: &mut Vec<u8>) {
        let pal = self.unit_palette();
        // Apply player buffered 90-degree turn.
        if self.units[0].turn_q != 0 {
            let d = (self.units[0].dir as i8 + self.units[0].turn_q).rem_euclid(4) as u8;
            self.units[0].dir = d;
            self.units[0].turn_q = 0;
        }
        // Choose AI headings.
        for i in 1..4 {
            if self.units[i].alive {
                self.units[i].dir = self.step_ai_dir(i);
            }
        }
        // Move all living cycles.
        let mut crashed = [false; 4];
        let mut targets = [(0i32, 0i32); 4];
        for (i, u) in self.units.iter().enumerate() {
            if !u.alive {
                continue;
            }
            let (dx, dz) = DIR_VEC[usize::from(u.dir)];
            let (nx, nz) = (u.x + dx, u.z + dz);
            targets[i] = (nx, nz);
            let phased = i == 0 && self.phase_t > 0.0;
            if !Self::in_bounds(nx, nz) || (!phased && self.grid[Self::idx(nx, nz)] != 0) {
                crashed[i] = true;
            }
        }
        // Head-on tie check.
        for i in 0..4 {
            if !self.units[i].alive || crashed[i] {
                continue;
            }
            for j in (i + 1)..4 {
                if self.units[j].alive && !crashed[j] && targets[i] == targets[j] {
                    crashed[i] = true;
                    crashed[j] = true;
                }
            }
        }
        for i in 0..4 {
            if !self.units[i].alive {
                continue;
            }
            if crashed[i] {
                self.units[i].alive = false;
                let (cx, cz) = (self.units[i].x, self.units[i].z);
                self.spawn_sparks(cx, cz, pal[i], 14);
                let (wx, wz) = Self::world_xz(cx as f32, cz as f32);
                push_ring(
                    &mut self.rings,
                    [wx, 0.08, wz],
                    pal[i],
                    12,
                    self.reduced_motion,
                );
                if i == 0 {
                    self.lives -= 1;
                    self.flash_t = 0.34;
                    audio.push(AudioCue::Crash as u8);
                    if self.lives <= 0 {
                        self.game_over = true;
                        self.caption = "Derezzed! Press R or Restart.";
                    } else {
                        self.caption = "Ribbon impact! Round resetting.";
                        self.reset_round();
                    }
                    return;
                }
                self.score += 150 + i64::from(self.stage) * 50;
                audio.push(AudioCue::SpecialBlast as u8);
            } else {
                let (nx, nz) = targets[i];
                self.units[i].prev_x = self.units[i].x;
                self.units[i].prev_z = self.units[i].z;
                self.units[i].x = nx;
                self.units[i].z = nz;
                self.grid[Self::idx(nx, nz)] = (i + 1) as u8;
                if i == 0 {
                    self.score += if self.turbo { 8 } else { 4 };
                }
            }
        }
        if self.alive_rivals() == 0 {
            self.score += 300;
            let (wx, wz) = Self::world_xz(self.units[0].x as f32, self.units[0].z as f32);
            push_ring(
                &mut self.rings,
                [wx, 0.08, wz],
                pal[0],
                12,
                self.reduced_motion,
            );
            audio.push(AudioCue::StageClear as u8);
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "Grid champion! All 3 sectors cleared.";
            } else {
                self.stage += 1;
                self.caption = "Sector cleared! Rival speed increased.";
                self.reset_round();
            }
        }
    }

    pub fn score(&self) -> i64 {
        self.score
    }

    pub fn player_dir(&self) -> u8 {
        self.units[0].dir
    }
}

impl<W: WorldPack> FlagshipGame for CycleGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        if (input.options & OPT_RESTART) != 0 {
            *self = Self::new(self.world, self.utc_day, 0, input.options);
            return;
        }
        let rising = input.actions & !self.last_actions;
        self.last_actions = input.actions;
        if (rising & IN_STAGE_NEXT) != 0 {
            let next = (self.stage + 1) % MAX_STAGE;
            *self = Self::new(self.world, self.utc_day, next, input.options);
            return;
        }
        if self.game_over || self.victory {
            return;
        }
        self.time_s += dt_s;
        self.flash_t = (self.flash_t - dt_s).max(0.0);
        self.mut_cd = (self.mut_cd - dt_s).max(0.0);
        self.phase_t = (self.phase_t - dt_s).max(0.0);
        step_sparks(&mut self.sparks, dt_s, 9.0);

        if (rising & IN_LEFT) != 0 {
            self.units[0].turn_q = -1;
            audio.push(AudioCue::LaneShift as u8);
        } else if (rising & IN_RIGHT) != 0 {
            self.units[0].turn_q = 1;
            audio.push(AudioCue::LaneShift as u8);
        }
        self.turbo = (input.actions & IN_JUMP) != 0;
        if (rising & (IN_BOARD | IN_SWAP)) != 0 {
            self.trigger_mutator(audio);
        }

        let base_hz = 8.0 + f32::from(self.stage) * 1.4;
        let step_s = 1.0 / (if self.turbo { base_hz * 1.55 } else { base_hz });
        self.step_acc += dt_s;
        step_rings(&mut self.rings, dt_s, 0.46);
        while self.step_acc >= step_s && !self.game_over && !self.victory {
            self.step_acc -= step_s;
            self.step_sim(audio);
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.unit_palette();
        let (px, pz) = Self::world_xz(self.units[0].x as f32, self.units[0].z as f32);
        let eye_z = (pz + 9.2).clamp(-4.0, 15.0);
        frame.setup_top(
            self.time_s,
            0.0,
            [px * 0.42, 9.2, eye_z],
            [px * 0.5, 0.2, pz],
            0.72,
        );
        frame.set_env(
            self.world.runner_bg_fog(),
            0.010,
            self.world.runner_light(),
            [-0.32, 0.88, 0.36],
            0.78,
        );
        frame.ortho_light(
            [-10.0, 10.0, -10.0, 10.0, 0.5, 34.0],
            [-6.0, 15.0, 8.0],
            [0.0; 3],
        );
        frame.set_fx(self.reduced_motion, self.flash_t, true);
        frame.mirror_floor_y = Some(-0.06);
        frame.push_light(
            [px, 0.65, pz],
            11.5,
            pal[0],
            if self.turbo { 2.8 } else { 2.2 },
        );
        for (idx, rv) in self.units[1..]
            .iter()
            .enumerate()
            .filter(|(_, u)| u.alive)
            .take(3)
        {
            let (rx, rz) = Self::world_xz(rv.x as f32, rv.z as f32);
            frame.push_light([rx, 0.65, rz], 10.0, pal[idx + 1], 1.85);
        }

        let span = (GRID as f32) * CELL;
        frame.mat_trs(
            MeshId::Slab,
            [0.0, -0.06, 0.0],
            [(span + 0.56) / 9.6, 1.0, (span + 0.56) / 8.4],
            [0.020, 0.026, 0.040],
            0.0,
            MAT_ASPHALT_WET,
        );
        for s in [-1.0_f32, 1.0_f32] {
            frame.mat_trs(
                MeshId::BevelCube,
                [s * (span * 0.5 + 0.18), 0.16, 0.0],
                [0.26, 0.42, span + 0.56],
                [0.035, 0.045, 0.068],
                0.0,
                MAT_CARBON,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [s * (span * 0.5 + 0.18), 0.39, 0.0],
                [0.07, 0.06, span + 0.40],
                pal[0],
                1.05,
                MAT_ENERGY,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [0.0, 0.16, s * (span * 0.5 + 0.18)],
                [span + 0.56, 0.42, 0.26],
                [0.035, 0.045, 0.068],
                0.0,
                MAT_CARBON,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [0.0, 0.39, s * (span * 0.5 + 0.18)],
                [span + 0.40, 0.06, 0.07],
                pal[0],
                1.05,
                MAT_ENERGY,
            );
            for sz in [-1.0_f32, 1.0_f32] {
                let cx = s * (span * 0.5 + 0.24);
                let cz = sz * (span * 0.5 + 0.24);
                frame.mat_trs(
                    MeshId::BevelCube,
                    [cx, 0.72, cz],
                    [0.44, 1.56, 0.44],
                    [0.028, 0.036, 0.056],
                    0.0,
                    MAT_CARBON,
                );
                frame.mat_trs(
                    MeshId::BevelCube,
                    [cx, 1.54, cz],
                    [0.14, 0.36, 0.14],
                    pal[0],
                    1.35,
                    MAT_ENERGY,
                );
            }
        }
        // Run-merged 3-layer translucent refracting glass light-walls (TRON: Legacy / Ares).
        let emit_wall =
            |frame: &mut SceneFrame, cx: f32, cz: f32, gx: f32, gz: f32, col: [f32; 3]| {
                frame.mat_trs(
                    MeshId::BevelCube,
                    [cx, -0.02, cz],
                    [gx + 0.04, 0.08, gz + 0.04],
                    [0.020, 0.026, 0.040],
                    0.0,
                    MAT_CARBON,
                );
                frame.mat_trs(
                    MeshId::BevelCube,
                    [cx, 0.62, cz],
                    [gx, 0.06, gz],
                    col,
                    1.35,
                    MAT_ENERGY,
                );
                frame.gem_trrs(
                    MeshId::BevelCube,
                    [cx, 0.30, cz],
                    [0.0; 3],
                    [gx, 0.56, gz],
                    col,
                    2.0,
                );
            };
        for z in 0..GRID {
            let mut x = 0;
            while x < GRID {
                let owner = self.grid[z * GRID + x];
                if owner == 0 {
                    x += 1;
                    continue;
                }
                let x0 = x;
                while x + 1 < GRID && self.grid[z * GRID + x + 1] == owner {
                    x += 1;
                }
                if x > x0 {
                    let (wx0, wz) = Self::world_xz(x0 as f32, z as f32);
                    let (wx1, _) = Self::world_xz(x as f32, z as f32);
                    let cx = (wx0 + wx1) * 0.5;
                    let gx = ((x - x0 + 1) as f32) * CELL;
                    emit_wall(frame, cx, wz, gx, 0.14, pal[(owner - 1) as usize]);
                }
                x += 1;
            }
        }
        for x in 0..GRID {
            let mut z = 0;
            while z < GRID {
                let owner = self.grid[z * GRID + x];
                if owner == 0 {
                    z += 1;
                    continue;
                }
                let z0 = z;
                while z + 1 < GRID && self.grid[(z + 1) * GRID + x] == owner {
                    z += 1;
                }
                if z > z0 {
                    let (wx, wz0) = Self::world_xz(x as f32, z0 as f32);
                    let (_, wz1) = Self::world_xz(x as f32, z as f32);
                    let cz = (wz0 + wz1) * 0.5;
                    let gz = ((z - z0 + 1) as f32) * CELL;
                    emit_wall(frame, wx, cz, 0.14, gz, pal[(owner - 1) as usize]);
                }
                z += 1;
            }
        }
        for z in 0..GRID {
            for x in 0..GRID {
                let owner = self.grid[z * GRID + x];
                if owner == 0 {
                    continue;
                }
                let has_h = (x > 0 && self.grid[z * GRID + x - 1] == owner)
                    || (x + 1 < GRID && self.grid[z * GRID + x + 1] == owner);
                let has_v = (z > 0 && self.grid[(z - 1) * GRID + x] == owner)
                    || (z + 1 < GRID && self.grid[(z + 1) * GRID + x] == owner);
                if !has_h && !has_v {
                    let (wx, wz) = Self::world_xz(x as f32, z as f32);
                    emit_wall(frame, wx, wz, 0.18, 0.18, pal[(owner - 1) as usize]);
                }
            }
        }
        // Stealth obsidian cycle chassis, tinted canopies, glowing hubless wheels & headlights.
        for (i, u) in self.units.iter().enumerate() {
            if !u.alive {
                continue;
            }
            let (wx, wz) = Self::world_xz(u.x as f32, u.z as f32);
            let (fdx, fdz) = DIR_VEC[usize::from(u.dir)];
            let (fx, fz) = (fdx as f32, fdz as f32);
            let yaw = match u.dir {
                0 => 0.0,
                1 => FRAC_PI_2,
                2 => core::f32::consts::PI,
                _ => -FRAC_PI_2,
            };
            let phase = i == 0 && self.phase_t > 0.0;
            let mat = if phase { MAT_CHROME } else { MAT_LACQUER };
            frame.instances.push(InstanceDraw::contact_shadow(
                [wx, -0.046, wz],
                0.38,
                0.56,
                [0.02, 0.03, 0.05],
                0.80,
            ));
            frame.mat_trrs(
                MeshId::DriftCar,
                [wx, -0.03, wz],
                [yaw, 0.0, 0.0],
                [0.42, 0.46, 0.62],
                if phase { pal[i] } else { [0.024, 0.030, 0.046] },
                if phase { 1.15 } else { 0.0 },
                mat,
            );
            frame.mat_trrs(
                MeshId::BevelCube,
                [wx, 0.28, wz],
                [yaw, 0.0, 0.0],
                [0.28, 0.12, 0.48],
                [0.014, 0.020, 0.034],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trrs(
                MeshId::BevelCube,
                [wx, 0.35, wz],
                [yaw, 0.0, 0.0],
                [0.07, 0.04, 0.56],
                pal[i],
                1.35,
                MAT_ENERGY,
            );
            frame.mat_trrs(
                MeshId::BevelCube,
                [wx + fx * 0.54, 0.14, wz + fz * 0.54],
                [yaw, 0.0, 0.0],
                [0.34, 0.06, 0.06],
                [0.88, 0.98, 1.0],
                1.65,
                MAT_ENERGY,
            );
            let (rx, rz) = (-fz, fx);
            for woff in [-0.42_f32, 0.42_f32] {
                for side in [-0.39_f32, 0.39_f32] {
                    frame.mat_trrs(
                        MeshId::Ring,
                        [wx + fx * woff + rx * side, 0.14, wz + fz * woff + rz * side],
                        [yaw, 0.0, FRAC_PI_2],
                        [0.27, 0.10, 0.27],
                        pal[i],
                        1.45,
                        MAT_ENERGY,
                    );
                }
            }
            if !self.reduced_motion {
                let mult = if i == 0 && self.turbo { 2.4 } else { 1.35 };
                frame.streak_v3(
                    [wx - fx * 0.56, 0.14, wz - fz * 0.56],
                    [-fx * mult, 0.0, -fz * mult],
                    if i == 0 && self.turbo { 0.16 } else { 0.11 },
                    pal[i],
                    1.25,
                );
            }
        }
        frame.emit_rain(
            [px, 0.0, pz],
            self.time_s,
            self.world.optics(self.cvd_safe).rain,
            self.reduced_motion,
        );
        frame.emit_streaks(&self.sparks, 0.09, 0.42, 1.5);
        frame.emit_rings(&self.rings, 0.46, 0.42, 2.2);
    }

    fn hud(&self) -> HudSnapshot {
        let rivals = self.alive_rivals() as i64;
        let (a, b) = (("Rivals", rivals), ("Lives", i64::from(self.lives)));
        let f = [self.game_over, self.victory, self.turbo, self.phase_t > 0.0];
        let ex = format!(
            "Rivals {rivals} | Lives {} | S{}",
            self.lives,
            self.stage + 1
        );
        HudSnapshot::make(
            self.world.cycle_title(),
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
        pack_header_flags(true, go, vi, rm, self.turbo, self.phase_t > 0.0)
    }
}
