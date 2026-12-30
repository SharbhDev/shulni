//! Pure-Rust 3D Neon Web Vortex / Tube Shooter (`gid = 25`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_LEFT, IN_RIGHT, IN_STAGE_NEXT, IN_SWAP, InputState, MeshId,
    OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CARBON, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark,
    emit_sparks, pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, VortexMutator, WorldPack};

const LANES: usize = 12;
const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const MAX_BOLTS: usize = 18;
const MAX_ENEMIES: usize = 24;
const MAX_SPARKS: usize = 72;
const MAX_RINGS: usize = 14;
const NEAR_Z: f32 = 0.0;
const FAR_Z: f32 = -16.5;
const FIRE_CD: f32 = 0.13;
const STEP_CD: f32 = 0.11;
const MUT_CD: f32 = 8.5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnemyKind {
    Flipper,
    Tanker,
    Pulsar,
}

#[derive(Clone, Copy)]
struct Enemy {
    kind: EnemyKind,
    lane: usize,
    depth: f32, // 1.0 = far core, 0.0 = player rim
    speed: f32,
    hop_cd: f32,
    pulse_t: f32,
}

#[derive(Clone, Copy)]
struct Bolt {
    lane: usize,
    depth: f32,
    pierce: bool,
}

fn lane_radius(lane: usize, stage: u8) -> f32 {
    match stage {
        0 => 5.0,
        1 => {
            if lane.is_multiple_of(2) {
                5.45
            } else {
                3.75
            }
        }
        _ => {
            let m = lane % 3;
            if m == 0 { 5.4 } else { 3.55 }
        }
    }
}

fn lane_center_pos(lane: usize, depth: f32, stage: u8) -> [f32; 3] {
    let a = ((lane as f32) + 0.5) * (std::f32::consts::TAU / LANES as f32)
        - std::f32::consts::FRAC_PI_2;
    let r_near = lane_radius(lane, stage);
    let r_far = r_near * 0.21;
    let d = depth.clamp(0.0, 1.0);
    let r = r_near + (r_far - r_near) * d;
    let z = NEAR_Z + (FAR_Z - NEAR_Z) * d;
    [a.cos() * r, a.sin() * r, z]
}

fn vertex_pos(v: usize, depth: f32, stage: u8) -> [f32; 3] {
    let a = (v as f32) * (std::f32::consts::TAU / LANES as f32) - std::f32::consts::FRAC_PI_2;
    let r_near = lane_radius(v % LANES, stage);
    let r_far = r_near * 0.21;
    let d = depth.clamp(0.0, 1.0);
    let r = r_near + (r_far - r_near) * d;
    let z = NEAR_Z + (FAR_Z - NEAR_Z) * d;
    [a.cos() * r, a.sin() * r, z]
}

fn wrap_lane(lane: usize, delta: i32) -> usize {
    ((lane as i64 + i64::from(delta)).rem_euclid(LANES as i64)) as usize
}

/// Deterministic pure-Rust 3D Neon Web Vortex / Tube Shooter simulation.
pub struct VortexGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    stage: u8,
    score: i64,
    lives: i32,
    lane: usize,
    step_cd: f32,
    fire_cd: f32,
    last_ptr_x: f32,
    last_ptr_y: f32,
    wave_left: usize,
    spawn_cd: f32,
    enemies: Vec<Enemy>,
    bolts: Vec<Bolt>,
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

impl<W: WorldPack> VortexGame<W> {
    pub fn new(world: W, utc_day: u32, start_stage: u8, flags: u32) -> Self {
        let stage = start_stage.min(MAX_STAGE - 1);
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(u64::from(utc_day).wrapping_mul(0x9E37_79B9) ^ 0x564F_5254),
            stage,
            score: 0,
            lives: START_LIVES,
            lane: 0,
            step_cd: 0.0,
            fire_cd: 0.0,
            last_ptr_x: 0.0,
            last_ptr_y: 0.0,
            wave_left: 0,
            spawn_cd: 0.5,
            enemies: Vec::with_capacity(MAX_ENEMIES),
            bolts: Vec::with_capacity(MAX_BOLTS),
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
            caption: world.vortex_caption_start(),
        };
        g.load_sector(stage);
        g
    }

    pub fn bolt_count(&self) -> usize {
        self.bolts.len()
    }

    pub fn enemy_count(&self) -> usize {
        self.enemies.len()
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0
    }

    fn load_sector(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        self.lane = 0;
        self.step_cd = 0.0;
        self.fire_cd = 0.0;
        self.bolts.clear();
        self.enemies.clear();
        self.wave_left = 10usize + usize::from(self.stage) * 5;
        self.spawn_cd = 0.45;
        for i in 0..3 {
            let lane = (i * 4) % LANES;
            self.enemies.push(Enemy {
                kind: if i == 1 {
                    EnemyKind::Tanker
                } else {
                    EnemyKind::Flipper
                },
                lane,
                depth: 0.72 + (i as f32) * 0.1,
                speed: 0.17 + f32::from(self.stage) * 0.035,
                hop_cd: 0.9,
                pulse_t: 0.0,
            });
        }
        self.caption = self.world.vortex_caption_start();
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

    fn spawn_enemy(&mut self) {
        if self.wave_left == 0 || self.enemies.len() >= MAX_ENEMIES {
            return;
        }
        let r = self.rng.next_u64();
        let lane = (r as usize) % LANES;
        let kind = match (r >> 8) % 5 {
            0 => EnemyKind::Tanker,
            1 if self.stage >= 1 => EnemyKind::Pulsar,
            _ => EnemyKind::Flipper,
        };
        self.enemies.push(Enemy {
            kind,
            lane,
            depth: 1.0,
            speed: 0.18 + f32::from(self.stage) * 0.04 + (((r >> 16) % 5) as f32) * 0.012,
            hop_cd: 0.85,
            pulse_t: 0.0,
        });
        self.wave_left -= 1;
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
        let pos = lane_center_pos(self.lane, 0.0, self.stage);
        match self.world.vortex_mutator() {
            VortexMutator::CedarZapper => {
                self.mut_t = 2.8;
                let count = self.enemies.len() as i64;
                for e in self.enemies.drain(..) {
                    let ep = lane_center_pos(e.lane, e.depth, self.stage);
                    push_ring(&mut self.rings, ep, pal[2], MAX_RINGS, self.reduced_motion);
                }
                self.score += count * 120;
                push_ring(&mut self.rings, pos, pal[0], MAX_RINGS, self.reduced_motion);
                self.caption = "Cedar Zapper purged the web and raised rim shield!";
            }
            VortexMutator::SlagBeam => {
                self.mut_t = 3.6;
                push_ring(&mut self.rings, pos, pal[1], MAX_RINGS, self.reduced_motion);
                self.caption = "Slag Beam active — bolts pierce entire lanes!";
            }
            VortexMutator::PrismEcho => {
                self.mut_t = 4.0;
                push_ring(&mut self.rings, pos, pal[2], MAX_RINGS, self.reduced_motion);
                self.caption = "Prism Echo active — tri-lane fan volley!";
            }
        }
        self.mut_cd = MUT_CD;
        audio.push(AudioCue::BoardOn as u8);
    }

    fn fire_bolt(&mut self, audio: &mut Vec<u8>) {
        if self.fire_cd > 0.0 || self.bolts.len() >= MAX_BOLTS {
            return;
        }
        let pierce = self.mut_t > 0.0 && self.world.vortex_mutator() == VortexMutator::SlagBeam;
        let tri = self.mut_t > 0.0 && self.world.vortex_mutator() == VortexMutator::PrismEcho;
        if tri && self.bolts.len() + 3 <= MAX_BOLTS {
            for d in [-1i32, 0, 1] {
                self.bolts.push(Bolt {
                    lane: wrap_lane(self.lane, d),
                    depth: 0.02,
                    pierce,
                });
            }
        } else {
            self.bolts.push(Bolt {
                lane: self.lane,
                depth: 0.02,
                pierce,
            });
        }
        self.fire_cd = FIRE_CD;
        audio.push(AudioCue::Jump as u8);
    }

    fn lane_electrified(&self, lane: usize) -> bool {
        self.enemies
            .iter()
            .any(|e| e.kind == EnemyKind::Pulsar && e.lane == lane && e.pulse_t > 0.72)
    }

    fn lose_life(&mut self, audio: &mut Vec<u8>) {
        let pal = self.palette();
        let pos = lane_center_pos(self.lane, 0.0, self.stage);
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            pos,
            pal[1],
            18,
        );
        push_ring(&mut self.rings, pos, pal[1], MAX_RINGS, self.reduced_motion);
        self.flash_t = 0.28;
        self.lives -= 1;
        audio.push(AudioCue::Crash as u8);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Rim breached! Press R to restart.";
        } else {
            self.load_sector(self.stage);
            self.caption = "Claw breached! Sector reset.";
        }
    }
}

impl<W: WorldPack> FlagshipGame for VortexGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        self.flash_t = (self.flash_t - dt).max(0.0);
        self.fire_cd = (self.fire_cd - dt).max(0.0);
        self.step_cd = (self.step_cd - dt).max(0.0);
        self.mut_t = (self.mut_t - dt).max(0.0);
        self.mut_cd = (self.mut_cd - dt).max(0.0);
        step_rings(&mut self.rings, dt, 0.35);
        step_sparks(&mut self.sparks, dt, 2.5);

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

        // Rim stepping (keyboard + pointer angle).
        if (rising & IN_LEFT) != 0 || ((input.actions & IN_LEFT) != 0 && self.step_cd <= 0.0) {
            self.lane = wrap_lane(self.lane, -1);
            self.step_cd = STEP_CD;
            audio.push(AudioCue::LaneShift as u8);
        } else if (rising & IN_RIGHT) != 0
            || ((input.actions & IN_RIGHT) != 0 && self.step_cd <= 0.0)
        {
            self.lane = wrap_lane(self.lane, 1);
            self.step_cd = STEP_CD;
            audio.push(AudioCue::LaneShift as u8);
        }
        if ((input.ptr_x - self.last_ptr_x).abs() > 0.02
            || (input.ptr_y - self.last_ptr_y).abs() > 0.02)
            && (input.ptr_x * input.ptr_x + input.ptr_y * input.ptr_y) > 0.04
        {
            self.last_ptr_x = input.ptr_x;
            self.last_ptr_y = input.ptr_y;
            let ang =
                (-input.ptr_y).atan2(input.ptr_x).wrapping_add_zero() + std::f32::consts::FRAC_PI_2;
            let norm = ang.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
            self.lane = ((norm * LANES as f32).floor() as usize) % LANES;
        }

        if (input.actions & IN_SWAP) != 0 {
            self.fire_bolt(audio);
        }

        // Spawn wave enemies.
        if self.wave_left > 0 {
            self.spawn_cd -= dt;
            if self.spawn_cd <= 0.0 {
                self.spawn_enemy();
                self.spawn_cd = (1.15 - f32::from(self.stage) * 0.22).max(0.45);
            }
        }

        // Advance bolts and resolve hits.
        let pal = self.palette();
        let mut bi = 0;
        let mut splits = Vec::new();
        while bi < self.bolts.len() {
            self.bolts[bi].depth += 1.65 * dt;
            let b = self.bolts[bi];
            if b.depth > 1.04 {
                self.bolts.swap_remove(bi);
                continue;
            }
            let mut consumed = false;
            let mut ei = 0;
            while ei < self.enemies.len() {
                let e = self.enemies[ei];
                if e.lane == b.lane && (e.depth - b.depth).abs() < 0.11 {
                    let pos = lane_center_pos(e.lane, e.depth, self.stage);
                    self.score += match e.kind {
                        EnemyKind::Flipper => 150,
                        EnemyKind::Tanker => 250,
                        EnemyKind::Pulsar => 200,
                    };
                    if e.kind == EnemyKind::Tanker {
                        splits.push((wrap_lane(e.lane, -1), e.depth));
                        splits.push((wrap_lane(e.lane, 1), e.depth));
                    }
                    emit_sparks(
                        &mut self.sparks,
                        &mut self.rng,
                        self.reduced_motion,
                        MAX_SPARKS,
                        pos,
                        pal[1],
                        10,
                    );
                    push_ring(&mut self.rings, pos, pal[0], MAX_RINGS, self.reduced_motion);
                    self.enemies.swap_remove(ei);
                    audio.push(AudioCue::GemMatch as u8);
                    if !b.pierce {
                        consumed = true;
                        break;
                    }
                } else {
                    ei += 1;
                }
            }
            if consumed {
                self.bolts.swap_remove(bi);
            } else {
                bi += 1;
            }
        }
        for (lane, depth) in splits {
            if self.enemies.len() < MAX_ENEMIES {
                self.enemies.push(Enemy {
                    kind: EnemyKind::Flipper,
                    lane,
                    depth: depth.clamp(0.08, 0.95),
                    speed: 0.22 + f32::from(self.stage) * 0.04,
                    hop_cd: 0.7,
                    pulse_t: 0.0,
                });
            }
        }

        // Advance enemies.
        let shielded =
            self.mut_t > 0.0 && self.world.vortex_mutator() == VortexMutator::CedarZapper;
        let mut breach = false;
        for e in &mut self.enemies {
            if e.depth > 0.0 {
                e.depth = (e.depth - e.speed * dt).max(0.0);
                if e.kind == EnemyKind::Pulsar {
                    e.pulse_t = (e.pulse_t + dt * 0.85).fract();
                }
            } else {
                e.hop_cd -= dt;
                if e.hop_cd <= 0.0 {
                    let cw = (self.lane as i32 - e.lane as i32).rem_euclid(LANES as i32);
                    let dir = if cw == 0 {
                        0
                    } else if cw <= (LANES as i32) / 2 {
                        1
                    } else {
                        -1
                    };
                    e.lane = wrap_lane(e.lane, dir);
                    e.hop_cd = 0.65;
                }
                if e.lane == self.lane && !shielded {
                    breach = true;
                }
            }
        }
        if !shielded && self.lane_electrified(self.lane) {
            breach = true;
        }
        if breach {
            self.lose_life(audio);
            return;
        }

        // Sector clear.
        if self.wave_left == 0 && self.enemies.is_empty() {
            self.score += 600 * i64::from(self.stage + 1);
            audio.push(AudioCue::StageClear as u8);
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "All 3 Vortex Webs cleared! Press R to replay.";
            } else {
                self.load_sector(self.stage + 1);
                self.caption = "Web cleared! Warping into next tunnel.";
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.palette();
        frame.clear();
        frame.setup_top(self.time_s, 1.0, [0.0, 1.35, 9.8], [0.0, 0.0, -7.5], 0.78);
        frame.set_env(
            [0.03, 0.04, 0.09],
            0.032,
            [0.95, 0.92, 1.0],
            [0.18, 0.88, 0.44],
            0.16,
        );
        frame.set_fx(self.reduced_motion, self.flash_t, false);
        frame.ortho_light(
            [-10.0, 10.0, -10.0, 10.0, 1.0, 32.0],
            [2.5, 9.0, 10.0],
            [0.0, 0.0, -6.0],
        );
        let claw_pos = lane_center_pos(self.lane, 0.0, self.stage);
        frame.push_light([claw_pos[0], claw_pos[1], 1.2], 7.0, pal[0], 1.6);

        // Converging TRON: Legacy obsidian tunnel ribs & plasma filaments.
        for l in 0..LANES {
            let active = l == self.lane;
            let shock = self.lane_electrified(l);
            let rgb = if shock {
                pal[2]
            } else if active {
                pal[3]
            } else {
                pal[0]
            };
            let em = if shock || active { 1.35 } else { 0.65 };
            let p0 = vertex_pos(l, 0.0, self.stage);
            let p1 = vertex_pos(l, 1.0, self.stage);
            let mid = [
                (p0[0] + p1[0]) * 0.5,
                (p0[1] + p1[1]) * 0.5,
                (p0[2] + p1[2]) * 0.5,
            ];
            let dx = p1[0] - p0[0];
            let dy = p1[1] - p0[1];
            let dz = p1[2] - p0[2];
            let len = (dx * dx + dy * dy + dz * dz).sqrt();
            let yaw = dx.atan2(dz);
            let pitch = (-dy).atan2(dx.hypot(dz));
            frame.mat_trrs(
                MeshId::BevelCube,
                mid,
                [yaw, pitch, 0.0],
                [0.14, 0.12, len],
                [0.020, 0.026, 0.042],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trrs(
                MeshId::BevelCube,
                mid,
                [yaw, pitch, 0.0],
                [if active { 0.075 } else { 0.042 }, 0.042, len],
                rgb,
                em,
                MAT_ENERGY,
            );
        }
        for step in 0..=4 {
            let d = (step as f32) * 0.25;
            for l in 0..LANES {
                let a = vertex_pos(l, d, self.stage);
                let b = vertex_pos((l + 1) % LANES, d, self.stage);
                let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, a[2]];
                let seg_len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
                let roll = (b[1] - a[1]).atan2(b[0] - a[0]);
                if step == 0 {
                    frame.mat_trrs(
                        MeshId::BevelCube,
                        mid,
                        [0.0, 0.0, roll],
                        [seg_len + 0.08, 0.16, 0.16],
                        [0.020, 0.026, 0.042],
                        0.0,
                        MAT_LACQUER,
                    );
                    frame.mat_trrs(
                        MeshId::BevelCube,
                        [mid[0], mid[1], mid[2] + 0.06],
                        [0.0, 0.0, roll],
                        [seg_len + 0.04, 0.048, 0.055],
                        pal[0],
                        0.88,
                        MAT_ENERGY,
                    );
                } else {
                    frame.mat_trrs(
                        MeshId::BevelCube,
                        mid,
                        [0.0, 0.0, roll],
                        [seg_len + 0.06, 0.095, 0.12],
                        [0.020, 0.026, 0.042],
                        0.0,
                        MAT_LACQUER,
                    );
                    frame.mat_trrs(
                        MeshId::BevelCube,
                        [mid[0], mid[1], mid[2] + 0.05],
                        [0.0, 0.0, roll],
                        [seg_len + 0.04, 0.025, 0.04],
                        pal[0],
                        0.36,
                        MAT_ENERGY,
                    );
                }
            }
        }

        // Enemies.
        for e in &self.enemies {
            let p = lane_center_pos(e.lane, e.depth, self.stage);
            let s = 0.52 - e.depth * 0.26;
            match e.kind {
                EnemyKind::Flipper => {
                    frame.mat_trrs(
                        MeshId::CutDiamond,
                        p,
                        [0.0, 0.0, self.time_s * 3.0],
                        [s * 1.15, s * 0.65, s * 0.65],
                        pal[1],
                        1.35,
                        MAT_LACQUER,
                    );
                }
                EnemyKind::Tanker => {
                    frame.mat_trs(
                        MeshId::HexPrismGem,
                        p,
                        [s * 0.95, s * 0.95, s * 0.72],
                        pal[2],
                        1.15,
                        MAT_CHROME,
                    );
                }
                EnemyKind::Pulsar => {
                    frame.mat_trs(
                        MeshId::StarFacet,
                        p,
                        [s * (1.0 + e.pulse_t * 0.35); 3],
                        pal[3],
                        if e.pulse_t > 0.72 { 2.0 } else { 0.95 },
                        MAT_ENERGY,
                    );
                }
            }
        }

        // Blaster bolts.
        for b in &self.bolts {
            let p = lane_center_pos(b.lane, b.depth, self.stage);
            let rgb = if b.pierce { pal[1] } else { [1.0, 0.96, 0.45] };
            frame.mat_trs(
                MeshId::CapsuleLimb,
                p,
                [0.12, 0.12, 0.62],
                rgb,
                1.95,
                MAT_ENERGY,
            );
        }

        // Player obsidian rim claw + glowing ice-cyan canopy core.
        let ang = ((self.lane as f32) + 0.5) * (std::f32::consts::TAU / LANES as f32)
            - std::f32::consts::FRAC_PI_2;
        frame.mat_trrs(
            MeshId::Turret,
            claw_pos,
            [0.0, 0.0, ang + std::f32::consts::FRAC_PI_2],
            [0.68, 0.34, 0.72],
            [0.03, 0.04, 0.065],
            0.0,
            MAT_CARBON,
        );
        frame.mat_trs(
            MeshId::Orb,
            [claw_pos[0], claw_pos[1], claw_pos[2] + 0.08],
            [0.24, 0.24, 0.24],
            pal[0],
            1.45,
            MAT_ENERGY,
        );
        if self.mut_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                claw_pos,
                [0.92, 0.92, 0.18],
                pal[2],
                1.5,
                MAT_ENERGY,
            );
        }
        frame.emit_rings(&self.rings, 0.35, 0.28, 1.7);
        frame.emit_streaks(&self.sparks, 0.08, 0.42, 1.45);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [
            self.game_over,
            self.victory,
            self.mut_t > 0.0,
            self.wave_left > 0,
        ];
        let rem = self.wave_left + self.enemies.len();
        let ex = format!(
            "Sector {}/{MAX_STAGE} | Left {rem} | Lives {}",
            self.stage + 1,
            self.lives
        );
        HudSnapshot::make(
            self.world.vortex_title(),
            self.utc_day,
            self.score,
            ("Sector", i64::from(self.stage + 1)),
            ("Left", rem as i64),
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
            self.wave_left > 0,
        )
    }
}

trait FloatZeroFix {
    fn wrapping_add_zero(self) -> Self;
}

impl FloatZeroFix for f32 {
    #[inline]
    fn wrapping_add_zero(self) -> Self {
        if self.is_finite() { self } else { 0.0 }
    }
}
