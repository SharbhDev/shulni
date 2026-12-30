//! Pure-Rust 3D Physics Brick-Breaker simulation (`gid = 3`) across the Trinity.

use crate::core::math::{SplitMix64, Vec3};
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_STAGE_NEXT, InputState, MeshId,
    OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_BRUSHED_STEEL, MAT_CARBON, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, ParticleDraw,
    SceneFrame, pack_header_flags,
};
use crate::core::sim::{BreakerMutator, FlagshipGame, WorldPack};
use core::f32::consts::FRAC_PI_2;

pub const ARENA_W: f32 = 5.2;
pub const ARENA_TOP: f32 = 4.6;
pub const ARENA_BOT: f32 = -4.6;
pub const PADDLE_Y: f32 = -3.85;
pub const PADDLE_HALF_H: f32 = 0.22;
const BASE_PADDLE_HALF_W: f32 = 0.96;
const WIDE_PADDLE_HALF_W: f32 = 1.48;
const PADDLE_SPEED: f32 = 12.5;
const BALL_RADIUS: f32 = 0.20;
const BASE_BALL_SPEED: f32 = 9.4;
const MAX_BALLS: usize = 6;
const COLS: usize = 9;
const ROWS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrickKind {
    Standard,
    Armored,
    Explosive,
    Crystal,
    Bumper,
}

#[derive(Debug, Clone, Copy)]
pub struct Brick {
    pub col: usize,
    pub row: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub hp: u8,
    pub max_hp: u8,
    pub color: u8,
    pub kind: BrickKind,
    pub hit_flash: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Ball {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    pub stuck: bool,
    pub stuck_off: f32,
    pub pierce_t: f32,
    pub trail: [(f32, f32); 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerKind {
    MultiBall,
    WidePaddle,
    Laser,
    Magnet,
    Pierce,
}

#[derive(Debug, Clone, Copy)]
pub struct Capsule {
    pub x: f32,
    pub y: f32,
    pub vy: f32,
    pub kind: PowerKind,
}

#[derive(Debug, Clone, Copy)]
pub struct LaserBolt {
    pub x: f32,
    pub y: f32,
    pub vy: f32,
}

/// Pure-Rust 3D Brick-Breaker implementing [`FlagshipGame`].
pub struct BreakerGame<W: WorldPack> {
    pub world: W,
    pub utc_day: u32,
    pub stage: u8,
    pub rng: SplitMix64,
    pub paddle_x: f32,
    pub paddle_half_w: f32,
    pub wide_t: f32,
    pub laser_t: f32,
    pub laser_cd: f32,
    pub magnet_t: f32,
    pub lives: i32,
    pub score: i64,
    pub combo: i32,
    pub bricks: Vec<Brick>,
    pub balls: Vec<Ball>,
    pub capsules: Vec<Capsule>,
    pub bolts: Vec<LaserBolt>,
    pub particles: Vec<(Vec3, Vec3, f32, [f32; 3])>,
    rings: Vec<([f32; 2], f32, [f32; 3])>,
    pub cvd_safe: bool,
    pub reduced_motion: bool,
    pub time_s: f32,
    pub shake_t: f32,
    pub flash_t: f32,
    pub game_over: bool,
    pub victory: bool,
    pub last_actions: u32,
    pub last_ptr_x: f32,
    pub caption: &'static str,
}

impl<W: WorldPack> BreakerGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, options: u32) -> Self {
        let clamped_stage = stage.min(11);
        let seed = (u64::from(utc_day)).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(clamped_stage).wrapping_mul(0xD6E8_FEB8_6659_FD93))
            ^ 0x0042_524B_5233;
        let mut g = Self {
            world,
            utc_day,
            stage: clamped_stage,
            rng: SplitMix64::new(seed),
            paddle_x: 0.0,
            paddle_half_w: BASE_PADDLE_HALF_W,
            wide_t: 0.0,
            laser_t: 0.0,
            laser_cd: 0.0,
            magnet_t: 0.0,
            lives: 3,
            score: 0,
            combo: 0,
            bricks: Vec::with_capacity(COLS * ROWS + 2),
            balls: Vec::with_capacity(MAX_BALLS),
            capsules: Vec::with_capacity(12),
            bolts: Vec::with_capacity(16),
            particles: Vec::with_capacity(128),
            rings: Vec::with_capacity(16),
            cvd_safe: options & OPT_CVD_SAFE != 0,
            reduced_motion: options & OPT_REDUCED_MOTION != 0,
            time_s: 0.0,
            shake_t: 0.0,
            flash_t: 0.0,
            game_over: false,
            victory: false,
            last_actions: 0,
            last_ptr_x: 0.0,
            caption: world.breaker_caption_start(),
        };
        g.build_stage();
        g.spawn_stuck_ball();
        g
    }

    fn build_stage(&mut self) {
        self.bricks.clear();
        let bw = 0.96f32;
        let bh = 0.44f32;
        let gap_x = 0.12f32;
        let gap_y = 0.12f32;
        let total_w = (COLS as f32) * bw + ((COLS - 1) as f32) * gap_x;
        let x0 = -total_w * 0.5 + bw * 0.5;
        let y0 = 3.65f32;
        let st = usize::from(self.stage);
        let mutator = self.world.breaker_mutator();

        for row in 0..ROWS {
            for col in 0..COLS {
                let skip = match st % 4 {
                    1 => (row + col).is_multiple_of(5) && row >= 2,
                    2 => row == 2 && (col == 1 || col == COLS - 2),
                    3 => row >= 4 && (col == 0 || col == COLS - 1),
                    _ => false,
                };
                if skip {
                    continue;
                }
                let x = x0 + (col as f32) * (bw + gap_x);
                let y = y0 - (row as f32) * (bh + gap_y);
                let (kind, hp) = if row == 0 && (col == 2 || col == 6) {
                    (BrickKind::Armored, (2 + (st / 4).min(1)) as u8)
                } else if row == 2 && col == 4 {
                    (BrickKind::Explosive, 1)
                } else if (row == 1 && (col == 1 || col == 7))
                    || (row == 3 && (col == 3 || col == 5))
                {
                    (BrickKind::Crystal, 1)
                } else if row == 1 && mutator == BreakerMutator::MoltenSlag && col == 4 {
                    (BrickKind::Explosive, 1)
                } else if row == 0 && (col + st).is_multiple_of(3) {
                    (BrickKind::Armored, 2)
                } else {
                    (BrickKind::Standard, 1)
                };
                let color = ((row + col / 2 + st) % 6) as u8;
                self.bricks.push(Brick {
                    col,
                    row,
                    x,
                    y,
                    w: bw,
                    h: bh,
                    hp,
                    max_hp: hp,
                    color,
                    kind,
                    hit_flash: 0.0,
                });
            }
        }
        if mutator == BreakerMutator::SecurityGates {
            for side in [-1.0f32, 1.0] {
                self.bricks.push(Brick {
                    col: 0,
                    row: ROWS,
                    x: side * 3.75,
                    y: -0.35,
                    w: 0.90,
                    h: 0.36,
                    hp: 99,
                    max_hp: 99,
                    color: 5,
                    kind: BrickKind::Bumper,
                    hit_flash: 0.0,
                });
            }
        }
    }

    fn spawn_stuck_ball(&mut self) {
        let bx = self.paddle_x;
        let by = PADDLE_Y + PADDLE_HALF_H + BALL_RADIUS + 0.04;
        self.balls.push(Ball {
            x: bx,
            y: by,
            vx: 2.2,
            vy: BASE_BALL_SPEED,
            radius: BALL_RADIUS,
            stuck: true,
            stuck_off: 0.0,
            pierce_t: 0.0,
            trail: [(bx, by); 4],
        });
    }

    pub fn remaining_destructible(&self) -> usize {
        self.bricks
            .iter()
            .filter(|b| b.hp > 0 && b.kind != BrickKind::Bumper)
            .count()
    }

    fn emit_burst(&mut self, x: f32, y: f32, rgb: [f32; 3], count: usize) {
        if self.particles.len() > 140 {
            return;
        }
        for _ in 0..count {
            let vx = (self.rng.next_f32() - 0.5) * 6.4;
            let vy = (self.rng.next_f32() - 0.35) * 6.2;
            let vz = 0.8 + self.rng.next_f32() * 3.4;
            self.particles
                .push((Vec3::new(x, y, 0.25), Vec3::new(vx, vy, vz), 0.42, rgb));
        }
    }

    fn spawn_split_balls(&mut self, origin_x: f32, origin_y: f32, vx: f32, vy: f32, count: usize) {
        let speed = (vx * vx + vy * vy).sqrt().max(BASE_BALL_SPEED);
        let base_ang = vy.atan2(vx);
        for k in 0..count {
            if self.balls.len() >= MAX_BALLS {
                break;
            }
            let delta = if k % 2 == 0 { 0.42f32 } else { -0.42f32 };
            let ang = base_ang + delta * ((k / 2 + 1) as f32);
            let mut nvy = ang.sin() * speed;
            if nvy.abs() < 2.2 {
                nvy = if nvy >= 0.0 { 2.2 } else { -2.2 };
            }
            let nvx = ang.cos() * speed;
            self.balls.push(Ball {
                x: origin_x,
                y: origin_y,
                vx: nvx,
                vy: nvy,
                radius: BALL_RADIUS,
                stuck: false,
                stuck_off: 0.0,
                pierce_t: 0.0,
                trail: [(origin_x, origin_y); 4],
            });
        }
    }

    fn maybe_drop_capsule(&mut self, x: f32, y: f32) {
        if self.capsules.len() >= 4 || self.rng.next_range(100) >= 24 {
            return;
        }
        let kind = match self.rng.next_range(5) {
            0 => PowerKind::MultiBall,
            1 => PowerKind::WidePaddle,
            2 => PowerKind::Laser,
            3 => PowerKind::Magnet,
            _ => PowerKind::Pierce,
        };
        self.capsules.push(Capsule {
            x,
            y,
            vy: -4.2,
            kind,
        });
    }

    fn damage_brick(&mut self, idx: usize, dmg: u8, hit_vx: f32, hit_vy: f32, audio: &mut Vec<u8>) {
        if idx >= self.bricks.len() {
            return;
        }
        let (kind, bx, by, color, destroyed) = {
            let b = &mut self.bricks[idx];
            if b.hp == 0 {
                return;
            }
            b.hit_flash = 0.16;
            if b.kind == BrickKind::Bumper {
                return;
            }
            b.hp = b.hp.saturating_sub(dmg);
            (b.kind, b.x, b.y, b.color, b.hp == 0)
        };
        let pal = self.world.match3_gem_palette(self.cvd_safe);
        let rgb = pal[usize::from(color.min(5))];
        if !destroyed {
            self.score += 35;
            self.emit_burst(bx, by, rgb, 3);
            audio.push(AudioCue::GemSwap as u8);
            return;
        }
        self.combo = (self.combo + 1).min(12);
        self.score += 100 + i64::from(self.combo) * 15;
        self.emit_burst(bx, by, rgb, 6);
        if !self.reduced_motion && self.rings.len() < 16 {
            self.rings.push(([bx, by], 0.0, rgb));
        }
        audio.push(AudioCue::GemMatch as u8);
        self.maybe_drop_capsule(bx, by);

        match kind {
            BrickKind::Explosive => {
                self.shake_t = 0.22;
                self.flash_t = 0.24;
                audio.push(AudioCue::SpecialBlast as u8);
                self.caption = "Core blast! Adjacent bricks shattered.";
                let mut adj = Vec::new();
                for (j, ob) in self.bricks.iter().enumerate() {
                    if j != idx
                        && ob.hp > 0
                        && ob.kind != BrickKind::Bumper
                        && (ob.x - bx).hypot(ob.y - by) <= 1.55
                    {
                        adj.push(j);
                    }
                }
                for j in adj {
                    self.damage_brick(j, 2, hit_vx, hit_vy, audio);
                }
            }
            BrickKind::Crystal => match self.world.breaker_mutator() {
                BreakerMutator::SecurityGates => {
                    self.score += 150;
                    self.spawn_split_balls(bx, by, hit_vx, hit_vy, 1);
                    self.caption = "Capacitor crystal split! Multi-ball engaged.";
                    audio.push(AudioCue::Cascade as u8);
                }
                BreakerMutator::MoltenSlag => {
                    for ball in &mut self.balls {
                        ball.pierce_t = 4.5;
                    }
                    self.emit_burst(bx, by, [1.0, 0.50, 0.14], 8);
                    self.caption = "Molten core ignited! Piercing slag active.";
                    audio.push(AudioCue::SpecialBlast as u8);
                }
                BreakerMutator::RefractSplit => {
                    self.score += 120;
                    self.spawn_split_balls(bx, by, hit_vx, hit_vy, 2);
                    self.caption = "Prism refracted ball into twin chromatic rays!";
                    audio.push(AudioCue::Cascade as u8);
                }
            },
            _ => {}
        }
    }

    fn apply_power(&mut self, kind: PowerKind, audio: &mut Vec<u8>) {
        self.score += 200;
        audio.push(AudioCue::Pickup as u8);
        match kind {
            PowerKind::MultiBall => {
                if let Some(b) = self.balls.first().copied() {
                    self.spawn_split_balls(b.x, b.y, b.vx, b.vy.abs().max(4.0), 2);
                }
                self.caption = "Multi-ball deployed!";
            }
            PowerKind::WidePaddle => {
                self.wide_t = 12.0;
                self.paddle_half_w = WIDE_PADDLE_HALF_W;
                self.caption = "Wide deck engaged.";
            }
            PowerKind::Laser => {
                self.laser_t = 10.0;
                self.caption = "Twin pulse lasers online! Space or click fires.";
            }
            PowerKind::Magnet => {
                self.magnet_t = 9.0;
                self.caption = "Magnetic catch online. Aim and relaunch.";
            }
            PowerKind::Pierce => {
                for b in &mut self.balls {
                    b.pierce_t = 5.0;
                }
                self.caption = "Piercing charge online!";
            }
        }
    }

    fn launch_stuck_balls(&mut self, audio: &mut Vec<u8>) -> bool {
        let mut launched = false;
        for b in &mut self.balls {
            if b.stuck {
                let ang = (b.stuck_off * 0.65).clamp(-0.95, 0.95);
                b.vx = ang.sin() * BASE_BALL_SPEED;
                b.vy = ang.cos() * BASE_BALL_SPEED;
                b.stuck = false;
                launched = true;
            }
        }
        if launched {
            audio.push(AudioCue::Jump as u8);
        }
        launched
    }

    fn step_physics(&mut self, sub_dt: f32, audio: &mut Vec<u8>) {
        let max_x = ARENA_W - BALL_RADIUS;
        let max_y = ARENA_TOP - BALL_RADIUS;
        let mut i = 0;
        while i < self.balls.len() {
            let mut b = self.balls[i];
            if b.stuck {
                b.x = (self.paddle_x + b.stuck_off).clamp(-max_x, max_x);
                b.y = PADDLE_Y + PADDLE_HALF_H + b.radius + 0.04;
                self.balls[i] = b;
                i += 1;
                continue;
            }
            b.x += b.vx * sub_dt;
            b.y += b.vy * sub_dt;
            if b.x <= -max_x {
                b.x = -max_x;
                b.vx = b.vx.abs();
                audio.push(AudioCue::Step as u8);
            } else if b.x >= max_x {
                b.x = max_x;
                b.vx = -b.vx.abs();
                audio.push(AudioCue::Step as u8);
            }
            if b.y >= max_y {
                b.y = max_y;
                b.vy = -b.vy.abs();
                audio.push(AudioCue::Step as u8);
            }

            let pad_top = PADDLE_Y + PADDLE_HALF_H + b.radius;
            if b.vy < 0.0
                && b.y <= pad_top
                && b.y >= PADDLE_Y - PADDLE_HALF_H
                && (b.x - self.paddle_x).abs() <= self.paddle_half_w + b.radius * 0.7
            {
                let rel = ((b.x - self.paddle_x) / self.paddle_half_w.max(0.2)).clamp(-1.0, 1.0);
                let spd = (b.vx * b.vx + b.vy * b.vy)
                    .sqrt()
                    .clamp(BASE_BALL_SPEED, 14.5);
                let ang = rel * 1.08;
                b.y = pad_top + 0.01;
                b.vx = ang.sin() * spd;
                b.vy = ang.cos() * spd.max(3.2);
                self.combo = 0;
                if self.magnet_t > 0.0 {
                    b.stuck = true;
                    b.stuck_off = (b.x - self.paddle_x)
                        .clamp(-self.paddle_half_w * 0.8, self.paddle_half_w * 0.8);
                }
                audio.push(AudioCue::BoardOn as u8);
            }

            let mut hit_idx: Option<(usize, bool)> = None;
            for (bi, br) in self.bricks.iter().enumerate() {
                if br.hp == 0 {
                    continue;
                }
                let hx = br.w * 0.5;
                let hy = br.h * 0.5;
                let cx = b.x.clamp(br.x - hx, br.x + hx);
                let cy = b.y.clamp(br.y - hy, br.y + hy);
                let dx = b.x - cx;
                let dy = b.y - cy;
                if dx * dx + dy * dy <= b.radius * b.radius {
                    let flip_x = dx.abs() > dy.abs();
                    hit_idx = Some((bi, flip_x));
                    break;
                }
            }
            if let Some((bi, flip_x)) = hit_idx {
                let kind = self.bricks[bi].kind;
                let should_bounce =
                    b.pierce_t <= 0.0 || kind == BrickKind::Bumper || kind == BrickKind::Armored;
                if should_bounce {
                    if flip_x {
                        b.vx = -b.vx;
                    } else {
                        b.vy = -b.vy;
                    }
                    b.x += b.vx * sub_dt * 1.2;
                    b.y += b.vy * sub_dt * 1.2;
                }
                let (hvx, hvy) = (b.vx, b.vy);
                self.balls[i] = b;
                self.damage_brick(bi, 1, hvx, hvy, audio);
            } else {
                self.balls[i] = b;
            }
            i += 1;
        }
        self.balls.retain(|b| b.y >= ARENA_BOT - 0.5);
    }
}

impl<W: WorldPack> FlagshipGame for BreakerGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        self.cvd_safe = input.options & OPT_CVD_SAFE != 0;
        self.reduced_motion = input.options & OPT_REDUCED_MOTION != 0;
        self.time_s += dt_s;
        self.shake_t = (self.shake_t - dt_s).max(0.0);
        self.flash_t = (self.flash_t - dt_s).max(0.0);
        if input.options & OPT_RESTART != 0 {
            *self = Self::new(self.world, self.utc_day, self.stage, input.options);
            return;
        }
        let rising = input.actions & !self.last_actions;
        self.last_actions = input.actions;
        if rising & IN_STAGE_NEXT != 0 && self.victory {
            *self = Self::new(
                self.world,
                self.utc_day,
                (self.stage + 1) % 12,
                input.options,
            );
            audio.push(AudioCue::StageClear as u8);
            return;
        }
        if self.game_over || self.victory {
            return;
        }

        let mut dir = 0.0f32;
        if input.actions & IN_LEFT != 0 {
            dir -= 1.0;
        }
        if input.actions & IN_RIGHT != 0 {
            dir += 1.0;
        }
        let clamp_p = ARENA_W - self.paddle_half_w;
        if dir != 0.0 {
            self.paddle_x = (self.paddle_x + dir * PADDLE_SPEED * dt_s).clamp(-clamp_p, clamp_p);
        } else if input.ptr_y > 0.5 && (input.ptr_x - self.last_ptr_x).abs() > 0.001 {
            let target = (input.ptr_x * 4.4).clamp(-clamp_p, clamp_p);
            self.paddle_x += (target - self.paddle_x) * (dt_s * 24.0).min(1.0);
            self.last_ptr_x = input.ptr_x;
        }

        if self.wide_t > 0.0 {
            self.wide_t = (self.wide_t - dt_s).max(0.0);
            if self.wide_t <= 0.0 {
                self.paddle_half_w = BASE_PADDLE_HALF_W;
            }
        }
        self.laser_t = (self.laser_t - dt_s).max(0.0);
        self.laser_cd = (self.laser_cd - dt_s).max(0.0);
        self.magnet_t = (self.magnet_t - dt_s).max(0.0);
        for b in &mut self.balls {
            b.pierce_t = (b.pierce_t - dt_s).max(0.0);
        }
        for br in &mut self.bricks {
            br.hit_flash = (br.hit_flash - dt_s).max(0.0);
        }

        if rising & IN_BOARD != 0 {
            if self.balls.iter().any(|b| b.stuck) {
                self.launch_stuck_balls(audio);
            } else if self.magnet_t <= 0.0 {
                self.magnet_t = 8.0;
                self.caption = "Magnetic catch armed.";
                audio.push(AudioCue::BoardOn as u8);
            }
        }
        if rising & IN_JUMP != 0 {
            let launched = self.launch_stuck_balls(audio);
            if !launched && self.laser_t > 0.0 && self.laser_cd <= 0.0 {
                let off = (self.paddle_half_w - 0.18).max(0.25);
                self.bolts.push(LaserBolt {
                    x: self.paddle_x - off,
                    y: PADDLE_Y + 0.35,
                    vy: 16.5,
                });
                self.bolts.push(LaserBolt {
                    x: self.paddle_x + off,
                    y: PADDLE_Y + 0.35,
                    vy: 16.5,
                });
                self.laser_cd = 0.24;
                audio.push(AudioCue::GemSwap as u8);
            }
        }

        for b in &mut self.balls {
            b.trail[3] = b.trail[2];
            b.trail[2] = b.trail[1];
            b.trail[1] = b.trail[0];
            b.trail[0] = (b.x, b.y);
        }
        let sub_dt = dt_s * 0.25;
        for _ in 0..4 {
            self.step_physics(sub_dt, audio);
        }

        let mut bi_to_hit = Vec::new();
        for bolt in &mut self.bolts {
            bolt.y += bolt.vy * dt_s;
            for (bi, br) in self.bricks.iter().enumerate() {
                if br.hp > 0
                    && (bolt.x - br.x).abs() <= br.w * 0.5 + 0.12
                    && (bolt.y - br.y).abs() <= br.h * 0.5 + 0.18
                {
                    bi_to_hit.push(bi);
                    bolt.y = ARENA_TOP + 2.0;
                    break;
                }
            }
        }
        for bi in bi_to_hit {
            self.damage_brick(bi, 1, 0.0, BASE_BALL_SPEED, audio);
        }
        self.bolts.retain(|b| b.y < ARENA_TOP + 0.5);

        let mut got_powers = Vec::new();
        for cap in &mut self.capsules {
            cap.y += cap.vy * dt_s;
            if (cap.y - PADDLE_Y).abs() <= 0.42
                && (cap.x - self.paddle_x).abs() <= self.paddle_half_w + 0.35
            {
                got_powers.push(cap.kind);
                cap.y = ARENA_BOT - 2.0;
            }
        }
        for p in got_powers {
            self.apply_power(p, audio);
        }
        self.capsules.retain(|c| c.y >= ARENA_BOT - 0.5);

        for p in &mut self.particles {
            p.0 = p.0.add(p.1.scale(dt_s));
            p.1.y -= 9.5 * dt_s;
            p.2 -= dt_s;
        }
        self.particles.retain(|p| p.2 > 0.0);
        self.rings.retain_mut(|r| {
            r.1 += dt_s;
            r.1 < 0.36
        });

        if self.remaining_destructible() == 0 {
            self.victory = true;
            self.caption = "Sector cleared! Press Next Stage or Copy Share Card.";
            audio.push(AudioCue::StageClear as u8);
            return;
        }
        if self.balls.is_empty() {
            self.lives -= 1;
            self.combo = 0;
            if self.lives <= 0 {
                self.game_over = true;
                self.caption = "Out of balls. Press R or Restart.";
                audio.push(AudioCue::Crash as u8);
            } else {
                self.spawn_stuck_ball();
                self.caption = "Ball lost! Press Space or click to relaunch.";
                audio.push(AudioCue::Stumble as u8);
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let shake = if self.reduced_motion || self.shake_t <= 0.0 {
            0.0
        } else {
            (self.time_s * 58.0).sin() * self.shake_t * 0.32
        };
        frame.setup_top(
            self.time_s,
            1.0,
            [shake, -2.5, 13.0],
            [0.0, 0.25, 0.0],
            0.96,
        );
        frame.set_env(
            [0.04, 0.05, 0.09],
            0.006,
            self.world.runner_light(),
            [-0.32, 0.76, 0.58],
            0.0,
        );
        if let Some(b) = self.balls.first() {
            let lcol = if b.pierce_t > 0.0 {
                [1.0, 0.48, 0.14]
            } else {
                self.world.runner_courier_visor()
            };
            frame.push_light([b.x, b.y, 1.4], 10.0, lcol, 2.0);
        }
        if let Some(bolt) = self.bolts.first() {
            frame.push_light([bolt.x, bolt.y, 1.1], 6.5, [1.0, 0.44, 0.22], 1.8);
        }
        if let Some(cap) = self.capsules.first() {
            frame.push_light([cap.x, cap.y, 1.1], 6.0, [0.22, 0.92, 1.0], 1.4);
        }
        frame.set_fx(self.reduced_motion, self.flash_t, true);
        let lpos = frame.light_dir.scale(18.0);
        frame.ortho_light(
            [-7.5, 7.5, -6.5, 6.5, 2.0, 36.0],
            lpos.to_array(),
            [0.0, 0.0, 0.0],
        );

        let opt = self.world.optics(self.cvd_safe);
        let rail_col = opt.primary;
        frame.mat_trs(
            MeshId::BoardFrame,
            [0.0, 0.0, -0.55],
            [1.14, 1.04, 1.0],
            [0.014, 0.018, 0.032],
            0.0,
            MAT_LACQUER,
        );
        for side in [-1.0f32, 1.0] {
            frame.mat_trs(
                MeshId::BevelCube,
                [side * (ARENA_W + 0.16), 0.0, 0.12],
                [0.24, 9.6, 0.44],
                [0.016, 0.022, 0.036],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [side * (ARENA_W + 0.06), 0.0, 0.28],
                [0.08, 9.52, 0.08],
                rail_col,
                1.15,
                MAT_ENERGY,
            );
        }
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, ARENA_TOP + 0.16, 0.12],
            [ARENA_W * 2.0 + 0.56, 0.24, 0.44],
            [0.016, 0.022, 0.036],
            0.0,
            MAT_LACQUER,
        );
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, ARENA_TOP + 0.06, 0.28],
            [ARENA_W * 2.0 + 0.20, 0.08, 0.08],
            rail_col,
            1.15,
            MAT_ENERGY,
        );
        for side in [-1.0_f32, 1.0] {
            frame.mat_trs(
                MeshId::BevelCube,
                [side * (ARENA_W + 0.16), ARENA_TOP + 0.16, 0.20],
                [0.46, 0.46, 0.56],
                [0.82, 0.88, 0.96],
                0.22,
                MAT_CHROME,
            );
            frame.mat_trs(
                MeshId::Orb,
                [side * (ARENA_W + 0.16), ARENA_TOP + 0.16, 0.50],
                [0.24; 3],
                rail_col,
                1.45,
                MAT_ENERGY,
            );
        }

        let pal = self.world.match3_gem_palette(self.cvd_safe);
        for br in &self.bricks {
            if br.hp == 0 {
                continue;
            }
            let base = pal[usize::from(br.color.min(5))];
            if br.kind == BrickKind::Crystal {
                let ry = if self.reduced_motion {
                    0.0
                } else {
                    self.time_s * 1.1 + br.x * 0.4
                };
                frame.gem_trrs(
                    MeshId::CutDiamond,
                    [br.x, br.y, 0.22],
                    [ry, 0.15, 0.0],
                    [br.w * 0.85, br.h * 1.35, 0.55],
                    base,
                    1.20,
                );
                continue;
            }
            let (col, em, mat) = match br.kind {
                BrickKind::Armored => {
                    let tint = if br.hp < br.max_hp { 0.88 } else { 0.58 };
                    (
                        [tint, tint + 0.04, tint + 0.08],
                        0.18 + br.hit_flash * 2.0,
                        MAT_BRUSHED_STEEL,
                    )
                }
                BrickKind::Explosive => ([0.24, 0.16, 0.14], 0.25, MAT_CARBON),
                BrickKind::Bumper => ([0.82, 0.88, 0.96], 0.35 + br.hit_flash * 3.0, MAT_CHROME),
                _ => (base, 0.22 + br.hit_flash * 2.0, MAT_LACQUER),
            };
            frame.mat_trs(
                MeshId::BevelCube,
                [br.x, br.y, 0.18],
                [br.w, br.h, 0.42],
                col,
                em,
                mat,
            );
            if br.kind == BrickKind::Explosive {
                frame.mat_trs(
                    MeshId::BevelCube,
                    [br.x, br.y, 0.22],
                    [br.w * 0.94, br.h * 0.36, 0.46],
                    [1.0, 0.46, 0.14],
                    1.25 + (self.time_s * 8.0).sin().abs() * 0.55,
                    MAT_ENERGY,
                );
            } else if br.kind == BrickKind::Bumper {
                frame.mat_trrs(
                    MeshId::Ring,
                    [br.x, br.y, 0.28],
                    [0.0, FRAC_PI_2, 0.0],
                    [br.w * 0.58, 0.12, br.w * 0.58],
                    rail_col,
                    1.15 + br.hit_flash * 2.5,
                    MAT_ENERGY,
                );
            }
        }

        let pad_col = if self.magnet_t > 0.0 {
            [0.24, 0.90, 1.0]
        } else {
            self.world.runner_courier_armor()
        };
        frame.mat_trs(
            MeshId::BevelCube,
            [self.paddle_x, PADDLE_Y, 0.22],
            [self.paddle_half_w * 2.0, PADDLE_HALF_H * 2.0, 0.48],
            pad_col,
            if self.magnet_t > 0.0 { 0.58 } else { 0.12 },
            MAT_BRUSHED_STEEL,
        );
        frame.mat_trs(
            MeshId::BevelCube,
            [self.paddle_x, PADDLE_Y, 0.47],
            [self.paddle_half_w * 1.68, PADDLE_HALF_H * 0.62, 0.06],
            rail_col,
            0.95 + (self.time_s * 5.0).sin().abs() * 0.55,
            MAT_ENERGY,
        );
        for side in [-1.0_f32, 1.0] {
            frame.mat_trs(
                MeshId::Orb,
                [self.paddle_x + side * self.paddle_half_w, PADDLE_Y, 0.22],
                [PADDLE_HALF_H * 2.25; 3],
                [0.84, 0.90, 0.98],
                0.20,
                MAT_CHROME,
            );
        }
        if self.laser_t > 0.0 {
            let off = (self.paddle_half_w - 0.18).max(0.25);
            for side in [-1.0f32, 1.0] {
                frame.mat_trs(
                    MeshId::BevelCube,
                    [self.paddle_x + side * off, PADDLE_Y + 0.24, 0.24],
                    [0.16, 0.28, 0.24],
                    [0.82, 0.88, 0.96],
                    0.22,
                    MAT_CHROME,
                );
                frame.mat_trs(
                    MeshId::Orb,
                    [self.paddle_x + side * off, PADDLE_Y + 0.40, 0.24],
                    [0.16; 3],
                    [1.0, 0.42, 0.24],
                    1.85,
                    MAT_ENERGY,
                );
            }
        }

        for b in &self.balls {
            let pierce = b.pierce_t > 0.0;
            let col = if pierce {
                [1.0, 0.48, 0.14]
            } else {
                [0.98, 0.96, 1.0]
            };
            frame.mat_trs(
                MeshId::Orb,
                [b.x, b.y, 0.28],
                [b.radius * 2.2; 3],
                col,
                if pierce { 1.55 } else { 0.55 },
                if pierce { MAT_ENERGY } else { MAT_CHROME },
            );
            if pierce {
                frame.mat_trrs(
                    MeshId::Ring,
                    [b.x, b.y, 0.28],
                    [0.0, FRAC_PI_2, self.time_s * 6.0],
                    [b.radius * 2.4, 0.08, b.radius * 2.4],
                    [1.0, 0.54, 0.16],
                    1.65,
                    MAT_ENERGY,
                );
            }
            if !self.reduced_motion {
                frame.particles.push(ParticleDraw::streak(
                    Vec3::new(b.x, b.y, 0.24),
                    Vec3::new(-b.vx * 0.16, -b.vy * 0.16, 0.0),
                    b.radius * 0.65,
                    col,
                    if pierce { 1.85 } else { 1.15 },
                ));
                for (ti, &(tx, ty)) in b.trail.iter().enumerate() {
                    let s = b.radius * (1.2 - ti as f32 * 0.24);
                    frame.particles.push(ParticleDraw::dot(
                        Vec3::new(tx, ty, 0.24),
                        s * 0.65,
                        col,
                        0.85 - ti as f32 * 0.18,
                    ));
                }
            }
        }

        for cap in &self.capsules {
            let col = match cap.kind {
                PowerKind::MultiBall => [0.22, 0.92, 1.0],
                PowerKind::WidePaddle => [0.26, 0.90, 0.56],
                PowerKind::Laser => [1.0, 0.32, 0.28],
                PowerKind::Magnet => [0.98, 0.80, 0.22],
                PowerKind::Pierce => [1.0, 0.50, 0.14],
            };
            frame.gem_trrs(
                MeshId::OctaGem,
                [cap.x, cap.y, 0.26],
                [self.time_s * 2.8, 0.3, 0.0],
                [0.46; 3],
                col,
                1.30,
            );
        }
        for bolt in &self.bolts {
            frame.mat_trs(
                MeshId::BevelCube,
                [bolt.x, bolt.y, 0.26],
                [0.12, 0.56, 0.14],
                [1.0, 0.44, 0.22],
                1.60,
                MAT_ENERGY,
            );
            if !self.reduced_motion {
                frame.particles.push(ParticleDraw::streak(
                    Vec3::new(bolt.x, bolt.y - 0.18, 0.24),
                    Vec3::new(0.0, -3.6, 0.0),
                    0.10,
                    [1.0, 0.48, 0.22],
                    1.65,
                ));
            }
        }
        frame.emit_v3_mul(&self.particles, 0.38, 1.65);
        for r in &self.rings {
            let t = r.1 / 0.36;
            frame.particles.push(ParticleDraw::ring(
                Vec3::new(r.0[0], r.0[1], 0.32),
                0.38 + t * 1.25,
                r.2,
                (1.0 - t) * 1.5,
            ));
        }
    }

    fn hud(&self) -> HudSnapshot {
        let rem = self.remaining_destructible() as i64;
        let ex = format!(
            "S{} | {} lives | {rem} bricks left",
            self.stage + 1,
            self.lives
        );
        let f = [
            self.game_over,
            self.victory,
            self.laser_t > 0.0,
            self.magnet_t > 0.0,
        ];
        HudSnapshot::make(
            self.world.breaker_title(),
            self.utc_day,
            self.score,
            ("Lives", i64::from(self.lives)),
            ("Bricks", rem),
            self.caption,
            f,
            ex,
        )
    }

    fn header_flags(&self) -> u32 {
        let (go, vi, rm) = (self.game_over, self.victory, self.reduced_motion);
        pack_header_flags(true, go, vi, rm, self.laser_t > 0.0, self.magnet_t > 0.0)
    }
}
