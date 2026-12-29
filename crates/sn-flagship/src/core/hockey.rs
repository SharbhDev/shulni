//! Pure-Rust 3D Air Hockey (`gid = 11`) across the Sharbh Trinity.

use crate::core::math::Mat4;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_ASPHALT_WET, MAT_BRUSHED_STEEL, MAT_CHROME, MAT_ENERGY,
    MAT_LACQUER, SceneFrame, ShockRing, Spark, pack_header_flags, push_ring, step_rings,
    step_sparks,
};
use crate::core::sim::{FlagshipGame, HockeyMutator, WorldPack};

const RINK_HW: f32 = 3.2;
const RINK_HL: f32 = 5.4;
const GOAL_HW: f32 = 1.15;
const PUCK_R: f32 = 0.28;
const MALLET_R: f32 = 0.44;
const MAX_GOALS: u8 = 7;
const MAX_PUCK_SPEED: f32 = 15.5;
const MIN_PUCK_SPEED: f32 = 3.2;
const MAX_SPARKS: usize = 48;

pub struct HockeyGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    tier: u8,
    cvd_safe: bool,
    reduced_motion: bool,
    px: f32,
    pz: f32,
    pvx: f32,
    pvz: f32,
    mx: f32,
    mz: f32,
    mvx: f32,
    mvz: f32,
    ax: f32,
    az: f32,
    avx: f32,
    avz: f32,
    dash_t: f32,
    dash_cd: f32,
    guide_on: bool,
    last_bank: bool,
    player_goals: u8,
    ai_goals: u8,
    score: i64,
    rally: u32,
    serve_wait: f32,
    last_ptr: (f32, f32),
    flash_t: f32,
    time_s: f32,
    game_over: bool,
    victory: bool,
    caption: &'static str,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
}

impl<W: WorldPack> HockeyGame<W> {
    pub fn new(world: W, utc_day: u32, tier: u8, flags: u32) -> Self {
        Self {
            world,
            utc_day,
            tier: tier % 3,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            px: 0.0,
            pz: 0.0,
            pvx: 2.2,
            pvz: 3.4,
            mx: 0.0,
            mz: 3.8,
            mvx: 0.0,
            mvz: 0.0,
            ax: 0.0,
            az: -3.8,
            avx: 0.0,
            avz: 0.0,
            dash_t: 0.0,
            dash_cd: 0.0,
            guide_on: true,
            last_bank: false,
            player_goals: 0,
            ai_goals: 0,
            score: 0,
            rally: 0,
            serve_wait: 0.0,
            last_ptr: (0.0, 0.0),
            flash_t: 0.0,
            time_s: 0.0,
            game_over: false,
            victory: false,
            caption: world.hockey_caption_start(),
            sparks: Vec::with_capacity(MAX_SPARKS),
            rings: Vec::with_capacity(12),
        }
    }

    pub fn player_goals(&self) -> u8 {
        self.player_goals
    }

    pub fn ai_goals(&self) -> u8 {
        self.ai_goals
    }

    pub fn puck_pos(&self) -> (f32, f32) {
        (self.px, self.pz)
    }

    pub fn mallet_pos(&self) -> (f32, f32) {
        (self.mx, self.mz)
    }

    pub fn score(&self) -> i64 {
        self.score
    }

    pub fn set_puck_for_test(&mut self, x: f32, z: f32, vx: f32, vz: f32) {
        self.px = x;
        self.pz = z;
        self.pvx = vx;
        self.pvz = vz;
        self.serve_wait = 0.0;
    }

    fn reset_faceoff(&mut self, to_player: bool) {
        self.px = 0.0;
        self.pz = if to_player { 0.85 } else { -0.85 };
        self.pvx = if (self.player_goals + self.ai_goals) & 1 == 0 {
            1.6
        } else {
            -1.6
        };
        self.pvz = if to_player { 2.8 } else { -2.8 };
        self.mx = 0.0;
        self.mz = 3.8;
        self.ax = 0.0;
        self.az = -3.8;
        self.mvx = 0.0;
        self.mvz = 0.0;
        self.avx = 0.0;
        self.avz = 0.0;
        self.last_bank = false;
        self.rally = 0;
        self.serve_wait = 0.55;
    }

    fn burst(&mut self, x: f32, z: f32, rgb: [f32; 3], n: usize) {
        for i in 0..n {
            if self.sparks.len() >= MAX_SPARKS {
                break;
            }
            let a = (i as f32) * core::f32::consts::TAU / (n.max(1) as f32) + self.time_s;
            let spd = 2.6 + ((i % 3) as f32) * 1.1;
            self.sparks
                .push(([x, 0.28, z], [a.cos() * spd, 2.2, a.sin() * spd], 0.36, rgb));
        }
    }

    fn collide_mallet(
        &mut self,
        mpos: (f32, f32),
        mvel: (f32, f32),
        boost: f32,
        is_player: bool,
        audio: &mut Vec<u8>,
    ) {
        let (mx, mz) = mpos;
        let (mvx, mvz) = mvel;
        let dx = self.px - mx;
        let dz = self.pz - mz;
        let min_d = PUCK_R + MALLET_R;
        let d2 = dx * dx + dz * dz;
        if d2 >= min_d * min_d || d2 < 1e-6 {
            return;
        }
        let d = d2.sqrt();
        let nx = dx / d;
        let nz = dz / d;
        self.px = mx + nx * (min_d + 0.01);
        self.pz = mz + nz * (min_d + 0.01);

        let rvx = self.pvx - mvx;
        let rvz = self.pvz - mvz;
        let rel_n = rvx * nx + rvz * nz;
        if rel_n < 0.0 {
            let e = 0.92;
            self.pvx = (self.pvx - (1.0 + e) * rel_n * nx + mvx * 0.45) * boost;
            self.pvz = (self.pvz - (1.0 + e) * rel_n * nz + mvz * 0.45) * boost;
        } else {
            self.pvx += nx * 3.8 * boost + mvx * 0.45;
            self.pvz += nz * 3.8 * boost + mvz * 0.45;
        }
        let spd = (self.pvx * self.pvx + self.pvz * self.pvz).sqrt();
        if spd < MIN_PUCK_SPEED {
            let s = MIN_PUCK_SPEED / spd.max(0.01);
            self.pvx *= s;
            self.pvz *= s;
        } else if spd > MAX_PUCK_SPEED {
            let s = MAX_PUCK_SPEED / spd;
            self.pvx *= s;
            self.pvz *= s;
        }
        if is_player {
            self.rally += 1;
            self.score += 15 + if boost > 1.1 { 25 } else { 0 };
            let col = self.world.runner_courier_visor();
            self.burst(self.px, self.pz, col, 6);
            push_ring(
                &mut self.rings,
                [self.px, 0.04, self.pz],
                col,
                12,
                self.reduced_motion,
            );
        } else {
            self.burst(self.px, self.pz, [1.0, 0.36, 0.28], 5);
            push_ring(
                &mut self.rings,
                [self.px, 0.04, self.pz],
                [1.0, 0.36, 0.28],
                12,
                self.reduced_motion,
            );
        }
        audio.push(AudioCue::Pickup as u8);
    }

    fn step_physics(&mut self, dt: f32, audio: &mut Vec<u8>) {
        self.px += self.pvx * dt;
        self.pz += self.pvz * dt;
        let drag = (1.0 - 0.16 * dt).max(0.85);
        self.pvx *= drag;
        self.pvz *= drag;

        let p_boost = if self.dash_t > 0.0 {
            match self.world.hockey_mutator() {
                HockeyMutator::MoltenSlapshot => 1.40,
                HockeyMutator::LaserDash => 1.35,
                HockeyMutator::RefractSplit => 1.25,
            }
        } else {
            1.0
        };
        self.collide_mallet(
            (self.mx, self.mz),
            (self.mvx, self.mvz),
            p_boost,
            true,
            audio,
        );
        self.collide_mallet((self.ax, self.az), (self.avx, self.avz), 1.0, false, audio);

        // Corner prism bumpers for Prangri mutator.
        let wall_e = if self.world.hockey_mutator() == HockeyMutator::RefractSplit {
            1.06
        } else {
            0.96
        };
        if self.px < -RINK_HW + PUCK_R {
            self.px = -RINK_HW + PUCK_R;
            self.pvx = self.pvx.abs() * wall_e;
            self.last_bank = true;
            audio.push(AudioCue::LaneShift as u8);
        } else if self.px > RINK_HW - PUCK_R {
            self.px = RINK_HW - PUCK_R;
            self.pvx = -self.pvx.abs() * wall_e;
            self.last_bank = true;
            audio.push(AudioCue::LaneShift as u8);
        }

        // End walls with open goal mouths.
        let in_goal = self.px.abs() < GOAL_HW - PUCK_R * 0.45;
        if !in_goal {
            if self.pz < -RINK_HL + PUCK_R {
                self.pz = -RINK_HL + PUCK_R;
                self.pvz = self.pvz.abs() * wall_e;
                self.last_bank = true;
                audio.push(AudioCue::LaneShift as u8);
            } else if self.pz > RINK_HL - PUCK_R {
                self.pz = RINK_HL - PUCK_R;
                self.pvz = -self.pvz.abs() * wall_e;
                self.last_bank = true;
                audio.push(AudioCue::LaneShift as u8);
            }
        } else if self.pz < -RINK_HL - PUCK_R * 0.4 {
            self.player_goals = self.player_goals.saturating_add(1);
            let bonus = match self.world.hockey_mutator() {
                HockeyMutator::MoltenSlapshot if self.dash_t > 0.0 => 50,
                HockeyMutator::RefractSplit if self.last_bank => 75,
                HockeyMutator::LaserDash if self.last_bank => 40,
                _ => 0,
            };
            self.score += 250 + bonus;
            self.flash_t = 0.45;
            self.burst(self.px, -RINK_HL + 0.3, [0.16, 0.96, 0.72], 14);
            push_ring(
                &mut self.rings,
                [self.px, 0.06, -RINK_HL + 0.25],
                [0.16, 0.96, 0.72],
                12,
                self.reduced_motion,
            );
            audio.push(AudioCue::StageClear as u8);
            if self.player_goals >= MAX_GOALS {
                self.victory = true;
                self.caption = "GOAL! You won the rink match (7 goals). Press R to rematch.";
            } else {
                self.caption = "GOAL! Player scores — center face-off.";
                self.reset_faceoff(false);
            }
        } else if self.pz > RINK_HL + PUCK_R * 0.4 {
            self.ai_goals = self.ai_goals.saturating_add(1);
            self.flash_t = 0.45;
            self.burst(self.px, RINK_HL - 0.3, [1.0, 0.28, 0.24], 14);
            push_ring(
                &mut self.rings,
                [self.px, 0.06, RINK_HL - 0.25],
                [1.0, 0.28, 0.24],
                12,
                self.reduced_motion,
            );
            audio.push(AudioCue::Crash as u8);
            if self.ai_goals >= MAX_GOALS {
                self.game_over = true;
                self.caption = "CPU reached 7 goals. Press R to rematch.";
            } else {
                self.caption = "CPU scores — defend the crease.";
                self.reset_faceoff(true);
            }
        }

        // Clamp puck speed so rebounds never blow up.
        let spd = (self.pvx * self.pvx + self.pvz * self.pvz).sqrt();
        if spd > MAX_PUCK_SPEED {
            let s = MAX_PUCK_SPEED / spd;
            self.pvx *= s;
            self.pvz *= s;
        }
    }
}

impl<W: WorldPack> FlagshipGame for HockeyGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        let dt = dt_s.clamp(0.0, 0.05);
        self.time_s += dt;
        self.flash_t = (self.flash_t - dt).max(0.0);
        self.dash_t = (self.dash_t - dt).max(0.0);
        self.dash_cd = (self.dash_cd - dt).max(0.0);
        step_sparks(&mut self.sparks, dt, 6.2);
        step_rings(&mut self.rings, dt, 0.42);

        if (input.options & OPT_RESTART) != 0 {
            let mut fresh = Self::new(
                self.world,
                self.utc_day,
                self.tier,
                (u32::from(self.cvd_safe) * OPT_CVD_SAFE)
                    | (u32::from(self.reduced_motion) * OPT_REDUCED_MOTION),
            );
            fresh.guide_on = self.guide_on;
            *self = fresh;
            return;
        }
        if (input.actions & IN_STAGE_NEXT) != 0 {
            self.tier = (self.tier + 1) % 3;
            self.caption = match self.tier {
                0 => "Arena tier: Rookie CPU.",
                1 => "Arena tier: Pro CPU.",
                _ => "Arena tier: Apex CPU.",
            };
        }
        if (input.actions & IN_BOARD) != 0 {
            self.guide_on = !self.guide_on;
            audio.push(AudioCue::BoardOn as u8);
        }
        if (input.actions & IN_SWAP) != 0 && self.dash_cd <= 0.0 && !self.victory && !self.game_over
        {
            self.dash_t = 0.65;
            self.dash_cd = 2.0;
            self.caption = match self.world.hockey_mutator() {
                HockeyMutator::LaserDash => "Laser Dash armed — 1.35x strike!",
                HockeyMutator::MoltenSlapshot => "Molten Slapshot armed — 1.40x strike!",
                HockeyMutator::RefractSplit => "Prism Surge armed — bank boost active!",
            };
            audio.push(AudioCue::SpecialBlast as u8);
        }
        if self.victory || self.game_over {
            return;
        }

        // Player mallet movement (keys + pointer).
        let old_mx = self.mx;
        let old_mz = self.mz;
        let spd = if self.dash_t > 0.0 { 11.5 } else { 8.4 };
        if (input.actions & IN_LEFT) != 0 {
            self.mx -= spd * dt;
        }
        if (input.actions & IN_RIGHT) != 0 {
            self.mx += spd * dt;
        }
        if (input.actions & IN_JUMP) != 0 {
            self.mz -= spd * dt;
        }
        if (input.actions & IN_ROLL) != 0 {
            self.mz += spd * dt;
        }
        let ptr_moved = (input.ptr_x - self.last_ptr.0).abs() > 0.004
            || (input.ptr_y - self.last_ptr.1).abs() > 0.004;
        if ptr_moved {
            self.last_ptr = (input.ptr_x, input.ptr_y);
            let tx = input.ptr_x * (RINK_HW - MALLET_R);
            let tz =
                0.45 + ((input.ptr_y + 1.0) * 0.5).clamp(0.0, 1.0) * (RINK_HL - MALLET_R - 0.45);
            self.mx += (tx - self.mx) * (dt * 16.0).min(1.0);
            self.mz += (tz - self.mz) * (dt * 16.0).min(1.0);
        }
        self.mx = self.mx.clamp(-RINK_HW + MALLET_R, RINK_HW - MALLET_R);
        self.mz = self.mz.clamp(0.45, RINK_HL - MALLET_R);
        if dt > 1e-4 {
            self.mvx = (self.mx - old_mx) / dt;
            self.mvz = (self.mz - old_mz) / dt;
        }

        // AI goalie/striker tracking.
        let old_ax = self.ax;
        let old_az = self.az;
        let ai_spd = 4.6 + (self.tier as f32) * 1.35;
        let target_x = if self.pz < 0.0 {
            self.px.clamp(-RINK_HW + MALLET_R, RINK_HW - MALLET_R)
        } else {
            (self.px * 0.65).clamp(-GOAL_HW, GOAL_HW)
        };
        let target_z = if self.pz < -0.5 && self.pvz > -1.0 {
            (self.pz - 0.25).clamp(-RINK_HL + MALLET_R, -0.55)
        } else {
            -4.15
        };
        let dx = target_x - self.ax;
        let dz = target_z - self.az;
        self.ax += dx.clamp(-ai_spd * dt, ai_spd * dt);
        self.az += dz.clamp(-ai_spd * dt, ai_spd * dt);
        self.ax = self.ax.clamp(-RINK_HW + MALLET_R, RINK_HW - MALLET_R);
        self.az = self.az.clamp(-RINK_HL + MALLET_R, -0.45);
        if dt > 1e-4 {
            self.avx = (self.ax - old_ax) / dt;
            self.avz = (self.az - old_az) / dt;
        }

        if self.serve_wait > 0.0 {
            self.serve_wait = (self.serve_wait - dt).max(0.0);
            return;
        }
        let sub = dt / 3.0;
        for _ in 0..3 {
            self.step_physics(sub, audio);
            if self.serve_wait > 0.0 || self.victory || self.game_over {
                break;
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let opt = self.world.optics(self.cvd_safe);
        let accent = match self.world.hockey_mutator() {
            HockeyMutator::LaserDash => opt.primary,
            HockeyMutator::MoltenSlapshot => opt.secondary,
            HockeyMutator::RefractSplit => opt.iso,
        };
        let ice = [0.018, 0.030, 0.052];
        frame.setup_top(
            self.time_s,
            2.0,
            [self.mx * 0.14, 8.6, 9.8],
            [0.0, 0.2, -0.4],
            0.66,
        );
        frame.set_env(
            self.world.runner_bg_fog(),
            0.011,
            self.world.runner_light(),
            [-0.30, 0.90, 0.32],
            0.80,
        );
        frame.ortho_light(
            [-5.5, 5.5, -7.5, 7.5, 0.5, 28.0],
            [-4.0, 12.0, 4.0],
            [0.0, 0.0, 0.0],
        );
        frame.set_fx(self.reduced_motion, self.flash_t * 0.3, false);
        frame.mirror_floor_y = Some(-0.06);
        frame.push_light([self.px, 0.65, self.pz], 5.5, accent, 1.3);
        frame.push_light([self.mx, 0.7, self.mz], 4.0, accent, 0.9);
        frame.push_light([self.ax, 0.7, self.az], 4.0, [1.0, 0.32, 0.24], 0.85);

        // Obsidian ice rink slab + steel frame.
        frame.mat_trs(
            MeshId::Slab,
            [0.0, -0.06, 0.0],
            [RINK_HW * 2.0 / 9.6, 1.0, RINK_HL * 2.0 / 8.4],
            ice,
            0.0,
            MAT_ASPHALT_WET,
        );
        // Center line and face-off circle.
        frame.mat_trs(
            MeshId::BevelCube,
            [0.0, -0.052, 0.0],
            [RINK_HW * 2.0, 0.015, 0.09],
            accent,
            0.55,
            MAT_ENERGY,
        );
        frame.mat_trs(
            MeshId::Ring,
            [0.0, -0.048, 0.0],
            [1.05, 0.08, 1.05],
            accent,
            0.52,
            MAT_ENERGY,
        );
        // Side rails.
        for s in [-1.0_f32, 1.0_f32] {
            frame.mat_trs(
                MeshId::Rail,
                [s * (RINK_HW + 0.14), 0.18, 0.0],
                [0.85, 1.6, RINK_HL * 2.0 / 4.2],
                accent,
                0.28,
                MAT_BRUSHED_STEEL,
            );
            // Goal end segments flanking the open mouths.
            let wing = RINK_HW - GOAL_HW;
            for gz in [-RINK_HL - 0.12, RINK_HL + 0.12] {
                frame.mat_trs(
                    MeshId::BevelCube,
                    [s * (GOAL_HW + wing * 0.5), 0.22, gz],
                    [wing, 0.44, 0.24],
                    [0.24, 0.30, 0.40],
                    0.18,
                    MAT_BRUSHED_STEEL,
                );
            }
            // Goal posts.
            for gz in [-RINK_HL, RINK_HL] {
                frame.mat_trs(
                    MeshId::CapsuleLimb,
                    [s * GOAL_HW, 0.34, gz],
                    [0.14, 0.38, 0.14],
                    if gz < 0.0 { accent } else { [1.0, 0.34, 0.28] },
                    0.75,
                    MAT_CHROME,
                );
            }
        }
        // Goal creases.
        for gz in [-RINK_HL + 0.05, RINK_HL - 0.05] {
            frame.mat_trs(
                MeshId::Ring,
                [0.0, -0.048, gz],
                [GOAL_HW, 0.06, GOAL_HW * 0.72],
                if gz < 0.0 { accent } else { [1.0, 0.32, 0.24] },
                0.62,
                MAT_ENERGY,
            );
        }

        // Laser bank guide preview.
        if self.guide_on {
            for i in 1..=4 {
                let t = (i as f32) * 0.12;
                let gx = (self.px + self.pvx * t).clamp(-RINK_HW + PUCK_R, RINK_HW - PUCK_R);
                let gz = (self.pz + self.pvz * t).clamp(-RINK_HL, RINK_HL);
                frame.mat_trs(
                    MeshId::Orb,
                    [gx, 0.04, gz],
                    [0.09, 0.04, 0.09],
                    accent,
                    0.92,
                    MAT_ENERGY,
                );
            }
        }

        // Puck contact shadow + round 3D puck + glowing rim + chrome top cap.
        frame.instances.push(InstanceDraw::contact_shadow(
            [self.px, -0.046, self.pz],
            PUCK_R * 2.55,
            PUCK_R * 2.55,
            ice,
            0.58,
        ));
        let pcol = if self.dash_t > 0.0 {
            [1.0, 0.86, 0.24]
        } else {
            [0.07, 0.09, 0.13]
        };
        frame.mat_trs(
            MeshId::Orb,
            [self.px, 0.04, self.pz],
            [PUCK_R * 2.38, 0.24, PUCK_R * 2.38],
            pcol,
            0.18,
            MAT_LACQUER,
        );
        frame.mat_trs(
            MeshId::Ring,
            [self.px, 0.06, self.pz],
            [PUCK_R * 1.92, 0.14, PUCK_R * 1.92],
            accent,
            0.95,
            MAT_ENERGY,
        );
        frame.mat_trs(
            MeshId::Orb,
            [self.px, 0.11, self.pz],
            [PUCK_R * 0.92, 0.08, PUCK_R * 0.92],
            [0.82, 0.88, 0.95],
            0.10,
            MAT_CHROME,
        );

        // Player & AI mallets with contact shadows, solid discs, steel stems, and chrome caps.
        let m_em = if self.dash_t > 0.0 { 1.1 } else { 0.45 };
        for (x, z, col, em) in [
            (self.mx, self.mz, accent, m_em),
            (self.ax, self.az, [1.0, 0.30, 0.24], 0.45),
        ] {
            frame.instances.push(InstanceDraw::contact_shadow(
                [x, -0.046, z],
                MALLET_R * 2.50,
                MALLET_R * 2.50,
                ice,
                0.62,
            ));
            frame.mat_trs(
                MeshId::Orb,
                [x, 0.025, z],
                [MALLET_R * 2.30, 0.20, MALLET_R * 2.30],
                col,
                em * 0.45,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::Ring,
                [x, 0.08, z],
                [MALLET_R * 1.88, 0.20, MALLET_R * 1.88],
                col,
                em,
                MAT_LACQUER,
            );
            frame.mat_trs(
                MeshId::CapsuleLimb,
                [x, 0.22, z],
                [0.22, 0.22, 0.22],
                [0.22, 0.26, 0.34],
                0.12,
                MAT_BRUSHED_STEEL,
            );
            frame.mat_trs(
                MeshId::Orb,
                [x, 0.34, z],
                [MALLET_R * 0.56, 0.26, MALLET_R * 0.56],
                col,
                em * 0.8,
                MAT_CHROME,
            );
        }

        frame.gem(
            MeshId::CutDiamond,
            Mat4::trrs(
                [0.0, 1.85, -RINK_HL - 0.6],
                self.time_s * 1.4,
                0.0,
                0.0,
                [0.34; 3],
            ),
            accent,
            0.92,
        );
        if self.pvx * self.pvx + self.pvz * self.pvz > 30.0 && !self.reduced_motion {
            frame.streak_v3(
                [self.px, 0.08, self.pz],
                [-self.pvx * 0.18, 0.0, -self.pvz * 0.18],
                0.14,
                accent,
                1.15,
            );
        }
        frame.emit_streaks(&self.sparks, 0.09, 0.36, 1.35);
        frame.emit_rings(&self.rings, 0.42, 0.35, 1.55);
    }

    fn hud(&self) -> HudSnapshot {
        let (a, b) = (
            ("YOU", i64::from(self.player_goals)),
            ("CPU", i64::from(self.ai_goals)),
        );
        let f = [
            self.game_over,
            self.victory,
            self.guide_on,
            self.dash_t > 0.0,
        ];
        let ex = format!("YOU {} - {} CPU", self.player_goals, self.ai_goals);
        HudSnapshot::make(
            self.world.hockey_title(),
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
        pack_header_flags(true, go, vi, rm, self.guide_on, self.dash_t > 0.0)
    }
}
