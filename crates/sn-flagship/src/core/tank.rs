//! Pure-Rust 3D Neon Tank Arena (`gid = 17`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_ASPHALT_WET, MAT_BRUSHED_STEEL, MAT_CARBON, MAT_CHROME,
    MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks, pack_header_flags,
    push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, TankMutator, WorldPack};

const HALF_X: f32 = 8.4;
const HALF_Z: f32 = 6.2;
const TANK_R: f32 = 0.62;
const SHELL_R: f32 = 0.22;
const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const MAX_SHELLS: usize = 24;
const MAX_SPARKS: usize = 48;
const PLAYER_SPEED: f32 = 4.6;
const TURN_SPEED: f32 = 3.1;
const SHELL_SPEED: f32 = 10.8;

#[derive(Clone, Copy)]
struct Shell {
    x: f32,
    z: f32,
    vx: f32,
    vz: f32,
    bounces: u8,
    ttl: f32,
    from_player: bool,
    molten: bool,
    bounced: bool,
}

#[derive(Clone, Copy)]
struct Enemy {
    x: f32,
    z: f32,
    yaw: f32,
    fire_cd: f32,
    turn_t: f32,
    dir: f32,
    alive: bool,
}

// (x, z, hx, hz)
fn stage_pillars(stage: u8) -> [(f32, f32, f32, f32); 4] {
    match stage % MAX_STAGE {
        0 => [
            (-3.6, -2.0, 0.9, 1.2),
            (3.6, -2.0, 0.9, 1.2),
            (-3.6, 2.2, 0.9, 0.9),
            (3.6, 2.2, 0.9, 0.9),
        ],
        1 => [
            (0.0, -2.6, 2.1, 0.7),
            (0.0, 2.6, 2.1, 0.7),
            (-4.8, 0.0, 0.7, 1.6),
            (4.8, 0.0, 0.7, 1.6),
        ],
        _ => [
            (-3.2, -2.5, 1.3, 0.7),
            (3.2, -2.5, 1.3, 0.7),
            (-2.4, 2.1, 0.7, 1.4),
            (2.4, 2.1, 0.7, 1.4),
        ],
    }
}

fn push_out_pillar(x: &mut f32, z: &mut f32, r: f32, p: (f32, f32, f32, f32)) {
    let (dx, dz) = (*x - p.0, *z - p.1);
    let (ox, oz) = (p.2 + r - dx.abs(), p.3 + r - dz.abs());
    if ox > 0.0 && oz > 0.0 {
        if ox < oz {
            *x += if dx >= 0.0 { ox } else { -ox };
        } else {
            *z += if dz >= 0.0 { oz } else { -oz };
        }
    }
}

/// Deterministic pure-Rust 3D Neon Tank Arena simulation.
pub struct TankGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    stage: u8,
    rng: SplitMix64,
    time_s: f32,
    px: f32,
    pz: f32,
    yaw: f32,
    aim_yaw: f32,
    fire_cd: f32,
    invuln_t: f32,
    shield_t: f32,
    prism_t: f32,
    mut_cd: f32,
    flash_t: f32,
    lives: i32,
    score: i64,
    kills: usize,
    last_actions: u32,
    enemies: Vec<Enemy>,
    shells: Vec<Shell>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
    game_over: bool,
    victory: bool,
    cvd_safe: bool,
    reduced_motion: bool,
    caption: &'static str,
}

impl<W: WorldPack> TankGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, flags: u32) -> Self {
        let s = stage % MAX_STAGE;
        let seed =
            (u64::from(utc_day) << 16) ^ (u64::from(s) * 0x9E37_79B9_7F4A_7C15) ^ 0x5441_4E4B;
        let mut rng = SplitMix64::new(seed);
        let spawns: [(f32, f32); 5] = [
            (-5.8, -4.4),
            (5.8, -4.4),
            (0.0, -4.7),
            (-6.2, 0.2),
            (6.2, 0.2),
        ];
        let count = 3 + s as usize;
        let mut enemies = Vec::with_capacity(count);
        for (i, &(ex, ez)) in spawns.iter().take(count).enumerate() {
            enemies.push(Enemy {
                x: ex,
                z: ez,
                yaw: 0.0,
                fire_cd: 0.9 + (i as f32) * 0.45 + rng.next_f32() * 0.4,
                turn_t: 0.8 + rng.next_f32() * 1.1,
                dir: if i % 2 == 0 { 1.0 } else { -1.0 },
                alive: true,
            });
        }
        Self {
            world,
            utc_day,
            stage: s,
            rng,
            time_s: 0.0,
            px: 0.0,
            pz: 4.4,
            yaw: core::f32::consts::PI,
            aim_yaw: core::f32::consts::PI,
            fire_cd: 0.0,
            invuln_t: 1.0,
            shield_t: 0.0,
            prism_t: 0.0,
            mut_cd: 0.0,
            flash_t: 0.0,
            lives: START_LIVES,
            score: 0,
            kills: 0,
            last_actions: 0,
            enemies,
            shells: Vec::with_capacity(MAX_SHELLS),
            sparks: Vec::with_capacity(MAX_SPARKS),
            rings: Vec::with_capacity(12),
            game_over: false,
            victory: false,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            caption: world.tank_caption_start(),
        }
    }

    fn palette(&self) -> [[f32; 3]; 4] {
        let o = self.world.optics(self.cvd_safe);
        [o.primary, o.secondary, o.hazard, o.iso]
    }

    fn spawn_sparks(&mut self, pos: [f32; 3], rgb: [f32; 3], n: usize) {
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            pos,
            rgb,
            n,
        );
    }

    fn push_shell(
        &mut self,
        pos: [f32; 2],
        yaw: f32,
        speed: f32,
        bounces: u8,
        from_player: bool,
        molten: bool,
    ) {
        if self.shells.len() >= MAX_SHELLS {
            return;
        }
        let (sx, cz) = yaw.sin_cos();
        self.shells.push(Shell {
            x: pos[0] + sx * 0.88,
            z: pos[1] + cz * 0.88,
            vx: sx * speed,
            vz: cz * speed,
            bounces,
            ttl: 4.5,
            from_player,
            molten,
            bounced: false,
        });
    }

    fn fire_player(&mut self, audio: &mut Vec<u8>) {
        if self.fire_cd > 0.0 {
            return;
        }
        let bounces = if self.prism_t > 0.0 { 3 } else { 1 };
        self.push_shell(
            [self.px, self.pz],
            self.aim_yaw,
            SHELL_SPEED,
            bounces,
            true,
            false,
        );
        self.fire_cd = 0.28;
        audio.push(AudioCue::Pickup as u8);
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 {
            return;
        }
        let pal = self.palette();
        match self.world.tank_mutator() {
            TankMutator::CedarShield => {
                self.shield_t = 2.4;
                self.mut_cd = 4.6;
                self.caption = "Cedar Shield online: incoming shells reflect!";
                audio.push(AudioCue::BoardOn as u8);
            }
            TankMutator::SlagMortar => {
                for off in [-0.24_f32, 0.0, 0.24] {
                    self.push_shell(
                        [self.px, self.pz],
                        self.aim_yaw + off,
                        SHELL_SPEED * 1.08,
                        2,
                        true,
                        true,
                    );
                }
                self.mut_cd = 3.8;
                self.caption = "Slag Mortar fired 3-shell volley!";
                audio.push(AudioCue::SpecialBlast as u8);
            }
            TankMutator::PrismRicochet => {
                self.prism_t = 3.5;
                self.mut_cd = 4.8;
                self.caption = "Prism Ricochet active: 3-bounce shells!";
                audio.push(AudioCue::BoardOn as u8);
            }
        }
        self.spawn_sparks([self.px, 0.55, self.pz], pal[0], 10);
        push_ring(
            &mut self.rings,
            [self.px, 0.06, self.pz],
            pal[0],
            12,
            self.reduced_motion,
        );
    }

    fn alive_enemies(&self) -> usize {
        self.enemies.iter().filter(|e| e.alive).count()
    }

    pub fn score(&self) -> i64 {
        self.score
    }

    pub fn shells_active(&self) -> usize {
        self.shells.len()
    }

    pub fn stage(&self) -> u8 {
        self.stage
    }
}

impl<W: WorldPack> FlagshipGame for TankGame<W> {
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
        self.fire_cd = (self.fire_cd - dt_s).max(0.0);
        self.invuln_t = (self.invuln_t - dt_s).max(0.0);
        self.shield_t = (self.shield_t - dt_s).max(0.0);
        self.prism_t = (self.prism_t - dt_s).max(0.0);
        self.mut_cd = (self.mut_cd - dt_s).max(0.0);
        self.flash_t = (self.flash_t - dt_s).max(0.0);
        step_sparks(&mut self.sparks, dt_s, 10.0);
        step_rings(&mut self.rings, dt_s, 0.44);

        let pillars = stage_pillars(self.stage);
        let turn = if (input.actions & IN_LEFT) != 0 {
            1.0
        } else if (input.actions & IN_RIGHT) != 0 {
            -1.0
        } else {
            0.0
        };
        self.yaw += turn * TURN_SPEED * dt_s;
        let drive = if (input.actions & IN_JUMP) != 0 {
            1.0
        } else if (input.actions & IN_ROLL) != 0 {
            -0.75
        } else {
            0.0
        };
        let (sx, cz) = self.yaw.sin_cos();
        self.px =
            (self.px + sx * drive * PLAYER_SPEED * dt_s).clamp(-(HALF_X - TANK_R), HALF_X - TANK_R);
        self.pz =
            (self.pz + cz * drive * PLAYER_SPEED * dt_s).clamp(-(HALF_Z - TANK_R), HALF_Z - TANK_R);
        for &p in &pillars {
            push_out_pillar(&mut self.px, &mut self.pz, TANK_R, p);
        }
        self.aim_yaw = if input.ptr_x.hypot(input.ptr_y) > 0.12 {
            let tx = input.ptr_x * HALF_X;
            let tz = input.ptr_y * HALF_Z;
            (tx - self.px).atan2(tz - self.pz)
        } else {
            self.yaw
        };

        if (rising & IN_SWAP) != 0 {
            self.fire_player(audio);
        }
        if (rising & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }

        // Update enemy patrol tanks.
        let mut enemy_shots: Vec<(f32, f32, f32)> = Vec::new();
        let espeed = 2.0 + f32::from(self.stage) * 0.35;
        for e in &mut self.enemies {
            if !e.alive {
                continue;
            }
            e.turn_t -= dt_s;
            if e.turn_t <= 0.0 {
                e.dir = -e.dir;
                e.turn_t = 1.4 + self.rng.next_f32() * 1.2;
            }
            let target_yaw = (self.px - e.x).atan2(self.pz - e.z);
            e.yaw = target_yaw;
            e.x += e.dir * espeed * dt_s;
            if e.x.abs() > HALF_X - TANK_R {
                e.x = e.x.clamp(-(HALF_X - TANK_R), HALF_X - TANK_R);
                e.dir = -e.dir;
            }
            for &p in &pillars {
                push_out_pillar(&mut e.x, &mut e.z, TANK_R, p);
            }
            e.fire_cd -= dt_s;
            if e.fire_cd <= 0.0 {
                enemy_shots.push((e.x, e.z, e.yaw));
                e.fire_cd =
                    (2.1 - f32::from(self.stage) * 0.25).max(1.2) + self.rng.next_f32() * 0.7;
            }
        }
        for (ex, ez, eyaw) in enemy_shots {
            self.push_shell([ex, ez], eyaw, SHELL_SPEED * 0.72, 1, false, false);
        }

        // Advance shells with ricochet and hit detection.
        let pal = self.palette();
        let mut player_hit = false;
        let mut next_shells = Vec::with_capacity(self.shells.len());
        let mut pending_sparks: Vec<([f32; 3], [f32; 3], usize)> = Vec::new();
        let mut pending_rings: Vec<([f32; 3], [f32; 3])> = Vec::new();
        for mut sh in self.shells.drain(..) {
            sh.ttl -= dt_s;
            if sh.ttl <= 0.0 {
                continue;
            }
            sh.x += sh.vx * dt_s;
            sh.z += sh.vz * dt_s;
            let mut hit_wall = false;
            if sh.x.abs() > HALF_X - SHELL_R {
                sh.x = sh.x.clamp(-(HALF_X - SHELL_R), HALF_X - SHELL_R);
                sh.vx = -sh.vx;
                hit_wall = true;
            }
            if sh.z.abs() > HALF_Z - SHELL_R {
                sh.z = sh.z.clamp(-(HALF_Z - SHELL_R), HALF_Z - SHELL_R);
                sh.vz = -sh.vz;
                hit_wall = true;
            }
            for &p in &pillars {
                let (dx, dz) = (sh.x - p.0, sh.z - p.1);
                let (ox, oz) = (p.2 + SHELL_R - dx.abs(), p.3 + SHELL_R - dz.abs());
                if ox > 0.0 && oz > 0.0 {
                    if ox < oz {
                        sh.x += if dx >= 0.0 { ox } else { -ox };
                        sh.vx = -sh.vx;
                    } else {
                        sh.z += if dz >= 0.0 { oz } else { -oz };
                        sh.vz = -sh.vz;
                    }
                    hit_wall = true;
                }
            }
            if hit_wall {
                if sh.bounces == 0 {
                    pending_sparks.push(([sh.x, 0.45, sh.z], pal[1], 5));
                    pending_rings.push(([sh.x, 0.04, sh.z], pal[1]));
                    continue;
                }
                sh.bounces -= 1;
                sh.bounced = true;
                audio.push(AudioCue::LaneShift as u8);
            }
            let mut consumed = false;
            if sh.from_player {
                for e in &mut self.enemies {
                    if e.alive && (sh.x - e.x).hypot(sh.z - e.z) < TANK_R + SHELL_R {
                        e.alive = false;
                        consumed = true;
                        self.kills += 1;
                        let bonus = if sh.bounced { 120 } else { 0 };
                        self.score += 150 + bonus;
                        self.caption = if sh.bounced {
                            "Ricochet bank kill! +270"
                        } else {
                            "Hostile tank destroyed! +150"
                        };
                        audio.push(AudioCue::SpecialBlast as u8);
                        pending_sparks.push(([e.x, 0.55, e.z], pal[2], 14));
                        pending_rings.push(([e.x, 0.06, e.z], pal[2]));
                        break;
                    }
                }
            } else if (sh.x - self.px).hypot(sh.z - self.pz) < TANK_R + SHELL_R {
                if self.shield_t > 0.0 {
                    sh.from_player = true;
                    sh.vx = -sh.vx;
                    sh.vz = -sh.vz;
                    sh.bounced = true;
                    self.score += 50;
                    audio.push(AudioCue::LaneShift as u8);
                    pending_sparks.push(([sh.x, 0.55, sh.z], pal[0], 8));
                    pending_rings.push(([sh.x, 0.06, sh.z], pal[0]));
                } else if self.invuln_t <= 0.0 {
                    consumed = true;
                    player_hit = true;
                }
            }
            if !consumed {
                next_shells.push(sh);
            }
        }
        self.shells = next_shells;
        for (pos, rgb, n) in pending_sparks {
            self.spawn_sparks(pos, rgb, n);
        }
        for (pos, rgb) in pending_rings {
            push_ring(&mut self.rings, pos, rgb, 12, self.reduced_motion);
        }
        if player_hit {
            self.lives -= 1;
            self.flash_t = 0.35;
            self.invuln_t = 1.6;
            self.spawn_sparks([self.px, 0.55, self.pz], pal[2], 16);
            push_ring(
                &mut self.rings,
                [self.px, 0.06, self.pz],
                pal[2],
                12,
                self.reduced_motion,
            );
            audio.push(AudioCue::Crash as u8);
            if self.lives <= 0 {
                self.game_over = true;
                self.caption = "Hull breached! Press R or Restart.";
                return;
            }
            self.caption = "Shield hit! Evade incoming fire.";
        }

        if self.alive_enemies() == 0 {
            self.score += 300 + i64::from(self.lives) * 100;
            audio.push(AudioCue::StageClear as u8);
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "All 3 tank arenas cleared! Victory.";
            } else {
                let next = self.stage + 1;
                let keep_score = self.score;
                let keep_lives = self.lives;
                let keep_kills = self.kills;
                *self = Self::new(self.world, self.utc_day, next, input.options);
                self.score = keep_score;
                self.lives = keep_lives;
                self.kills = keep_kills;
                self.caption = match next {
                    1 => "BASTION GRID — heavier patrols!",
                    _ => "CITADEL CORE — final arena!",
                };
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.palette();
        frame.setup_top(self.time_s, 1.0, [0.0, 12.8, 12.4], [0.0, 0.0, -0.4], 0.65);
        frame.set_env(
            self.world.runner_bg_fog(),
            0.008,
            self.world.runner_light(),
            [-0.36, 0.88, 0.32],
            0.82,
        );
        frame.ortho_light(
            [-11.0, 11.0, -9.0, 9.0, 0.5, 36.0],
            [-5.0, 14.0, 8.0],
            [0.0, 0.0, 0.0],
        );
        frame.set_fx(self.reduced_motion, self.flash_t, false);
        frame.mirror_floor_y = Some(-0.10);
        frame.push_light([self.px, 1.4, self.pz], 7.5, pal[0], 1.8);
        if let Some(sh) = self.shells.first() {
            frame.push_light(
                [sh.x, 1.0, sh.z],
                6.5,
                if sh.molten {
                    pal[1]
                } else if sh.from_player {
                    pal[3]
                } else {
                    pal[2]
                },
                1.6,
            );
        } else {
            frame.push_light([0.0, 2.2, 0.0], 11.0, pal[1], 1.1);
        }

        // Wet asphalt arena floor & neon perimeter rails.
        frame.mat_trs(
            MeshId::Slab,
            [0.0, -0.10, 0.0],
            [(HALF_X * 2.0) / 9.6, 1.0, (HALF_Z * 2.0) / 8.4],
            [0.016, 0.022, 0.036],
            0.0,
            MAT_ASPHALT_WET,
        );
        for side in [-1.0_f32, 1.0] {
            frame.mat_trs(
                MeshId::BevelCube,
                [0.0, 0.36, side * (HALF_Z + 0.25)],
                [HALF_X * 2.0 + 1.0, 0.72, 0.45],
                [0.022, 0.028, 0.046],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [0.0, 0.74, side * (HALF_Z + 0.25)],
                [HALF_X * 2.0 + 1.0, 0.06, 0.48],
                pal[0],
                0.92,
                MAT_ENERGY,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [side * (HALF_X + 0.25), 0.36, 0.0],
                [0.45, 0.72, HALF_Z * 2.0 + 0.4],
                [0.022, 0.028, 0.046],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [side * (HALF_X + 0.25), 0.74, 0.0],
                [0.48, 0.06, HALF_Z * 2.0 + 0.4],
                pal[0],
                0.92,
                MAT_ENERGY,
            );
        }
        // Grounded obsidian monolith pillars + glowing neon collars + flush contact shadows.
        for &p in &stage_pillars(self.stage) {
            frame.instances.push(InstanceDraw::contact_shadow(
                [p.0, -0.086, p.1],
                p.2 * 2.4 + 0.35,
                p.3 * 2.4 + 0.35,
                [0.05, 0.07, 0.11],
                0.68,
            ));
            frame.mat_trs(
                MeshId::BevelCube,
                [p.0, 0.44, p.1],
                [p.2 * 2.0, 1.12, p.3 * 2.0],
                [0.020, 0.026, 0.044],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [p.0, 0.78, p.1],
                [p.2 * 2.04, 0.06, p.3 * 2.04],
                pal[0],
                0.88,
                MAT_ENERGY,
            );
        }
        // Grounded armored tank rig (twin carbon treads + hull + exhaust + turret + muzzle).
        let draw_tank =
            |f: &mut SceneFrame, x: f32, z: f32, hy: f32, ay: f32, rgb: [f32; 3], em: f32| {
                let (hx, hz) = hy.sin_cos();
                let (rx, rz) = (hz, -hx);
                f.instances.push(InstanceDraw::contact_shadow(
                    [x, -0.086, z],
                    1.28,
                    1.28,
                    [0.05, 0.07, 0.11],
                    0.74,
                ));
                for side in [-0.46_f32, 0.46_f32] {
                    f.mat_trrs(
                        MeshId::BevelCube,
                        [x + rx * side, 0.03, z + rz * side],
                        [hy, 0.0, 0.0],
                        [0.24, 0.24, 1.28],
                        [0.09, 0.11, 0.16],
                        0.06,
                        MAT_CARBON,
                    );
                }
                f.mat_trrs(
                    MeshId::BevelCube,
                    [x, 0.14, z],
                    [hy, 0.0, 0.0],
                    [0.76, 0.34, 1.18],
                    rgb,
                    em,
                    MAT_LACQUER,
                );
                f.mat_trrs(
                    MeshId::BevelCube,
                    [x - hx * 0.58, 0.16, z - hz * 0.58],
                    [hy, 0.0, 0.0],
                    [0.42, 0.10, 0.08],
                    rgb,
                    1.20,
                    MAT_ENERGY,
                );
                f.mat_trrs(
                    MeshId::Turret,
                    [x, 0.38, z],
                    [ay, 0.0, 0.0],
                    [0.54, 0.44, 0.54],
                    rgb,
                    em + 0.15,
                    MAT_CHROME,
                );
                let (sx, cz) = ay.sin_cos();
                f.mat_trrs(
                    MeshId::Rail,
                    [x + sx * 0.50, 0.38, z + cz * 0.50],
                    [ay, 0.0, 0.0],
                    [0.48, 0.58, 0.115],
                    [0.82, 0.88, 0.96],
                    0.35,
                    MAT_BRUSHED_STEEL,
                );
                f.mat_trs(
                    MeshId::Orb,
                    [x + sx * 0.98, 0.44, z + cz * 0.98],
                    [0.22, 0.22, 0.22],
                    rgb,
                    1.35,
                    MAT_ENERGY,
                );
            };
        draw_tank(
            frame,
            self.px,
            self.pz,
            self.yaw,
            self.aim_yaw,
            pal[0],
            if self.prism_t > 0.0 { 0.85 } else { 0.45 },
        );
        if self.shield_t > 0.0 {
            frame.mat_trrs(
                MeshId::Ring,
                [self.px, 0.52, self.pz],
                [self.time_s * 3.0, 0.0, 0.0],
                [1.18, 0.42, 1.18],
                pal[0],
                1.15,
                MAT_ENERGY,
            );
        }
        for e in &self.enemies {
            if e.alive {
                draw_tank(frame, e.x, e.z, e.yaw, e.yaw, pal[2], 0.48);
            }
        }
        for sh in &self.shells {
            let rgb = if sh.molten {
                pal[1]
            } else if sh.from_player {
                pal[3]
            } else {
                pal[2]
            };
            frame.mat_trs(
                MeshId::Orb,
                [sh.x, 0.44, sh.z],
                [0.24, 0.24, 0.24],
                rgb,
                1.35,
                MAT_ENERGY,
            );
            if !self.reduced_motion {
                frame.streak_v3(
                    [sh.x, 0.44, sh.z],
                    [-sh.vx * 0.14, 0.0, -sh.vz * 0.14],
                    0.12,
                    rgb,
                    1.35,
                );
            }
        }
        frame.emit_rain(
            [self.px, 0.0, self.pz],
            self.time_s,
            self.world.optics(self.cvd_safe).rain,
            self.reduced_motion,
        );
        frame.emit_streaks(&self.sparks, 0.09, 0.42, 1.5);
        frame.emit_rings(&self.rings, 0.44, 0.38, 1.95);
    }

    fn hud(&self) -> HudSnapshot {
        let alive = self.alive_enemies() as i64;
        let f = [
            self.game_over,
            self.victory,
            self.shield_t > 0.0 || self.prism_t > 0.0,
            self.mut_cd <= 0.0,
        ];
        let ex = format!("Foes {alive} | Lives {} | S{}", self.lives, self.stage + 1);
        HudSnapshot::make(
            self.world.tank_title(),
            self.utc_day,
            self.score,
            ("Foes", alive),
            ("Lives", i64::from(self.lives)),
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
            self.shield_t > 0.0 || self.prism_t > 0.0,
            self.mut_cd <= 0.0,
        )
    }
}
