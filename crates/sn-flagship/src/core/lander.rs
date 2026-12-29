//! Pure-Rust 3D Neon Lunar Lander (`gid = 23`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_BRUSHED_STEEL, MAT_CARBON, MAT_CHROME, MAT_ENERGY, MAT_LACQUER,
    SceneFrame, ShockRing, Spark, emit_sparks, pack_header_flags, push_ring, step_rings,
    step_sparks,
};
use crate::core::sim::{FlagshipGame, LanderMutator, WorldPack};
use core::f32::consts::FRAC_PI_2;

const HALF_W: f32 = 8.4;
const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const START_FUEL: f32 = 100.0;
const MAX_SPARKS: usize = 64;
const MAX_RINGS: usize = 12;
const LANDER_HALF_H: f32 = 0.56;

#[derive(Clone, Copy)]
struct Pad {
    x: f32,
    half_w: f32,
    y: f32,
    mult: u64,
}

fn sector_pads(stage: u8) -> [Pad; 3] {
    match stage {
        0 => [
            Pad {
                x: -5.4,
                half_w: 1.25,
                y: 0.75,
                mult: 1,
            },
            Pad {
                x: 0.4,
                half_w: 0.95,
                y: 1.85,
                mult: 2,
            },
            Pad {
                x: 5.8,
                half_w: 0.72,
                y: 1.10,
                mult: 3,
            },
        ],
        1 => [
            Pad {
                x: -6.0,
                half_w: 1.05,
                y: 1.65,
                mult: 1,
            },
            Pad {
                x: -0.2,
                half_w: 0.85,
                y: 0.65,
                mult: 2,
            },
            Pad {
                x: 5.4,
                half_w: 0.65,
                y: 2.35,
                mult: 3,
            },
        ],
        _ => [
            Pad {
                x: -5.6,
                half_w: 0.92,
                y: 2.25,
                mult: 1,
            },
            Pad {
                x: 0.2,
                half_w: 0.75,
                y: 1.25,
                mult: 2,
            },
            Pad {
                x: 6.0,
                half_w: 0.60,
                y: 0.80,
                mult: 3,
            },
        ],
    }
}

fn terrain_y(x: f32, pads: &[Pad; 3], stage: u8) -> f32 {
    for p in pads {
        if (x - p.x).abs() <= p.half_w {
            return p.y;
        }
    }
    let ridge = (x * 0.85 + f32::from(stage) * 1.1).sin() * 0.65
        + (x * 1.9 - f32::from(stage) * 0.7).cos() * 0.35;
    (1.65 + ridge).clamp(0.45, 3.35)
}

/// Deterministic pure-Rust 3D Neon Lunar Lander simulation.
pub struct LanderGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    stage: u8,
    score: i64,
    lives: i32,
    fuel: f32,
    px: f32,
    py: f32,
    vx: f32,
    vy: f32,
    tilt: f32,
    thrusting: bool,
    pads: [Pad; 3],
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

impl<W: WorldPack> LanderGame<W> {
    pub fn new(world: W, utc_day: u32, start_stage: u8, flags: u32) -> Self {
        let stage = start_stage.min(MAX_STAGE - 1);
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(u64::from(utc_day).wrapping_mul(0x9E37_79B9) ^ 0x4C41_4E44),
            stage,
            score: 0,
            lives: START_LIVES,
            fuel: START_FUEL,
            px: 0.0,
            py: 8.2,
            vx: 0.0,
            vy: 0.0,
            tilt: 0.0,
            thrusting: false,
            pads: sector_pads(stage),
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
            caption: world.lander_caption_start(),
        };
        g.load_sector(stage);
        g
    }

    pub fn thrusting(&self) -> bool {
        self.thrusting
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0
    }

    pub fn fuel(&self) -> f32 {
        self.fuel
    }

    fn load_sector(&mut self, stage: u8) {
        self.stage = stage;
        self.pads = sector_pads(stage);
        self.fuel = START_FUEL;
        self.reset_drop();
    }

    fn reset_drop(&mut self) {
        self.px = (self.stage as f32 - 1.0) * -1.4;
        self.py = 8.2;
        self.vx = if self.stage == 0 { 0.25 } else { -0.45 };
        self.vy = -0.2;
        self.tilt = 0.0;
        self.thrusting = false;
    }

    fn palette(&self) -> [[f32; 3]; 4] {
        let o = self.world.optics(self.cvd_safe);
        [o.primary, o.secondary, o.hazard, o.iso]
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 {
            return;
        }
        match self.world.lander_mutator() {
            LanderMutator::CedarHover => {
                self.mut_t = 2.2;
                self.caption = "Cedar Hover active: auto-level zero-fuel damper!";
            }
            LanderMutator::SlagBurn => {
                self.mut_t = 2.0;
                self.caption = "Slag Burn active: high-impulse retro thrust!";
            }
            LanderMutator::PrismGlide => {
                self.mut_t = 3.0;
                self.caption = "Prism Glide active: crosswind nullified!";
            }
        }
        self.mut_cd = 8.0;
        self.flash_t = 0.25;
        audio.push(AudioCue::BoardOn as u8);
    }

    fn check_touchdown(&mut self, audio: &mut Vec<u8>) {
        let pal = self.palette();
        let gy = terrain_y(self.px, &self.pads, self.stage);
        if self.py - LANDER_HALF_H > gy {
            return;
        }
        self.py = gy + LANDER_HALF_H;
        let pad_hit = self
            .pads
            .iter()
            .find(|p| (self.px - p.x).abs() <= p.half_w - 0.14);
        let safe_env = self.vx.abs() <= 1.35 && self.vy >= -2.35 && self.tilt.abs() <= 0.30;
        if let Some(pad) = pad_hit
            && safe_env
        {
            self.score += (300 * pad.mult) as i64 + (self.fuel.round() as i64) * 4;
            push_ring(
                &mut self.rings,
                [self.px, gy + 0.1, 0.0],
                pal[0],
                MAX_RINGS,
                self.reduced_motion,
            );
            audio.push(AudioCue::StageClear as u8);
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "Victory! All three lunar sectors landed safely.";
            } else {
                self.load_sector(self.stage + 1);
                self.caption = "Touchdown! Next descent sector engaged.";
            }
            return;
        }
        push_ring(
            &mut self.rings,
            [self.px, gy + 0.1, 0.0],
            pal[2],
            MAX_RINGS,
            self.reduced_motion,
        );
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            [self.px, gy + 0.2, 0.0],
            pal[2],
            14,
        );
        self.flash_t = 0.40;
        self.lives -= 1;
        audio.push(AudioCue::Crash as u8);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Hull lost. Press R to restart.";
        } else {
            self.reset_drop();
            self.caption = "Hard impact! Re-initializing descent pod.";
        }
    }
}

impl<W: WorldPack> FlagshipGame for LanderGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        if (input.options & OPT_RESTART) != 0 {
            *self = Self::new(self.world, self.utc_day, 0, input.options);
            return;
        }
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        let rising = input.actions & !self.prev_actions;
        self.prev_actions = input.actions;
        if (rising & IN_STAGE_NEXT) != 0 && self.victory {
            *self = Self::new(self.world, self.utc_day, 0, input.options);
            return;
        }
        if self.game_over || self.victory {
            return;
        }
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        self.mut_t = (self.mut_t - dt).max(0.0);
        self.mut_cd = (self.mut_cd - dt).max(0.0);
        self.flash_t = (self.flash_t - dt).max(0.0);
        step_rings(&mut self.rings, dt, 0.35);
        step_sparks(&mut self.sparks, dt, 0.0);

        if (rising & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }
        let m = self.world.lander_mutator();
        let hover_on = self.mut_t > 0.0 && m == LanderMutator::CedarHover;
        let burn_on = self.mut_t > 0.0 && m == LanderMutator::SlagBurn;
        let glide_on = self.mut_t > 0.0 && m == LanderMutator::PrismGlide;

        if (input.actions & IN_LEFT) != 0 {
            self.tilt = (self.tilt + 2.1 * dt).min(1.15);
        }
        if (input.actions & IN_RIGHT) != 0 {
            self.tilt = (self.tilt - 2.1 * dt).max(-1.15);
        }
        if (input.actions & IN_ROLL) != 0 || hover_on {
            self.tilt *= (1.0 - 4.5 * dt).max(0.0);
        }

        let grav = (1.55 + f32::from(self.stage) * 0.30) * if glide_on { 0.55 } else { 1.0 };
        let wind = if glide_on {
            0.0
        } else {
            f32::from(self.stage) * 0.35 * (self.time_s * 0.9).sin()
        };
        self.vx += wind * dt;
        self.vy -= grav * dt;

        let want_thrust = (input.actions & (IN_JUMP | IN_SWAP)) != 0;
        if hover_on {
            self.vy = self.vy.max(-0.95);
            self.vx *= (1.0 - 1.8 * dt).max(0.0);
            self.thrusting = true;
        } else if want_thrust && self.fuel > 0.0 {
            let accel = if burn_on { 3.95 * 1.7 } else { 3.95 };
            let (st, ct) = self.tilt.sin_cos();
            self.vx -= st * accel * dt;
            self.vy += ct * accel * dt;
            self.fuel = (self.fuel - 16.0 * dt).max(0.0);
            self.thrusting = true;
            if !self.reduced_motion && self.sparks.len() < MAX_SPARKS {
                let pal = self.palette();
                emit_sparks(
                    &mut self.sparks,
                    &mut self.rng,
                    self.reduced_motion,
                    MAX_SPARKS,
                    [self.px + st * 0.45, self.py - ct * 0.48, 0.0],
                    pal[1],
                    1,
                );
            }
            if (rising & (IN_JUMP | IN_SWAP)) != 0 {
                audio.push(AudioCue::Jump as u8);
            }
        } else {
            self.thrusting = false;
        }

        self.px = (self.px + self.vx * dt).clamp(-HALF_W + 0.5, HALF_W - 0.5);
        self.py = (self.py + self.vy * dt).min(9.4);
        if self.px.abs() >= HALF_W - 0.51 {
            self.vx *= -0.45;
        }
        self.check_touchdown(audio);
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.palette();
        frame.setup_top(self.time_s, 1.0, [0.0, 5.1, 17.8], [0.0, 4.1, 0.0], 0.62);
        frame.set_env(
            [0.012, 0.016, 0.036],
            0.010,
            self.world.runner_light(),
            [-0.30, 0.88, 0.35],
            0.16,
        );
        frame.ortho_light(
            [-11.0, 11.0, -3.0, 11.0, 0.5, 34.0],
            [-3.5, 12.5, 10.5],
            [0.0, 2.0, 0.0],
        );
        frame.set_fx(self.reduced_motion, self.flash_t * 0.38, false);
        frame.push_light([self.px, self.py - 0.4, 1.0], 8.5, pal[0], 1.4);
        let (st, ct) = self.tilt.sin_cos();
        if self.thrusting {
            frame.push_light(
                [self.px + st * 0.6, self.py - ct * 0.6, 0.8],
                6.5,
                pal[1],
                1.8,
            );
        }
        let segs = 28;
        let step = (HALF_W * 2.0) / segs as f32;
        for i in 0..segs {
            let x = -HALF_W + (i as f32 + 0.5) * step;
            let h = terrain_y(x, &self.pads, self.stage);
            frame.mat_trs(
                MeshId::BevelCube,
                [x, h * 0.5, 0.0],
                [step * 1.04, h, 2.4],
                [0.16, 0.19, 0.26],
                0.08,
                MAT_CARBON,
            );
        }
        for p in &self.pads {
            let pcol = match p.mult {
                3 => pal[1],
                2 => pal[2],
                _ => pal[0],
            };
            frame.mat_trs(
                MeshId::BevelCube,
                [p.x, p.y + 0.08, 0.0],
                [p.half_w * 2.0, 0.18, 2.6],
                pcol,
                0.35,
                MAT_BRUSHED_STEEL,
            );
            frame.mat_trs(
                MeshId::Ring,
                [p.x, p.y + 0.20, 0.0],
                [p.half_w * 0.72, 0.10, p.half_w * 0.72],
                pcol,
                1.35,
                MAT_ENERGY,
            );
            for side in [-1.0_f32, 1.0] {
                frame.mat_trs(
                    MeshId::Orb,
                    [p.x + side * (p.half_w - 0.12), p.y + 0.24, 0.9],
                    [0.16; 3],
                    pcol,
                    1.65,
                    MAT_ENERGY,
                );
            }
        }
        let gy = terrain_y(self.px, &self.pads, self.stage);
        let alt = (self.py - gy).max(0.0);
        frame.instances.push(InstanceDraw::contact_shadow(
            [self.px, gy + 0.16, 0.0],
            (0.65 - alt * 0.05).clamp(0.24, 0.65),
            0.55,
            [0.05, 0.07, 0.12],
            (0.72 - alt * 0.06).clamp(0.18, 0.72),
        ));
        for side in [-0.34_f32, 0.34_f32] {
            frame.mat_trrs(
                MeshId::CapsuleLimb,
                [
                    self.px + ct * side + st * 0.32,
                    self.py + st * side - ct * 0.32,
                    0.0,
                ],
                [0.0, 0.0, self.tilt - side * 0.55],
                [0.10, 0.34, 0.10],
                [0.22, 0.26, 0.36],
                0.10,
                MAT_CARBON,
            );
        }
        frame.mat_trs(
            MeshId::Orb,
            [self.px + st * 0.34, self.py - ct * 0.34, 0.0],
            [0.18; 3],
            if self.thrusting {
                pal[1]
            } else {
                [0.55, 0.60, 0.70]
            },
            if self.thrusting { 1.85 } else { 0.12 },
            if self.thrusting {
                MAT_ENERGY
            } else {
                MAT_CHROME
            },
        );
        frame.mat_trrs(
            MeshId::Starfighter,
            [self.px, self.py, 0.0],
            [0.0, 0.0, self.tilt],
            [0.52, 0.48, 0.52],
            pal[0],
            0.95,
            MAT_CHROME,
        );
        frame.mat_trrs(
            MeshId::BevelCube,
            [self.px, self.py + 0.20, 0.0],
            [0.0, 0.0, self.tilt],
            [0.24, 0.14, 0.24],
            [0.05, 0.08, 0.14],
            0.06,
            MAT_LACQUER,
        );
        if self.thrusting && !self.reduced_motion {
            frame.streak_v3(
                [self.px + st * 0.48, self.py - ct * 0.48, 0.0],
                [st * 3.0, -ct * 3.4, 0.0],
                0.18,
                pal[1],
                1.65,
            );
        }
        if self.mut_t > 0.0 {
            frame.mat_trrs(
                MeshId::Ring,
                [self.px, self.py, 0.0],
                [0.0, FRAC_PI_2, self.time_s * 3.0],
                [0.98, 0.12, 0.98],
                pal[0],
                1.45,
                MAT_ENERGY,
            );
        }
        frame.emit_rings(&self.rings, 0.45, 0.35, 2.0);
        frame.emit_streaks(&self.sparks, 0.08, 0.42, 1.4);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [
            self.game_over,
            self.victory,
            self.mut_t > 0.0,
            self.thrusting,
        ];
        let ex = format!(
            "Sector {}/{MAX_STAGE} | Fuel {:.0}% | Lives {}",
            self.stage + 1,
            self.fuel,
            self.lives
        );
        HudSnapshot::make(
            self.world.lander_title(),
            self.utc_day,
            self.score,
            ("Sector", i64::from(self.stage + 1)),
            ("Fuel", self.fuel.round() as i64),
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
            self.thrusting,
        )
    }
}
