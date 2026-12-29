//! Complete MVF 3-lane Endless Runner simulation with 12-bone exo-courier rig.

use crate::core::math::{Mat4, SplitMix64, Vec3};
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, InputState, MeshId,
    OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_ASPHALT_WET, MAT_BRUSHED_STEEL, MAT_CARBON, MAT_CHROME,
    MAT_ENERGY, MAT_LACQUER, ParticleDraw, SceneFrame, ShockRing, pack_header_flags, push_ring,
    step_rings,
};
use crate::core::sim::{FlagshipGame, RunnerMutator, WorldPack};

pub const LANE_X: [f32; 3] = [-2.55, 0.0, 2.55];
const GRAVITY: f32 = 34.0;
const JUMP_VEL: f32 = 12.8;
const FAST_FALL_VEL: f32 = -18.5;
const TRAIN_ROOF_Y: f32 = 2.40;
const BUFFER_WINDOW_S: f32 = 0.120;
const COYOTE_WINDOW_S: f32 = 0.080;
const ROLL_DURATION_S: f32 = 0.62;
const BOARD_DURATION_S: f32 = 12.0;
const MAGNET_DURATION_S: f32 = 9.0;
const STUMBLE_PURSUE_S: f32 = 7.0;
const GHOST_MARKS: [f32; 3] = [150.0, 400.0, 800.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObstacleKind {
    LowBarrier,
    HighBarrier,
    Train,
    Ramp,
    /// Sharbh `metro` energized switch-track junction strip.
    SwitchBoost,
    /// Shulni `forge` molten vent launching high thermal jump-chains.
    ThermalUpdraft,
    /// Shulni `forge` oscillating overhead foundry crane ladle.
    CraneLadle,
    /// Prangri `skyrail` elevated glass deck panel that cracks and shatters after contact.
    GlassPanel,
}

#[derive(Debug, Clone, Copy)]
pub struct Obstacle {
    pub kind: ObstacleKind,
    pub lane: u8,
    pub z: f32,
    pub len: f32,
    pub phase: f32,
    pub triggered: bool,
}

impl Obstacle {
    const fn phased(kind: ObstacleKind, lane: u8, z: f32, len: f32, phase: f32) -> Self {
        Self {
            kind,
            lane,
            z,
            len,
            phase,
            triggered: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickupKind {
    Orb,
    Magnet,
}

#[derive(Debug, Clone, Copy)]
pub struct Pickup {
    pub kind: PickupKind,
    pub lane: u8,
    pub y: f32,
    pub z: f32,
    pub taken: bool,
}

impl Pickup {
    const fn new(kind: PickupKind, lane: u8, y: f32, z: f32) -> Self {
        Self {
            kind,
            lane,
            y,
            z,
            taken: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ScarfNode {
    pos: Vec3,
    prev: Vec3,
}

/// Pure-Rust 3-lane Endless Runner implementing [`FlagshipGame`].
pub struct RunnerGame<W: WorldPack> {
    pub world: W,
    pub utc_day: u32,
    pub rng: SplitMix64,
    pub time_s: f32,
    pub distance: f32,
    pub speed: f32,
    pub orbs: i64,
    pub score: i64,
    pub lane: u8,
    pub lane_x: f32,
    pub player_y: f32,
    pub player_vy: f32,
    pub grounded: bool,
    pub coyote_t: f32,
    pub jump_buf_t: f32,
    pub roll_t: f32,
    pub board_t: f32,
    pub boards_left: u8,
    pub magnet_t: f32,
    pub stumble_t: f32,
    pub drone_gap: f32,
    pub game_over: bool,
    pub reduced_motion: bool,
    pub last_actions: u32,
    pub step_accum: f32,
    pub shake_t: f32,
    pub flash_t: f32,
    pub chunk_z: f32,
    pub switch_phase: f32,
    pub caption: &'static str,
    pub obstacles: Vec<Obstacle>,
    pub pickups: Vec<Pickup>,
    pub sparks: Vec<(Vec3, Vec3, f32, [f32; 3])>,
    pub rings: Vec<ShockRing>,
    scarf: [ScarfNode; 4],
}

impl<W: WorldPack> RunnerGame<W> {
    pub fn new(world: W, utc_day: u32, options: u32) -> Self {
        let seed = (u64::from(utc_day)).wrapping_mul(0x517C_C1B7_2722_0A95) ^ 0x004D_4554_524F;
        let scarf = [ScarfNode {
            pos: Vec3::new(0.0, 1.45, 0.25),
            prev: Vec3::new(0.0, 1.45, 0.25),
        }; 4];
        let mut g = Self {
            world,
            utc_day,
            rng: SplitMix64::new(seed),
            time_s: 0.0,
            distance: 0.0,
            speed: 19.0,
            orbs: 0,
            score: 0,
            lane: 1,
            lane_x: LANE_X[1],
            player_y: 0.0,
            player_vy: 0.0,
            grounded: true,
            coyote_t: COYOTE_WINDOW_S,
            jump_buf_t: 0.0,
            roll_t: 0.0,
            board_t: 0.0,
            boards_left: 2,
            magnet_t: 0.0,
            stumble_t: 0.0,
            drone_gap: 4.5,
            game_over: false,
            reduced_motion: options & OPT_REDUCED_MOTION != 0,
            last_actions: 0,
            step_accum: 0.0,
            shake_t: 0.0,
            flash_t: 0.0,
            chunk_z: -24.0,
            switch_phase: 0.0,
            caption: world.runner_caption_start(),
            obstacles: Vec::with_capacity(64),
            pickups: Vec::with_capacity(96),
            sparks: Vec::with_capacity(64),
            rings: Vec::with_capacity(12),
            scarf,
        };
        while g.chunk_z > -110.0 {
            g.spawn_chunk();
        }
        g
    }

    /// Spawn a guaranteed-solvable procedural chunk (at least 1 lane always passable).
    pub fn spawn_chunk(&mut self) {
        let z0 = self.chunk_z;
        let open_lane = self.rng.next_range(3) as u8;
        let pat = self.rng.next_range(4);
        let mut add_ob = |kind, lane, z, len, phase| {
            self.obstacles
                .push(Obstacle::phased(kind, lane, z, len, phase));
        };
        let mut add_orb = |lane, y, z| self.pickups.push(Pickup::new(PickupKind::Orb, lane, y, z));
        match pat {
            0 => {
                // Two trains with one ramp lane and one open orb lane.
                let ramp_lane = (open_lane + 1) % 3;
                let block_lane = (open_lane + 2) % 3;
                add_ob(ObstacleKind::Ramp, ramp_lane, z0, 7.2, 0.0);
                add_ob(ObstacleKind::Train, ramp_lane, z0 - 9.0, 8.2, 0.0);
                add_ob(ObstacleKind::Train, block_lane, z0 - 6.0, 8.2, 0.0);
                for i in 0..5 {
                    add_orb(ramp_lane, TRAIN_ROOF_Y + 0.9, z0 - 5.5 - (i as f32) * 1.8);
                }
                match self.world.runner_mutator() {
                    RunnerMutator::FoundryThermal => {
                        add_ob(ObstacleKind::ThermalUpdraft, open_lane, z0 + 1.5, 3.4, 0.0);
                        for i in 0..3 {
                            add_orb(open_lane, 4.2, z0 - 2.0 - (i as f32) * 2.2);
                        }
                    }
                    RunnerMutator::ShatterSkyway => {
                        add_ob(ObstacleKind::GlassPanel, ramp_lane, z0 - 15.8, 6.4, 0.38);
                        for i in 0..3 {
                            add_orb(ramp_lane, TRAIN_ROOF_Y + 0.9, z0 - 14.0 - (i as f32) * 1.8);
                        }
                    }
                    RunnerMutator::SwitchTracks => {}
                }
                self.chunk_z -= 20.0;
            }
            1 => {
                // Low/high barrier mix with guaranteed open lane.
                for lane in 0u8..3 {
                    if lane == open_lane {
                        continue;
                    }
                    let kind = if (lane + pat as u8).is_multiple_of(2) {
                        ObstacleKind::LowBarrier
                    } else {
                        ObstacleKind::HighBarrier
                    };
                    add_ob(kind, lane, z0, 0.9, 0.0);
                }
                for i in 0..4 {
                    add_orb(open_lane, 0.95, z0 + 2.0 - (i as f32) * 2.2);
                }
                if self.world.runner_mutator() == RunnerMutator::FoundryThermal {
                    let ph = self.rng.next_f32() * core::f32::consts::TAU;
                    add_ob(ObstacleKind::CraneLadle, 1, z0 - 6.0, 1.4, ph);
                }
                self.chunk_z -= 16.0;
            }
            2 => {
                // Jumpable low hurdle on open lane + train blocker elsewhere.
                add_ob(ObstacleKind::LowBarrier, open_lane, z0, 0.9, 0.0);
                add_ob(ObstacleKind::Train, (open_lane + 1) % 3, z0 - 3.0, 8.2, 0.0);
                self.pickups
                    .push(Pickup::new(PickupKind::Magnet, open_lane, 2.3, z0));
                match self.world.runner_mutator() {
                    RunnerMutator::FoundryThermal => {
                        add_ob(ObstacleKind::ThermalUpdraft, open_lane, z0 + 1.5, 3.4, 0.0);
                    }
                    RunnerMutator::ShatterSkyway => {
                        add_ob(
                            ObstacleKind::GlassPanel,
                            (open_lane + 2) % 3,
                            z0 - 4.0,
                            6.4,
                            0.38,
                        );
                    }
                    RunnerMutator::SwitchTracks => {}
                }
                self.chunk_z -= 18.0;
            }
            _ => {
                // Clear orb ribbon through switch-track junction.
                let orb_lane = (open_lane + (self.rng.next_range(2) as u8)) % 3;
                for i in 0..6 {
                    add_orb(orb_lane, 0.95, z0 - (i as f32) * 2.0);
                }
                add_ob(
                    ObstacleKind::HighBarrier,
                    (orb_lane + 2) % 3,
                    z0 - 4.0,
                    0.9,
                    0.0,
                );
                match self.world.runner_mutator() {
                    RunnerMutator::SwitchTracks => {
                        add_ob(ObstacleKind::SwitchBoost, orb_lane, z0 - 2.0, 4.5, 0.0);
                    }
                    RunnerMutator::FoundryThermal => {
                        let ph = self.rng.next_f32() * core::f32::consts::TAU;
                        add_ob(ObstacleKind::CraneLadle, 1, z0 - 6.0, 1.4, ph);
                    }
                    RunnerMutator::ShatterSkyway => {}
                }
                self.chunk_z -= 17.0;
            }
        }
    }

    /// Return the supporting floor height at `(lane, player_z = 0)` given current obstacles.
    fn support_height(&self, lane: u8) -> f32 {
        let mut h = 0.0f32;
        for ob in &self.obstacles {
            if ob.lane != lane {
                continue;
            }
            let half = ob.len * 0.5;
            if ob.z + half >= -0.35 && ob.z - half <= 0.35 {
                match ob.kind {
                    ObstacleKind::Train => {
                        if self.player_y >= TRAIN_ROOF_Y - 0.55 {
                            h = h.max(TRAIN_ROOF_Y);
                        }
                    }
                    ObstacleKind::Ramp => {
                        // Slopes linearly from z = +half (0.0) to z = -half (TRAIN_ROOF_Y).
                        let t = ((half - (-ob.z)) / ob.len).clamp(0.0, 1.0);
                        h = h.max(t * TRAIN_ROOF_Y);
                    }
                    ObstacleKind::GlassPanel
                        if (!ob.triggered || ob.phase > 0.0)
                            && self.player_y >= TRAIN_ROOF_Y - 0.55 =>
                    {
                        h = h.max(TRAIN_ROOF_Y);
                    }
                    _ => {}
                }
            }
        }
        h
    }

    fn ring(&mut self, pos: [f32; 3], rgb: [f32; 3]) {
        push_ring(&mut self.rings, pos, rgb, 12, self.reduced_motion);
    }

    fn emit_sparks(&mut self, origin: Vec3, rgb: [f32; 3], count: usize) {
        for _ in 0..count {
            let vx = (self.rng.next_f32() - 0.5) * 6.5;
            let vy = 2.0 + self.rng.next_f32() * 5.0;
            let vz = (self.rng.next_f32() - 0.2) * 6.0;
            self.sparks.push((origin, Vec3::new(vx, vy, vz), 0.42, rgb));
        }
    }

    fn step_scarf(&mut self, dt_s: f32) {
        let head = Vec3::new(
            self.lane_x,
            self.player_y + if self.roll_t > 0.0 { 0.85 } else { 1.48 },
            0.16,
        );
        self.scarf[0].pos = head;
        self.scarf[0].prev = head;
        let wind = Vec3::new((self.time_s * 5.2).sin() * 0.8, -2.4, self.speed * 0.9);
        for node in self.scarf.iter_mut().skip(1) {
            let vel = node.pos.sub(node.prev).scale(0.84);
            let next = node.pos.add(vel).add(wind.scale(dt_s * dt_s));
            node.prev = node.pos;
            node.pos = next;
        }
        for _ in 0..2 {
            for i in 1..4 {
                let d = self.scarf[i].pos.sub(self.scarf[i - 1].pos);
                let l = d.len().max(1e-4);
                let target = 0.26;
                let corr = d.scale((l - target) / l);
                self.scarf[i].pos = self.scarf[i].pos.sub(corr);
            }
        }
    }

    fn trigger_hit(&mut self, side_graze: bool, audio: &mut Vec<u8>) {
        if self.board_t > 0.0 {
            self.board_t = 0.0;
            self.flash_t = 0.28;
            self.shake_t = 0.18;
            self.caption = "Hoverboard absorbed impact. Clear lane ahead.";
            self.emit_sparks(
                Vec3::new(self.lane_x, self.player_y + 0.6, 0.0),
                [0.25, 0.88, 1.0],
                12,
            );
            self.ring([self.lane_x, self.player_y + 0.4, 0.0], [0.25, 0.88, 1.0]);
            audio.push(AudioCue::BoardOn as u8);
            self.obstacles.retain(|ob| ob.z < -8.0 || ob.z > 2.0);
            return;
        }
        if side_graze && self.stumble_t <= 0.0 {
            self.stumble_t = STUMBLE_PURSUE_S;
            self.drone_gap = 1.65;
            self.shake_t = 0.20;
            self.ring([self.lane_x, self.player_y + 0.25, 0.0], [1.0, 0.62, 0.18]);
            self.caption = "Stumble detected. Pursuer drone closed distance.";
            audio.push(AudioCue::Stumble as u8);
            return;
        }
        self.game_over = true;
        self.flash_t = 0.34;
        self.shake_t = 0.28;
        self.ring([self.lane_x, self.player_y + 0.4, 0.0], [1.0, 0.22, 0.26]);
        self.caption = "Run stopped. Press R or Ignite to restart.";
        audio.push(AudioCue::Crash as u8);
    }

    fn push_courier(&self, out: &mut Vec<InstanceDraw>) {
        let t = self.time_s;
        let rolling = self.roll_t > 0.0;
        let armor = self.world.runner_courier_armor();
        let visor = self.world.runner_courier_visor();
        let bank = ((LANE_X[usize::from(self.lane)] - self.lane_x) * -0.18).clamp(-0.35, 0.35);
        let stride = if self.grounded && !rolling {
            (t * (9.0 + self.speed * 0.25)).sin()
        } else {
            0.35
        };
        let bob = if self.grounded && !rolling {
            stride.abs() * 0.08
        } else {
            0.0
        };
        let base_y = self.player_y + bob;
        let torso_y = base_y + if rolling { 0.56 } else { 1.12 };
        let pitch = if rolling { -1.15 } else { 0.16 };
        let support_y = self.support_height(self.lane);
        let jump_h = (self.player_y - support_y).max(0.0);
        let sh_s = (0.72 - jump_h * 0.10).clamp(0.32, 0.72);
        let sh_d = (0.76 - jump_h * 0.14).clamp(0.24, 0.76);
        out.push(InstanceDraw::contact_shadow(
            [self.lane_x, support_y + 0.018, 0.0],
            sh_s,
            sh_s,
            [0.18, 0.21, 0.25],
            sh_d,
        ));

        // 12-bone articulated industrial exo-courier.
        let mut bone = |m, p: [f32; 3], r: [f32; 3], s: [f32; 3], c, e, mat| {
            out.push(InstanceDraw::with_mat(
                m,
                Mat4::trrs(p, r[0], r[1], r[2], s),
                c,
                e,
                mat,
            ));
        };
        let hy = torso_y + if rolling { 0.22 } else { 0.48 };
        let vy = torso_y + if rolling { 0.24 } else { 0.49 };
        let lx0 = self.lane_x;
        bone(
            MeshId::BevelCube,
            [lx0, torso_y - 0.32, 0.0],
            [0.0, pitch * 0.5, bank],
            [0.44, 0.24, 0.30],
            armor,
            0.06,
            MAT_CARBON,
        );
        bone(
            MeshId::BevelCube,
            [lx0, torso_y, 0.0],
            [0.0, pitch, bank],
            [0.58, 0.62, 0.40],
            armor,
            0.08,
            MAT_LACQUER,
        );
        bone(
            MeshId::BevelCube,
            [lx0, torso_y + 0.05, -0.21],
            [0.0, pitch, bank],
            [0.24, 0.06, 0.04],
            visor,
            1.45,
            MAT_ENERGY,
        );
        bone(
            MeshId::BevelCube,
            [lx0, torso_y + 0.04, 0.38],
            [0.0, pitch, bank],
            [0.24, 0.06, 0.04],
            visor,
            1.45,
            MAT_ENERGY,
        );
        bone(
            MeshId::Orb,
            [lx0, hy, -0.04],
            [0.0, pitch * 0.6, bank],
            [0.52, 0.48, 0.54],
            armor,
            0.10,
            MAT_LACQUER,
        );
        bone(
            MeshId::BevelCube,
            [lx0, vy, -0.23],
            [0.0, pitch * 0.6, bank],
            [0.36, 0.13, 0.14],
            visor,
            1.65,
            MAT_ENERGY,
        );
        let jet_em = if !self.grounded || self.board_t > 0.0 {
            2.2
        } else {
            1.1
        };
        bone(
            MeshId::BevelCube,
            [lx0, torso_y + 0.02, 0.26],
            [0.0, pitch, bank],
            [0.42, 0.44, 0.22],
            armor,
            0.06,
            MAT_BRUSHED_STEEL,
        );
        for side in [-0.12_f32, 0.12_f32] {
            bone(
                MeshId::Orb,
                [lx0 + side, torso_y - 0.18, 0.34],
                [0.0; 3],
                [0.10, 0.14, 0.10],
                visor,
                jet_em,
                MAT_ENERGY,
            );
        }
        for (side, sgn) in [(-1.0f32, 1.0f32), (1.0, -1.0)] {
            let sw = stride * sgn * 0.72;
            let sx = lx0 + side * 0.36;
            bone(
                MeshId::Orb,
                [sx, torso_y + 0.24, 0.0],
                [0.0, pitch, bank],
                [0.24, 0.14, 0.24],
                [0.86, 0.90, 0.96],
                0.06,
                MAT_CHROME,
            );
            bone(
                MeshId::CapsuleLimb,
                [sx, torso_y + 0.08, sw * 0.15],
                [0.0, sw, bank],
                [0.32, 0.46, 0.32],
                armor,
                0.06,
                MAT_LACQUER,
            );
            bone(
                MeshId::CapsuleLimb,
                [sx + side * 0.04, torso_y - 0.18, sw * 0.28 - 0.1],
                [0.0, sw - 0.45, bank],
                [0.24, 0.40, 0.24],
                armor,
                0.06,
                MAT_BRUSHED_STEEL,
            );
            let lsw = -stride * sgn * 0.85;
            let lx = lx0 + side * 0.18;
            let ly = base_y + if rolling { 0.30 } else { 0.56 };
            bone(
                MeshId::CapsuleLimb,
                [lx, ly, lsw * 0.18],
                [0.0, lsw, 0.0],
                [0.36, 0.52, 0.36],
                armor,
                0.05,
                MAT_CARBON,
            );
            bone(
                MeshId::CapsuleLimb,
                [lx, (ly - 0.30).max(0.14), lsw * 0.28],
                [0.0, lsw + 0.25, 0.0],
                [0.28, 0.46, 0.28],
                armor,
                0.05,
                MAT_BRUSHED_STEEL,
            );
            bone(
                MeshId::BevelCube,
                [
                    lx,
                    (ly - 0.46).max(0.08),
                    lsw * 0.28 - (lsw + 0.25).sin() * 0.18 - 0.04,
                ],
                [0.0; 3],
                [0.20, 0.12, 0.34],
                [0.10, 0.12, 0.16],
                0.04,
                MAT_CARBON,
            );
        }
        // 4-segment Verlet trailing scarf.
        let scarf_col = self.world.runner_scarf_color();
        for i in 1..4 {
            let mid = self.scarf[i].pos.add(self.scarf[i - 1].pos).scale(0.5);
            out.push(InstanceDraw::new(
                MeshId::BevelCube,
                Mat4::trrs(mid.to_array(), 0.0, 0.2, bank, [0.20, 0.06, 0.36]),
                scarf_col,
                0.55,
            ));
        }
        // Hoverboard shield deck when active.
        if self.board_t > 0.0 {
            out.push(InstanceDraw::new(
                MeshId::Hoverboard,
                Mat4::trrs(
                    [lx0, self.player_y + 0.14, 0.0],
                    0.0,
                    0.0,
                    bank * 1.4,
                    [1.2, 1.0, 1.25],
                ),
                visor,
                1.20,
            ));
        }
    }
}

impl<W: WorldPack> FlagshipGame for RunnerGame<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        self.reduced_motion = input.options & OPT_REDUCED_MOTION != 0;
        if input.options & OPT_RESTART != 0 {
            *self = Self::new(self.world, self.utc_day, input.options);
            return;
        }
        let rising = input.actions & !self.last_actions;
        self.last_actions = input.actions;
        self.shake_t = (self.shake_t - dt_s).max(0.0);
        self.flash_t = (self.flash_t - dt_s).max(0.0);
        if self.game_over {
            return;
        }

        let prev_lane = self.lane;
        if rising & IN_LEFT != 0 {
            self.lane = self.lane.saturating_sub(1);
        } else if rising & IN_RIGHT != 0 {
            self.lane = (self.lane + 1).min(2);
        }
        if self.lane != prev_lane {
            audio.push(AudioCue::LaneShift as u8);
            // Side-graze detection when shifting into an adjacent train side.
            for ob in &self.obstacles {
                if ob.kind == ObstacleKind::Train
                    && ob.lane == self.lane
                    && ob.z.abs() < ob.len * 0.48
                    && self.player_y < TRAIN_ROOF_Y - 0.6
                {
                    self.lane = prev_lane;
                    self.trigger_hit(true, audio);
                    break;
                }
            }
        }
        if rising & IN_JUMP != 0 {
            self.jump_buf_t = BUFFER_WINDOW_S;
        } else {
            self.jump_buf_t = (self.jump_buf_t - dt_s).max(0.0);
        }
        if rising & IN_ROLL != 0 {
            self.roll_t = ROLL_DURATION_S;
            if !self.grounded {
                self.player_vy = self.player_vy.min(FAST_FALL_VEL);
            }
            audio.push(AudioCue::Roll as u8);
        }
        if rising & IN_BOARD != 0 && self.boards_left > 0 && self.board_t <= 0.0 {
            self.boards_left -= 1;
            self.board_t = BOARD_DURATION_S;
            let v = self.world.runner_courier_visor();
            self.ring([self.lane_x, self.player_y + 0.16, 0.0], v);
            audio.push(AudioCue::BoardOn as u8);
        }

        self.time_s += dt_s;
        self.speed = (19.0 + self.distance * 0.015).min(38.0);
        let dz = self.speed * dt_s;
        self.distance += dz;
        self.score += (dz * 1.4) as i64;
        self.switch_phase = (self.switch_phase + dt_s * 0.35).rem_euclid(1.0);
        let target_x = LANE_X[usize::from(self.lane)];
        self.lane_x += (target_x - self.lane_x) * (dt_s * 16.0).min(1.0);

        self.roll_t = (self.roll_t - dt_s).max(0.0);
        self.board_t = (self.board_t - dt_s).max(0.0);
        self.magnet_t = (self.magnet_t - dt_s).max(0.0);
        if self.stumble_t > 0.0 {
            self.stumble_t = (self.stumble_t - dt_s).max(0.0);
            self.drone_gap += (if self.stumble_t > 0.0 { 1.65 } else { 4.5 } - self.drone_gap)
                * (dt_s * 3.0).min(1.0);
        } else {
            self.drone_gap += (4.5 - self.drone_gap) * (dt_s * 2.0).min(1.0);
        }

        // Scroll obstacles and pickups forward (+Z).
        for ob in &mut self.obstacles {
            ob.z += dz;
        }
        for pk in &mut self.pickups {
            pk.z += dz;
        }
        self.chunk_z += dz;
        while self.chunk_z > -110.0 {
            self.spawn_chunk();
        }
        self.obstacles.retain(|ob| ob.z < 12.0);
        self.pickups.retain(|pk| !pk.taken && pk.z < 8.0);

        // Execute buffered jump with coyote-time tolerance.
        if self.grounded {
            self.coyote_t = COYOTE_WINDOW_S;
        } else {
            self.coyote_t = (self.coyote_t - dt_s).max(0.0);
        }
        if self.jump_buf_t > 0.0 && self.coyote_t > 0.0 {
            self.player_vy = JUMP_VEL;
            self.grounded = false;
            self.coyote_t = 0.0;
            self.jump_buf_t = 0.0;
            self.roll_t = 0.0;
            audio.push(AudioCue::Jump as u8);
        }

        let floor_h = self.support_height(self.lane);
        self.player_vy -= GRAVITY * dt_s;
        self.player_y += self.player_vy * dt_s;
        if self.player_y <= floor_h {
            self.player_y = floor_h;
            self.player_vy = 0.0;
            self.grounded = true;
        } else {
            self.grounded = false;
        }

        if self.grounded && self.roll_t <= 0.0 {
            self.step_accum += dt_s * (self.speed / 8.0);
            if self.step_accum >= 1.0 {
                self.step_accum = 0.0;
                audio.push(AudioCue::Step as u8);
            }
        }

        // Obstacle collision & biome mutator trigger check at z == 0.
        let mut hit = false;
        let mut glass_shattered: Option<f32> = None;
        let mut boost_spark = false;
        let mut thermal_spark = false;
        let mut thermal_launch = false;
        for ob in &mut self.obstacles {
            if ob.kind == ObstacleKind::GlassPanel && ob.triggered && ob.phase > 0.0 {
                ob.phase -= dt_s;
                if ob.phase <= 0.0 {
                    ob.phase = 0.0;
                    glass_shattered = Some(LANE_X[usize::from(ob.lane)]);
                }
            }
            let half = ob.len * 0.5;
            if ob.z + half < -0.35 || ob.z - half > 0.35 {
                continue;
            }
            if ob.kind == ObstacleKind::CraneLadle {
                let ladle_x = (self.time_s * 2.1 + ob.phase).sin() * 2.55;
                if (ladle_x - self.lane_x).abs() < 1.05
                    && self.roll_t <= 0.0
                    && self.player_y < 2.35
                {
                    hit = true;
                }
                continue;
            }
            if ob.lane != self.lane {
                continue;
            }
            match ob.kind {
                ObstacleKind::LowBarrier => {
                    if self.player_y < 0.92 {
                        hit = true;
                    }
                }
                ObstacleKind::HighBarrier => {
                    if self.roll_t <= 0.0 && self.player_y < 1.95 {
                        hit = true;
                    }
                }
                ObstacleKind::Train => {
                    if self.player_y < TRAIN_ROOF_Y - 0.55 {
                        hit = true;
                    }
                }
                ObstacleKind::SwitchBoost => {
                    if !ob.triggered {
                        ob.triggered = true;
                        boost_spark = true;
                    }
                }
                ObstacleKind::ThermalUpdraft => {
                    if !ob.triggered && self.player_y < 1.2 {
                        ob.triggered = true;
                        thermal_launch = true;
                        thermal_spark = true;
                    }
                }
                ObstacleKind::GlassPanel => {
                    if !ob.triggered && self.grounded && (self.player_y - TRAIN_ROOF_Y).abs() < 0.35
                    {
                        ob.triggered = true;
                        self.caption = "Glass deck cracking! Vault across lanes.";
                    }
                }
                ObstacleKind::Ramp | ObstacleKind::CraneLadle => {}
            }
        }
        if let Some(sx) = glass_shattered {
            self.score += 60;
            self.emit_sparks(Vec3::new(sx, TRAIN_ROOF_Y, 0.0), [0.24, 0.88, 1.0], 8);
            audio.push(AudioCue::Pickup as u8);
            self.caption = "Glass deck shattered behind courier!";
        }
        if boost_spark {
            self.score += 50;
            self.emit_sparks(
                Vec3::new(self.lane_x, self.player_y + 0.4, 0.0),
                [0.98, 0.76, 0.22],
                6,
            );
            self.ring(
                [LANE_X[usize::from(self.lane)], 0.20, 0.0],
                [0.98, 0.78, 0.22],
            );
            audio.push(AudioCue::Pickup as u8);
            self.caption = "Switch junction locked. Rail boost engaged.";
        }
        if thermal_launch {
            self.player_vy = JUMP_VEL * 1.42;
            self.grounded = false;
            self.coyote_t = 0.0;
            self.roll_t = 0.0;
            self.score += 40;
            self.caption = "Thermal updraft! Chaining high foundry arc.";
            audio.push(AudioCue::Jump as u8);
        }
        if thermal_spark {
            self.emit_sparks(
                Vec3::new(self.lane_x, self.player_y + 0.5, 0.0),
                [1.0, 0.48, 0.14],
                8,
            );
        }
        if hit {
            self.trigger_hit(false, audio);
        }

        // Orb & Magnet collection.
        let mut collected = 0usize;
        let mut got_magnet = false;
        for pk in &mut self.pickups {
            if pk.taken {
                continue;
            }
            let px = LANE_X[usize::from(pk.lane)];
            let dist_sq =
                (px - self.lane_x).powi(2) + (pk.y - (self.player_y + 0.8)).powi(2) + pk.z.powi(2);
            let grab_r = if self.magnet_t > 0.0 && pk.kind == PickupKind::Orb {
                42.0
            } else {
                2.25
            };
            if dist_sq <= grab_r {
                pk.taken = true;
                collected += 1;
                if pk.kind == PickupKind::Magnet {
                    got_magnet = true;
                }
            }
        }
        if collected > 0 {
            self.orbs += collected as i64;
            self.score += (collected as i64) * 25;
            if got_magnet {
                self.magnet_t = MAGNET_DURATION_S;
                self.ring(
                    [LANE_X[usize::from(self.lane)], 0.20, 0.0],
                    [0.22, 0.88, 1.0],
                );
                self.caption = "Mag-Field active. Attracting adjacent rail orbs.";
            }
            self.emit_sparks(
                Vec3::new(self.lane_x, self.player_y + 1.0, 0.0),
                self.world.runner_visor_spark(),
                3,
            );
            audio.push(AudioCue::Pickup as u8);
        }

        // Update particles and scarf physics.
        for sp in &mut self.sparks {
            sp.0 = sp.0.add(sp.1.scale(dt_s));
            sp.1.y -= 14.0 * dt_s;
            sp.2 -= dt_s;
        }
        self.sparks.retain(|sp| sp.2 > 0.0);
        step_rings(&mut self.rings, dt_s, 0.42);
        self.step_scarf(dt_s);
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let shake = if self.reduced_motion || self.shake_t <= 0.0 {
            0.0
        } else {
            (self.time_s * 54.0).sin() * self.shake_t * 0.45
        };
        let visor = self.world.runner_courier_visor();
        let fov = (0.94 + (self.speed - 16.0).max(0.0) * 0.008).min(1.08);
        frame.setup_top(
            self.time_s,
            0.0,
            [self.lane_x * 0.42 + shake, 4.9 + self.player_y * 0.45, 7.6],
            [self.lane_x * 0.35, 1.35 + self.player_y * 0.35, -10.5],
            fov,
        );
        frame.set_env(
            self.world.runner_bg_fog(),
            0.014,
            self.world.runner_light(),
            [-0.42, 0.82, 0.36],
            self.world.runner_puddle_strength().max(0.82),
        );
        frame.set_fx(self.reduced_motion, self.flash_t, false);
        frame.mirror_floor_y = Some(0.0);
        frame.post_fx.chroma_aberration = if self.board_t > 0.0 {
            0.28
        } else {
            (self.shake_t * 1.4).min(0.45)
        };
        frame.push_light(
            [self.lane_x, self.player_y + 1.1, 0.3],
            9.5,
            visor,
            if self.board_t > 0.0 { 2.4 } else { 1.4 },
        );
        if let Some(tr) = self
            .obstacles
            .iter()
            .filter(|o| o.kind == ObstacleKind::Train && o.z < 2.0 && o.z > -32.0)
            .max_by(|a, b| a.z.total_cmp(&b.z))
        {
            frame.push_light(
                [LANE_X[usize::from(tr.lane)], 1.4, tr.z + 4.4],
                12.0,
                [1.0, 0.90, 0.65],
                2.2,
            );
        }
        let light_pos = frame.light_dir.scale(26.0).add(Vec3::new(0.0, 0.0, -14.0));
        let light_view = Mat4::look_at(
            light_pos,
            Vec3::new(0.0, 0.0, -14.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let light_proj = Mat4::ortho(-12.0, 12.0, -18.0, 18.0, 2.0, 62.0);
        frame.light_vp = light_proj.mul(light_view);

        let scroll = self.distance % 8.4;
        let rail_col = self.world.runner_rail_color();
        let train_col = self.world.runner_train_color();
        for i in 0..14 {
            let z = 8.4 - (i as f32) * 8.4 + scroll;
            frame.mat_trs(
                MeshId::Slab,
                [0.0, 0.0, z],
                [1.0; 3],
                [0.014, 0.018, 0.028],
                0.0,
                MAT_ASPHALT_WET,
            );
            for &lx in &LANE_X {
                for off in [-0.72f32, 0.72] {
                    frame.mat_trs(
                        MeshId::Rail,
                        [lx + off, 0.0, z],
                        [1.0; 3],
                        rail_col,
                        0.04,
                        MAT_CHROME,
                    );
                }
            }
            if i % 3 == 0 {
                let sw_x = if self.switch_phase > 0.5 { 1.25 } else { -1.25 };
                frame.trrs(
                    MeshId::Rail,
                    [sw_x, 0.02, z],
                    [0.30, 0.0, 0.0],
                    [1.0, 1.0, 0.92],
                    [0.95, 0.72, 0.20],
                    0.32,
                );
            }
            if i % 2 == 0 {
                let opt = self.world.optics(false);
                let (arch_col, trim_col) = match self.world.runner_mutator() {
                    RunnerMutator::SwitchTracks => ([0.028, 0.038, 0.060], opt.primary),
                    RunnerMutator::FoundryThermal => ([0.042, 0.026, 0.028], opt.primary),
                    RunnerMutator::ShatterSkyway => ([0.032, 0.044, 0.068], opt.primary),
                };
                for sx in [-4.55f32, 4.55] {
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [sx, 2.6, z],
                        [0.34, 5.2, 0.38],
                        arch_col,
                        0.08,
                        MAT_BRUSHED_STEEL,
                    );
                }
                frame.mat_trs(
                    MeshId::BevelCube,
                    [0.0, 5.1, z],
                    [9.44, 0.32, 0.42],
                    [0.10, 0.13, 0.20],
                    0.06,
                    MAT_CARBON,
                );
                frame.mat_trs(
                    MeshId::BevelCube,
                    [0.0, 4.88, z],
                    [8.8, 0.10, 0.22],
                    trim_col,
                    1.05,
                    MAT_ENERGY,
                );
            }
        }
        for mark in GHOST_MARKS {
            let gz = self.distance - mark;
            if (-80.0..=10.0).contains(&gz) {
                frame.trs(
                    MeshId::BevelCube,
                    [-4.2, 2.2, gz],
                    [0.22, 4.4, 0.22],
                    [0.25, 0.90, 0.85],
                    1.1,
                );
            }
        }
        for ob in &self.obstacles {
            let x = LANE_X[usize::from(ob.lane)];
            match ob.kind {
                ObstacleKind::SwitchBoost => {
                    let em = if ob.triggered { 0.18 } else { 1.15 };
                    frame.trrs(
                        MeshId::Rail,
                        [x - 0.36, 0.04, ob.z],
                        [0.28, 0.0, 0.0],
                        [0.75, 1.0, 0.55],
                        [0.98, 0.78, 0.22],
                        em,
                    );
                    frame.trrs(
                        MeshId::Rail,
                        [x + 0.36, 0.04, ob.z],
                        [-0.28, 0.0, 0.0],
                        [0.75, 1.0, 0.55],
                        [0.98, 0.78, 0.22],
                        em,
                    );
                }
                ObstacleKind::ThermalUpdraft => {
                    frame.trs(
                        MeshId::BevelCube,
                        [x, 0.06, ob.z],
                        [1.7, 0.12, ob.len],
                        [1.0, 0.44, 0.12],
                        1.35,
                    );
                    let pulse = 0.6 + (self.time_s * 7.5 + ob.z).sin().abs() * 0.6;
                    frame.trs(
                        MeshId::BevelCube,
                        [x, 0.45 * pulse, ob.z],
                        [0.9, 0.9 * pulse, 1.6],
                        [1.0, 0.78, 0.24],
                        1.5,
                    );
                }
                ObstacleKind::CraneLadle => {
                    let ladle_x = (self.time_s * 2.1 + ob.phase).sin() * 2.55;
                    frame.trs(
                        MeshId::BevelCube,
                        [ladle_x, 1.65, ob.z],
                        [1.55, 0.92, 1.15],
                        [0.96, 0.52, 0.16],
                        0.95,
                    );
                    frame.trs(
                        MeshId::CapsuleLimb,
                        [ladle_x, 3.6, ob.z],
                        [0.22, 3.1, 0.22],
                        [0.52, 0.46, 0.42],
                        0.15,
                    );
                }
                ObstacleKind::GlassPanel => {
                    if !ob.triggered || ob.phase > 0.0 {
                        if ob.triggered {
                            frame.mat_trs(
                                MeshId::BevelCube,
                                [x, TRAIN_ROOF_Y - 0.14, ob.z],
                                [2.1, 0.18, ob.len],
                                [0.98, 0.42, 0.48],
                                1.1,
                                MAT_ENERGY,
                            );
                        } else {
                            frame.gem_trrs(
                                MeshId::BevelCube,
                                [x, TRAIN_ROOF_Y - 0.14, ob.z],
                                [0.0; 3],
                                [2.1, 0.18, ob.len],
                                [0.28, 0.88, 1.0],
                                0.92,
                            );
                        }
                    }
                }
                _ => {
                    let (mesh, col, em, mat) = match ob.kind {
                        ObstacleKind::Train => {
                            (MeshId::TrainCar, train_col, 0.0, MAT_BRUSHED_STEEL)
                        }
                        ObstacleKind::Ramp => {
                            (MeshId::Ramp, [0.045, 0.058, 0.085], 0.0, MAT_LACQUER)
                        }
                        ObstacleKind::LowBarrier => {
                            (MeshId::LowBarrier, [0.16, 0.19, 0.27], 0.0, MAT_CARBON)
                        }
                        _ => (MeshId::HighBarrier, [0.16, 0.19, 0.27], 0.0, MAT_CARBON),
                    };
                    frame.mat_trs(mesh, [x, 0.0, ob.z], [1.0; 3], col, em, mat);
                    if ob.kind == ObstacleKind::Ramp {
                        frame.mat_trrs(
                            MeshId::BevelCube,
                            [x, 1.20, ob.z],
                            [0.0, -0.32, 0.0],
                            [0.24, 0.08, 6.8],
                            visor,
                            1.25,
                            MAT_ENERGY,
                        );
                    }
                    if ob.kind == ObstacleKind::LowBarrier {
                        frame.mat_trs(
                            MeshId::BevelCube,
                            [x, 0.80, ob.z + 0.16],
                            [1.92, 0.16, 0.06],
                            [1.0, 0.42, 0.16],
                            1.8,
                            MAT_ENERGY,
                        );
                    } else if ob.kind == ObstacleKind::HighBarrier {
                        frame.mat_trs(
                            MeshId::BevelCube,
                            [x, 1.98, ob.z + 0.17],
                            [2.02, 0.22, 0.06],
                            [1.0, 0.24, 0.34],
                            1.8,
                            MAT_ENERGY,
                        );
                    }
                    if ob.kind == ObstacleKind::Train {
                        frame.instances.push(InstanceDraw::contact_shadow(
                            [x, 0.018, ob.z],
                            1.15,
                            4.3,
                            [0.18, 0.21, 0.25],
                            0.78,
                        ));
                        frame.mat_trrs(
                            MeshId::BevelCube,
                            [x, 1.68, ob.z + 3.74],
                            [0.0, -0.42, 0.0],
                            [1.52, 0.42, 0.34],
                            [0.04, 0.08, 0.14],
                            0.04,
                            MAT_LACQUER,
                        );
                        for wx in [-1.03_f32, 1.03_f32] {
                            frame.mat_trs(
                                MeshId::BevelCube,
                                [x + wx, 1.62, ob.z - 0.35],
                                [0.08, 0.36, 5.8],
                                [1.0, 0.88, 0.58],
                                0.95,
                                MAT_ENERGY,
                            );
                        }
                        for hx in [-0.46_f32, 0.46_f32] {
                            frame.mat_trs(
                                MeshId::Orb,
                                [x + hx, 0.88, ob.z + 4.22],
                                [0.28, 0.22, 0.12],
                                [1.0, 0.94, 0.72],
                                2.2,
                                MAT_ENERGY,
                            );
                        }
                    }
                }
            }
        }
        for pk in &self.pickups {
            if pk.taken {
                continue;
            }
            let x = LANE_X[usize::from(pk.lane)];
            let py = pk.y + (self.time_s * 3.8 + pk.z).sin() * 0.10;
            if pk.y < 1.8 {
                frame.instances.push(InstanceDraw::contact_shadow(
                    [x, 0.018, pk.z],
                    0.42,
                    0.42,
                    [0.14, 0.17, 0.22],
                    0.56,
                ));
            }
            match pk.kind {
                PickupKind::Orb => {
                    frame.gem_trrs(
                        MeshId::CutDiamond,
                        [x, py, pk.z],
                        [self.time_s * 2.6, 0.2, 0.0],
                        [0.58; 3],
                        [1.0, 0.86, 0.24],
                        0.96,
                    );
                }
                PickupKind::Magnet => {
                    frame.gem_trrs(
                        MeshId::OctaGem,
                        [x, py, pk.z],
                        [self.time_s * 2.8, 0.0, 0.0],
                        [0.76; 3],
                        [0.22, 0.88, 1.0],
                        1.10,
                    );
                    frame.mat_trrs(
                        MeshId::Ring,
                        [x, py, pk.z],
                        [0.0, self.time_s * 3.0, 0.35],
                        [0.68, 0.10, 0.68],
                        [0.22, 0.88, 1.0],
                        1.35,
                        MAT_ENERGY,
                    );
                }
            }
        }
        self.push_courier(&mut frame.instances);
        let drone_y = 1.9 + (self.time_s * 4.5).sin() * 0.18;
        frame.instances.push(InstanceDraw::contact_shadow(
            [self.lane_x, 0.018, self.drone_gap],
            0.56,
            0.56,
            [0.14, 0.17, 0.22],
            0.62,
        ));
        frame.gem_trrs(
            MeshId::OctaGem,
            [self.lane_x, drone_y, self.drone_gap],
            [self.time_s * 3.2, 0.0, 0.0],
            [0.72, 0.48, 0.72],
            [1.0, 0.22, 0.26],
            1.15,
        );
        frame.mat_trrs(
            MeshId::Ring,
            [self.lane_x, drone_y, self.drone_gap],
            [-self.time_s * 5.0, 0.0, 0.0],
            [0.88, 0.12, 0.88],
            [1.0, 0.24, 0.24],
            1.45,
            MAT_ENERGY,
        );
        frame.mat_trs(
            MeshId::Orb,
            [self.lane_x, drone_y, self.drone_gap - 0.36],
            [0.22; 3],
            [1.0, 0.86, 0.62],
            2.0,
            MAT_ENERGY,
        );
        if self.board_t > 0.0 {
            frame.particles.push(ParticleDraw::ring(
                Vec3::new(self.lane_x, self.player_y + 0.12, 0.0),
                1.2 + (self.time_s * 6.0).sin() * 0.12,
                visor,
                1.35,
            ));
            if !self.reduced_motion {
                for side in [-0.24_f32, 0.24_f32] {
                    frame.particles.push(ParticleDraw::streak(
                        Vec3::new(self.lane_x + side, self.player_y + 0.10, 0.65),
                        Vec3::new(0.0, 0.0, self.speed * 0.45),
                        0.14,
                        visor,
                        1.85,
                    ));
                }
            }
        }
        frame.emit_rain(
            [0.0, 0.0, -6.0],
            self.time_s,
            self.world.optics(false).rain,
            self.reduced_motion,
        );
        frame.emit_rings(&self.rings, 0.42, 0.35, 2.4);
        frame.emit_v3_mul(&self.sparks, 0.42, 1.8);
    }

    fn hud(&self) -> HudSnapshot {
        let d = self.distance as i64;
        let (a, b) = (("Dist", d), ("Orbs", self.orbs));
        let f = [
            self.game_over,
            false,
            self.board_t > 0.0,
            self.magnet_t > 0.0,
        ];
        let ex = format!("{d}m | {} orbs", self.orbs);
        HudSnapshot::make(
            self.world.runner_title(),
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
        let (go, rm) = (self.game_over, self.reduced_motion);
        pack_header_flags(
            false,
            go,
            false,
            rm,
            self.board_t > 0.0,
            self.magnet_t > 0.0,
        )
    }
}

trait RunnerSparkExt {
    fn runner_visor_spark(self) -> [f32; 3];
}
impl<W: WorldPack> RunnerSparkExt for W {
    fn runner_visor_spark(self) -> [f32; 3] {
        self.runner_courier_visor()
    }
}
