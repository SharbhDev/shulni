//! Pure-Rust 3D Neon Maze (`gid = 13`) across the Sharbh Trinity.

use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, InputState, MeshId,
    OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_ASPHALT_WET, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame,
    ShockRing, Spark, pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, MazeMutator, WorldPack};

const W: usize = 15;
const H: usize = 13;
const CELL: f32 = 0.86;
const MAX_SPARKS: usize = 48;

const BASE_MAP: [&str; H] = [
    "###############",
    "#P.....#.....P#",
    "#.###.###.###.#",
    "#.............#",
    "#.###.#.#.###.#",
    "#.....#.#.....#",
    "  ###.# #.###  ",
    "#.....#.#.....#",
    "#.###.###.###.#",
    "#...#..@..#...#",
    "###.#.###.#.###",
    "#P...........P#",
    "###############",
];

const DIRS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, -1), (0, 1)];

#[derive(Clone, Copy)]
struct Ghost {
    x: f32,
    z: f32,
    dir: u8,
    home_x: i32,
    home_z: i32,
    eaten: bool,
    stun_t: f32,
}

pub struct MazeGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    stage: u8,
    cvd_safe: bool,
    reduced_motion: bool,
    walls: [bool; W * H],
    pellets: [u8; W * H],
    px: f32,
    pz: f32,
    pdir: u8,
    want_dir: u8,
    lives: u8,
    pellets_left: u32,
    score: i64,
    fright_t: f32,
    fright_chain: u32,
    shield_t: f32,
    trail_t: f32,
    mut_cd: f32,
    flash_t: f32,
    time_s: f32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    ghosts: [Ghost; 4],
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> MazeGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, flags: u32) -> Self {
        let mut g = Self {
            world,
            utc_day,
            stage: stage % 3,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            walls: [false; W * H],
            pellets: [0; W * H],
            px: 7.0,
            pz: 9.0,
            pdir: 0,
            want_dir: 0,
            lives: 3,
            pellets_left: 0,
            score: 0,
            fright_t: 0.0,
            fright_chain: 0,
            shield_t: 0.0,
            trail_t: 0.0,
            mut_cd: 0.0,
            flash_t: 0.0,
            time_s: 0.0,
            game_over: false,
            victory: false,
            caption: world.maze_caption_start(),
            ghosts: [
                Ghost {
                    x: 7.0,
                    z: 4.0,
                    dir: 0,
                    home_x: 7,
                    home_z: 6,
                    eaten: false,
                    stun_t: 0.0,
                },
                Ghost {
                    x: 6.0,
                    z: 6.0,
                    dir: 1,
                    home_x: 6,
                    home_z: 6,
                    eaten: false,
                    stun_t: 0.0,
                },
                Ghost {
                    x: 8.0,
                    z: 6.0,
                    dir: 0,
                    home_x: 8,
                    home_z: 6,
                    eaten: false,
                    stun_t: 0.0,
                },
                Ghost {
                    x: 7.0,
                    z: 5.0,
                    dir: 2,
                    home_x: 7,
                    home_z: 5,
                    eaten: false,
                    stun_t: 0.0,
                },
            ],
            sparks: Vec::with_capacity(MAX_SPARKS),
            rings: Vec::with_capacity(12),
        };
        g.load_map();
        g
    }

    fn load_map(&mut self) {
        self.pellets_left = 0;
        for (r, row) in BASE_MAP.iter().enumerate() {
            for (c, ch) in row.bytes().enumerate() {
                let i = r * W + c;
                self.walls[i] = ch == b'#';
                self.pellets[i] = match ch {
                    b'.' => 1,
                    b'P' => 2,
                    _ => 0,
                };
                if ch == b'.' && self.stage == 2 && (r + c) % 5 == 0 {
                    self.pellets[i] = 1;
                }
                if self.pellets[i] > 0 {
                    self.pellets_left += 1;
                }
                if ch == b'@' {
                    self.px = c as f32;
                    self.pz = r as f32;
                }
            }
        }
        // Subtle stage variation opens side pockets for higher mobility.
        if self.stage >= 1 {
            for (r, c) in [(4, 5), (4, 9), (8, 5), (8, 9)] {
                let i = r * W + c;
                if self.walls[i] {
                    self.walls[i] = false;
                    self.pellets[i] = 1;
                    self.pellets_left += 1;
                }
            }
        }
    }

    fn is_wall(&self, cx: i32, cz: i32) -> bool {
        if cz < 0 || cz >= H as i32 {
            return true;
        }
        if cz == 6 && (cx < 0 || cx >= W as i32) {
            return false;
        }
        if cx < 0 || cx >= W as i32 {
            return true;
        }
        self.walls[cz as usize * W + cx as usize]
    }

    fn world_xz(gx: f32, gz: f32) -> (f32, f32) {
        (
            (gx - (W as f32 - 1.0) * 0.5) * CELL,
            (gz - (H as f32 - 1.0) * 0.5) * CELL,
        )
    }

    fn burst(&mut self, gx: f32, gz: f32, rgb: [f32; 3], n: usize) {
        if self.reduced_motion {
            return;
        }
        let (wx, wz) = Self::world_xz(gx, gz);
        for k in 0..n {
            if self.sparks.len() >= MAX_SPARKS {
                break;
            }
            let a = (k as f32) * core::f32::consts::TAU / (n.max(1) as f32) + self.time_s * 3.0;
            let spd = 2.4 + (k % 3) as f32 * 0.9;
            self.sparks.push((
                [wx, 0.45, wz],
                [a.cos() * spd, 2.8, a.sin() * spd],
                0.42,
                rgb,
            ));
        }
    }

    pub fn score(&self) -> i64 {
        self.score
    }
    pub fn pellets_left(&self) -> u32 {
        self.pellets_left
    }
    pub fn fright_active(&self) -> bool {
        self.fright_t > 0.0
    }
    pub fn player_xy(&self) -> (f32, f32) {
        (self.px, self.pz)
    }
    pub fn set_player_for_test(&mut self, x: f32, z: f32) {
        self.px = x;
        self.pz = z;
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 {
            return;
        }
        self.mut_cd = 10.0;
        self.flash_t = 0.25;
        audio.push(AudioCue::BoardOn as u8);
        match self.world.maze_mutator() {
            MazeMutator::CedarPulse => {
                for g in &mut self.ghosts {
                    g.stun_t = 2.5;
                }
                let (cx, cz) = (self.px.round() as i32, self.pz.round() as i32);
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        let (nx, nz) = (cx + dx, cz + dz);
                        if (0..W as i32).contains(&nx) && (0..H as i32).contains(&nz) {
                            let i = nz as usize * W + nx as usize;
                            if self.pellets[i] > 0 {
                                self.collect_cell(i, audio);
                            }
                        }
                    }
                }
                self.caption = "Cedar Pulse! Sentinels stunned and nearby pellets pulled.";
            }
            MazeMutator::MoltenTrail => {
                self.trail_t = 4.0;
                for g in &mut self.ghosts {
                    g.stun_t = g.stun_t.max(1.2);
                }
                self.caption = "Molten Trail! 2x pellet score and slowed Sentinels.";
            }
            MazeMutator::PrismWarp => {
                let target = (W as f32 - 1.0 - self.px).round() as i32;
                let rz = self.pz.round() as i32;
                if !self.is_wall(target, rz) {
                    self.px = target as f32;
                }
                self.shield_t = 1.6;
                self.caption = "Prism Warp! Phase-blink complete with shield.";
            }
        }
        let accent = self.world.runner_courier_visor();
        let (pwx, pwz) = Self::world_xz(self.px, self.pz);
        self.burst(self.px, self.pz, accent, 10);
        push_ring(
            &mut self.rings,
            [pwx, 0.04, pwz],
            accent,
            12,
            self.reduced_motion,
        );
    }

    fn collect_cell(&mut self, i: usize, audio: &mut Vec<u8>) {
        let kind = self.pellets[i];
        if kind == 0 {
            return;
        }
        self.pellets[i] = 0;
        self.pellets_left = self.pellets_left.saturating_sub(1);
        let mult = if self.trail_t > 0.0 { 2 } else { 1 };
        if kind == 2 {
            self.score += 50 * mult;
            self.fright_t = 7.0;
            self.fright_chain = 0;
            self.flash_t = 0.22;
            self.caption = "Power Core! Sentinels vulnerable.";
            let (pwx, pwz) = Self::world_xz(self.px, self.pz);
            self.burst(self.px, self.pz, [0.22, 0.96, 1.0], 10);
            push_ring(
                &mut self.rings,
                [pwx, 0.04, pwz],
                [0.22, 0.96, 1.0],
                12,
                self.reduced_motion,
            );
            audio.push(AudioCue::BoardOn as u8);
        } else {
            self.score += 10 * mult;
            audio.push(AudioCue::Pickup as u8);
        }
        if self.pellets_left == 0 {
            self.victory = true;
            self.score += 500;
            self.caption = "Maze cleared! Press R to replay or Stage for next sector.";
            audio.push(AudioCue::StageClear as u8);
        }
    }

    fn step_player(&mut self, dt: f32, audio: &mut Vec<u8>) {
        let speed = 4.6 + self.stage as f32 * 0.35;
        let (cx, cz) = (self.px.round(), self.pz.round());
        let aligned = (self.px - cx).abs() < 0.14 && (self.pz - cz).abs() < 0.14;
        if aligned {
            let (wx, wz) = DIRS[self.want_dir as usize];
            if !self.is_wall(cx as i32 + wx, cz as i32 + wz) {
                self.pdir = self.want_dir;
            }
        }
        let (dx, dz) = DIRS[self.pdir as usize];
        let nx = self.px + dx as f32 * speed * dt;
        let nz = self.pz + dz as f32 * speed * dt;
        let tx = if dx > 0 { nx.ceil() } else { nx.floor() } as i32;
        let tz = if dz > 0 { nz.ceil() } else { nz.floor() } as i32;
        if !self.is_wall(tx, tz) {
            self.px = nx;
            self.pz = nz;
        } else {
            self.px = cx;
            self.pz = cz;
        }
        if self.px < -0.5 {
            self.px = W as f32 - 0.5;
        } else if self.px > W as f32 - 0.5 {
            self.px = -0.5;
        }
        let ix = self.px.round().clamp(0.0, (W - 1) as f32) as usize;
        let iz = self.pz.round().clamp(0.0, (H - 1) as f32) as usize;
        self.collect_cell(iz * W + ix, audio);
    }

    fn step_ghosts(&mut self, dt: f32, audio: &mut Vec<u8>) {
        let base_spd = 2.8 + self.stage as f32 * 0.30;
        let px = self.px;
        let pz = self.pz;
        let fright = self.fright_t > 0.0;
        let slow = self.trail_t > 0.0;
        let mut eat_pos: Option<(f32, f32)> = None;
        let mut hit = false;

        let walls = self.walls;
        let is_w = |cx: i32, cz: i32| -> bool {
            if !(0..H as i32).contains(&cz) {
                return true;
            }
            if cz == 6 && !(0..W as i32).contains(&cx) {
                return false;
            }
            !(0..W as i32).contains(&cx) || walls[cz as usize * W + cx as usize]
        };
        for (gi, g) in self.ghosts.iter_mut().enumerate() {
            g.stun_t = (g.stun_t - dt).max(0.0);
            if g.stun_t > 0.0 {
                continue;
            }
            let spd = if g.eaten {
                5.4
            } else if fright || slow {
                base_spd * 0.58
            } else {
                base_spd
            };
            let (cx, cz) = (g.x.round() as i32, g.z.round() as i32);
            if g.eaten && cx == g.home_x && cz == g.home_z {
                g.eaten = false;
            }
            if (g.x - cx as f32).abs() < 0.12 && (g.z - cz as f32).abs() < 0.12 {
                let (tx, tz) = if g.eaten {
                    (g.home_x as f32, g.home_z as f32)
                } else {
                    match gi {
                        0 => (px, pz),
                        1 => (
                            px + DIRS[self.pdir as usize].0 as f32 * 2.0,
                            pz + DIRS[self.pdir as usize].1 as f32 * 2.0,
                        ),
                        2 => (W as f32 - 1.0 - px, H as f32 - 1.0 - pz),
                        _ => (
                            if (self.time_s * 0.2) as i32 % 2 == 0 {
                                1.0
                            } else {
                                13.0
                            },
                            1.0,
                        ),
                    }
                };
                let mut best = g.dir;
                let mut best_d = if fright && !g.eaten { -1.0 } else { 1e9 };
                for d in 0..4u8 {
                    let (dx, dz) = DIRS[d as usize];
                    let (nx, nz) = (cx + dx, cz + dz);
                    if is_w(nx, nz) {
                        continue;
                    }
                    let dist = (nx as f32 - tx).powi(2) + (nz as f32 - tz).powi(2);
                    let better = if fright && !g.eaten {
                        dist > best_d
                    } else {
                        dist < best_d
                    };
                    if better {
                        best_d = dist;
                        best = d;
                    }
                }
                g.dir = best;
            }
            let (dx, dz) = DIRS[g.dir as usize];
            let (nx, nz) = (g.x + dx as f32 * spd * dt, g.z + dz as f32 * spd * dt);
            if !is_w(nx.round() as i32, nz.round() as i32) {
                g.x = nx.clamp(0.0, (W - 1) as f32);
                g.z = nz.clamp(0.0, (H - 1) as f32);
            }
            if (g.x - px).hypot(g.z - pz) < 0.56 {
                if g.eaten {
                    continue;
                } else if fright {
                    g.eaten = true;
                    eat_pos = Some((g.x, g.z));
                } else if self.shield_t <= 0.0 {
                    hit = true;
                }
            }
        }
        if let Some((gx, gz)) = eat_pos {
            let bonus = 200_i64 << self.fright_chain.min(3);
            self.fright_chain += 1;
            self.score += bonus;
            self.flash_t = 0.16;
            self.caption = "Sentinel purged! Bonus awarded.";
            let (wx, wz) = Self::world_xz(gx, gz);
            self.burst(gx, gz, [0.28, 0.96, 1.0], 8);
            push_ring(
                &mut self.rings,
                [wx, 0.04, wz],
                [0.28, 0.96, 1.0],
                12,
                self.reduced_motion,
            );
            audio.push(AudioCue::StageClear as u8);
        }
        if hit {
            self.lives = self.lives.saturating_sub(1);
            self.shield_t = 2.0;
            self.flash_t = 0.28;
            let (wx, wz) = Self::world_xz(self.px, self.pz);
            self.burst(self.px, self.pz, [1.0, 0.28, 0.24], 10);
            push_ring(
                &mut self.rings,
                [wx, 0.04, wz],
                [1.0, 0.28, 0.24],
                12,
                self.reduced_motion,
            );
            audio.push(AudioCue::Crash as u8);
            if self.lives == 0 {
                self.game_over = true;
                self.caption = "Out of lives! Press R to restart.";
            } else {
                self.px = 7.0;
                self.pz = 9.0;
                self.caption = "Sentinel contact! Shield online.";
            }
        }
    }
}

impl<W: WorldPack> FlagshipGame for MazeGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        if (input.options & OPT_RESTART) != 0 {
            let opt = (input.options & (OPT_CVD_SAFE | OPT_REDUCED_MOTION))
                | if self.cvd_safe { OPT_CVD_SAFE } else { 0 };
            *self = Self::new(self.world, self.utc_day, self.stage, opt);
            return;
        }
        if (input.actions & IN_STAGE_NEXT) != 0 {
            *self = Self::new(
                self.world,
                self.utc_day,
                (self.stage + 1) % 3,
                input.options,
            );
            return;
        }
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        if self.game_over || self.victory || dt_s <= 0.0 || !dt_s.is_finite() {
            return;
        }
        let dt = dt_s.min(0.05);
        self.time_s += dt;
        self.fright_t = (self.fright_t - dt).max(0.0);
        self.shield_t = (self.shield_t - dt).max(0.0);
        self.trail_t = (self.trail_t - dt).max(0.0);
        self.mut_cd = (self.mut_cd - dt).max(0.0);
        self.flash_t = (self.flash_t - dt).max(0.0);

        if (input.actions & IN_RIGHT) != 0 {
            self.want_dir = 0;
        } else if (input.actions & IN_LEFT) != 0 {
            self.want_dir = 1;
        } else if (input.actions & IN_JUMP) != 0 {
            self.want_dir = 2;
        } else if (input.actions & IN_ROLL) != 0 {
            self.want_dir = 3;
        }
        if (input.actions & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }
        self.step_player(dt, audio);
        self.step_ghosts(dt, audio);
        step_sparks(&mut self.sparks, dt, 6.2);
        step_rings(&mut self.rings, dt, 0.44);
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let opt = self.world.optics(self.cvd_safe);
        let accent = opt.primary;
        frame.setup_top(self.time_s, 1.0, [0.0, 12.6, 8.8], [0.0, 0.0, 0.4], 0.72);
        frame.set_env(
            self.world.runner_bg_fog(),
            0.006,
            self.world.runner_light(),
            [-0.35, 0.85, 0.42],
            0.80,
        );
        frame.set_fx(self.reduced_motion, self.flash_t, true);
        frame.mirror_floor_y = Some(-0.08);
        let (pwx, pwz) = Self::world_xz(self.px, self.pz);
        frame.push_light([pwx, 1.3, pwz], 7.0, accent, 1.7);
        let (g0x, g0z) = Self::world_xz(self.ghosts[0].x, self.ghosts[0].z);
        frame.push_light(
            [g0x, 1.2, g0z],
            5.5,
            if self.fright_t > 0.0 {
                [0.24, 0.48, 1.0]
            } else {
                [1.0, 0.26, 0.32]
            },
            1.2,
        );
        frame.mat_trs(
            MeshId::Slab,
            [0.0, -0.08, 0.0],
            [1.45, 1.0, 1.45],
            [0.016, 0.022, 0.036],
            0.0,
            MAT_ASPHALT_WET,
        );

        for r in 0..H {
            for c in 0..W {
                let i = r * W + c;
                let (wx, wz) = Self::world_xz(c as f32, r as f32);
                if self.walls[i] {
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [wx, 0.34, wz],
                        [CELL * 0.94, 0.68, CELL * 0.94],
                        [0.024, 0.032, 0.052],
                        0.0,
                        MAT_LACQUER,
                    );
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [wx, 0.56, wz],
                        [CELL * 0.97, 0.045, CELL * 0.97],
                        accent,
                        0.68,
                        MAT_ENERGY,
                    );
                } else if self.pellets[i] == 1 {
                    frame.mat_trs(
                        MeshId::Orb,
                        [wx, 0.20, wz],
                        [0.16; 3],
                        [1.0, 0.88, 0.32],
                        0.78,
                        MAT_ENERGY,
                    );
                } else if self.pellets[i] == 2 {
                    let s = 0.34 + (self.time_s * 5.0).sin().abs() * 0.10;
                    frame.gem_trrs(
                        MeshId::OctaGem,
                        [wx, 0.36, wz],
                        [self.time_s * 2.0, 0.0, 0.0],
                        [s; 3],
                        [0.22, 0.96, 1.0],
                        0.95,
                    );
                    frame.mat_trs(
                        MeshId::Ring,
                        [wx, 0.10, wz],
                        [0.46, 0.12, 0.46],
                        [0.22, 0.96, 1.0],
                        0.85,
                        MAT_ENERGY,
                    );
                }
            }
        }
        let pcol = if self.shield_t > 0.0 {
            [0.28, 0.98, 0.72]
        } else {
            [1.0, 0.86, 0.18]
        };
        let (pdx, pdz) = (
            DIRS[self.pdir as usize].0 as f32,
            DIRS[self.pdir as usize].1 as f32,
        );
        let pyaw = pdx.atan2(pdz);
        frame.instances.push(InstanceDraw::contact_shadow(
            [pwx, -0.066, pwz],
            0.62,
            0.62,
            [0.06, 0.08, 0.13],
            0.72,
        ));
        frame.mat_trs(
            MeshId::Orb,
            [pwx, 0.34, pwz],
            [0.56; 3],
            pcol,
            0.65,
            MAT_LACQUER,
        );
        frame.mat_trrs(
            MeshId::BevelCube,
            [pwx + pdx * 0.21, 0.38, pwz + pdz * 0.21],
            [pyaw, 0.0, 0.0],
            [0.24, 0.11, 0.10],
            [0.92, 0.98, 1.0],
            1.20,
            MAT_ENERGY,
        );
        frame.mat_trs(
            MeshId::Ring,
            [pwx, 0.14, pwz],
            [0.48, 0.10, 0.48],
            [0.78, 0.84, 0.92],
            0.15,
            MAT_CHROME,
        );
        if self.shield_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                [pwx, 0.34, pwz],
                [0.82, 0.12, 0.82],
                [0.28, 0.98, 0.72],
                1.25,
                MAT_ENERGY,
            );
        }
        if self.trail_t > 0.0 && !self.reduced_motion {
            frame.streak_v3(
                [pwx - pdx * 0.24, 0.18, pwz - pdz * 0.24],
                [-pdx * 1.4, 0.0, -pdz * 1.4],
                0.14,
                [1.0, 0.56, 0.16],
                1.30,
            );
        }
        let gcols = if self.cvd_safe {
            [
                [0.90, 0.62, 0.00],
                [0.34, 0.71, 0.91],
                [0.00, 0.62, 0.45],
                [0.80, 0.47, 0.65],
            ]
        } else {
            [
                [1.0, 0.26, 0.32],
                [1.0, 0.56, 0.92],
                [0.24, 0.90, 1.0],
                [1.0, 0.62, 0.18],
            ]
        };
        for (gi, g) in self.ghosts.iter().enumerate() {
            let (gx, gz) = Self::world_xz(g.x, g.z);
            let bob = if self.reduced_motion {
                0.0
            } else {
                (self.time_s * 4.6 + gi as f32 * 1.45).sin() * 0.06
            };
            let (gdx, gdz) = (DIRS[g.dir as usize].0 as f32, DIRS[g.dir as usize].1 as f32);
            let (px_o, pz_o) = (-gdz, gdx);
            let col = if g.eaten {
                [0.85, 0.92, 1.0]
            } else if self.fright_t > 0.0 {
                [0.24, 0.48, 1.0]
            } else {
                gcols[gi]
            };
            let em = if self.fright_t > 0.0 || g.stun_t > 0.0 {
                0.85
            } else {
                0.42
            };
            frame.instances.push(InstanceDraw::contact_shadow(
                [gx, -0.066, gz],
                0.56 - bob * 0.4,
                0.56 - bob * 0.4,
                [0.06, 0.08, 0.13],
                0.64,
            ));
            if !g.eaten {
                let sway = if self.reduced_motion {
                    0.0
                } else {
                    (self.time_s * 3.0 + gi as f32).sin() * 0.18
                };
                frame.mat_trrs(
                    MeshId::CutDiamond,
                    [gx, 0.42 + bob, gz],
                    [gdx.atan2(gdz) + sway, 0.0, 0.0],
                    [0.54, 0.64, 0.54],
                    col,
                    em,
                    MAT_LACQUER,
                );
                frame.mat_trs(
                    MeshId::Ring,
                    [gx, 0.10 + bob, gz],
                    [0.54, 0.10, 0.54],
                    col,
                    0.95,
                    MAT_ENERGY,
                );
            } else {
                frame.mat_trs(
                    MeshId::Ring,
                    [gx, 0.36 + bob, gz],
                    [0.34, 0.08, 0.34],
                    [0.42, 0.92, 1.0],
                    0.85,
                    MAT_ENERGY,
                );
            }
            for side in [-0.11_f32, 0.11_f32] {
                frame.mat_trs(
                    MeshId::Orb,
                    [
                        gx + gdx * 0.20 + px_o * side,
                        0.48 + bob,
                        gz + gdz * 0.20 + pz_o * side,
                    ],
                    [0.13; 3],
                    [0.94, 0.98, 1.0],
                    1.15,
                    MAT_ENERGY,
                );
            }
        }
        frame.emit_rain([pwx, 0.0, pwz], self.time_s, opt.rain, self.reduced_motion);
        frame.emit_streaks(&self.sparks, 0.09, 1.0, 1.4);
        frame.emit_rings(&self.rings, 0.44, 0.35, 1.85);
    }

    fn hud(&self) -> HudSnapshot {
        let (a, b) = (
            ("Pellets", i64::from(self.pellets_left)),
            ("Lives", i64::from(self.lives)),
        );
        let f = [
            self.game_over,
            self.victory,
            self.fright_t > 0.0,
            self.trail_t > 0.0,
        ];
        let ex = format!("Left {} | Lives {}", self.pellets_left, self.lives);
        HudSnapshot::make(
            self.world.maze_title(),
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
        pack_header_flags(true, go, vi, rm, self.fright_t > 0.0, self.trail_t > 0.0)
    }
}
