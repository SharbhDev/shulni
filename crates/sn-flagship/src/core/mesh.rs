//! Procedural sculpted 3D meshes with smooth normals, bevels, and 20 `MeshId` assets.

use crate::core::math::Vec3;
use crate::core::protocol::{CmdOp, MeshId, push_f32, push_u16, push_u32};
use std::f32::consts::{PI, TAU};

/// Interleaved vertex (`position[3]`, `normal[3]`, `uv[2]` = 32 B).
#[derive(Debug, Clone)]
pub struct MeshData {
    pub id: MeshId,
    pub verts: Vec<f32>,
    pub indices: Vec<u16>,
}

impl MeshData {
    fn new(id: MeshId) -> Self {
        Self {
            id,
            verts: Vec::new(),
            indices: Vec::new(),
        }
    }

    fn push_vert(&mut self, p: [f32; 3], n: [f32; 3], uv: [f32; 2]) -> u16 {
        let Ok(idx) = u16::try_from(self.verts.len() / 8) else {
            return u16::MAX;
        };
        self.verts.extend_from_slice(&p);
        self.verts.extend_from_slice(&n);
        self.verts.extend_from_slice(&uv);
        idx
    }

    fn push_tri(&mut self, a: [f32; 3], b: [f32; 3], c: [f32; 3]) {
        let va = Vec3::new(a[0], a[1], a[2]);
        let vb = Vec3::new(b[0], b[1], b[2]);
        let vc = Vec3::new(c[0], c[1], c[2]);
        let n = vb.sub(va).cross(vc.sub(va)).normalize().to_array();
        let i0 = self.push_vert(a, n, [a[0] * 0.5 + 0.5, a[2] * 0.5 + 0.5]);
        let i1 = self.push_vert(b, n, [b[0] * 0.5 + 0.5, b[2] * 0.5 + 0.5]);
        let i2 = self.push_vert(c, n, [c[0] * 0.5 + 0.5, c[2] * 0.5 + 0.5]);
        self.indices.extend_from_slice(&[i0, i1, i2]);
    }

    fn push_quad(&mut self, a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]) {
        let va = Vec3::new(a[0], a[1], a[2]);
        let vb = Vec3::new(b[0], b[1], b[2]);
        let vc = Vec3::new(c[0], c[1], c[2]);
        let n = vb.sub(va).cross(vc.sub(va)).normalize().to_array();
        let i0 = self.push_vert(a, n, [0.0, 0.0]);
        let i1 = self.push_vert(b, n, [1.0, 0.0]);
        let i2 = self.push_vert(c, n, [1.0, 1.0]);
        let i3 = self.push_vert(d, n, [0.0, 1.0]);
        self.indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
    }

    fn push_box(&mut self, cx: f32, cy: f32, cz: f32, hx: f32, hy: f32, hz: f32) {
        let (x0, x1) = (cx - hx, cx + hx);
        let (y0, y1) = (cy - hy, cy + hy);
        let (z0, z1) = (cz - hz, cz + hz);
        self.push_quad([x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]);
        self.push_quad([x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]);
        self.push_quad([x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]);
        self.push_quad([x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]);
        self.push_quad([x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]);
        self.push_quad([x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]);
    }

    /// Axis-aligned chamfered box with 6 main faces, 12 edge chamfers, and 8 corners.
    #[allow(clippy::too_many_arguments)]
    fn push_bevel_box(&mut self, cx: f32, cy: f32, cz: f32, hx: f32, hy: f32, hz: f32, bv: f32) {
        let b = bv.min(hx * 0.35).min(hy * 0.35).min(hz * 0.35);
        let (ix, iy, iz) = (hx - b, hy - b, hz - b);
        let pt = |x: f32, y: f32, z: f32| [cx + x, cy + y, cz + z];
        for s in [-1.0_f32, 1.0_f32] {
            let (a, b_, c, d) = (
                pt(-s * ix, -iy, s * hz),
                pt(s * ix, -iy, s * hz),
                pt(s * ix, iy, s * hz),
                pt(-s * ix, iy, s * hz),
            );
            self.push_quad(a, b_, c, d);
            let (a, b_, c, d) = (
                pt(s * hx, -iy, s * iz),
                pt(s * hx, -iy, -s * iz),
                pt(s * hx, iy, -s * iz),
                pt(s * hx, iy, s * iz),
            );
            self.push_quad(a, b_, c, d);
            let (a, b_, c, d) = (
                pt(-ix, s * hy, s * iz),
                pt(ix, s * hy, s * iz),
                pt(ix, s * hy, -s * iz),
                pt(-ix, s * hy, -s * iz),
            );
            self.push_quad(a, b_, c, d);
        }
        for s1 in [-1.0_f32, 1.0_f32] {
            for s2 in [-1.0_f32, 1.0_f32] {
                let (p0, p1) = (pt(s1 * ix, -iy, s2 * hz), pt(s1 * hx, -iy, s2 * iz));
                let (q0, q1) = (pt(s1 * ix, iy, s2 * hz), pt(s1 * hx, iy, s2 * iz));
                if s1 * s2 > 0.0 {
                    self.push_quad(p0, p1, q1, q0);
                } else {
                    self.push_quad(p1, p0, q0, q1);
                }
                let (p0, p1) = (pt(-ix, s1 * iy, s2 * hz), pt(-ix, s1 * hy, s2 * iz));
                let (q0, q1) = (pt(ix, s1 * iy, s2 * hz), pt(ix, s1 * hy, s2 * iz));
                if s1 * s2 > 0.0 {
                    self.push_quad(p0, q0, q1, p1);
                } else {
                    self.push_quad(p1, q1, q0, p0);
                }
                let (p0, p1) = (pt(s1 * hx, s2 * iy, iz), pt(s1 * ix, s2 * hy, iz));
                let (q0, q1) = (pt(s1 * hx, s2 * iy, -iz), pt(s1 * ix, s2 * hy, -iz));
                if s1 * s2 > 0.0 {
                    self.push_quad(p0, q0, q1, p1);
                } else {
                    self.push_quad(p1, q1, q0, p0);
                }
            }
        }
        for sx in [-1.0_f32, 1.0_f32] {
            for sy in [-1.0_f32, 1.0_f32] {
                for sz in [-1.0_f32, 1.0_f32] {
                    let (a, b_, c) = (
                        pt(sx * ix, sy * hy, sz * iz),
                        pt(sx * ix, sy * iy, sz * hz),
                        pt(sx * hx, sy * iy, sz * iz),
                    );
                    if sx * sy * sz > 0.0 {
                        self.push_tri(a, b_, c);
                    } else {
                        self.push_tri(a, c, b_);
                    }
                }
            }
        }
    }

    fn push_uv_sphere(&mut self, cx: f32, cy: f32, cz: f32, r: f32, rings: usize, segs: usize) {
        let base = (self.verts.len() / 8) as u16;
        for ry in 0..=rings {
            let v = (ry as f32) / (rings as f32);
            let phi = v * PI;
            let (sp, cp) = phi.sin_cos();
            for sx in 0..=segs {
                let u = (sx as f32) / (segs as f32);
                let th = u * TAU;
                let (st, ct) = th.sin_cos();
                let n = [sp * ct, cp, sp * st];
                let p = [cx + n[0] * r, cy + n[1] * r, cz + n[2] * r];
                self.push_vert(p, n, [u, v]);
            }
        }
        let stride = (segs + 1) as u16;
        for ry in 0..rings as u16 {
            for sx in 0..segs as u16 {
                let a = base + ry * stride + sx;
                let b = a + stride;
                self.indices
                    .extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
            }
        }
    }

    fn push_smooth_capsule(&mut self, cx: f32, cy: f32, cz: f32, r: f32, half_h: f32, segs: usize) {
        let rings = 6usize;
        let base = (self.verts.len() / 8) as u16;
        let total_rings = rings * 2 + 1;
        for ry in 0..=total_rings {
            let (y_off, nr, ny) = if ry <= rings {
                let t = (ry as f32) / (rings as f32) * (PI * 0.5);
                let (st, ct) = t.sin_cos();
                (half_h + ct * r, st, ct)
            } else {
                let t = ((ry - rings - 1) as f32) / (rings as f32) * (PI * 0.5);
                let (st, ct) = t.sin_cos();
                (-half_h - st * r, ct, -st)
            };
            for sx in 0..=segs {
                let u = (sx as f32) / (segs as f32);
                let th = u * TAU;
                let (st, ct) = th.sin_cos();
                let n = [nr * ct, ny, nr * st];
                let p = [cx + r * nr * ct, cy + y_off, cz + r * nr * st];
                self.push_vert(p, n, [u, (ry as f32) / (total_rings as f32)]);
            }
        }
        let stride = (segs + 1) as u16;
        for ry in 0..total_rings as u16 {
            for sx in 0..segs as u16 {
                let a = base + ry * stride + sx;
                let b = a + stride;
                self.indices
                    .extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_torus(
        &mut self,
        cx: f32,
        cy: f32,
        cz: f32,
        major_r: f32,
        minor_r: f32,
        segs: usize,
        tube_segs: usize,
    ) {
        let base = (self.verts.len() / 8) as u16;
        for i in 0..=segs {
            let u = (i as f32) / (segs as f32);
            let th = u * TAU;
            let (st, ct) = th.sin_cos();
            for j in 0..=tube_segs {
                let v = (j as f32) / (tube_segs as f32);
                let ph = v * TAU;
                let (sp, cp) = ph.sin_cos();
                let rr = major_r + minor_r * cp;
                let p = [cx + rr * ct, cy + minor_r * sp, cz + rr * st];
                let n = [cp * ct, sp, cp * st];
                self.push_vert(p, n, [u, v]);
            }
        }
        let stride = (tube_segs + 1) as u16;
        for i in 0..segs as u16 {
            for j in 0..tube_segs as u16 {
                let a = base + i * stride + j;
                let b = a + stride;
                self.indices
                    .extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
            }
        }
    }

    fn push_prism(&mut self, sides: usize, radius: f32, half_h: f32, top_scale: f32, twist: f32) {
        for i in 0..sides {
            let a0 = (i as f32) * TAU / (sides as f32);
            let a1 = ((i + 1) as f32) * TAU / (sides as f32);
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            let (ts0, tc0) = (a0 + twist).sin_cos();
            let (ts1, tc1) = (a1 + twist).sin_cos();
            let b0 = [c0 * radius, -half_h, s0 * radius];
            let b1 = [c1 * radius, -half_h, s1 * radius];
            let t0 = [tc0 * radius * top_scale, half_h, ts0 * radius * top_scale];
            let t1 = [tc1 * radius * top_scale, half_h, ts1 * radius * top_scale];
            self.push_quad(b0, t0, t1, b1);
            self.push_tri([0.0, half_h, 0.0], t1, t0);
            self.push_tri([0.0, -half_h, 0.0], b0, b1);
        }
    }

    fn push_bipyramid(&mut self, sides: usize, radius: f32, h_top: f32, h_bot: f32) {
        for i in 0..sides {
            let a0 = (i as f32) * TAU / (sides as f32);
            let a1 = ((i + 1) as f32) * TAU / (sides as f32);
            let p0 = [a0.cos() * radius, 0.0, a0.sin() * radius];
            let p1 = [a1.cos() * radius, 0.0, a1.sin() * radius];
            self.push_tri([0.0, h_top, 0.0], p1, p0);
            self.push_tri([0.0, -h_bot, 0.0], p0, p1);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_wedge_z(
        &mut self,
        cx: f32,
        y0: f32,
        y1: f32,
        z_back: f32,
        z_front: f32,
        w_back: f32,
        w_front: f32,
        y1_front: f32,
    ) {
        let bl0 = [cx - w_back, y0, z_back];
        let br0 = [cx + w_back, y0, z_back];
        let tl0 = [cx - w_back, y1, z_back];
        let tr0 = [cx + w_back, y1, z_back];
        let bl1 = [cx - w_front, y0, z_front];
        let br1 = [cx + w_front, y0, z_front];
        let tl1 = [cx - w_front, y1_front, z_front];
        let tr1 = [cx + w_front, y1_front, z_front];
        self.push_quad(bl1, br1, tr1, tl1);
        self.push_quad(br0, bl0, tl0, tr0);
        self.push_quad(tl1, tr1, tr0, tl0);
        self.push_quad(bl0, br0, br1, bl1);
        self.push_quad(br1, br0, tr0, tr1);
        self.push_quad(bl0, bl1, tl1, tl0);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_cyl_x(&mut self, cx: f32, cy: f32, cz: f32, r: f32, hw: f32, segs: usize) {
        let rc = self.push_vert([cx + hw, cy, cz], [1.0, 0.0, 0.0], [0.5, 0.5]);
        let lc = self.push_vert([cx - hw, cy, cz], [-1.0, 0.0, 0.0], [0.5, 0.5]);
        for i in 0..segs {
            let a0 = (i as f32) * TAU / (segs as f32);
            let a1 = ((i + 1) as f32) * TAU / (segs as f32);
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            let n0 = [0.0, c0, s0];
            let n1 = [0.0, c1, s1];
            let l0 = [cx - hw, cy + r * c0, cz + r * s0];
            let r0 = [cx + hw, cy + r * c0, cz + r * s0];
            let r1 = [cx + hw, cy + r * c1, cz + r * s1];
            let l1 = [cx - hw, cy + r * c1, cz + r * s1];
            let i0 = self.push_vert(l0, n0, [0.0, (i as f32) / (segs as f32)]);
            let i1 = self.push_vert(l1, n1, [0.0, ((i + 1) as f32) / (segs as f32)]);
            let i2 = self.push_vert(r1, n1, [1.0, ((i + 1) as f32) / (segs as f32)]);
            let i3 = self.push_vert(r0, n0, [1.0, (i as f32) / (segs as f32)]);
            self.indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
            let cr0 = self.push_vert(r0, [1.0, 0.0, 0.0], [0.5 + 0.5 * c0, 0.5 + 0.5 * s0]);
            let cr1 = self.push_vert(r1, [1.0, 0.0, 0.0], [0.5 + 0.5 * c1, 0.5 + 0.5 * s1]);
            self.indices.extend_from_slice(&[rc, cr0, cr1]);
            let cl0 = self.push_vert(l0, [-1.0, 0.0, 0.0], [0.5 + 0.5 * c0, 0.5 + 0.5 * s0]);
            let cl1 = self.push_vert(l1, [-1.0, 0.0, 0.0], [0.5 + 0.5 * c1, 0.5 + 0.5 * s1]);
            self.indices.extend_from_slice(&[lc, cl1, cl0]);
        }
    }

    pub fn encode_upload(&self, out: &mut Vec<u8>) {
        let vc = (self.verts.len() / 8).min(usize::from(u16::MAX));
        let mut valid_indices: Vec<u16> = Vec::with_capacity(self.indices.len());
        if vc > 0 {
            for tri in self.indices.as_chunks::<3>().0 {
                if usize::from(tri[0]) < vc && usize::from(tri[1]) < vc && usize::from(tri[2]) < vc
                {
                    valid_indices.extend_from_slice(tri);
                }
            }
        }
        let ic = valid_indices.len().min(u32::MAX as usize);
        out.push(CmdOp::UploadMesh as u8);
        out.push(self.id as u8);
        push_u32(out, vc as u32);
        push_u32(out, ic as u32);
        for &v in &self.verts[..vc * 8] {
            push_f32(out, v);
        }
        for &i in &valid_indices[..ic] {
            push_u16(out, i);
        }
    }
}

/// Build all 20 procedural meshes uploaded once at startup.
pub fn build_all_meshes() -> Vec<MeshData> {
    vec![
        build_slab(),
        build_rail(),
        build_train_car(),
        build_ramp(),
        build_low_barrier(),
        build_high_barrier(),
        build_bevel_cube(),
        build_capsule_limb(),
        build_hoverboard(),
        build_orb(),
        build_octa_gem(),
        build_hex_prism_gem(),
        build_cut_diamond(),
        build_prism_teardrop(),
        build_star_facet(),
        build_board_frame(),
        build_ring(),
        build_drift_car(),
        build_starfighter(),
        build_turret(),
    ]
}

fn build_slab() -> MeshData {
    let mut m = MeshData::new(MeshId::Slab);
    m.push_bevel_box(0.0, -0.1, 0.0, 4.8, 0.1, 4.2, 0.04);
    m
}

fn build_rail() -> MeshData {
    let mut m = MeshData::new(MeshId::Rail);
    m.push_box(0.0, 0.03, 0.0, 0.14, 0.03, 4.2);
    m.push_box(0.0, 0.10, 0.0, 0.055, 0.06, 4.2);
    m.push_bevel_box(0.0, 0.175, 0.0, 0.125, 0.03, 4.2, 0.015);
    m
}

fn build_train_car() -> MeshData {
    let mut m = MeshData::new(MeshId::TrainCar);
    m.push_bevel_box(0.0, 1.22, -0.25, 1.02, 1.04, 3.65, 0.14);
    m.push_wedge_z(0.0, 0.28, 2.24, 3.4, 4.25, 1.00, 0.72, 1.02);
    // Lower cowcatcher snowplow bevel & recessed windshield frame.
    m.push_wedge_z(0.0, 0.08, 0.42, 4.02, 4.46, 0.94, 0.58, 0.12);
    m.push_bevel_box(0.0, 1.72, 3.74, 0.78, 0.34, 0.08, 0.025);
    m.push_bevel_box(0.0, 0.24, -0.1, 0.94, 0.22, 3.7, 0.05);
    // Side door & window pilaster frames along both flanks.
    for sx in [-1.02_f32, 1.02_f32] {
        for sz in [-2.6_f32, -0.9_f32, 0.8_f32, 2.4_f32] {
            m.push_bevel_box(sx, 1.18, sz, 0.03, 0.82, 0.09, 0.01);
        }
        m.push_bevel_box(sx, 0.78, -0.25, 0.025, 0.08, 3.45, 0.01);
    }
    // Ribbed roof HVAC housings and articulated scissor pantograph.
    m.push_bevel_box(0.0, 2.34, -0.2, 0.80, 0.10, 3.1, 0.05);
    for sz in [-1.75_f32, 1.25_f32] {
        m.push_bevel_box(0.0, 2.48, sz, 0.56, 0.11, 0.70, 0.04);
        for rx in [-0.30_f32, 0.0_f32, 0.30_f32] {
            m.push_box(rx, 2.60, sz, 0.06, 0.025, 0.56);
        }
    }
    m.push_box(0.0, 2.74, -0.25, 0.64, 0.03, 0.04);
    m.push_box(-0.34, 2.58, -0.25, 0.03, 0.18, 0.04);
    m.push_box(0.34, 2.58, -0.25, 0.03, 0.18, 0.04);
    m.push_box(0.0, 2.56, -0.45, 0.04, 0.03, 0.42);
    for sx in [-0.74_f32, 0.74_f32] {
        for sz in [-2.35_f32, 2.15_f32] {
            m.push_bevel_box(sx, 0.22, sz, 0.18, 0.20, 0.62, 0.04);
        }
    }
    m
}

fn build_ramp() -> MeshData {
    let mut m = MeshData::new(MeshId::Ramp);
    let (x0, x1) = (-0.98, 0.98);
    let (z0, z1) = (-3.6, 3.6);
    let y1 = 2.25;
    m.push_quad([x0, 0.0, z1], [x1, 0.0, z1], [x1, y1, z0], [x0, y1, z0]);
    m.push_quad([x1, 0.0, z0], [x0, 0.0, z0], [x0, y1, z0], [x1, y1, z0]);
    m.push_tri([x0, 0.0, z1], [x0, y1, z0], [x0, 0.0, z0]);
    m.push_tri([x1, 0.0, z0], [x1, y1, z0], [x1, 0.0, z1]);
    m.push_quad([x0, 0.0, z0], [x1, 0.0, z0], [x1, 0.0, z1], [x0, 0.0, z1]);
    m.push_bevel_box(-0.92, 0.10, 0.0, 0.08, 0.08, 3.4, 0.02);
    m.push_bevel_box(0.92, 0.10, 0.0, 0.08, 0.08, 3.4, 0.02);
    m
}

fn build_low_barrier() -> MeshData {
    let mut m = MeshData::new(MeshId::LowBarrier);
    for sx in [-0.85_f32, 0.85_f32] {
        m.push_bevel_box(sx, 0.11, 0.0, 0.23, 0.11, 0.30, 0.04);
        m.push_bevel_box(sx, 0.56, 0.0, 0.10, 0.48, 0.13, 0.025);
        m.push_wedge_z(sx, 0.16, 0.54, 0.12, 0.26, 0.06, 0.04, 0.16);
        m.push_wedge_z(sx, 0.16, 0.54, -0.12, -0.26, 0.06, 0.04, 0.16);
        m.push_bevel_box(sx, 1.07, 0.0, 0.08, 0.06, 0.08, 0.02);
    }
    m.push_bevel_box(0.0, 0.80, 0.0, 1.04, 0.26, 0.15, 0.045);
    m.push_bevel_box(0.0, 0.99, 0.12, 0.98, 0.035, 0.04, 0.01);
    m.push_bevel_box(0.0, 0.61, 0.12, 0.98, 0.035, 0.04, 0.01);
    m.push_bevel_box(0.0, 0.36, 0.0, 0.94, 0.08, 0.11, 0.02);
    m
}

fn build_high_barrier() -> MeshData {
    let mut m = MeshData::new(MeshId::HighBarrier);
    for sx in [-0.92_f32, 0.92_f32] {
        m.push_bevel_box(sx, 0.14, 0.0, 0.25, 0.14, 0.34, 0.05);
        m.push_bevel_box(sx, 1.42, 0.0, 0.12, 1.32, 0.15, 0.03);
        m.push_wedge_z(sx, 0.20, 0.88, 0.14, 0.30, 0.07, 0.04, 0.20);
        m.push_wedge_z(sx, 0.20, 0.88, -0.14, -0.30, 0.07, 0.04, 0.20);
        m.push_bevel_box(sx, 2.86, 0.0, 0.09, 0.07, 0.09, 0.02);
    }
    m.push_bevel_box(0.0, 1.98, 0.0, 1.10, 0.72, 0.16, 0.05);
    m.push_bevel_box(0.0, 2.24, 0.13, 1.04, 0.04, 0.04, 0.01);
    m.push_bevel_box(0.0, 1.72, 0.13, 1.04, 0.04, 0.04, 0.01);
    m.push_bevel_box(0.0, 2.74, 0.0, 1.14, 0.10, 0.21, 0.025);
    m
}

fn build_bevel_cube() -> MeshData {
    let mut m = MeshData::new(MeshId::BevelCube);
    m.push_bevel_box(0.0, 0.0, 0.0, 0.48, 0.48, 0.48, 0.075);
    m
}

fn build_capsule_limb() -> MeshData {
    let mut m = MeshData::new(MeshId::CapsuleLimb);
    m.push_smooth_capsule(0.0, 0.0, 0.0, 0.22, 0.34, 18);
    m
}

fn build_hoverboard() -> MeshData {
    let mut m = MeshData::new(MeshId::Hoverboard);
    m.push_bevel_box(0.0, 0.06, 0.0, 0.36, 0.055, 0.88, 0.025);
    m.push_wedge_z(0.0, 0.03, 0.14, 0.84, 1.10, 0.34, 0.20, 0.18);
    m.push_wedge_z(0.0, 0.03, 0.14, -0.84, -1.08, 0.34, 0.22, 0.16);
    m.push_bevel_box(0.0, 0.01, -0.52, 0.20, 0.04, 0.18, 0.015);
    m.push_bevel_box(0.0, 0.01, 0.52, 0.20, 0.04, 0.18, 0.015);
    m
}

fn build_orb() -> MeshData {
    let mut m = MeshData::new(MeshId::Orb);
    m.push_uv_sphere(0.0, 0.0, 0.0, 0.42, 16, 28);
    m
}

fn build_octa_gem() -> MeshData {
    let mut m = MeshData::new(MeshId::OctaGem);
    m.push_prism(8, 0.44, 0.07, 1.0, 0.0);
    m.push_bipyramid(8, 0.44, 0.54, 0.54);
    m
}

fn build_hex_prism_gem() -> MeshData {
    let mut m = MeshData::new(MeshId::HexPrismGem);
    m.push_prism(6, 0.43, 0.26, 0.94, 0.0);
    m.push_bipyramid(6, 0.41, 0.46, 0.46);
    m
}

fn build_cut_diamond() -> MeshData {
    let mut m = MeshData::new(MeshId::CutDiamond);
    m.push_prism(12, 0.46, 0.05, 1.0, 0.0);
    m.push_bipyramid(12, 0.46, 0.28, 0.56);
    m.push_prism(12, 0.30, 0.26, 0.62, 0.0);
    m
}

fn build_prism_teardrop() -> MeshData {
    let mut m = MeshData::new(MeshId::PrismTeardrop);
    m.push_bipyramid(10, 0.40, 0.62, 0.36);
    m.push_prism(10, 0.40, 0.08, 0.94, 0.0);
    m
}

fn build_star_facet() -> MeshData {
    let mut m = MeshData::new(MeshId::StarFacet);
    let pts = 10usize;
    for i in 0..pts {
        let a0 = (i as f32) * TAU / (pts as f32);
        let a1 = ((i + 1) as f32) * TAU / (pts as f32);
        let r0 = if i % 2 == 0 { 0.50 } else { 0.23 };
        let r1 = if (i + 1) % 2 == 0 { 0.50 } else { 0.23 };
        let p0 = [a0.cos() * r0, a0.sin() * r0, 0.0];
        let p1 = [a1.cos() * r1, a1.sin() * r1, 0.0];
        m.push_tri([0.0, 0.0, 0.26], p0, p1);
        m.push_tri([0.0, 0.0, -0.26], p1, p0);
    }
    m
}

fn build_board_frame() -> MeshData {
    let mut m = MeshData::new(MeshId::BoardFrame);
    m.push_bevel_box(0.0, 0.0, -0.35, 4.9, 4.9, 0.25, 0.08);
    m
}

fn build_ring() -> MeshData {
    let mut m = MeshData::new(MeshId::Ring);
    m.push_torus(0.0, 0.0, 0.0, 0.50, 0.11, 32, 14);
    m
}

/// Sculpted low-slung GT supercar facing `+Z`.
fn build_drift_car() -> MeshData {
    let mut m = MeshData::new(MeshId::DriftCar);
    m.push_bevel_box(0.0, 0.24, 0.0, 0.88, 0.18, 1.56, 0.07);
    // Front chin splitter + aerodynamic side winglets.
    m.push_bevel_box(0.0, 0.10, 1.58, 0.88, 0.04, 0.22, 0.015);
    m.push_bevel_box(0.0, 0.28, 0.02, 0.94, 0.05, 1.28, 0.02);
    for sx in [-0.90_f32, 0.90_f32] {
        m.push_bevel_box(sx, 0.14, 1.52, 0.04, 0.09, 0.16, 0.01);
        // Side skirt splitter + wing mirror.
        m.push_bevel_box(sx, 0.09, 0.0, 0.06, 0.035, 0.88, 0.01);
        m.push_bevel_box(sx * 0.82, 0.54, 0.34, 0.10, 0.04, 0.07, 0.015);
    }
    m.push_wedge_z(0.0, 0.28, 0.46, 0.55, 1.66, 0.84, 0.72, 0.24);
    m.push_wedge_z(0.0, 0.30, 0.52, -1.62, -0.58, 0.86, 0.84, 0.48);
    m.push_wedge_z(0.0, 0.42, 0.76, -0.45, 0.65, 0.60, 0.54, 0.50);
    m.push_wedge_z(0.0, 0.42, 0.76, -1.35, -0.45, 0.54, 0.60, 0.76);
    // Streamlined roof pillar buttresses.
    for sx in [-0.52_f32, 0.52_f32] {
        m.push_wedge_z(sx, 0.46, 0.74, -1.20, -0.42, 0.07, 0.05, 0.72);
    }
    // Wide flared wheel arches + cylindrical low-profile wheels & recessed hubs.
    for sx in [-0.78_f32, 0.78_f32] {
        m.push_bevel_box(sx, 0.31, 0.98, 0.18, 0.16, 0.43, 0.05);
        m.push_bevel_box(sx, 0.33, -0.96, 0.20, 0.18, 0.45, 0.05);
    }
    for sx in [-0.86_f32, 0.86_f32] {
        for sz in [-0.96_f32, 0.98_f32] {
            m.push_cyl_x(sx, 0.22, sz, 0.24, 0.13, 14);
        }
    }
    // Rear diffuser vertical strakes + twin exhaust cans + GT wing.
    m.push_bevel_box(0.0, 0.16, -1.58, 0.70, 0.09, 0.12, 0.02);
    for sx in [-0.46_f32, -0.22_f32, 0.22_f32, 0.46_f32] {
        m.push_box(sx, 0.12, -1.67, 0.02, 0.07, 0.07);
    }
    for sx in [-0.34_f32, 0.34_f32] {
        m.push_bevel_box(sx, 0.16, -1.68, 0.07, 0.06, 0.10, 0.02);
    }
    m.push_box(-0.46, 0.62, -1.38, 0.04, 0.18, 0.09);
    m.push_box(0.46, 0.62, -1.38, 0.04, 0.18, 0.09);
    m.push_bevel_box(0.0, 0.80, -1.42, 0.90, 0.035, 0.18, 0.015);
    m
}

/// Sculpted delta-wing space interceptor facing `-Z`.
fn build_starfighter() -> MeshData {
    let mut m = MeshData::new(MeshId::Starfighter);
    m.push_wedge_z(0.0, -0.10, 0.18, -0.35, -1.88, 0.32, 0.06, 0.02);
    m.push_bevel_box(0.0, 0.02, 0.25, 0.34, 0.17, 0.84, 0.06);
    // Elongated horizontal bubble cockpit fairing along Z.
    m.push_wedge_z(0.0, 0.16, 0.36, -0.18, -0.96, 0.20, 0.08, 0.18);
    m.push_wedge_z(0.0, 0.16, 0.36, 0.56, -0.18, 0.12, 0.20, 0.36);
    // Leading-edge strakes & twin sculpted side air-intake nacelles.
    for sx in [-0.46_f32, 0.46_f32] {
        m.push_bevel_box(sx, 0.0, 0.12, 0.15, 0.12, 0.56, 0.04);
        m.push_wedge_z(sx, -0.06, 0.10, -0.42, -1.05, 0.14, 0.05, 0.04);
    }
    // Continuous swept delta-wing airfoils with outward-facing CCW normals.
    for side in [-1.0_f32, 1.0_f32] {
        let mut q = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| {
            if side > 0.0 {
                m.push_quad(a, b, c, d);
            } else {
                m.push_quad(d, c, b, a);
            }
        };
        let (x0, x1) = (side * 0.30, side * 1.28);
        let (rlt, rlb) = ([x0, 0.04, -0.48], [x0, 0.00, -0.48]);
        let (rct, rcb) = ([x0, 0.085, 0.16], [x0, -0.045, 0.16]);
        let (rtt, rtb) = ([x0, 0.035, 0.84], [x0, 0.005, 0.84]);
        let (tlt, tlb) = ([x1, -0.005, 0.36], [x1, -0.035, 0.36]);
        let (tct, tcb) = ([x1, 0.005, 0.62], [x1, -0.045, 0.62]);
        let (ttt, ttb) = ([x1, -0.005, 0.90], [x1, -0.035, 0.90]);
        q(rlt, rct, tct, tlt);
        q(rct, rtt, ttt, tct);
        q(tlb, tcb, rcb, rlb);
        q(tcb, ttb, rtb, rcb);
        q(rlb, rlt, tlt, tlb);
        q(rtt, rtb, ttb, ttt);
        q(tlt, tct, tcb, tlb);
        q(tct, ttt, ttb, tcb);
        m.push_bevel_box(side * 1.30, -0.01, 0.56, 0.075, 0.07, 0.50, 0.02);
    }
    // Twin canted V-tail fins & rear thruster nozzles.
    for sx in [-0.36_f32, 0.36_f32] {
        m.push_wedge_z(sx, 0.14, 0.48, 0.92, 0.34, 0.055, 0.03, 0.22);
        m.push_bevel_box(sx * 0.78, -0.02, 0.96, 0.15, 0.15, 0.24, 0.045);
        m.push_bevel_box(sx * 0.78, -0.02, 1.18, 0.12, 0.12, 0.08, 0.025);
    }
    m
}

/// Sculpted armored sci-fi defense turret facing `+Z`.
fn build_turret() -> MeshData {
    let mut m = MeshData::new(MeshId::Turret);
    m.push_prism(8, 0.56, 0.18, 0.86, 0.0);
    m.push_bevel_box(0.0, 0.26, -0.04, 0.38, 0.18, 0.42, 0.05);
    for sx in [-0.17_f32, 0.17_f32] {
        m.push_bevel_box(sx, 0.26, 0.56, 0.065, 0.065, 0.42, 0.02);
        m.push_box(sx, 0.26, 0.98, 0.08, 0.08, 0.05);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_upload_keeps_header_counts_and_emitted_payload_synchronized() {
        let mut m = MeshData::new(MeshId::Slab);
        m.verts.extend_from_slice(&[1.0; 11]);
        m.indices.extend_from_slice(&[0, 0, 0]);
        let mut out = Vec::new();
        m.encode_upload(&mut out);
        assert_eq!(out.len(), 1 + 1 + 4 + 4 + 32 + 6);
        let vc = u32::from_le_bytes([out[2], out[3], out[4], out[5]]);
        let ic = u32::from_le_bytes([out[6], out[7], out[8], out[9]]);
        assert_eq!(vc, 1);
        assert_eq!(ic, 3);
    }

    #[test]
    fn bevel_cube_top_cap_normals_face_upward() {
        let m = build_bevel_cube();
        let top_tris = m
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| {
                let y0 = m.verts[usize::from(t[0]) * 8 + 1];
                let y1 = m.verts[usize::from(t[1]) * 8 + 1];
                let y2 = m.verts[usize::from(t[2]) * 8 + 1];
                y0 > 0.45
                    && y1 > 0.45
                    && y2 > 0.45
                    && (y0 - y1).abs() < 1e-4
                    && (y1 - y2).abs() < 1e-4
            })
            .collect::<Vec<_>>();
        assert!(!top_tris.is_empty());
        for t in top_tris {
            let ny = m.verts[usize::from(t[0]) * 8 + 4];
            assert!(ny > 0.9, "expected upward top-cap normal, got {ny}");
        }
    }

    #[test]
    fn all_20_meshes_stay_well_inside_init_budget() {
        let all = build_all_meshes();
        assert_eq!(all.len(), 20);
        let mut buf = Vec::new();
        for m in &all {
            assert!(!m.verts.is_empty() && !m.indices.is_empty());
            m.encode_upload(&mut buf);
        }
        assert!(
            buf.len() < 450_000,
            "mesh upload too large: {} B",
            buf.len()
        );
    }

    #[test]
    fn encode_upload_drops_unaligned_trailing_and_oob_triangles() {
        let mut m = MeshData::new(MeshId::Orb);
        m.verts.extend_from_slice(&[0.0; 16]); // 2 vertices (indices 0, 1 valid)
        // Triangle 0 valid; triangle 1 has OOB index 2; trailing 2 indices incomplete.
        m.indices.extend_from_slice(&[0, 1, 0, 0, 1, 2, 0, 1]);
        let mut out = Vec::new();
        m.encode_upload(&mut out);
        let vc = u32::from_le_bytes([out[2], out[3], out[4], out[5]]);
        let ic = u32::from_le_bytes([out[6], out[7], out[8], out[9]]);
        assert_eq!(vc, 2);
        assert_eq!(ic, 3);
        assert_eq!(out.len(), 10 + 2 * 32 + 3 * 2);

        let mut empty = MeshData::new(MeshId::Slab);
        empty.indices.extend_from_slice(&[0, 0, 0]);
        let mut empty_out = Vec::new();
        empty.encode_upload(&mut empty_out);
        let evc = u32::from_le_bytes([empty_out[2], empty_out[3], empty_out[4], empty_out[5]]);
        let eic = u32::from_le_bytes([empty_out[6], empty_out[7], empty_out[8], empty_out[9]]);
        assert_eq!(evc, 0);
        assert_eq!(eic, 0);
    }
}
