//! Engine-neutral render scene schema reusable by WebGL2 and future Prangri native hosts.

use crate::core::math::{Mat4, Vec3};
use crate::core::protocol::MeshId;

// PBR material presets: [metallic, roughness, clearcoat, pattern_id].
// Pattern IDs: 0=Clean/Lacquer/Chrome, 1=WetAsphalt, 2=BrushedSteel, 3=Felt/Turf,
// 4=VarnishedWood, 5=CarbonFiber, 6=AnimatedEnergy, 7=SolidBall, 8=StripeBall,
// 9=GolfBall, 10=ContactShadow.
pub const MAT_DEFAULT: [f32; 4] = [0.22, 0.36, 0.12, 0.0];
pub const MAT_LACQUER: [f32; 4] = [0.05, 0.08, 1.0, 0.0];
pub const MAT_CHROME: [f32; 4] = [0.98, 0.07, 0.35, 0.0];
pub const MAT_BRUSHED_STEEL: [f32; 4] = [0.85, 0.28, 0.15, 2.0];
pub const MAT_ASPHALT_WET: [f32; 4] = [0.04, 0.44, 0.35, 1.0];
pub const MAT_FELT: [f32; 4] = [0.0, 0.88, 0.0, 3.0];
pub const MAT_WOOD: [f32; 4] = [0.02, 0.30, 0.70, 4.0];
pub const MAT_CARBON: [f32; 4] = [0.24, 0.28, 0.55, 5.0];
pub const MAT_ENERGY: [f32; 4] = [0.0, 0.12, 0.0, 6.0];
pub const MAT_BALL_SOLID: [f32; 4] = [0.04, 0.07, 1.0, 7.0];
pub const MAT_BALL_STRIPE: [f32; 4] = [0.04, 0.07, 1.0, 8.0];
pub const MAT_GOLF_BALL: [f32; 4] = [0.02, 0.16, 0.88, 9.0];
pub const MAT_CONTACT_SHADOW: [f32; 4] = [0.0, 0.96, 0.0, 10.0];

/// Packed 96-byte instanced draw payload (model matrix + PBR color/emissive + material).
#[derive(Debug, Clone, Copy)]
pub struct InstanceDraw {
    pub mesh: MeshId,
    pub model: [f32; 16],
    /// `[r, g, b, emissive_strength]`
    pub color: [f32; 4],
    /// `[metallic, roughness, clearcoat, pattern_id]`
    pub mat: [f32; 4],
}

impl InstanceDraw {
    pub const fn new(mesh: MeshId, model: Mat4, rgb: [f32; 3], emissive: f32) -> Self {
        Self {
            mesh,
            model: model.0,
            color: [rgb[0], rgb[1], rgb[2], emissive],
            mat: MAT_DEFAULT,
        }
    }

    pub const fn with_mat(
        mesh: MeshId,
        model: Mat4,
        rgb: [f32; 3],
        emissive: f32,
        mat: [f32; 4],
    ) -> Self {
        Self {
            mesh,
            model: model.0,
            color: [rgb[0], rgb[1], rgb[2], emissive],
            mat,
        }
    }

    pub const fn mat(mut self, mat: [f32; 4]) -> Self {
        self.mat = mat;
        self
    }

    /// Flat soft radial contact shadow disc (rendered via `MeshId::Orb` with `pid == 10`).
    pub fn contact_shadow(
        pos: [f32; 3],
        rx: f32,
        rz: f32,
        floor_rgb: [f32; 3],
        darkness: f32,
    ) -> Self {
        Self::with_mat(
            MeshId::Orb,
            Mat4::trs(pos, [rx, 0.012, rz]),
            floor_rgb,
            darkness.clamp(0.15, 0.90),
            MAT_CONTACT_SHADOW,
        )
    }

    pub fn pack_96(&self) -> [f32; 24] {
        let m = self.model;
        let c = self.color;
        let t = self.mat;
        [
            m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], m[9], m[10], m[11], m[12], m[13],
            m[14], m[15], c[0], c[1], c[2], c[3], t[0], t[1], t[2], t[3],
        ]
    }
}

/// Refractive polyhedral gem draw rendered in Pass 3 (Match-3 / optical objects).
#[derive(Debug, Clone, Copy)]
pub struct RefractiveGemDraw {
    pub mesh: MeshId,
    pub model: [f32; 16],
    /// `[r, g, b, tint_density]`
    pub color: [f32; 4],
}

impl RefractiveGemDraw {
    pub const fn new(mesh: MeshId, model: Mat4, rgb: [f32; 3], density: f32) -> Self {
        Self {
            mesh,
            model: model.0,
            color: [rgb[0], rgb[1], rgb[2], density],
        }
    }

    pub fn pack_80(&self) -> [f32; 20] {
        let m = self.model;
        let c = self.color;
        [
            m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], m[9], m[10], m[11], m[12], m[13],
            m[14], m[15], c[0], c[1], c[2], c[3],
        ]
    }
}

/// Additive volumetric VFX draw (sparks, streaks, shockwave rings, energy flares).
#[derive(Debug, Clone, Copy)]
pub struct ParticleDraw {
    pub pos: Vec3,
    pub vel: Vec3,
    pub scale: f32,
    pub rgb: [f32; 3],
    pub emissive: f32,
    pub mesh: MeshId,
}

impl ParticleDraw {
    pub const fn dot(pos: Vec3, scale: f32, rgb: [f32; 3], emissive: f32) -> Self {
        Self {
            pos,
            vel: Vec3::new(0.0, 0.0, 0.0),
            scale,
            rgb,
            emissive,
            mesh: MeshId::Orb,
        }
    }

    pub const fn streak(pos: Vec3, vel: Vec3, scale: f32, rgb: [f32; 3], emissive: f32) -> Self {
        Self {
            pos,
            vel,
            scale,
            rgb,
            emissive,
            mesh: MeshId::CapsuleLimb,
        }
    }

    pub const fn ring(pos: Vec3, radius: f32, rgb: [f32; 3], emissive: f32) -> Self {
        Self {
            pos,
            vel: Vec3::new(0.0, 0.0, 0.0),
            scale: radius,
            rgb,
            emissive,
            mesh: MeshId::Ring,
        }
    }
}

/// Camera and lighting description for one frame.
#[derive(Debug, Clone, Copy)]
pub struct CameraDesc {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_y_rad: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for CameraDesc {
    fn default() -> Self {
        Self {
            eye: Vec3::new(0.0, 5.2, 8.8),
            target: Vec3::new(0.0, 1.4, -8.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            fov_y_rad: 0.96,
            near: 0.5,
            far: 90.0,
        }
    }
}

/// Post-processing parameters consumed by Pass 4 (Bloom + ACES + IGN dither).
#[derive(Debug, Clone, Copy)]
pub struct PostFxParams {
    pub bloom_threshold: f32,
    pub bloom_strength: f32,
    pub exposure: f32,
    pub vignette: f32,
    pub flash_intensity: f32,
    pub chroma_aberration: f32,
    pub reduced_motion: bool,
    pub is_match3: bool,
}

impl Default for PostFxParams {
    fn default() -> Self {
        Self {
            bloom_threshold: 1.12,
            bloom_strength: 0.46,
            exposure: 1.26,
            vignette: 0.42,
            flash_intensity: 0.0,
            chroma_aberration: 0.0,
            reduced_motion: false,
            is_match3: false,
        }
    }
}

/// Complete engine-neutral frame emitted by `FlagshipGame::build_scene`.
#[derive(Debug, Clone)]
pub struct SceneFrame {
    pub time_s: f32,
    pub sky_mode: f32,
    pub camera: CameraDesc,
    pub light_dir: Vec3,
    pub light_color: [f32; 3],
    pub fog_color: [f32; 3],
    pub fog_density: f32,
    pub puddle_strength: f32,
    pub mirror_floor_y: Option<f32>,
    pub light_vp: Mat4,
    pub point_lights: [[f32; 4]; 4],
    pub point_colors: [[f32; 4]; 4],
    pub instances: Vec<InstanceDraw>,
    pub refractive: Vec<RefractiveGemDraw>,
    pub particles: Vec<ParticleDraw>,
    pub post_fx: PostFxParams,
}

impl Default for SceneFrame {
    fn default() -> Self {
        Self {
            time_s: 0.0,
            sky_mode: 0.0,
            camera: CameraDesc::default(),
            light_dir: Vec3::new(-0.42, 0.82, 0.38).normalize(),
            light_color: [1.0, 0.96, 0.88],
            fog_color: [0.05, 0.08, 0.14],
            fog_density: 0.018,
            puddle_strength: 0.72,
            mirror_floor_y: None,
            light_vp: Mat4::identity(),
            point_lights: [[0.0; 4]; 4],
            point_colors: [[0.0; 4]; 4],
            instances: Vec::with_capacity(320),
            refractive: Vec::with_capacity(96),
            particles: Vec::with_capacity(128),
            post_fx: PostFxParams::default(),
        }
    }
}

impl SceneFrame {
    pub fn clear(&mut self) {
        self.sky_mode = 0.0;
        self.mirror_floor_y = None;
        self.point_lights = [[0.0; 4]; 4];
        self.point_colors = [[0.0; 4]; 4];
        self.post_fx.chroma_aberration = 0.0;
        self.post_fx.flash_intensity = 0.0;
        self.instances.clear();
        self.refractive.clear();
        self.particles.clear();
    }

    pub fn setup_top(&mut self, t: f32, sky: f32, eye: [f32; 3], tgt: [f32; 3], fov: f32) {
        self.clear();
        self.time_s = t;
        self.sky_mode = sky;
        self.camera.eye = Vec3::new(eye[0], eye[1], eye[2]);
        self.camera.target = Vec3::new(tgt[0], tgt[1], tgt[2]);
        self.camera.fov_y_rad = fov;
    }

    pub fn set_env(&mut self, fog: [f32; 3], fd: f32, lc: [f32; 3], ld: [f32; 3], pud: f32) {
        self.fog_color = fog;
        self.fog_density = fd;
        self.light_color = lc;
        self.light_dir = Vec3::new(ld[0], ld[1], ld[2]).normalize();
        self.puddle_strength = pud;
    }

    pub fn set_fx(&mut self, rm: bool, flash: f32, m3: bool) {
        self.post_fx.is_match3 = m3;
        self.post_fx.reduced_motion = rm;
        self.post_fx.flash_intensity = if rm { 0.0 } else { flash };
    }

    pub fn ortho_light(&mut self, b: [f32; 6], eye: [f32; 3], tgt: [f32; 3]) {
        let up = Vec3::new(0.0, 1.0, 0.0);
        self.light_vp = Mat4::ortho(b[0], b[1], b[2], b[3], b[4], b[5]).mul(Mat4::look_at(
            Vec3::new(eye[0], eye[1], eye[2]),
            Vec3::new(tgt[0], tgt[1], tgt[2]),
            up,
        ));
    }

    pub fn push_light(&mut self, pos: [f32; 3], radius: f32, rgb: [f32; 3], intensity: f32) {
        for i in 0..4 {
            if self.point_lights[i][3] <= 0.0 {
                self.point_lights[i] = [pos[0], pos[1], pos[2], radius];
                self.point_colors[i] = [rgb[0], rgb[1], rgb[2], intensity];
                return;
            }
        }
    }

    pub fn draw(&mut self, mesh: MeshId, model: Mat4, rgb: [f32; 3], emissive: f32) {
        self.instances
            .push(InstanceDraw::new(mesh, model, rgb, emissive));
    }

    pub fn trs(
        &mut self,
        mesh: MeshId,
        pos: [f32; 3],
        scale: [f32; 3],
        rgb: [f32; 3],
        emissive: f32,
    ) {
        self.draw(mesh, Mat4::trs(pos, scale), rgb, emissive);
    }

    pub fn trrs(
        &mut self,
        mesh: MeshId,
        pos: [f32; 3],
        rot: [f32; 3],
        scale: [f32; 3],
        rgb: [f32; 3],
        emissive: f32,
    ) {
        self.draw(
            mesh,
            Mat4::trrs(pos, rot[0], rot[1], rot[2], scale),
            rgb,
            emissive,
        );
    }

    pub fn mat_trs(
        &mut self,
        mesh: MeshId,
        pos: [f32; 3],
        scale: [f32; 3],
        rgb: [f32; 3],
        emissive: f32,
        mat: [f32; 4],
    ) {
        self.instances.push(InstanceDraw::with_mat(
            mesh,
            Mat4::trs(pos, scale),
            rgb,
            emissive,
            mat,
        ));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn mat_trrs(
        &mut self,
        mesh: MeshId,
        pos: [f32; 3],
        rot: [f32; 3],
        scale: [f32; 3],
        rgb: [f32; 3],
        emissive: f32,
        mat: [f32; 4],
    ) {
        self.instances.push(InstanceDraw::with_mat(
            mesh,
            Mat4::trrs(pos, rot[0], rot[1], rot[2], scale),
            rgb,
            emissive,
            mat,
        ));
    }

    pub fn gem(&mut self, mesh: MeshId, model: Mat4, rgb: [f32; 3], density: f32) {
        self.refractive
            .push(RefractiveGemDraw::new(mesh, model, rgb, density));
    }

    pub fn gem_trrs(
        &mut self,
        mesh: MeshId,
        pos: [f32; 3],
        rot: [f32; 3],
        scale: [f32; 3],
        rgb: [f32; 3],
        density: f32,
    ) {
        self.gem(
            mesh,
            Mat4::trrs(pos, rot[0], rot[1], rot[2], scale),
            rgb,
            density,
        );
    }

    pub fn emit_sparks(&mut self, sparks: &[Spark], scale: f32, max_life: f32) {
        let inv = if max_life > 1e-4 { 1.0 / max_life } else { 1.0 };
        for s in sparks {
            self.particles.push(ParticleDraw::dot(
                Vec3::new(s.0[0], s.0[1], s.0[2]),
                scale * (s.2 * inv).clamp(0.25, 1.0),
                s.3,
                0.96,
            ));
        }
    }

    pub fn streak_v3(&mut self, p: [f32; 3], v: [f32; 3], scale: f32, rgb: [f32; 3], em: f32) {
        self.particles.push(ParticleDraw::streak(
            Vec3::new(p[0], p[1], p[2]),
            Vec3::new(v[0], v[1], v[2]),
            scale,
            rgb,
            em,
        ));
    }

    pub fn emit_streaks(&mut self, sparks: &[Spark], scale: f32, max_life: f32, em: f32) {
        let inv = if max_life > 1e-4 { 1.0 / max_life } else { 1.0 };
        for s in sparks {
            let sc = scale * (s.2 * inv).clamp(0.25, 1.0);
            self.streak_v3(s.0, s.1, sc, s.3, em);
        }
    }

    /// Emit deterministic slanted 3D rain streaks around `center`, keeping the central sightline clear.
    pub fn emit_rain(&mut self, center: [f32; 3], time_s: f32, rgb: [f32; 3], reduced: bool) {
        if reduced {
            return;
        }
        for i in 0..36u32 {
            let fi = i as f32;
            let ang = fi * 2.399_963;
            let rad = 4.6 + ((fi * 1.73).sin() * 0.5 + 0.5) * 9.4;
            let (s, c) = ang.sin_cos();
            let fall = (time_s * 12.5 + fi * 1.37).rem_euclid(11.0);
            let y = 11.4 - fall;
            self.streak_v3(
                [center[0] + c * rad, y, center[2] + s * rad],
                [-0.8, -11.5, 0.2],
                0.022,
                rgb,
                0.42,
            );
        }
    }

    pub fn emit_v3(&mut self, list: &[SparkV], scale: f32, max_life: f32, em: f32) {
        let inv = if max_life > 1e-4 { 1.0 / max_life } else { 1.0 };
        for p in list {
            let sc = scale * (p.2 * inv).clamp(0.25, 1.0);
            self.particles
                .push(ParticleDraw::streak(p.0, p.1, sc, p.3, em));
        }
    }

    pub fn emit_v3_mul(&mut self, list: &[SparkV], mul: f32, em: f32) {
        for p in list {
            self.particles.push(ParticleDraw::streak(
                p.0,
                p.1,
                (p.2 * mul).max(0.05),
                p.3,
                em,
            ));
        }
    }

    pub fn emit_rings(&mut self, rings: &[ShockRing], max_life: f32, base_r: f32, grow_r: f32) {
        let inv = if max_life > 1e-4 { 1.0 / max_life } else { 1.0 };
        for r in rings {
            let t = (r.1 * inv).clamp(0.0, 1.0);
            self.particles.push(ParticleDraw::ring(
                Vec3::new(r.0[0], r.0[1], r.0[2]),
                base_r + t * grow_r,
                r.2,
                (1.0 - t) * 1.45,
            ));
        }
    }
}

pub type Spark = ([f32; 3], [f32; 3], f32, [f32; 3]);
pub type SparkV = (Vec3, Vec3, f32, [f32; 3]);
pub type ShockRing = ([f32; 3], f32, [f32; 3]);

pub fn push_ring(
    rings: &mut Vec<ShockRing>,
    pos: [f32; 3],
    rgb: [f32; 3],
    cap: usize,
    reduced_motion: bool,
) {
    if !reduced_motion && rings.len() < cap {
        rings.push((pos, 0.0, rgb));
    }
}

pub fn step_rings(rings: &mut Vec<ShockRing>, dt: f32, max_life: f32) {
    rings.retain_mut(|r| {
        r.1 += dt;
        r.1 < max_life
    });
}

pub fn step_v3(list: &mut Vec<SparkV>, dt: f32, grav: f32) {
    list.retain_mut(|p| {
        p.0 = p.0.add(p.1.scale(dt));
        p.1.y -= grav * dt;
        p.2 -= dt;
        p.2 > 0.0
    });
}

pub fn step_sparks(sparks: &mut Vec<Spark>, dt: f32, grav: f32) {
    sparks.retain_mut(|s| {
        s.2 -= dt;
        s.0[0] += s.1[0] * dt;
        s.0[1] = (s.0[1] + s.1[1] * dt).max(0.05);
        s.0[2] += s.1[2] * dt;
        s.1[1] -= grav * dt;
        s.2 > 0.0
    });
}

pub const fn pack_header_flags(
    is_match3: bool,
    game_over: bool,
    victory: bool,
    reduced_motion: bool,
    board_active: bool,
    magnet_active: bool,
) -> u32 {
    use crate::core::protocol::{
        HDR_FLAG_BOARD_ACTIVE, HDR_FLAG_GAME_OVER, HDR_FLAG_IS_MATCH3, HDR_FLAG_MAGNET_ACTIVE,
        HDR_FLAG_REDUCED_MOTION, HDR_FLAG_VICTORY,
    };
    let mut f = 0u32;
    if is_match3 {
        f |= HDR_FLAG_IS_MATCH3;
    }
    if game_over {
        f |= HDR_FLAG_GAME_OVER;
    }
    if victory {
        f |= HDR_FLAG_VICTORY;
    }
    if reduced_motion {
        f |= HDR_FLAG_REDUCED_MOTION;
    }
    if board_active {
        f |= HDR_FLAG_BOARD_ACTIVE;
    }
    if magnet_active {
        f |= HDR_FLAG_MAGNET_ACTIVE;
    }
    f
}

/// Minimal HUD payload serialized to JSON for static-class DOM updates.
#[derive(Debug, Clone)]
pub struct HudSnapshot {
    pub title: &'static str,
    pub date_utc: String,
    pub score: i64,
    pub metric_a_label: &'static str,
    pub metric_a: i64,
    pub metric_b_label: &'static str,
    pub metric_b: i64,
    pub status: &'static str,
    pub game_over: bool,
    pub victory: bool,
    pub board_active: bool,
    pub magnet_active: bool,
    pub share_line: String,
}

impl HudSnapshot {
    #[allow(clippy::too_many_arguments)]
    pub fn make(
        title: &'static str,
        day: u32,
        score: i64,
        a: (&'static str, i64),
        b: (&'static str, i64),
        status: &'static str,
        f: [bool; 4],
        extra: String,
    ) -> Self {
        let date_utc = crate::core::math::format_utc_day(day);
        let share_line = format!("{title} {date_utc} | Score {score} | {extra}");
        Self {
            title,
            date_utc,
            score,
            metric_a_label: a.0,
            metric_a: a.1,
            metric_b_label: b.0,
            metric_b: b.1,
            status,
            game_over: f[0],
            victory: f[1],
            board_active: f[2],
            magnet_active: f[3],
            share_line,
        }
    }

    pub fn to_json(&self) -> String {
        let esc = |s: &str| {
            let mut out = String::with_capacity(s.len().min(4_096));
            for ch in s.chars() {
                match ch {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\x08' => out.push_str("\\b"),
                    '\x0C' => out.push_str("\\f"),
                    '\n' | '\r' => out.push(' '),
                    '\t' => out.push_str("\\t"),
                    c if (c as u32) < 0x20 => {
                        let code = c as u32;
                        let _ =
                            core::fmt::Write::write_fmt(&mut out, format_args!("\\u{code:04x}"));
                    }
                    c => out.push(c),
                }
            }
            out
        };
        format!(
            "{{\"title\":\"{}\",\"date\":\"{}\",\"score\":{},\"mlA\":\"{}\",\"mA\":{},\"mlB\":\"{}\",\"mB\":{},\"status\":\"{}\",\"over\":{},\"win\":{},\"board\":{},\"magnet\":{},\"share\":\"{}\"}}",
            esc(self.title),
            esc(&self.date_utc),
            self.score,
            esc(self.metric_a_label),
            self.metric_a,
            esc(self.metric_b_label),
            self.metric_b,
            esc(self.status),
            self.game_over,
            self.victory,
            self.board_active,
            self.magnet_active,
            esc(&self.share_line),
        )
    }
}

/// Shared 4-color neon palette with CVD-safe Okabe-Ito branch.
pub fn neon_palette(cvd_safe: bool) -> [[f32; 3]; 4] {
    if cvd_safe {
        [
            [0.0, 0.62, 0.88],
            [0.95, 0.62, 0.05],
            [0.85, 0.35, 0.65],
            [0.10, 0.72, 0.55],
        ]
    } else {
        [
            [0.20, 0.90, 1.0],
            [1.0, 0.48, 0.06],
            [1.0, 0.10, 0.15],
            [0.76, 0.95, 1.0],
        ]
    }
}

/// Emit radial burst sparks capped at `max`, skipped under reduced motion.
pub fn emit_sparks(
    sparks: &mut Vec<Spark>,
    rng: &mut crate::core::math::SplitMix64,
    reduced: bool,
    max: usize,
    pos: [f32; 3],
    rgb: [f32; 3],
    n: usize,
) {
    if reduced {
        return;
    }
    for _ in 0..n {
        if sparks.len() >= max {
            break;
        }
        let ang = rng.next_f32() * core::f32::consts::TAU;
        let spd = 2.0 + rng.next_f32() * 4.4;
        let (s, c) = ang.sin_cos();
        sparks.push((
            pos,
            [c * spd, 2.0 + rng.next_f32() * 2.8, s * spd],
            0.32 + rng.next_f32() * 0.24,
            rgb,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_snapshot_json_escapes_all_rfc8259_control_chars() {
        let snap = HudSnapshot {
            title: "FOUNDRY",
            date_utc: "2026-12-26".to_owned(),
            score: 120,
            metric_a_label: "DIST",
            metric_a: 10,
            metric_b_label: "HEAT",
            metric_b: 5,
            status: "OK",
            game_over: false,
            victory: false,
            board_active: false,
            magnet_active: false,
            share_line: "a\x00b\x08c\x0cd\te\x1bf\"\\".to_owned(),
        };
        let json = snap.to_json();
        assert!(json.contains(r#"a\u0000b\bc\fd\te\u001bf\"\\"#));
        assert!(!json.bytes().any(|b| b < 0x20));
    }

    #[test]
    fn shock_ring_steps_emits_and_respects_reduced_motion() {
        let mut rings = Vec::new();
        push_ring(&mut rings, [1.0, 0.2, 3.0], [0.2, 0.9, 1.0], 2, true);
        assert!(rings.is_empty());
        push_ring(&mut rings, [1.0, 0.2, 3.0], [0.2, 0.9, 1.0], 2, false);
        push_ring(&mut rings, [2.0, 0.2, 4.0], [1.0, 0.3, 0.2], 2, false);
        push_ring(&mut rings, [3.0, 0.2, 5.0], [0.5, 0.5, 0.5], 2, false);
        assert_eq!(rings.len(), 2);

        step_rings(&mut rings, 0.2, 0.4);
        let mut frame = SceneFrame::default();
        frame.emit_rings(&rings, 0.4, 0.3, 1.6);
        assert_eq!(frame.particles.len(), 2);
        assert!((frame.particles[0].scale - 1.1).abs() < 1e-4);
        assert!((frame.particles[0].emissive - 0.725).abs() < 1e-4);

        step_rings(&mut rings, 0.25, 0.4);
        assert!(rings.is_empty());
    }
}
