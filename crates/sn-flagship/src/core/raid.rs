//! Pure-Rust 3D Neon Canyon Raid (`gid = 36`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_CHROME, MAT_ENERGY, MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks,
    pack_header_flags, push_ring, step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, RaidMutator, WorldPack};

const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const VIEW_LEN: f32 = 22.0;
const FIRE_CD: f32 = 0.14;
const MUT_CD: f32 = 9.0;
const MAX_SPARKS: usize = 64;
const MAX_RINGS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetKind {
    Chopper,
    Tanker,
    FuelDepot,
    Bridge,
}

#[derive(Debug, Clone, Copy)]
struct Target {
    x: f32,
    y: f32,
    vx: f32,
    kind: TargetKind,
}

#[derive(Debug, Clone, Copy)]
struct Bolt {
    x: f32,
    y: f32,
}

#[inline]
fn channel_bounds(world_y: f32, stage: u8) -> (f32, f32) {
    let center = (world_y * 0.095).sin() * 2.1 + (world_y * 0.043 + f32::from(stage)).cos() * 1.1;
    let base_hw = (5.0 - f32::from(stage) * 0.55).max(3.1);
    let pinch = (world_y * 0.14).cos() * 0.65;
    let hw = (base_hw + pinch).clamp(2.5, 5.8);
    (center - hw, center + hw)
}

#[inline]
fn stage_length(stage: u8) -> f32 {
    85.0 + f32::from(stage) * 25.0
}

/// Deterministic 3D vertical-scrolling canyon jet raid arena.
pub struct RaidGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    rng: SplitMix64,
    cvd_safe: bool,
    reduced_motion: bool,
    stage: u8,
    score: u32,
    lives: i32,
    fuel: f32,
    dist: f32,
    px: f32,
    speed: f32,
    fire_cd: f32,
    mut_cd: f32,
    mut_t: f32,
    prev_actions: u32,
    bolts: Vec<Bolt>,
    targets: Vec<Target>,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> RaidGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, opt_flags: u32) -> Self {
        let seed = u64::from(utc_day).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(stage) << 32)
            ^ 0xC41D_0036;
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(seed.max(1)),
            cvd_safe: (opt_flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (opt_flags & OPT_REDUCED_MOTION) != 0,
            stage: stage.min(MAX_STAGE - 1),
            score: 0,
            lives: START_LIVES,
            fuel: 100.0,
            dist: 0.0,
            px: 0.0,
            speed: 8.5,
            fire_cd: 0.0,
            mut_cd: 0.0,
            mut_t: 0.0,
            prev_actions: 0,
            bolts: Vec::new(),
            targets: Vec::new(),
            game_over: false,
            victory: false,
            caption: world.raid_caption_start(),
            sparks: Vec::new(),
            rings: Vec::new(),
        };
        g.load_stage(g.stage);
        g
    }

    pub fn fuel_pct(&self) -> u32 {
        self.fuel.round().clamp(0.0, 100.0) as u32
    }

    pub fn bolt_count(&self) -> usize {
        self.bolts.len()
    }

    pub fn target_count(&self) -> usize {
        self.targets.len()
    }

    pub fn mutator_active(&self) -> bool {
        self.mut_t > 0.0
    }

    fn push_audio(&self, audio: &mut Vec<u8>, cue: AudioCue) {
        if audio.len() < 32 {
            audio.push(cue as u8);
        }
    }

    fn load_stage(&mut self, stage: u8) {
        self.stage = stage.min(MAX_STAGE - 1);
        self.dist = 0.0;
        self.fuel = 100.0;
        self.speed = 8.5 + f32::from(self.stage) * 1.1;
        self.mut_t = 0.0;
        self.bolts.clear();
        self.targets.clear();
        let (l0, r0) = channel_bounds(0.0, self.stage);
        self.px = (l0 + r0) * 0.5;
        let len = stage_length(self.stage);
        let mut y = 10.0f32;
        let mut idx = 0u32;
        while y < len - 6.0 {
            let (lb, rb) = channel_bounds(y, self.stage);
            let span = (rb - lb - 1.6).max(1.2);
            let frac = ((self.rng.next_u64() % 1000) as f32) / 1000.0;
            let x = lb + 0.8 + frac * span;
            let kind = match idx % 4 {
                0 => TargetKind::Tanker,
                1 => TargetKind::FuelDepot,
                2 => TargetKind::Chopper,
                _ => {
                    if self.rng.next_u64().is_multiple_of(3) {
                        TargetKind::FuelDepot
                    } else {
                        TargetKind::Chopper
                    }
                }
            };
            let vx = match kind {
                TargetKind::Chopper => {
                    if idx & 1 == 0 {
                        2.6
                    } else {
                        -2.6
                    }
                }
                TargetKind::Tanker => 1.1,
                _ => 0.0,
            };
            self.targets.push(Target { x, y, vx, kind });
            y += (7.2 - f32::from(self.stage) * 0.7).max(4.8);
            idx += 1;
        }
        let (bl, br) = channel_bounds(len, self.stage);
        self.targets.push(Target {
            x: (bl + br) * 0.5,
            y: len,
            vx: 0.0,
            kind: TargetKind::Bridge,
        });
        self.caption = self.world.raid_caption_start();
    }

    fn lose_life(&mut self, msg: &'static str, audio: &mut Vec<u8>) {
        self.lives -= 1;
        push_ring(
            &mut self.rings,
            [self.px, 0.0, 0.5],
            self.world.optics(self.cvd_safe).hazard,
            MAX_RINGS,
            self.reduced_motion,
        );
        self.push_audio(audio, AudioCue::Crash);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Canyon sortie lost. Press Restart to fly again.";
        } else {
            self.load_stage(self.stage);
            self.caption = msg;
        }
    }

    fn advance_stage(&mut self, audio: &mut Vec<u8>) {
        self.score += 500;
        self.push_audio(audio, AudioCue::StageClear);
        if self.stage + 1 < MAX_STAGE {
            self.load_stage(self.stage + 1);
            self.caption = "Bridge breached! Entering deeper canyon sector.";
        } else {
            self.victory = true;
            self.caption = "All canyon bridges breached! Cyber Raid victory.";
        }
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 || self.game_over || self.victory {
            return;
        }
        self.mut_cd = MUT_CD;
        match self.world.raid_mutator() {
            RaidMutator::CedarRefuel => {
                self.fuel = 100.0;
                self.mut_t = 3.5;
                self.score += 150;
                self.caption = "Cedar Refuel: tank restored and hull shielded (3.5s).";
            }
            RaidMutator::SlagNapalm => {
                self.mut_t = 2.5;
                let before = self.targets.len();
                self.targets
                    .retain(|t| !matches!(t.kind, TargetKind::Chopper | TargetKind::Tanker));
                let cleared = (before - self.targets.len()) as u32;
                self.score += 100 + cleared * 100;
                self.caption = "Slag Napalm: canyon hostiles incinerated.";
            }
            RaidMutator::PrismStealth => {
                self.mut_t = 4.0;
                self.score += 250;
                self.caption = "Prism Stealth: optical phase cloak active (4.0s).";
            }
        }
        push_ring(
            &mut self.rings,
            [self.px, 0.0, 0.55],
            self.world.optics(self.cvd_safe).primary,
            MAX_RINGS,
            self.reduced_motion,
        );
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            12,
            self.world.optics(self.cvd_safe).secondary,
            [self.px, 0.0, 0.5],
            MAX_SPARKS,
        );
        self.push_audio(audio, AudioCue::SpecialBlast);
    }
}

impl<W: WorldPack> FlagshipGame for RaidGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        if (input.options & OPT_RESTART) != 0 {
            let keep = input.options & (OPT_CVD_SAFE | OPT_REDUCED_MOTION);
            *self = Self::new(self.world, self.utc_day, 0, keep);
            return;
        }
        self.cvd_safe = (input.options & OPT_CVD_SAFE) != 0;
        self.reduced_motion = (input.options & OPT_REDUCED_MOTION) != 0;
        let dt = dt_s.clamp(0.0, 0.05);
        step_sparks(&mut self.sparks, dt, -8.0);
        step_rings(&mut self.rings, dt, 0.45);
        self.fire_cd = (self.fire_cd - dt).max(0.0);
        self.mut_cd = (self.mut_cd - dt).max(0.0);
        self.mut_t = (self.mut_t - dt).max(0.0);

        let edges = input.actions & !self.prev_actions;
        self.prev_actions = input.actions;
        if (edges & IN_STAGE_NEXT) != 0 && self.stage + 1 < MAX_STAGE {
            self.load_stage(self.stage + 1);
            return;
        }
        if self.game_over || self.victory {
            return;
        }
        if (edges & IN_BOARD) != 0 {
            self.trigger_mutator(audio);
        }
        if (edges & IN_SWAP) != 0 || ((input.actions & IN_SWAP) != 0 && self.fire_cd <= 0.0) {
            self.fire_cd = FIRE_CD;
            self.bolts.push(Bolt {
                x: self.px,
                y: self.dist + 1.0,
            });
            self.push_audio(audio, AudioCue::Jump);
        }
        let steer = if (input.actions & IN_LEFT) != 0 {
            -7.5
        } else if (input.actions & IN_RIGHT) != 0 {
            7.5
        } else {
            0.0
        };
        let target_spd = if (input.actions & IN_JUMP) != 0 {
            13.5
        } else if (input.actions & IN_ROLL) != 0 {
            4.8
        } else {
            8.5 + f32::from(self.stage) * 1.1
        };
        self.speed += (target_spd - self.speed) * (dt * 6.0).min(1.0);
        self.px += steer * dt;
        self.dist += self.speed * dt;
        self.fuel -= (4.2 + self.speed * 0.25) * dt;

        let (lb, rb) = channel_bounds(self.dist, self.stage);
        if self.px <= lb + 0.5 || self.px >= rb - 0.5 {
            if self.mut_t > 0.0 {
                self.px = self.px.clamp(lb + 0.55, rb - 0.55);
            } else {
                self.lose_life("Clipped canyon wall! Retrying sector.", audio);
                return;
            }
        }
        // Step bolts.
        for b in &mut self.bolts {
            b.y += 28.0 * dt;
        }
        self.bolts.retain(|b| b.y < self.dist + VIEW_LEN + 2.0);
        // Step targets and check collisions.
        let mut hit_player = false;
        let mut breached_bridge = false;
        let mut i = 0usize;
        while i < self.targets.len() {
            let t = &mut self.targets[i];
            if t.vx != 0.0 {
                t.x += t.vx * dt;
                let (tl, tr) = channel_bounds(t.y, self.stage);
                if t.x < tl + 0.7 || t.x > tr - 0.7 {
                    t.vx = -t.vx;
                    t.x = t.x.clamp(tl + 0.7, tr - 0.7);
                }
            }
            let (tx, ty, tk) = (t.x, t.y, t.kind);
            // Check bolt hit.
            let half_w = if tk == TargetKind::Bridge { 3.2 } else { 0.85 };
            if let Some(bi) = self
                .bolts
                .iter()
                .position(|b| (b.x - tx).abs() < half_w && (b.y - ty).abs() < 0.95)
            {
                self.bolts.swap_remove(bi);
                self.targets.swap_remove(i);
                let pts = match tk {
                    TargetKind::Chopper => 60,
                    TargetKind::Tanker => 30,
                    TargetKind::FuelDepot => 80,
                    TargetKind::Bridge => {
                        breached_bridge = true;
                        0
                    }
                };
                self.score += pts;
                emit_sparks(
                    &mut self.sparks,
                    &mut self.rng,
                    self.reduced_motion,
                    8,
                    self.world.optics(self.cvd_safe).secondary,
                    [tx, ty - self.dist, 0.4],
                    MAX_SPARKS,
                );
                self.push_audio(audio, AudioCue::GemMatch);
                if breached_bridge {
                    break;
                }
                continue;
            }
            // Check player overlap.
            let rel_y = ty - self.dist;
            if rel_y.abs() < 0.95 && (tx - self.px).abs() < half_w {
                if tk == TargetKind::FuelDepot {
                    self.fuel = (self.fuel + 55.0 * dt).min(100.0);
                } else if self.mut_t <= 0.0 {
                    hit_player = true;
                    break;
                }
            }
            i += 1;
        }
        if breached_bridge || self.dist > stage_length(self.stage) + 1.5 {
            self.advance_stage(audio);
        } else if hit_player {
            self.lose_life("Hostile impact! Retrying sector.", audio);
        } else if self.fuel <= 0.0 {
            self.lose_life("Fuel depleted! Retrying sector.", audio);
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let o = self.world.optics(self.cvd_safe);
        frame.clear();
        frame.setup_top(
            self.time_placeholder(),
            1.0,
            [0.0, -5.0, 15.5],
            [0.0, 6.0, 0.0],
            0.56,
        );
        frame.set_env(
            [0.012, 0.022, 0.044],
            0.012,
            [0.88, 0.94, 1.0],
            o.primary,
            0.16,
        );
        // Canyon banks & river segments.
        for s in 0..14 {
            let rel_y = -2.0 + s as f32 * 1.85;
            let wy = self.dist + rel_y;
            let (lb, rb) = channel_bounds(wy, self.stage);
            let w = (rb - lb).max(2.0);
            frame.mat_trs(
                MeshId::Slab,
                [(lb + rb) * 0.5, rel_y, -0.5],
                [w, 1.9, 0.18],
                [0.02, 0.05, 0.11],
                0.0,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [lb - 1.8, rel_y, 0.3],
                [3.6, 1.9, 1.1],
                o.primary,
                0.28,
                MAT_CHROME,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [rb + 1.8, rel_y, 0.3],
                [3.6, 1.9, 1.1],
                o.primary,
                0.28,
                MAT_CHROME,
            );
        }
        // Targets in viewport.
        for t in &self.targets {
            let ry = t.y - self.dist;
            if !(-2.0..=VIEW_LEN).contains(&ry) {
                continue;
            }
            let (mesh, sx, sy, col) = match t.kind {
                TargetKind::Chopper => (MeshId::StarFacet, 0.8, 0.5, o.hazard),
                TargetKind::Tanker => (MeshId::BevelCube, 1.1, 0.65, o.secondary),
                TargetKind::FuelDepot => (MeshId::OctaGem, 0.72, 1.0, o.iso),
                TargetKind::Bridge => (MeshId::Rail, 7.2, 0.9, o.secondary),
            };
            frame.mat_trs(mesh, [t.x, ry, 0.35], [sx, sy, 0.6], col, 1.05, MAT_ENERGY);
        }
        for b in &self.bolts {
            frame.mat_trs(
                MeshId::BevelCube,
                [b.x, b.y - self.dist, 0.45],
                [0.16, 0.68, 0.16],
                o.primary,
                1.3,
                MAT_ENERGY,
            );
        }
        frame.mat_trs(
            MeshId::OctaGem,
            [self.px, 0.0, 0.55],
            [0.52, 0.82, 0.34],
            if self.mut_t > 0.0 { o.iso } else { o.secondary },
            1.15,
            MAT_ENERGY,
        );
        frame.emit_rings(&self.rings, 0.28, 0.28, 1.5);
        frame.emit_streaks(&self.sparks, 0.08, 0.38, 1.3);
    }

    fn hud(&self) -> HudSnapshot {
        let f = [self.game_over, self.victory, self.mutator_active(), false];
        let ex = format!(
            "Sector {}/{MAX_STAGE} | Fuel {}% | Lives {} | Targets {}",
            self.stage + 1,
            self.fuel_pct(),
            self.lives,
            self.targets.len()
        );
        HudSnapshot::make(
            self.world.raid_title(),
            self.utc_day,
            i64::from(self.score),
            ("Fuel", i64::from(self.fuel_pct())),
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
            self.mutator_active(),
            false,
        )
    }
}

impl<W: WorldPack> RaidGame<W> {
    #[inline]
    fn time_placeholder(&self) -> f32 {
        self.dist * 0.08
    }
}
