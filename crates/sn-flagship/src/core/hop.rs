//! Pure-Rust 3D Neon Iso-Pyramid (`gid = 18`) across the Sharbh Trinity.

use crate::core::math::SplitMix64;
use crate::core::protocol::{
    AudioCue, IN_BOARD, IN_JUMP, IN_LEFT, IN_RIGHT, IN_ROLL, IN_STAGE_NEXT, IN_SWAP, InputState,
    MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION, OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, InstanceDraw, MAT_BALL_STRIPE, MAT_BRUSHED_STEEL, MAT_CHROME, MAT_ENERGY,
    MAT_LACQUER, SceneFrame, ShockRing, Spark, emit_sparks, pack_header_flags, push_ring,
    step_rings, step_sparks,
};
use crate::core::sim::{FlagshipGame, HopMutator, WorldPack};

pub const ROWS: usize = 7;
pub const TILES: usize = ROWS * (ROWS + 1) / 2;
const MAX_STAGE: u8 = 3;
const START_LIVES: i32 = 3;
const MAX_SPARKS: usize = 48;
const STEP_X: f32 = 1.32;
const STEP_Y: f32 = 0.86;
const STEP_Z: f32 = 1.16;

#[derive(Clone, Copy)]
struct Hazard {
    row: i32,
    col: i32,
    timer: f32,
    chaser: bool,
}

fn tile_idx(r: i32, c: i32) -> Option<usize> {
    if r < 0 || r >= ROWS as i32 || c < 0 || c > r {
        return None;
    }
    let ru = r as usize;
    Some(ru * (ru + 1) / 2 + c as usize)
}

fn tile_pos(r: i32, c: i32) -> [f32; 3] {
    let rf = r as f32;
    let cf = c as f32;
    [
        (cf - rf * 0.5) * STEP_X,
        (ROWS as f32 - 1.0 - rf) * STEP_Y,
        (rf - 3.0) * STEP_Z,
    ]
}

/// Deterministic pure-Rust 3D Neon Iso-Pyramid simulation.
pub struct HopGame<W: WorldPack> {
    world: W,
    utc_day: u32,
    stage: u8,
    rng: SplitMix64,
    time_s: f32,
    row: i32,
    col: i32,
    hop_t: f32,
    face_yaw: f32,
    tiles: [u8; TILES],
    disc_mask: u8,
    lives: i32,
    score: i64,
    freeze_t: f32,
    shield_t: f32,
    mut_cd: f32,
    spawn_cd: f32,
    flash_t: f32,
    last_actions: u32,
    hazards: Vec<Hazard>,
    sparks: Vec<Spark>,
    rings: Vec<ShockRing>,
    game_over: bool,
    victory: bool,
    cvd_safe: bool,
    reduced_motion: bool,
    caption: &'static str,
}

impl<W: WorldPack> HopGame<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, flags: u32) -> Self {
        let s = stage % MAX_STAGE;
        let seed =
            (u64::from(utc_day) << 16) ^ (u64::from(s) * 0x9E37_79B9_7F4A_7C15) ^ 0x484F_5033;
        let mut tiles = [0u8; TILES];
        tiles[0] = 1;
        Self {
            world,
            utc_day,
            stage: s,
            rng: SplitMix64::new(seed),
            time_s: 0.0,
            row: 0,
            col: 0,
            hop_t: 0.0,
            face_yaw: 0.0,
            tiles,
            disc_mask: 0b11,
            lives: START_LIVES,
            score: 0,
            freeze_t: 0.0,
            shield_t: 0.0,
            mut_cd: 0.0,
            spawn_cd: 1.5,
            flash_t: 0.0,
            last_actions: 0,
            hazards: Vec::with_capacity(6),
            sparks: Vec::with_capacity(MAX_SPARKS),
            rings: Vec::with_capacity(12),
            game_over: false,
            victory: false,
            cvd_safe: (flags & OPT_CVD_SAFE) != 0,
            reduced_motion: (flags & OPT_REDUCED_MOTION) != 0,
            caption: world.hop_caption_start(),
        }
    }

    fn target(&self) -> u8 {
        if self.stage == 1 { 2 } else { 1 }
    }

    fn stamp(&mut self, r: i32, c: i32) {
        let Some(idx) = tile_idx(r, c) else {
            return;
        };
        let tgt = self.target();
        let cur = self.tiles[idx];
        let next = if self.stage == 2 && cur >= tgt {
            tgt - 1
        } else {
            cur.saturating_add(1).min(tgt)
        };
        if next > cur {
            self.score += 25;
        }
        self.tiles[idx] = next;
        if next >= tgt && cur < tgt {
            let p = tile_pos(r, c);
            let col = self.palette()[3];
            push_ring(
                &mut self.rings,
                [p[0], p[1] + 0.38, p[2]],
                col,
                12,
                self.reduced_motion,
            );
        }
    }

    fn lit_count(&self) -> usize {
        let tgt = self.target();
        self.tiles.iter().filter(|&&v| v >= tgt).count()
    }

    fn palette(&self) -> [[f32; 3]; 4] {
        let o = self.world.optics(self.cvd_safe);
        [o.primary, o.secondary, o.hazard, o.iso]
    }

    fn trigger_mutator(&mut self, audio: &mut Vec<u8>) {
        if self.mut_cd > 0.0 {
            return;
        }
        let pal = self.palette();
        match self.world.hop_mutator() {
            HopMutator::CedarFreeze => {
                self.freeze_t = 2.6;
                self.mut_cd = 5.0;
                self.score += 30;
                self.caption = "Cedar Freeze halted pyramid hazards!";
                audio.push(AudioCue::BoardOn as u8);
            }
            HopMutator::SlagStamp => {
                let (r, c) = (self.row, self.col);
                for (dr, dc) in [(0, 0), (-1, -1), (-1, 0), (1, 0), (1, 1)] {
                    self.stamp(r + dr, c + dc);
                }
                self.mut_cd = 4.6;
                self.score += 40;
                self.caption = "Slag Stamp flipped adjacent tiles!";
                audio.push(AudioCue::SpecialBlast as u8);
            }
            HopMutator::PrismApex => {
                self.row = 0;
                self.col = 0;
                self.stamp(0, 0);
                self.shield_t = 0.8;
                self.mut_cd = 4.4;
                self.score += 35;
                self.caption = "Prism Apex warped back to the summit!";
                audio.push(AudioCue::Jump as u8);
            }
        }
        let p = tile_pos(self.row, self.col);
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            p,
            pal[0],
            10,
        );
        push_ring(
            &mut self.rings,
            [p[0], p[1] + 0.38, p[2]],
            pal[0],
            12,
            self.reduced_motion,
        );
    }

    fn hurt(&mut self, audio: &mut Vec<u8>) {
        let pal = self.palette();
        let p = tile_pos(self.row, self.col);
        emit_sparks(
            &mut self.sparks,
            &mut self.rng,
            self.reduced_motion,
            MAX_SPARKS,
            p,
            pal[2],
            14,
        );
        push_ring(
            &mut self.rings,
            [p[0], p[1] + 0.38, p[2]],
            pal[2],
            12,
            self.reduced_motion,
        );
        self.lives -= 1;
        self.flash_t = 0.35;
        audio.push(AudioCue::Crash as u8);
        if self.lives <= 0 {
            self.game_over = true;
            self.caption = "Pyramid run failed! Press R or Restart.";
        } else {
            self.row = 0;
            self.col = 0;
            self.hazards.clear();
            self.shield_t = 0.9;
            self.caption = "Respawned at apex! Mind the edge.";
        }
    }

    pub fn pos(&self) -> (i32, i32) {
        (self.row, self.col)
    }

    pub fn score(&self) -> i64 {
        self.score
    }

    pub fn stage(&self) -> u8 {
        self.stage
    }
}

impl<W: WorldPack> FlagshipGame for HopGame<W> {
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
        self.hop_t = (self.hop_t - dt_s).max(0.0);
        self.freeze_t = (self.freeze_t - dt_s).max(0.0);
        self.shield_t = (self.shield_t - dt_s).max(0.0);
        self.mut_cd = (self.mut_cd - dt_s).max(0.0);
        self.flash_t = (self.flash_t - dt_s).max(0.0);
        step_sparks(&mut self.sparks, dt_s, 10.0);
        step_rings(&mut self.rings, dt_s, 0.42);

        let delta = if (rising & IN_JUMP) != 0 {
            Some((-1, -1, -2.4_f32))
        } else if (rising & IN_RIGHT) != 0 {
            Some((-1, 0, 2.4_f32))
        } else if (rising & IN_LEFT) != 0 {
            Some((1, 0, -0.72_f32))
        } else if (rising & IN_ROLL) != 0 {
            Some((1, 1, 0.72_f32))
        } else {
            None
        };
        if let Some((dr, dc, fyaw)) = delta {
            self.face_yaw = fyaw;
            let (nr, nc) = (self.row + dr, self.col + dc);
            if tile_idx(nr, nc).is_some() {
                self.row = nr;
                self.col = nc;
                self.hop_t = 0.16;
                self.stamp(nr, nc);
                audio.push(AudioCue::LaneShift as u8);
            } else if self.row == 4 && self.col == 0 && dr == -1 && (self.disc_mask & 1) != 0 {
                let dp = tile_pos(4, 0);
                self.disc_mask &= !1;
                self.row = 0;
                self.col = 0;
                self.hazards.clear();
                self.score += 200;
                let rc = self.palette()[0];
                push_ring(
                    &mut self.rings,
                    [dp[0] - 1.25, dp[1] + 0.32, dp[2]],
                    rc,
                    12,
                    self.reduced_motion,
                );
                self.caption = "Left Warp Disc cleared hazards! +200";
                audio.push(AudioCue::Pickup as u8);
            } else if self.row == 4 && self.col == 4 && dr == -1 && (self.disc_mask & 2) != 0 {
                let dp = tile_pos(4, 4);
                self.disc_mask &= !2;
                self.row = 0;
                self.col = 0;
                self.hazards.clear();
                self.score += 200;
                let rc = self.palette()[0];
                push_ring(
                    &mut self.rings,
                    [dp[0] + 1.25, dp[1] + 0.32, dp[2]],
                    rc,
                    12,
                    self.reduced_motion,
                );
                self.caption = "Right Warp Disc cleared hazards! +200";
                audio.push(AudioCue::Pickup as u8);
            } else if self.shield_t <= 0.0 {
                self.hurt(audio);
                return;
            }
        }
        if (rising & (IN_SWAP | IN_BOARD)) != 0 {
            self.trigger_mutator(audio);
        }

        if self.freeze_t <= 0.0 {
            self.spawn_cd -= dt_s;
            let cap = 2 + self.stage as usize;
            if self.spawn_cd <= 0.0 && self.hazards.len() < cap {
                let col = if self.rng.next_f32() < 0.5 { 0 } else { 1 };
                self.hazards.push(Hazard {
                    row: 1,
                    col,
                    timer: 0.72,
                    chaser: self.hazards.is_empty(),
                });
                self.spawn_cd = (2.8 - f32::from(self.stage) * 0.45).max(1.5);
            }
            let step_t = (0.78 - f32::from(self.stage) * 0.12).max(0.42);
            let (pr, pc) = (self.row, self.col);
            let mut next = Vec::with_capacity(self.hazards.len());
            for mut h in self.hazards.drain(..) {
                h.timer -= dt_s;
                if h.timer <= 0.0 {
                    h.timer = step_t;
                    if h.chaser && h.row >= 4 {
                        let dr = if pr < h.row { -1 } else { 1 };
                        let dc = if pc < h.col {
                            if dr < 0 { -1 } else { 0 }
                        } else if dr < 0 {
                            0
                        } else {
                            1
                        };
                        if tile_idx(h.row + dr, h.col + dc).is_some() {
                            h.row += dr;
                            h.col += dc;
                        } else {
                            continue;
                        }
                    } else {
                        h.row += 1;
                        if self.rng.next_f32() < 0.5 {
                            h.col += 1;
                        }
                        if tile_idx(h.row, h.col).is_none() {
                            continue;
                        }
                    }
                }
                next.push(h);
            }
            self.hazards = next;
        }

        if self.shield_t <= 0.0
            && self
                .hazards
                .iter()
                .any(|h| h.row == self.row && h.col == self.col)
        {
            self.hurt(audio);
            return;
        }

        if self.lit_count() == TILES {
            self.score += 400 + i64::from(self.lives) * 100;
            let ap = tile_pos(0, 0);
            let rc = self.palette()[3];
            push_ring(
                &mut self.rings,
                [ap[0], ap[1] + 0.42, ap[2]],
                rc,
                12,
                self.reduced_motion,
            );
            audio.push(AudioCue::StageClear as u8);
            if self.stage + 1 >= MAX_STAGE {
                self.victory = true;
                self.caption = "All 3 neon pyramids cleared! Victory.";
            } else {
                let next = self.stage + 1;
                let (keep_score, keep_lives) = (self.score, self.lives);
                *self = Self::new(self.world, self.utc_day, next, input.options);
                self.score = keep_score;
                self.lives = keep_lives;
                self.caption = match next {
                    1 => "DUAL PRISM — step tiles twice!",
                    _ => "TOGGLE APEX — re-steps revert!",
                };
            }
        }
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let pal = self.palette();
        let tgt = self.target();
        frame.setup_top(self.time_s, 1.0, [0.0, 10.6, 14.0], [0.0, 2.35, 0.1], 0.56);
        frame.set_env(
            self.world.runner_bg_fog(),
            0.008,
            self.world.runner_light(),
            [-0.36, 0.88, 0.32],
            0.35,
        );
        frame.ortho_light(
            [-10.0, 10.0, -9.0, 9.0, 0.5, 34.0],
            [-5.0, 12.0, 8.0],
            [0.0, 2.0, 0.0],
        );
        frame.set_fx(self.reduced_motion, self.flash_t, false);
        let pp = tile_pos(self.row, self.col);
        frame.push_light([pp[0], pp[1] + 1.4, pp[2]], 7.5, pal[0], 1.8);
        frame.push_light([0.0, 6.2, -3.5], 9.0, pal[3], 1.4);

        for r in 0..ROWS as i32 {
            for c in 0..=r {
                let Some(idx) = tile_idx(r, c) else {
                    continue;
                };
                let p = tile_pos(r, c);
                let v = self.tiles[idx];
                let (body_col, rim_col, rim_em) = if v >= tgt {
                    ([0.022, 0.052, 0.068], pal[3], 1.15)
                } else if v > 0 {
                    ([0.036, 0.028, 0.052], pal[1], 0.82)
                } else {
                    ([0.018, 0.026, 0.044], pal[0], 0.34)
                };
                frame.mat_trs(
                    MeshId::BevelCube,
                    p,
                    [1.08, 0.72, 1.02],
                    body_col,
                    0.0,
                    MAT_LACQUER,
                );
                frame.mat_trs(
                    MeshId::BevelCube,
                    [p[0], p[1] + 0.37, p[2]],
                    [1.04, 0.04, 0.98],
                    rim_col,
                    rim_em,
                    MAT_ENERGY,
                );
            }
        }
        for (bit, xoff, c) in [(1u8, -1.25f32, 0), (2u8, 1.25f32, 4)] {
            if (self.disc_mask & bit) != 0 {
                let p = tile_pos(4, c);
                frame.mat_trrs(
                    MeshId::Ring,
                    [p[0] + xoff, p[1] + 0.18, p[2]],
                    [self.time_s * 2.5, 0.0, 0.0],
                    [0.75, 0.25, 0.75],
                    pal[0],
                    1.15,
                    MAT_ENERGY,
                );
                frame.gem_trrs(
                    MeshId::CutDiamond,
                    [p[0] + xoff, p[1] + 0.42, p[2]],
                    [self.time_s * 2.4, 0.0, 0.0],
                    [0.30; 3],
                    pal[0],
                    0.94,
                );
            }
        }
        // Articulated 5-part Cyber-Hopper rig + flush contact shadow.
        let arc = (self.hop_t / 0.16).clamp(0.0, 1.0);
        let hop_s = (arc * core::f32::consts::PI).sin();
        let py = hop_s * 0.72;
        let stretch = 1.0 + hop_s * 0.22;
        let sq = 1.0 / stretch.sqrt();
        let (fx, fz) = self.face_yaw.sin_cos();
        let (rx, rz) = (fz, -fx);
        let sr = (0.42 - py * 0.14).max(0.24);
        let by = pp[1] + 0.36 + py;
        let body_mat = if self.shield_t > 0.0 {
            MAT_CHROME
        } else {
            MAT_LACQUER
        };
        let body_em = if self.shield_t > 0.0 { 1.25 } else { 0.75 };
        frame.instances.push(InstanceDraw::contact_shadow(
            [pp[0], pp[1] + 0.360, pp[2]],
            sr,
            sr,
            [0.05, 0.07, 0.11],
            0.68,
        ));
        for side in [-0.13_f32, 0.13_f32] {
            frame.mat_trrs(
                MeshId::CapsuleLimb,
                [
                    pp[0] + rx * side,
                    by + 0.10 + hop_s * 0.08,
                    pp[2] + rz * side,
                ],
                [self.face_yaw, -hop_s * 0.32, 0.0],
                [0.20, 0.28, 0.20],
                [0.22, 0.28, 0.38],
                0.14,
                MAT_BRUSHED_STEEL,
            );
        }
        frame.mat_trs(
            MeshId::Orb,
            [pp[0], by + 0.36, pp[2]],
            [0.46 * sq, 0.48 * stretch, 0.46 * sq],
            pal[0],
            body_em,
            body_mat,
        );
        frame.mat_trrs(
            MeshId::BevelCube,
            [pp[0] + fx * 0.19, by + 0.42, pp[2] + fz * 0.19],
            [self.face_yaw, 0.0, 0.0],
            [0.24, 0.10, 0.08],
            [0.92, 0.98, 1.0],
            1.30,
            MAT_ENERGY,
        );
        if self.shield_t > 0.0 {
            frame.mat_trs(
                MeshId::Ring,
                [pp[0], by + 0.36, pp[2]],
                [0.74, 0.10, 0.74],
                pal[0],
                1.25,
                MAT_ENERGY,
            );
        }
        for h in &self.hazards {
            let hp = tile_pos(h.row, h.col);
            let hcol = if self.freeze_t > 0.0 { pal[0] } else { pal[2] };
            let hb = if self.reduced_motion {
                0.0
            } else {
                (self.time_s * 5.0 + hp[0]).sin() * 0.06
            };
            frame.instances.push(InstanceDraw::contact_shadow(
                [hp[0], hp[1] + 0.360, hp[2]],
                0.36,
                0.36,
                [0.05, 0.07, 0.11],
                0.64,
            ));
            if h.chaser {
                frame.gem_trrs(
                    MeshId::OctaGem,
                    [hp[0], hp[1] + 0.72 + hb, hp[2]],
                    [self.time_s * 2.8, 0.0, 0.0],
                    [0.38, 0.48, 0.38],
                    hcol,
                    0.94,
                );
                frame.mat_trs(
                    MeshId::Ring,
                    [hp[0], hp[1] + 0.44 + hb, hp[2]],
                    [0.44, 0.10, 0.44],
                    hcol,
                    1.05,
                    MAT_ENERGY,
                );
            } else {
                frame.mat_trrs(
                    MeshId::Orb,
                    [hp[0], hp[1] + 0.62 + hb.abs(), hp[2]],
                    [0.0, self.time_s * 5.0, self.time_s * 3.0],
                    [0.38; 3],
                    hcol,
                    0.75,
                    MAT_BALL_STRIPE,
                );
            }
        }
        frame.emit_streaks(&self.sparks, 0.09, 0.42, 1.5);
        frame.emit_rings(&self.rings, 0.42, 0.32, 1.65);
        frame.emit_rain(
            [0.0, 2.0, 0.0],
            self.time_s,
            self.world.optics(self.cvd_safe).rain,
            self.reduced_motion,
        );
    }

    fn hud(&self) -> HudSnapshot {
        let lit = self.lit_count() as i64;
        let f = [
            self.game_over,
            self.victory,
            self.freeze_t > 0.0,
            self.shield_t > 0.0 || self.mut_cd <= 0.0,
        ];
        let ex = format!(
            "Lit {lit}/{TILES} | Lives {} | S{}",
            self.lives,
            self.stage + 1
        );
        HudSnapshot::make(
            self.world.hop_title(),
            self.utc_day,
            self.score,
            ("Lit", lit),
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
            self.freeze_t > 0.0,
            self.shield_t > 0.0 || self.mut_cd <= 0.0,
        )
    }
}
