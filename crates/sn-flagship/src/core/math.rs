//! 3D math, fixed-timestep clock, deterministic `SplitMix64` PRNG, and color helpers.

/// Fixed 60 Hz simulation step in microseconds.
pub const TICK_US: u32 = 16_667;

/// Three-component float vector.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }

    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }

    pub fn scale(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }

    pub fn dot(self, rhs: Self) -> f32 {
        self.x * rhs.x + self.y * rhs.y + self.z * rhs.z
    }

    pub fn cross(self, rhs: Self) -> Self {
        Self::new(
            self.y * rhs.z - self.z * rhs.y,
            self.z * rhs.x - self.x * rhs.z,
            self.x * rhs.y - self.y * rhs.x,
        )
    }

    pub fn len(self) -> f32 {
        self.dot(self).sqrt()
    }

    pub fn normalize(self) -> Self {
        let l = self.len();
        if l > 1e-6 {
            self.scale(1.0 / l)
        } else {
            Self::new(0.0, 1.0, 0.0)
        }
    }

    pub fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }
}

/// Column-major 4x4 transformation matrix matching GLSL ES 3.00 conventions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4(pub [f32; 16]);

impl Mat4 {
    pub const fn identity() -> Self {
        Self([
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ])
    }

    #[allow(clippy::should_implement_trait)]
    pub fn mul(self, rhs: Self) -> Self {
        let mut out = [0.0f32; 16];
        for c in 0..4 {
            for r in 0..4 {
                out[c * 4 + r] = self.0[r] * rhs.0[c * 4]
                    + self.0[4 + r] * rhs.0[c * 4 + 1]
                    + self.0[8 + r] * rhs.0[c * 4 + 2]
                    + self.0[12 + r] * rhs.0[c * 4 + 3];
            }
        }
        Self(out)
    }

    pub const fn trs(t: [f32; 3], s: [f32; 3]) -> Self {
        Self([
            s[0], 0.0, 0.0, 0.0, 0.0, s[1], 0.0, 0.0, 0.0, 0.0, s[2], 0.0, t[0], t[1], t[2], 1.0,
        ])
    }

    pub fn trrs(t: [f32; 3], ry: f32, rx: f32, rz: f32, s: [f32; 3]) -> Self {
        Self::translation(t[0], t[1], t[2])
            .mul(Self::rotate_y(ry))
            .mul(Self::rotate_x(rx))
            .mul(Self::rotate_z(rz))
            .mul(Self::scale(s[0], s[1], s[2]))
    }

    pub const fn translation(x: f32, y: f32, z: f32) -> Self {
        Self::trs([x, y, z], [1.0; 3])
    }

    pub const fn scale(x: f32, y: f32, z: f32) -> Self {
        Self::trs([0.0; 3], [x, y, z])
    }

    pub fn rotate_x(a: f32) -> Self {
        let (s, c) = a.sin_cos();
        let mut m = Self::identity();
        m.0[5] = c;
        m.0[6] = s;
        m.0[9] = -s;
        m.0[10] = c;
        m
    }

    pub fn rotate_y(a: f32) -> Self {
        let (s, c) = a.sin_cos();
        let mut m = Self::identity();
        m.0[0] = c;
        m.0[2] = -s;
        m.0[8] = s;
        m.0[10] = c;
        m
    }

    pub fn rotate_z(a: f32) -> Self {
        let (s, c) = a.sin_cos();
        let mut m = Self::identity();
        m.0[0] = c;
        m.0[1] = s;
        m.0[4] = -s;
        m.0[5] = c;
        m
    }

    pub fn perspective(fov_y_rad: f32, aspect: f32, near: f32, far: f32) -> Self {
        let f = 1.0 / (fov_y_rad * 0.5).tan();
        let nf = 1.0 / (near - far);
        Self([
            f / aspect.max(0.25),
            0.0,
            0.0,
            0.0,
            0.0,
            f,
            0.0,
            0.0,
            0.0,
            0.0,
            (far + near) * nf,
            -1.0,
            0.0,
            0.0,
            2.0 * far * near * nf,
            0.0,
        ])
    }

    pub fn ortho(left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) -> Self {
        let lr = 1.0 / (right - left);
        let bt = 1.0 / (top - bottom);
        let nf = 1.0 / (far - near);
        Self([
            2.0 * lr,
            0.0,
            0.0,
            0.0,
            0.0,
            2.0 * bt,
            0.0,
            0.0,
            0.0,
            0.0,
            -2.0 * nf,
            0.0,
            -(right + left) * lr,
            -(top + bottom) * bt,
            -(far + near) * nf,
            1.0,
        ])
    }

    pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Self {
        let f = target.sub(eye).normalize();
        let s = f.cross(up).normalize();
        let u = s.cross(f);
        Self([
            s.x,
            u.x,
            -f.x,
            0.0,
            s.y,
            u.y,
            -f.y,
            0.0,
            s.z,
            u.z,
            -f.z,
            0.0,
            -s.dot(eye),
            -u.dot(eye),
            f.dot(eye),
            1.0,
        ])
    }
}

/// Deterministic `SplitMix64` PRNG for daily seeds and procedural chunks.
#[derive(Debug, Clone, Copy)]
pub struct SplitMix64(u64);

impl SplitMix64 {
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    pub fn next_range(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            return 0;
        }
        (self.next_u64() as usize) % bound
    }
}

/// Format days since Unix epoch (`1970-01-01`) as `YYYY-MM-DD`.
pub fn format_utc_day(days: u32) -> String {
    let z = i64::from(days) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}")
}

/// Approximate linear-sRGB to Oklab conversion for CVD separation checks.
pub fn srgb_to_oklab(rgb: [f32; 3]) -> [f32; 3] {
    let lin = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(rgb[0]), lin(rgb[1]), lin(rgb[2]));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Perceptual Oklab Euclidean distance (`ΔE_OK`) between two sRGB colors.
pub fn delta_e_ok(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (la, lb) = (srgb_to_oklab(a), srgb_to_oklab(b));
    let dl = la[0] - lb[0];
    let da = la[1] - lb[1];
    let db = la[2] - lb[2];
    (dl * dl + da * da + db * db).sqrt()
}

/// Apply Machado 2009 severe protan/deutan/tritan simulation matrix (severity 1.0).
pub fn simulate_machado_deutan(rgb: [f32; 3]) -> [f32; 3] {
    [
        (0.367_322 * rgb[0] + 0.860_646 * rgb[1] - 0.227_968 * rgb[2]).clamp(0.0, 1.0),
        (0.280_085 * rgb[0] + 0.672_501 * rgb[1] + 0.047_413 * rgb[2]).clamp(0.0, 1.0),
        (-0.011_82 * rgb[0] + 0.042_94 * rgb[1] + 0.968_881 * rgb[2]).clamp(0.0, 1.0),
    ]
}
