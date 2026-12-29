//! Pure-Rust 3D Space Rail-Shooter / Asteroid Sweeper (`gid = 7`) across the Trinity.

use crate::core::math::{SplitMix64, Vec3};
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_BRUSHED_STEEL, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, ParticleDraw, SceneFrame,
    pack_header_flags,
};
use crate::core::sim::{FlagshipGame, StarMutator, WorldPack};
use core::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

const SHIP_Z: f32 = 2.6;
const X_LIM: f32 = 5.2;
const Y_MIN: f32 = -2.4;
const Y_MAX: f32 = 2.6;
const MAX_PARTICLES: usize = 64;
const KILLS_FOR_BOSS: i32 = 10;
const MAX_WAVES: i32 = 3;

#[derive(Debug, Clone, Copy)]
struct Bolt {
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    friendly: bool,
    pierce: bool,
    rgb: [f32; 3],
}

#[derive(Debug, Clone, Copy)]
struct Rock {
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    rot: f32,
    scale: f32,
    hp: i32,
    kind: u8, // 0=octa rock, 1=hex rock, 2=star crystal, 3=weaving drone
    fire_t: f32,
}

#[derive(Debug, Clone, Copy)]
struct CoreOrb {
    x: f32,
    y: f32,
    z: f32,
    rot: f32,
}

/// Deterministic pure-Rust 3D Space Rail-Shooter / Asteroid Sweeper simulation.
pub struct StarGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    stage: u8,
    rng: SplitMix64,
    time_s: f32,
    scroll_z: f32,
    ship_x: f32,
    ship_y: f32,
    vx: f32,
    vy: f32,
    roll_t: f32,
    overdrive_t: f32,
    fire_cd: f32,
    heat: f32,
    hull: i32,
    energy: f32,
    cores_collected: i32,
    combo: i32,
    combo_t: f32,
    score: i64,
    wave: i32,
    kills_in_wave: i32,
    spawn_t: f32,
    boss_active: bool,
    boss_hp: i32,
    boss_max: i32,
    boss_x: f32,
    boss_y: f32,
    boss_z: f32,
    boss_fire_t: f32,
    bolts: Vec<Bolt>,
    rocks: Vec<Rock>,
    cores: Vec<CoreOrb>,
    particles: Vec<(Vec3, Vec3, f32, [f32; 3])>,
    rings: Vec<(Vec3, f32, [f32; 3])>,
    started: bool,
    last_actions: u32,
    flash_t: f32,
    game_over: bool,
    victory: bool,
    cvd_safe: bool,
    reduced_motion: bool,
    caption: &'static str,
}

impl<W: WorldPack> StarGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, flags: u32) -> Self {
        let s = stage % 3;
        let seed =
            (u64::from(utc_day) << 16) ^ (u64::from(s) * 0x9E37_79B9_7F4A_7C15) ^ 0x5354_4152;
        let mut g = Self {
            world,
            utc_day,
            stage: s,
            rng: SplitMix64::new(seed),
            time_s: 0.0,
            scroll_z: 0.0,
            ship_x: 0.0,
            ship_y: -0.2,
            vx: 0.0,
            vy: 0.0,
            roll_t: 0.0,
            overdrive_t: 0.0,
            fire_cd: 0.0,
            heat: 0.0,
            hull: 100,
            energy: 50.0,
            cores_collected: 0,
            combo: 1,
            combo_t: 0.0,
            score: 0,
            wave: 1,
            kills_in_wave: 0,
            spawn_t: 0.45,
            boss_active: false,
            boss_hp: 0,
            boss_max: 24,
            boss_x: 0.0,
            boss_y: 0.6,
            boss_z: -24.0,
            boss_fire_t: 1.4,
            bolts: Vec::with_capacity(64),
            rocks: Vec::with_capacity(32),
            cores: Vec::with_capacity(12),
            particles: Vec::with_capacity(MAX_PARTICLES),
            rings: Vec::with_capacity(16),
            started: false,
            last_actions: 0,
            flash_t: 0.0,
            game_over: false,
            victory: false,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            caption: world.star_caption_start(),
        };
        for i in 0..5 {
            g.spawn_rock(-14.0 - (i as f32) * 8.5, i == 2);
        }
        g.cores.push(CoreOrb {
            x: 0.0,
            y: 0.2,
            z: -16.0,
            rot: 0.0,
        });
        g
    }

    pub fn score(&self) -> i64 {
        self.score
    }

    pub fn hull(&self) -> i32 {
        self.hull
    }

    pub fn energy(&self) -> f32 {
        self.energy
    }

    pub fn ship_x(&self) -> f32 {
        self.ship_x
    }

    pub fn ship_y(&self) -> f32 {
        self.ship_y
    }

    pub fn bolt_count(&self) -> usize {
        self.bolts.len()
    }

    pub fn rock_count(&self) -> usize {
        self.rocks.len()
    }

    fn spawn_burst(&mut self, pos: Vec3, rgb: [f32; 3], count: usize) {
        for _ in 0..count {
            if self.particles.len() >= MAX_PARTICLES {
                return;
            }
            let vx = (self.rng.next_f32() - 0.5) * 9.0;
            let vy = (self.rng.next_f32() - 0.5) * 9.0;
            let vz = (self.rng.next_f32() - 0.2) * 8.0;
            self.particles.push((pos, Vec3::new(vx, vy, vz), 0.36, rgb));
        }
    }

    fn spawn_rock(&mut self, z: f32, force_drone: bool) {
        if self.rocks.len() >= 22 {
            return;
        }
        let roll = self.rng.next_f32();
        let kind = if force_drone || roll > 0.78 {
            3
        } else if roll > 0.52 {
            2
        } else if roll > 0.26 {
            1
        } else {
            0
        };
        let x = (self.rng.next_f32() - 0.5) * (X_LIM * 1.75);
        let y = Y_MIN + 0.5 + self.rng.next_f32() * (Y_MAX - Y_MIN - 0.8);
        let big = kind != 3 && self.rng.next_f32() > 0.55;
        let hp = if kind == 3 {
            2 + self.wave / 2
        } else if big {
            2
        } else {
            1
        };
        let scale = if kind == 3 {
            0.78
        } else if big {
            1.12
        } else {
            0.66
        };
        let speed = 11.0 + (self.wave as f32) * 1.6 + self.rng.next_f32() * 4.5;
        self.rocks.push(Rock {
            x,
            y,
            z,
            vx: if kind == 3 {
                (self.rng.next_f32() - 0.5) * 2.8
            } else {
                0.0
            },
            vy: 0.0,
            vz: speed,
            rot: self.rng.next_f32() * TAU,
            scale,
            hp,
            kind,
            fire_t: 0.9 + self.rng.next_f32() * 1.1,
        });
    }

    fn fire_player(&mut self, audio: &mut Vec<u8>) {
        let mutator = self.world.star_mutator();
        let accent = self.world.runner_courier_visor();
        let plasma = mutator == StarMutator::PlasmaBeam && self.heat > 0.55;
        let spread = mutator == StarMutator::RefractSpread
            && (self.energy >= 45.0 || self.overdrive_t > 0.0);
        let bolt_col = if plasma {
            [1.0, 0.72, 0.16]
        } else if self.overdrive_t > 0.0 {
            [0.98, 0.36, 0.96]
        } else {
            accent
        };
        for side in [-0.72_f32, 0.72_f32] {
            self.bolts.push(Bolt {
                x: self.ship_x + side,
                y: self.ship_y,
                z: SHIP_Z - 1.0,
                vx: 0.0,
                vy: 0.0,
                vz: -48.0,
                friendly: true,
                pierce: plasma,
                rgb: bolt_col,
            });
        }
        if spread {
            for vx in [-4.2_f32, 4.2_f32] {
                self.bolts.push(Bolt {
                    x: self.ship_x,
                    y: self.ship_y + 0.12,
                    z: SHIP_Z - 1.0,
                    vx,
                    vy: 0.0,
                    vz: -46.0,
                    friendly: true,
                    pierce: false,
                    rgb: [0.98, 0.38, 0.86],
                });
            }
        }
        self.heat = (self.heat + 0.11).min(1.0);
        self.fire_cd = if self.overdrive_t > 0.0 { 0.095 } else { 0.13 };
        audio.push(AudioCue::Pickup as u8);
    }

    fn trigger_nova(&mut self, audio: &mut Vec<u8>) {
        if self.energy < 40.0 {
            return;
        }
        self.energy -= 40.0;
        self.roll_t = 0.72;
        self.flash_t = 0.18;
        self.bolts.retain(|b| b.friendly);
        let mut bonus = 0_i64;
        for r in &mut self.rocks {
            if r.z > -26.0 {
                r.hp -= 2;
                bonus += 45;
            }
        }
        if self.boss_active {
            self.boss_hp = (self.boss_hp - 4).max(0);
        }
        self.score += bonus;
        self.spawn_burst(
            Vec3::new(self.ship_x, self.ship_y, SHIP_Z - 2.0),
            [0.36, 0.92, 1.0],
            14,
        );
        self.caption = "Nova Roll shockwave cleared nearby hazards!";
        audio.push(AudioCue::SpecialBlast as u8);
    }

    fn damage_ship(&mut self, dmg: i32, audio: &mut Vec<u8>) {
        if self.roll_t > 0.0 || self.overdrive_t > 0.0 {
            return;
        }
        self.hull = (self.hull - dmg).max(0);
        self.combo = 1;
        self.flash_t = 0.20;
        self.spawn_burst(
            Vec3::new(self.ship_x, self.ship_y, SHIP_Z),
            [1.0, 0.34, 0.20],
            10,
        );
        self.caption = "Hull hit! Evade or trigger Nova Roll (B).";
        audio.push(AudioCue::Crash as u8);
        if self.hull <= 0 {
            self.game_over = true;
            self.caption = "Hull breached — press R or Restart to fly again.";
        }
    }

    fn handle_kill(&mut self, x: f32, y: f32, z: f32, was_big: bool, kind: u8, aud: &mut Vec<u8>) {
        let mult = if self.overdrive_t > 0.0 {
            4
        } else {
            self.combo
        };
        let pts = if kind == 3 { 180 } else { 100 };
        self.score += i64::from(pts * mult);
        self.combo = (self.combo + 1).min(4);
        self.combo_t = 2.8;
        self.energy = (self.energy + if kind == 3 { 12.0 } else { 6.0 }).min(100.0);
        self.kills_in_wave += 1;
        let pal = self.world.match3_gem_palette(self.cvd_safe);
        let burst_col = pal[usize::from(kind) % 6];
        self.spawn_burst(Vec3::new(x, y, z), burst_col, 8);
        if !self.reduced_motion && self.rings.len() < 16 {
            self.rings.push((Vec3::new(x, y, z), 0.0, burst_col));
        }
        if self.rng.next_f32() > 0.62 && self.cores.len() < 6 {
            self.cores.push(CoreOrb { x, y, z, rot: 0.0 });
        }
        if was_big && self.rocks.len() < 20 {
            for sx in [-2.6_f32, 2.6_f32] {
                self.rocks.push(Rock {
                    x,
                    y,
                    z,
                    vx: sx,
                    vy: (self.rng.next_f32() - 0.5) * 1.4,
                    vz: 14.5,
                    rot: self.rng.next_f32() * TAU,
                    scale: 0.48,
                    hp: 1,
                    kind: kind.min(1),
                    fire_t: 4.0,
                });
            }
        }
        if !self.boss_active && self.kills_in_wave >= KILLS_FOR_BOSS {
            self.boss_active = true;
            self.boss_max = 18 + self.wave * 8;
            self.boss_hp = self.boss_max;
            self.boss_x = 0.0;
            self.boss_y = 0.4;
            self.boss_z = -24.0;
            self.caption = "Dreadnought Core inbound! Focus fire on the crystal.";
            aud.push(AudioCue::Cascade as u8);
        }
    }
}

impl<W: WorldPack> FlagshipGame for StarGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        if (input.options & OPT_RESTART) != 0 {
            let opt = (input.options & (OPT_CVD_SAFE | OPT_REDUCED_MOTION))
                | if self.cvd_safe { OPT_CVD_SAFE } else { 0 };
            *self = Self::new(self.world, self.utc_day, self.stage, opt);
            return;
        }
        if (input.actions & IN_STAGE_NEXT) != 0 {
            let opt = if self.cvd_safe { OPT_CVD_SAFE } else { 0 }
                | if self.reduced_motion {
                    OPT_REDUCED_MOTION
                } else {
                    0
                };
            *self = Self::new(self.world, self.utc_day, (self.stage + 1) % 3, opt);
            return;
        }
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;

        let rising = input.actions & !self.last_actions;
        self.last_actions = input.actions;
        if self.game_over || self.victory || dt_s <= 0.0 || !dt_s.is_finite() {
            return;
        }
        let dt = dt_s.min(0.05);
        self.time_s += dt;
        self.scroll_z = (self.scroll_z + 18.0 * dt) % 10.0;
        self.flash_t = (self.flash_t - dt).max(0.0);
        self.roll_t = (self.roll_t - dt).max(0.0);
        self.overdrive_t = (self.overdrive_t - dt).max(0.0);
        self.fire_cd = (self.fire_cd - dt).max(0.0);
        self.combo_t = (self.combo_t - dt).max(0.0);
        if self.combo_t <= 0.0 {
            self.combo = 1;
        }

        let mut ix = 0.0_f32;
        let mut iy = 0.0_f32;
        if (input.actions & IN_LEFT) != 0 {
            ix -= 1.0;
        }
        if (input.actions & IN_RIGHT) != 0 {
            ix += 1.0;
        }
        if (input.actions & IN_JUMP) != 0 {
            iy += 1.0;
        }
        if (input.actions & IN_ROLL) != 0 {
            iy -= 1.0;
        }
        if ix == 0.0 && iy == 0.0 && (input.ptr_x.abs() > 0.001 || input.ptr_y.abs() > 0.001) {
            let tx = input.ptr_x.clamp(-1.0, 1.0) * (X_LIM - 0.3);
            let ty = (-input.ptr_y).clamp(-1.0, 1.0) * 2.4;
            ix = (tx - self.ship_x).clamp(-1.0, 1.0);
            iy = (ty - self.ship_y).clamp(-1.0, 1.0);
        }
        let firing = (input.actions & IN_SWAP) != 0;
        if ix.abs() > 0.01 || iy.abs() > 0.01 || firing {
            self.started = true;
        }

        let spd = 12.5;
        self.vx += (ix * spd - self.vx) * (dt * 11.0).min(1.0);
        self.vy += (iy * spd * 0.72 - self.vy) * (dt * 11.0).min(1.0);
        self.ship_x = (self.ship_x + self.vx * dt).clamp(-X_LIM, X_LIM);
        self.ship_y = (self.ship_y + self.vy * dt).clamp(Y_MIN, Y_MAX);

        if firing && self.fire_cd <= 0.0 {
            self.fire_player(audio);
        } else if !firing {
            self.heat = (self.heat - 0.42 * dt).max(0.0);
        }
        if (rising & IN_BOARD) != 0 {
            self.trigger_nova(audio);
        }

        if self.started {
            self.spawn_t -= dt;
            if self.spawn_t <= 0.0 && !self.boss_active {
                self.spawn_rock(-52.0, false);
                self.spawn_t = (1.15 - (self.wave as f32) * 0.14).max(0.55);
            }
        }

        for b in &mut self.bolts {
            b.x += b.vx * dt;
            b.y += b.vy * dt;
            b.z += b.vz * dt;
        }

        let mut kills: Vec<(f32, f32, f32, bool, u8)> = Vec::new();
        let mut rock_hits = 0_i32;
        let mut ship_hit = false;
        let mut enemy_shots: Vec<Bolt> = Vec::new();
        for r in &mut self.rocks {
            if self.started {
                r.z += r.vz * dt;
                r.x += r.vx * dt;
                r.y += r.vy * dt;
                if r.x.abs() > X_LIM {
                    r.vx = -r.vx;
                    r.x = r.x.clamp(-X_LIM, X_LIM);
                }
                if r.y < Y_MIN || r.y > Y_MAX {
                    r.vy = -r.vy;
                    r.y = r.y.clamp(Y_MIN, Y_MAX);
                }
            }
            r.rot += 1.6 * dt;
            if r.kind == 3 && self.started && r.z > -42.0 && r.z < -6.0 {
                r.fire_t -= dt;
                if r.fire_t <= 0.0 {
                    r.fire_t = 1.6;
                    enemy_shots.push(Bolt {
                        x: r.x,
                        y: r.y,
                        z: r.z + 1.0,
                        vx: (self.ship_x - r.x) * 0.25,
                        vy: (self.ship_y - r.y) * 0.25,
                        vz: 16.5,
                        friendly: false,
                        pierce: false,
                        rgb: [1.0, 0.26, 0.34],
                    });
                }
            }
            let rad = r.scale + 0.55;
            for b in &mut self.bolts {
                if !b.friendly || b.z > 8.0 || b.z < -60.0 {
                    continue;
                }
                if (b.x - r.x).abs() < rad && (b.y - r.y).abs() < rad && (b.z - r.z).abs() < 2.2 {
                    r.hp -= if b.pierce { 2 } else { 1 };
                    if !b.pierce {
                        b.z = -99.0;
                    }
                    rock_hits += 1;
                }
            }
            if r.hp <= 0 {
                kills.push((r.x, r.y, r.z, r.scale > 0.9, r.kind));
            } else if (r.z - SHIP_Z).abs() < 1.3
                && (r.x - self.ship_x).abs() < r.scale + 0.55
                && (r.y - self.ship_y).abs() < r.scale + 0.45
            {
                r.hp = 0;
                ship_hit = true;
            }
        }
        self.rocks.retain(|r| r.hp > 0 && r.z < 9.0);
        for (x, y, z, big, kind) in kills {
            self.handle_kill(x, y, z, big, kind, audio);
        }
        if rock_hits > 0 && self.world.star_mutator() == StarMutator::PlasmaBeam && self.heat > 0.55
        {
            self.caption = "Plasma Slag overdrive active (+50% piercing damage)!";
        }
        self.bolts.extend(enemy_shots);

        if self.boss_active {
            self.boss_x = (self.time_s * 1.1).sin() * 3.4;
            self.boss_y = 0.5 + (self.time_s * 1.7).cos() * 0.9;
            self.boss_fire_t -= dt;
            if self.boss_fire_t <= 0.0 {
                self.boss_fire_t = (1.15 - (self.wave as f32) * 0.12).max(0.7);
                self.bolts.push(Bolt {
                    x: self.boss_x,
                    y: self.boss_y,
                    z: self.boss_z + 2.0,
                    vx: (self.ship_x - self.boss_x) * 0.35,
                    vy: (self.ship_y - self.boss_y) * 0.35,
                    vz: 18.0,
                    friendly: false,
                    pierce: false,
                    rgb: [1.0, 0.22, 0.48],
                });
            }
            for b in &mut self.bolts {
                if b.friendly
                    && (b.z - self.boss_z).abs() < 2.4
                    && (b.x - self.boss_x).abs() < 2.0
                    && (b.y - self.boss_y).abs() < 2.0
                {
                    let dmg = if b.pierce { 2 } else { 1 };
                    self.boss_hp = (self.boss_hp - dmg).max(0);
                    b.z = -99.0;
                    self.score += 20;
                }
            }
            if self.boss_hp <= 0 {
                self.boss_active = false;
                self.kills_in_wave = 0;
                self.score += 1200;
                self.hull = (self.hull + 20).min(100);
                self.spawn_burst(
                    Vec3::new(self.boss_x, self.boss_y, self.boss_z),
                    [1.0, 0.80, 0.22],
                    18,
                );
                if !self.reduced_motion && self.rings.len() < 16 {
                    self.rings.push((
                        Vec3::new(self.boss_x, self.boss_y, self.boss_z),
                        0.0,
                        [1.0, 0.56, 0.18],
                    ));
                }
                audio.push(AudioCue::StageClear as u8);
                if self.wave >= MAX_WAVES {
                    self.victory = true;
                    self.caption = "Sector cleared! All 3 Dreadnoughts defeated.";
                } else {
                    self.wave += 1;
                    self.caption = "Dreadnought destroyed (+1200)! Next wave inbound.";
                }
            }
        }

        for b in &mut self.bolts {
            if !b.friendly
                && (b.z - SHIP_Z).abs() < 1.1
                && (b.x - self.ship_x).abs() < 0.85
                && (b.y - self.ship_y).abs() < 0.72
            {
                b.z = 99.0;
                ship_hit = true;
            }
        }
        self.bolts.retain(|b| b.z > -58.0 && b.z < 11.0);
        if ship_hit {
            self.damage_ship(18, audio);
        }

        let mut core_picked = false;
        for c in &mut self.cores {
            if self.started {
                c.z += 13.0 * dt;
            }
            c.rot += 2.6 * dt;
            if (c.z - SHIP_Z).abs() < 1.5
                && (c.x - self.ship_x).abs() < 1.4
                && (c.y - self.ship_y).abs() < 1.3
            {
                c.z = 99.0;
                core_picked = true;
            }
        }
        self.cores.retain(|c| c.z < 10.0);
        if core_picked {
            self.energy = (self.energy + 25.0).min(100.0);
            self.score += 120;
            self.cores_collected += 1;
            audio.push(AudioCue::Pickup as u8);
            if self.world.star_mutator() == StarMutator::AegisOverload
                && self.cores_collected % 3 == 0
            {
                self.overdrive_t = 5.0;
                self.caption = "Aegis Overdrive (4x score + invulnerable)!";
                audio.push(AudioCue::BoardOn as u8);
            } else {
                self.caption = "Energy core collected (+25 Energy)!";
            }
        }

        crate::core::scene::step_v3(&mut self.particles, dt, 0.0);
        self.rings.retain_mut(|r| {
            r.1 += dt;
            r.1 < 0.45
        });
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let accent = self.world.runner_courier_visor();
        let rail_rgb = self.world.runner_rail_color();
        let pal = self.world.match3_gem_palette(self.cvd_safe);

        frame.setup_top(
            self.time_s,
            1.0,
            [self.ship_x * 0.45, 3.6 + self.ship_y * 0.35, 9.6],
            [self.ship_x * 0.72, self.ship_y * 0.60, -18.0],
            0.78,
        );
        frame.set_env(
            self.world.runner_bg_fog(),
            0.012,
            self.world.runner_light(),
            [-0.35, 0.78, 0.48],
            0.14,
        );
        frame.ortho_light(
            [-14.0, 14.0, -12.0, 12.0, 0.5, 48.0],
            [-6.0, 12.0, 10.0],
            [0.0, 0.0, -16.0],
        );
        frame.set_fx(self.reduced_motion, self.flash_t * 0.28, true);
        frame.post_fx.chroma_aberration = if self.overdrive_t > 0.0 {
            0.25
        } else {
            self.flash_t
        };
        frame.push_light(
            [self.ship_x, self.ship_y, SHIP_Z + 1.2],
            10.0,
            [1.0, 0.68, 0.22],
            2.0,
        );
        if self.boss_active {
            frame.push_light(
                [self.boss_x, self.boss_y, self.boss_z],
                14.0,
                [1.0, 0.24, 0.44],
                2.6,
            );
        }

        for (rx, ry) in [(-6.8_f32, -3.5_f32), (6.8, -3.5), (-6.8, 4.5), (6.8, 4.5)] {
            frame.mat_trs(
                MeshId::Rail,
                [rx, ry, -22.0],
                [0.9, 1.2, 6.8],
                rail_rgb,
                0.16,
                MAT_BRUSHED_STEEL,
            );
        }

        for i in 0..6 {
            let gz = -48.0 + (i as f32) * 10.0 + self.scroll_z;
            if gz > SHIP_Z - 1.4 {
                continue;
            }
            let em = if i % 2 == 0 { 0.36 } else { 0.16 };
            for ry in [-3.5_f32, 4.5_f32] {
                frame.mat_trrs(
                    MeshId::Rail,
                    [0.0, ry, gz],
                    [FRAC_PI_2, 0.0, 0.0],
                    [0.9, 1.0, 1.62],
                    accent,
                    em,
                    MAT_BRUSHED_STEEL,
                );
            }
            for rx in [-6.8_f32, 6.8_f32] {
                frame.mat_trrs(
                    MeshId::Rail,
                    [rx, 0.15, gz],
                    [0.0, FRAC_PI_2, 0.0],
                    [0.9, 1.0, 0.88],
                    rail_rgb,
                    em * 0.85,
                    MAT_BRUSHED_STEEL,
                );
            }
        }

        for k in 0..18_usize {
            let ang = (k as f32) * TAU / 18.0;
            let rad = 9.4 + ((k % 3) as f32) * 2.2;
            let sz = -50.0 + (((k as f32) * 3.3 + self.scroll_z * 2.5) % 56.0);
            frame.mat_trs(
                MeshId::Orb,
                [ang.cos() * rad, ang.sin() * rad * 0.58, sz],
                [0.22; 3],
                if k % 2 == 0 { accent } else { pal[k % 6] },
                1.15,
                MAT_ENERGY,
            );
        }

        let barrel = if self.roll_t > 0.0 {
            self.roll_t / 0.72 * TAU
        } else {
            0.0
        };
        let roll = -self.vx * 0.055 + barrel;
        let od = self.overdrive_t > 0.0;
        frame.mat_trrs(
            MeshId::Starfighter,
            [self.ship_x, self.ship_y, SHIP_Z],
            [0.0, self.vy * 0.025, roll],
            [1.15; 3],
            if od {
                [0.98, 0.42, 0.96]
            } else {
                self.world.runner_courier_armor()
            },
            if od { 0.35 } else { 0.06 },
            MAT_BRUSHED_STEEL,
        );
        for side in [-0.30_f32, 0.30_f32] {
            frame.particles.push(ParticleDraw::streak(
                Vec3::new(self.ship_x + side, self.ship_y - 0.02, SHIP_Z + 1.25),
                Vec3::new(0.0, 0.0, 12.0 + if od { 6.0 } else { 0.0 }),
                if od { 0.28 } else { 0.20 },
                if od {
                    [0.98, 0.42, 1.0]
                } else {
                    [1.0, 0.68, 0.18]
                },
                2.0,
            ));
        }
        let muzzle_em = if self.fire_cd > 0.08 { 2.4 } else { 0.85 };
        for side in [-1.42_f32, 1.42_f32] {
            frame.mat_trs(
                MeshId::Orb,
                [
                    self.ship_x + side * roll.cos(),
                    self.ship_y + side * roll.sin(),
                    SHIP_Z + 0.08,
                ],
                [if self.fire_cd > 0.08 { 0.22 } else { 0.12 }; 3],
                accent,
                muzzle_em,
                MAT_ENERGY,
            );
        }
        if od {
            frame.mat_trrs(
                MeshId::Ring,
                [self.ship_x, self.ship_y, SHIP_Z],
                [0.0, FRAC_PI_2, self.time_s * 3.5],
                [1.65, 0.10, 1.65],
                [0.98, 0.42, 1.0],
                1.55,
                MAT_ENERGY,
            );
        }
        if self.roll_t > 0.0 {
            frame.particles.push(ParticleDraw::ring(
                Vec3::new(self.ship_x, self.ship_y, SHIP_Z),
                1.8 + (0.72 - self.roll_t) * 2.5,
                accent,
                1.6,
            ));
        }
        frame.gem_trrs(
            MeshId::CutDiamond,
            [self.ship_x, self.ship_y + 0.24, SHIP_Z - 0.28],
            [0.0, self.vy * 0.025, roll],
            [0.32, 0.22, 0.64],
            accent,
            0.94,
        );

        for (ox, oy) in [
            (-0.45_f32, -0.35_f32),
            (0.45, -0.35),
            (-0.45, 0.35),
            (0.45, 0.35),
        ] {
            frame.mat_trs(
                MeshId::Orb,
                [self.ship_x + ox, self.ship_y + oy, -8.0],
                [0.10; 3],
                accent,
                1.45,
                MAT_ENERGY,
            );
        }

        for r in &self.rocks {
            let col = if r.kind == 3 {
                [0.98, 0.30, 0.26]
            } else {
                pal[usize::from(r.kind) % 6]
            };
            if r.kind == 3 {
                frame.mat_trrs(
                    MeshId::Starfighter,
                    [r.x, r.y, r.z],
                    [core::f32::consts::PI, 0.0, r.rot.sin() * 0.25],
                    [r.scale * 0.95; 3],
                    [0.26, 0.24, 0.34],
                    0.12,
                    MAT_LACQUER,
                );
                frame.mat_trs(
                    MeshId::Orb,
                    [r.x, r.y, r.z + 0.52],
                    [0.24; 3],
                    col,
                    1.65,
                    MAT_ENERGY,
                );
                for es in [-0.26_f32, 0.26_f32] {
                    frame.mat_trs(
                        MeshId::Orb,
                        [r.x + es, r.y, r.z + 0.56],
                        [0.18; 3],
                        [1.0, 0.42, 0.18],
                        1.9,
                        MAT_ENERGY,
                    );
                    if !self.reduced_motion {
                        frame.particles.push(ParticleDraw::streak(
                            Vec3::new(r.x + es, r.y, r.z + 0.62),
                            Vec3::new(0.0, 0.0, 5.5),
                            0.12,
                            [1.0, 0.42, 0.18],
                            1.65,
                        ));
                    }
                }
            } else {
                let mesh = match r.kind {
                    1 => MeshId::HexPrismGem,
                    2 => MeshId::StarFacet,
                    _ => MeshId::OctaGem,
                };
                frame.gem_trrs(
                    mesh,
                    [r.x, r.y, r.z],
                    [r.rot, r.rot * 0.7, 0.0],
                    [r.scale; 3],
                    col,
                    0.90,
                );
            }
        }
        for r in &self.rings {
            let t = r.1 / 0.45;
            frame.particles.push(ParticleDraw::ring(
                r.0,
                0.55 + t * 2.4,
                r.2,
                (1.0 - t) * 1.9,
            ));
        }

        for c in &self.cores {
            frame.gem_trrs(
                MeshId::CutDiamond,
                [c.x, c.y, c.z],
                [c.rot, 0.0, 0.0],
                [0.46; 3],
                [0.24, 0.96, 0.68],
                0.95,
            );
            frame.mat_trrs(
                MeshId::Ring,
                [c.x, c.y, c.z],
                [0.0, FRAC_PI_2, c.rot * 1.4],
                [0.62, 0.08, 0.62],
                [0.24, 0.96, 0.68],
                1.35,
                MAT_ENERGY,
            );
        }

        if self.boss_active {
            frame.gem_trrs(
                MeshId::StarFacet,
                [self.boss_x, self.boss_y, self.boss_z],
                [self.time_s * 1.2, self.time_s * 0.6, 0.0],
                [1.75; 3],
                [1.0, 0.26, 0.44],
                0.94,
            );
            frame.mat_trrs(
                MeshId::Ring,
                [self.boss_x, self.boss_y, self.boss_z],
                [self.time_s * 1.6, FRAC_PI_2, self.time_s * 1.1],
                [2.45, 0.16, 2.45],
                [1.0, 0.26, 0.48],
                1.55,
                MAT_ENERGY,
            );
            for k in 0..4 {
                let ang = self.time_s * 1.8 + (k as f32) * FRAC_PI_2;
                frame.mat_trrs(
                    MeshId::BevelCube,
                    [
                        self.boss_x + ang.cos() * 2.4,
                        self.boss_y + ang.sin() * 1.8,
                        self.boss_z,
                    ],
                    [ang + FRAC_PI_4, 0.0, 0.0],
                    [0.72; 3],
                    rail_rgb,
                    0.45,
                    MAT_CHROME,
                );
            }
        }

        for b in &self.bolts {
            if b.friendly {
                frame.mat_trs(
                    MeshId::Rail,
                    [b.x, b.y, b.z],
                    [1.2, 1.2, 0.24],
                    b.rgb,
                    1.85,
                    MAT_ENERGY,
                );
                if !self.reduced_motion {
                    frame.particles.push(ParticleDraw::streak(
                        Vec3::new(b.x, b.y, b.z + 0.55),
                        Vec3::new(0.0, 0.0, 4.5),
                        0.13,
                        b.rgb,
                        1.75,
                    ));
                }
            } else {
                frame.mat_trs(
                    MeshId::Orb,
                    [b.x, b.y, b.z],
                    [0.34; 3],
                    b.rgb,
                    1.85,
                    MAT_ENERGY,
                );
            }
        }

        frame.emit_v3(&self.particles, 0.11, 0.36, 1.65);
    }

    fn hud(&self) -> HudSnapshot {
        let (a, b) = (
            ("Hull", i64::from(self.hull)),
            ("Energy", self.energy.round() as i64),
        );
        let f = [
            self.game_over,
            self.victory,
            self.overdrive_t > 0.0 || self.roll_t > 0.0,
            self.combo > 1,
        ];
        let ex = format!(
            "Wave {}/{MAX_WAVES} | Hull {} | Stage {}",
            self.wave,
            self.hull,
            self.stage + 1
        );
        HudSnapshot::make(
            self.world.star_title(),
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
        let a = self.overdrive_t > 0.0 || self.roll_t > 0.0;
        pack_header_flags(true, go, vi, rm, a, self.combo > 1)
    }
}
