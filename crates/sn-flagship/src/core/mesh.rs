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
        self.push_quad(
            [cx - ix, cy - iy, cz + hz],
            [cx + ix, cy - iy, cz + hz],
            [cx + ix, cy + iy, cz + hz],
            [cx - ix, cy + iy, cz + hz],
        );
        self.push_quad(
            [cx + ix, cy - iy, cz - hz],
            [cx - ix, cy - iy, cz - hz],
            [cx - ix, cy + iy, cz - hz],
            [cx + ix, cy + iy, cz - hz],
        );
        self.push_quad(
            [cx + hx, cy - iy, cz + iz],
            [cx + hx, cy - iy, cz - iz],
            [cx + hx, cy + iy, cz - iz],
            [cx + hx, cy + iy, cz + iz],
        );
        self.push_quad(
            [cx - hx, cy - iy, cz - iz],
            [cx - hx, cy - iy, cz + iz],
            [cx - hx, cy + iy, cz + iz],
            [cx - hx, cy + iy, cz - iz],
        );
        self.push_quad(
            [cx - ix, cy + hy, cz + iz],
            [cx + ix, cy + hy, cz + iz],
            [cx + ix, cy + hy, cz - iz],
            [cx - ix, cy + hy, cz - iz],
        );
        self.push_quad(
            [cx - ix, cy - hy, cz - iz],
            [cx + ix, cy - hy, cz - iz],
            [cx + ix, cy - hy, cz + iz],
            [cx - ix, cy - hy, cz + iz],
        );
        self.push_quad(
            [cx + ix, cy - iy, cz + hz],
            [cx + hx, cy - iy, cz + iz],
            [cx + hx, cy + iy, cz + iz],
            [cx + ix, cy + iy, cz + hz],
        );
        self.push_quad(
            [cx + hx, cy - iy, cz - iz],
            [cx + ix, cy - iy, cz - hz],
            [cx + ix, cy + iy, cz - hz],
            [cx + hx, cy + iy, cz - iz],
        );
        self.push_quad(
            [cx - ix, cy - iy, cz - hz],
            [cx - hx, cy - iy, cz - iz],
            [cx - hx, cy + iy, cz - iz],
            [cx - ix, cy + iy, cz - hz],
        );
        self.push_quad(
            [cx - hx, cy - iy, cz + iz],
            [cx - ix, cy - iy, cz + hz],
            [cx - ix, cy + iy, cz + hz],
            [cx - hx, cy + iy, cz + iz],
        );
        self.push_quad(
            [cx - ix, cy + iy, cz + hz],
            [cx + ix, cy + iy, cz + hz],
            [cx + ix, cy + hy, cz + iz],
            [cx - ix, cy + hy, cz + iz],
        );
        self.push_quad(
            [cx + ix, cy + iy, cz - hz],
            [cx - ix, cy + iy, cz - hz],
            [cx - ix, cy + hy, cz - iz],
            [cx + ix, cy + hy, cz - iz],
        );
        self.push_quad(
            [cx + hx, cy + iy, cz + iz],
            [cx + hx, cy + iy, cz - iz],
            [cx + ix, cy + hy, cz - iz],
            [cx + ix, cy + hy, cz + iz],
        );
        self.push_quad(
            [cx - hx, cy + iy, cz - iz],
            [cx - hx, cy + iy, cz + iz],
            [cx - ix, cy + hy, cz + iz],
            [cx - ix, cy + hy, cz - iz],
        );
        self.push_quad(
            [cx + ix, cy - iy, cz + hz],
            [cx - ix, cy - iy, cz + hz],
            [cx - ix, cy - hy, cz + iz],
            [cx + ix, cy - hy, cz + iz],
        );
        self.push_quad(
            [cx - ix, cy - iy, cz - hz],
            [cx + ix, cy - iy, cz - hz],
            [cx + ix, cy - hy, cz - iz],
            [cx - ix, cy - hy, cz - iz],
        );
        self.push_quad(
            [cx + hx, cy - iy, cz - iz],
            [cx + hx, cy - iy, cz + iz],
            [cx + ix, cy - hy, cz + iz],
            [cx + ix, cy - hy, cz - iz],
        );
        self.push_quad(
            [cx - hx, cy - iy, cz + iz],
            [cx - hx, cy - iy, cz - iz],
            [cx - ix, cy - hy, cz - iz],
            [cx - ix, cy - hy, cz + iz],
        );
        for sy in [-1.0_f32, 1.0_f32] {
            let p = [
                [cx + ix, cy + sy * hy, cz + iz],
                [cx + ix, cy + sy * iy, cz + hz],
                [cx + hx, cy + sy * iy, cz + iz],
            ];
            let q = [
                [cx - ix, cy + sy * hy, cz + iz],
                [cx - hx, cy + sy * iy, cz + iz],
                [cx - ix, cy + sy * iy, cz + hz],
            ];
            let r = [
                [cx + ix, cy + sy * hy, cz - iz],
                [cx + hx, cy + sy * iy, cz - iz],
                [cx + ix, cy + sy * iy, cz - hz],
            ];
            let s = [
                [cx - ix, cy + sy * hy, cz - iz],
                [cx - ix, cy + sy * iy, cz - hz],
                [cx - hx, cy + sy * iy, cz - iz],
            ];
            for t in [p, q, r, s] {
                if sy > 0.0 {
                    self.push_tri(t[0], t[1], t[2]);
                } else {
                    self.push_tri(t[0], t[2], t[1]);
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

    pub fn encode_upload(&self, out: &mut Vec<u8>) {
        let vc = (self.verts.len() / 8).min(usize::from(u16::MAX));
        let ic = self.indices.len().min(u32::MAX as usize);
        out.push(CmdOp::UploadMesh as u8);
        out.push(self.id as u8);
        push_u32(out, vc as u32);
        push_u32(out, ic as u32);
        for &v in &self.verts[..vc * 8] {
            push_f32(out, v);
        }
        for &i in &self.indices[..ic] {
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
    m.push_bevel_box(0.0, 0.24, -0.1, 0.94, 0.22, 3.7, 0.05);
    m.push_bevel_box(0.0, 2.34, -0.2, 0.80, 0.10, 3.1, 0.05);
    m.push_bevel_box(0.0, 2.48, -1.75, 0.56, 0.11, 0.70, 0.04);
    m.push_bevel_box(0.0, 2.48, 1.25, 0.56, 0.11, 0.70, 0.04);
    m.push_box(0.0, 2.66, -0.25, 0.62, 0.03, 0.04);
    m.push_box(-0.32, 2.52, -0.25, 0.03, 0.14, 0.04);
    m.push_box(0.32, 2.52, -0.25, 0.03, 0.14, 0.04);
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
    m.push_bevel_box(-0.85, 0.10, 0.0, 0.18, 0.10, 0.24, 0.03);
    m.push_bevel_box(0.85, 0.10, 0.0, 0.18, 0.10, 0.24, 0.03);
    m.push_bevel_box(-0.85, 0.56, 0.0, 0.09, 0.48, 0.12, 0.02);
    m.push_bevel_box(0.85, 0.56, 0.0, 0.09, 0.48, 0.12, 0.02);
    m.push_bevel_box(0.0, 0.80, 0.0, 1.02, 0.24, 0.15, 0.04);
    m.push_bevel_box(0.0, 0.36, 0.0, 0.94, 0.08, 0.11, 0.02);
    m
}

fn build_high_barrier() -> MeshData {
    let mut m = MeshData::new(MeshId::HighBarrier);
    m.push_bevel_box(-0.92, 0.12, 0.0, 0.20, 0.12, 0.26, 0.04);
    m.push_bevel_box(0.92, 0.12, 0.0, 0.20, 0.12, 0.26, 0.04);
    m.push_bevel_box(-0.92, 1.40, 0.0, 0.11, 1.32, 0.14, 0.03);
    m.push_bevel_box(0.92, 1.40, 0.0, 0.11, 1.32, 0.14, 0.03);
    m.push_bevel_box(0.0, 1.98, 0.0, 1.08, 0.72, 0.16, 0.05);
    m.push_bevel_box(0.0, 2.74, 0.0, 1.12, 0.09, 0.20, 0.02);
    m
}

fn build_bevel_cube() -> MeshData {
    let mut m = MeshData::new(MeshId::BevelCube);
    m.push_bevel_box(0.0, 0.0, 0.0, 0.48, 0.48, 0.48, 0.075);
    m
}

fn build_capsule_limb() -> MeshData {
    let mut m = MeshData::new(MeshId::CapsuleLimb);
    m.push_smooth_capsule(0.0, 0.0, 0.0, 0.22, 0.34, 14);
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
    m.push_uv_sphere(0.0, 0.0, 0.0, 0.42, 12, 20);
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
    m.push_torus(0.0, 0.0, 0.0, 0.50, 0.11, 22, 10);
    m
}

/// Sculpted low-slung GT supercar facing `+Z`.
fn build_drift_car() -> MeshData {
    let mut m = MeshData::new(MeshId::DriftCar);
    m.push_bevel_box(0.0, 0.24, 0.0, 0.88, 0.18, 1.56, 0.07);
    m.push_bevel_box(0.0, 0.10, 1.58, 0.84, 0.04, 0.20, 0.015);
    m.push_wedge_z(0.0, 0.28, 0.46, 0.55, 1.66, 0.84, 0.72, 0.24);
    m.push_wedge_z(0.0, 0.30, 0.52, -1.62, -0.58, 0.86, 0.84, 0.48);
    m.push_wedge_z(0.0, 0.42, 0.76, -0.45, 0.65, 0.60, 0.54, 0.50);
    m.push_wedge_z(0.0, 0.42, 0.76, -1.35, -0.45, 0.54, 0.60, 0.76);
    for sx in [-0.78_f32, 0.78_f32] {
        m.push_bevel_box(sx, 0.30, 0.98, 0.17, 0.16, 0.42, 0.05);
        m.push_bevel_box(sx, 0.32, -0.96, 0.19, 0.18, 0.44, 0.05);
    }
    m.push_bevel_box(0.0, 0.16, -1.58, 0.68, 0.09, 0.12, 0.02);
    m.push_box(-0.46, 0.62, -1.38, 0.04, 0.18, 0.09);
    m.push_box(0.46, 0.62, -1.38, 0.04, 0.18, 0.09);
    m.push_bevel_box(0.0, 0.80, -1.42, 0.88, 0.035, 0.18, 0.015);
    m
}

/// Sculpted delta-wing space interceptor facing `-Z`.
fn build_starfighter() -> MeshData {
    let mut m = MeshData::new(MeshId::Starfighter);
    m.push_wedge_z(0.0, -0.10, 0.16, -0.4, -1.75, 0.30, 0.07, 0.03);
    m.push_bevel_box(0.0, 0.02, 0.25, 0.32, 0.16, 0.82, 0.06);
    m.push_quad(
        [-0.26, 0.02, -0.45],
        [-1.32, -0.06, 0.72],
        [-1.20, 0.02, 0.88],
        [-0.26, 0.06, 0.85],
    );
    m.push_quad(
        [-1.32, -0.06, 0.72],
        [-0.26, -0.04, -0.45],
        [-0.26, -0.06, 0.85],
        [-1.20, -0.04, 0.88],
    );
    m.push_quad(
        [1.32, -0.06, 0.72],
        [0.26, 0.02, -0.45],
        [0.26, 0.06, 0.85],
        [1.20, 0.02, 0.88],
    );
    m.push_quad(
        [0.26, -0.04, -0.45],
        [1.32, -0.06, 0.72],
        [1.20, -0.04, 0.88],
        [0.26, -0.06, 0.85],
    );
    for sx in [-1.26_f32, 1.26_f32] {
        m.push_bevel_box(sx, 0.0, 0.56, 0.07, 0.07, 0.48, 0.02);
    }
    for sx in [-0.34_f32, 0.34_f32] {
        m.push_bevel_box(sx, 0.28, 0.72, 0.04, 0.24, 0.30, 0.015);
        m.push_smooth_capsule(sx * 0.76, -0.02, 0.88, 0.14, 0.16, 10);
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
}
