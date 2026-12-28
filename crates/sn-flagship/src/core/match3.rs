//! Complete MVF 8x8/9x9 tactile glass-physics Match-3 board simulation.

use crate::core::math::{SplitMix64, Vec3};
use crate::core::protocol::{
    AudioCue, IN_STAGE_NEXT, IN_SWAP, InputState, MeshId, OPT_CVD_SAFE, OPT_REDUCED_MOTION,
    OPT_RESTART,
};
use crate::core::scene::{
    HudSnapshot, MAT_BRUSHED_STEEL, MAT_CARBON, MAT_CHROME, MAT_ENERGY, ParticleDraw, SceneFrame,
    ShockRing, pack_header_flags, push_ring, step_rings,
};
use crate::core::sim::{FlagshipGame, Match3Mutator, WorldPack};
use core::f32::consts::FRAC_PI_2;

pub const MAX_GRID: usize = 9;
pub const GEM_MESHES: [MeshId; 6] = [
    MeshId::OctaGem,
    MeshId::HexPrismGem,
    MeshId::CutDiamond,
    MeshId::PrismTeardrop,
    MeshId::BevelCube,
    MeshId::StarFacet,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialKind {
    None,
    StripeH,
    StripeV,
    Wrapped,
    PrismBomb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub color: u8,
    pub special: SpecialKind,
    pub sealed: bool,
    pub tainted: bool,
    /// Shulni `crucible` heavy alloy ingot that drops to the bottom row for extraction.
    pub ingot: bool,
    /// Prangri `prism` chromatic mirror cell that refracts a perpendicular cross-beam.
    pub mirror: bool,
}

/// Pure-Rust Match-3 simulation supporting 8x8 and 9x9 grids with full combo matrix.
pub struct Match3Game<W: WorldPack> {
    pub world: W,
    pub size: usize,
    pub utc_day: u32,
    pub stage: u8,
    pub rng: SplitMix64,
    pub grid: Vec<Option<Cell>>,
    pub drop_y: Vec<f32>,
    pub sel_cell: Option<(usize, usize)>,
    pub score: i64,
    pub moves_left: i32,
    pub target_score: i64,
    pub seals_left: i32,
    pub ingots_left: i32,
    pub conveyor_row: Option<usize>,
    pub mirror_beams_fired: u32,
    pub beam_flash: Vec<(usize, usize, f32)>,
    pub cascade_mult: i32,
    pub cvd_safe: bool,
    pub reduced_motion: bool,
    pub time_s: f32,
    pub game_over: bool,
    pub victory: bool,
    pub last_actions: u32,
    pub invalid_shake_t: f32,
    pub flash_t: f32,
    pub caption: &'static str,
    pub particles: Vec<(Vec3, Vec3, f32, [f32; 3])>,
    pub rings: Vec<ShockRing>,
}

impl<W: WorldPack> Match3Game<W> {
    pub fn new(world: W, utc_day: u32, stage: u8, options: u32) -> Self {
        let size = world.match3_grid_size().clamp(8, MAX_GRID);
        let clamped_stage = stage.min(11);
        let seed = (u64::from(utc_day)).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(clamped_stage) * 0xBF58_476D_1CE4_E5B9)
            ^ 0x0056_4155_4C54;
        let mut g = Self {
            world,
            size,
            utc_day,
            stage: clamped_stage,
            rng: SplitMix64::new(seed),
            grid: vec![None; size * size],
            drop_y: vec![0.0; size * size],
            sel_cell: None,
            score: 0,
            moves_left: 18 + i32::from(clamped_stage % 4) * 2,
            target_score: 2_000 + i64::from(clamped_stage) * 650,
            seals_left: 0,
            ingots_left: 0,
            conveyor_row: None,
            mirror_beams_fired: 0,
            beam_flash: Vec::with_capacity(8),
            cascade_mult: 1,
            cvd_safe: options & OPT_CVD_SAFE != 0,
            reduced_motion: options & OPT_REDUCED_MOTION != 0,
            time_s: 0.0,
            game_over: false,
            victory: false,
            last_actions: 0,
            invalid_shake_t: 0.0,
            flash_t: 0.0,
            caption: world.match3_caption_start(),
            particles: Vec::with_capacity(96),
            rings: Vec::with_capacity(16),
        };
        g.populate_initial();
        g.place_stage_features();
        if !g.has_valid_move() {
            g.reshuffle();
        }
        g
    }

    #[inline]
    pub fn idx(&self, r: usize, c: usize) -> usize {
        r * self.size + c
    }

    fn populate_initial(&mut self) {
        let n = self.size;
        for r in 0..n {
            for c in 0..n {
                let mut color = self.rng.next_range(6) as u8;
                // Avoid accidental initial 3-in-a-row runs.
                for _ in 0..12 {
                    let h_match = c >= 2
                        && self.grid[self.idx(r, c - 1)].is_some_and(|x| x.color == color)
                        && self.grid[self.idx(r, c - 2)].is_some_and(|x| x.color == color);
                    let v_match = r >= 2
                        && self.grid[self.idx(r - 1, c)].is_some_and(|x| x.color == color)
                        && self.grid[self.idx(r - 2, c)].is_some_and(|x| x.color == color);
                    if !h_match && !v_match {
                        break;
                    }
                    color = (color + 1) % 6;
                }
                let id = self.idx(r, c);
                self.grid[id] = Some(Cell {
                    color,
                    special: SpecialKind::None,
                    sealed: false,
                    tainted: false,
                    ingot: false,
                    mirror: false,
                });
            }
        }
    }

    fn place_stage_features(&mut self) {
        let st = usize::from(self.stage);
        let mutator = self.world.match3_mutator();
        let cap = match mutator {
            Match3Mutator::ContainmentTaint => 8,
            Match3Mutator::MirrorBeams => 4,
            Match3Mutator::ConveyorIngot => 0,
        };
        if cap > 0 {
            for s in 0..(2 + st / 2).min(cap) {
                let id = self.idx(
                    2 + (s % (self.size - 4)),
                    1 + ((s * 3 + st) % (self.size - 2)),
                );
                if let Some(cell) = self.grid[id].as_mut() {
                    cell.sealed = true;
                }
            }
        }
        match mutator {
            Match3Mutator::ContainmentTaint => {
                let id = self.idx(self.size - 2, self.size / 2);
                if let Some(cell) = self.grid[id].as_mut() {
                    cell.tainted = true;
                }
            }
            Match3Mutator::ConveyorIngot => {
                let conv = self.size / 2;
                self.conveyor_row = Some(conv);
                for i in 0..(2 + (st / 3).min(2)) {
                    let id = self.idx(i % 2, (1 + i * 2 + st) % self.size);
                    if let Some(cell) = self.grid[id].as_mut() {
                        cell.ingot = true;
                        cell.sealed = false;
                        cell.special = SpecialKind::None;
                    }
                }
                for s in 0..(1 + (st / 3).min(3)) {
                    let mut r = 2 + (s % (self.size - 3));
                    if r == conv {
                        r = (r + 1).min(self.size - 2);
                    }
                    let id = self.idx(r, (1 + s * 3) % self.size);
                    if let Some(cell) = self.grid[id].as_mut()
                        && !cell.ingot
                    {
                        cell.sealed = true;
                    }
                }
            }
            Match3Mutator::MirrorBeams => {
                for m in 0..(3 + st % 3) {
                    let id = self.idx(
                        1 + ((m * 2 + 1) % (self.size - 2)),
                        1 + ((m * 3 + 2) % (self.size - 2)),
                    );
                    if let Some(cell) = self.grid[id].as_mut() {
                        cell.mirror = true;
                        cell.sealed = false;
                    }
                }
            }
        }
        self.recount_seals();
    }

    fn recount_seals(&mut self) {
        self.seals_left = self.grid.iter().flatten().filter(|c| c.sealed).count() as i32;
        self.ingots_left = self.grid.iter().flatten().filter(|c| c.ingot).count() as i32;
    }

    fn emit_burst(&mut self, r: usize, c: usize, color: [f32; 3], count: usize) {
        let x = (c as f32 - (self.size as f32 - 1.0) * 0.5) * 1.08;
        let y = ((self.size as f32 - 1.0) * 0.5 - r as f32) * 1.08;
        for _ in 0..count {
            let vx = (self.rng.next_f32() - 0.5) * 5.2;
            let vy = 1.0 + (self.rng.next_f32() - 0.3) * 4.5;
            let vz = 1.2 + self.rng.next_f32() * 3.0;
            self.particles
                .push((Vec3::new(x, y, 0.35), Vec3::new(vx, vy, vz), 0.45, color));
        }
        push_ring(
            &mut self.rings,
            [x, y, 0.36],
            color,
            16,
            self.reduced_motion,
        );
    }

    /// Execute a player swap request; returns `true` if the move was valid and resolved.
    pub fn try_swap(
        &mut self,
        r0: usize,
        c0: usize,
        r1: usize,
        c1: usize,
        audio: &mut Vec<u8>,
    ) -> bool {
        if self.game_over
            || self.victory
            || r0 >= self.size
            || c0 >= self.size
            || r1 >= self.size
            || c1 >= self.size
        {
            return false;
        }
        let manhattan = r0.abs_diff(r1) + c0.abs_diff(c1);
        if manhattan != 1 {
            return false;
        }
        let i0 = self.idx(r0, c0);
        let i1 = self.idx(r1, c1);
        let (Some(a), Some(b)) = (self.grid[i0], self.grid[i1]) else {
            return false;
        };
        if a.sealed || b.sealed {
            self.invalid_shake_t = 0.22;
            self.caption = "Cell is sealed. Match adjacent gems to break the lock.";
            audio.push(AudioCue::GemReject as u8);
            return false;
        }

        // Check combo-on-combo between two special gems immediately.
        if a.special != SpecialKind::None && b.special != SpecialKind::None {
            self.moves_left -= 1;
            self.resolve_special_combo((r0, c0), a.special, (r1, c1), b.special, audio);
            self.apply_gravity_and_refill();
            self.resolve_cascades(audio);
            self.finish_turn();
            return true;
        }
        // Check Prism Bomb paired with any regular gem.
        if a.special == SpecialKind::PrismBomb || b.special == SpecialKind::PrismBomb {
            let target_color = if a.special == SpecialKind::PrismBomb {
                b.color
            } else {
                a.color
            };
            self.grid[i0] = None;
            self.grid[i1] = None;
            self.moves_left -= 1;
            self.clear_color(target_color, audio);
            self.apply_gravity_and_refill();
            self.resolve_cascades(audio);
            self.finish_turn();
            return true;
        }

        self.grid.swap(i0, i1);
        let matches = self.find_match_groups();
        if matches.is_empty() {
            self.grid.swap(i0, i1);
            self.invalid_shake_t = 0.24;
            self.caption = "No match formed. Swap snapped back.";
            audio.push(AudioCue::GemReject as u8);
            return false;
        }

        self.moves_left -= 1;
        self.cascade_mult = 1;
        audio.push(AudioCue::GemSwap as u8);
        self.clear_groups(&matches, Some((r1, c1)), audio);
        self.apply_gravity_and_refill();
        self.resolve_cascades(audio);
        self.finish_turn();
        true
    }

    fn resolve_special_combo(
        &mut self,
        a: (usize, usize),
        sa: SpecialKind,
        b: (usize, usize),
        sb: SpecialKind,
        audio: &mut Vec<u8>,
    ) {
        let (r0, c0) = a;
        let (r1, c1) = b;
        let mut to_clear = Vec::new();
        match (sa, sb) {
            (SpecialKind::PrismBomb, SpecialKind::PrismBomb) => {
                // Full board clear.
                for r in 0..self.size {
                    for c in 0..self.size {
                        to_clear.push((r, c));
                    }
                }
                self.caption = "Prism Supernova! Entire vault purged.";
            }
            (SpecialKind::PrismBomb, other) | (other, SpecialKind::PrismBomb) => {
                // Convert every cell of random dominant color into `other` and clear its line/area.
                let color = self.rng.next_range(6) as u8;
                for r in 0..self.size {
                    for c in 0..self.size {
                        if self.grid[self.idx(r, c)].is_some_and(|x| x.color == color) {
                            match other {
                                SpecialKind::Wrapped => {
                                    for dr in -1isize..=1 {
                                        for dc in -1isize..=1 {
                                            let nr = (r as isize + dr)
                                                .clamp(0, self.size as isize - 1)
                                                as usize;
                                            let nc = (c as isize + dc)
                                                .clamp(0, self.size as isize - 1)
                                                as usize;
                                            to_clear.push((nr, nc));
                                        }
                                    }
                                }
                                _ => {
                                    for k in 0..self.size {
                                        to_clear.push((r, k));
                                        to_clear.push((k, c));
                                    }
                                }
                            }
                        }
                    }
                }
                self.caption = "Prism Cascade combo triggered!";
            }
            (SpecialKind::Wrapped, SpecialKind::Wrapped) => {
                for dr in -2isize..=2 {
                    for dc in -2isize..=2 {
                        let nr = (r1 as isize + dr).clamp(0, self.size as isize - 1) as usize;
                        let nc = (c1 as isize + dc).clamp(0, self.size as isize - 1) as usize;
                        to_clear.push((nr, nc));
                    }
                }
                self.caption = "Dual Wrapped Blast cleared 5x5 vault zone.";
            }
            (SpecialKind::Wrapped, _) | (_, SpecialKind::Wrapped) => {
                for off in -1isize..=1 {
                    let rr = (r1 as isize + off).clamp(0, self.size as isize - 1) as usize;
                    let cc = (c1 as isize + off).clamp(0, self.size as isize - 1) as usize;
                    for k in 0..self.size {
                        to_clear.push((rr, k));
                        to_clear.push((k, cc));
                    }
                }
                self.caption = "Wrapped Cross-Line purged three rows and columns.";
            }
            _ => {
                // Striped + Striped: full row + full column cross.
                for k in 0..self.size {
                    to_clear.push((r1, k));
                    to_clear.push((k, c1));
                }
                self.caption = "Cross-Beam combo cleared row and column.";
            }
        }
        to_clear.push((r0, c0));
        to_clear.push((r1, c1));
        self.clear_coords(&to_clear, audio);
        self.flash_t = 0.25;
        audio.push(AudioCue::SpecialBlast as u8);
    }

    fn clear_color(&mut self, color: u8, audio: &mut Vec<u8>) {
        let mut coords = Vec::new();
        for r in 0..self.size {
            for c in 0..self.size {
                if self.grid[self.idx(r, c)].is_some_and(|x| x.color == color) {
                    coords.push((r, c));
                }
            }
        }
        self.clear_coords(&coords, audio);
        self.flash_t = 0.22;
        audio.push(AudioCue::SpecialBlast as u8);
    }

    fn clear_coords(&mut self, coords: &[(usize, usize)], audio: &mut Vec<u8>) {
        let palette = self.world.match3_gem_palette(self.cvd_safe);
        let is_mirrors = self.world.match3_mutator() == Match3Mutator::MirrorBeams;
        let mut queue: Vec<(usize, usize)> = coords.to_vec();
        if is_mirrors && coords.len() >= 4 {
            for &(r, c) in coords {
                for (dr, dc) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                    let nr = r as isize + dr;
                    let nc = c as isize + dc;
                    if nr >= 0 && nr < self.size as isize && nc >= 0 && nc < self.size as isize {
                        let nid = self.idx(nr as usize, nc as usize);
                        if self.grid[nid].is_some_and(|x| x.mirror) {
                            queue.push((nr as usize, nc as usize));
                        }
                    }
                }
            }
        }
        let mut fired: Vec<(usize, usize)> = Vec::new();
        let mut cleared = 0i64;
        let mut qi = 0usize;
        while qi < queue.len() {
            let (r, c) = queue[qi];
            qi += 1;
            let id = self.idx(r, c);
            if let Some(cell) = self.grid[id].take() {
                if cell.ingot {
                    // Ingots cannot be destroyed by matches; keep intact so gravity extracts them.
                    self.grid[id] = Some(cell);
                    continue;
                }
                cleared += 1;
                let rgb = palette[usize::from(cell.color.min(5))];
                self.emit_burst(r, c, rgb, 3);
                // Unlock adjacent containment seals.
                for (dr, dc) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                    let nr = r as isize + dr;
                    let nc = c as isize + dc;
                    if nr >= 0 && nr < self.size as isize && nc >= 0 && nc < self.size as isize {
                        let nid = self.idx(nr as usize, nc as usize);
                        if let Some(adj) = self.grid[nid].as_mut() {
                            adj.sealed = false;
                        }
                    }
                }
                if is_mirrors && cell.mirror && !fired.contains(&(r, c)) {
                    fired.push((r, c));
                    self.beam_flash.push((r, c, 0.38));
                    self.mirror_beams_fired += 1;
                    self.score += 180;
                    self.emit_burst(r, c, [0.36, 0.94, 1.0], 6);
                    self.caption = "Chromatic mirror split! Cross-beam refracted.";
                    for k in 0..self.size {
                        queue.push((r, k));
                        queue.push((k, c));
                    }
                }
            }
        }
        if cleared > 0 {
            self.score += cleared * 60 * i64::from(self.cascade_mult);
            audio.push(AudioCue::GemMatch as u8);
        }
    }

    fn find_match_groups(&self) -> Vec<Vec<(usize, usize)>> {
        let n = self.size;
        let mut groups = Vec::new();
        // Horizontal runs (skip inert ingots).
        for r in 0..n {
            let mut c = 0;
            while c < n {
                let Some(start) = self.grid[self.idx(r, c)].filter(|x| !x.ingot) else {
                    c += 1;
                    continue;
                };
                let mut end = c + 1;
                while end < n
                    && self.grid[self.idx(r, end)]
                        .is_some_and(|x| !x.ingot && x.color == start.color)
                {
                    end += 1;
                }
                if end - c >= 3 {
                    groups.push((c..end).map(|cc| (r, cc)).collect());
                }
                c = end;
            }
        }
        // Vertical runs (skip inert ingots).
        for c in 0..n {
            let mut r = 0;
            while r < n {
                let Some(start) = self.grid[self.idx(r, c)].filter(|x| !x.ingot) else {
                    r += 1;
                    continue;
                };
                let mut end = r + 1;
                while end < n
                    && self.grid[self.idx(end, c)]
                        .is_some_and(|x| !x.ingot && x.color == start.color)
                {
                    end += 1;
                }
                if end - r >= 3 {
                    groups.push((r..end).map(|rr| (rr, c)).collect());
                }
                r = end;
            }
        }
        groups
    }

    fn clear_groups(
        &mut self,
        groups: &[Vec<(usize, usize)>],
        pivot: Option<(usize, usize)>,
        audio: &mut Vec<u8>,
    ) {
        let mut all_coords = Vec::new();
        let mut spawn_special: Option<(usize, usize, u8, SpecialKind)> = None;
        for g in groups {
            if let Some(&(r0, c0)) = g.first()
                && let Some(cell) = self.grid[self.idx(r0, c0)]
            {
                let horiz = g.iter().all(|&(r, _)| r == r0);
                let sp = if g.len() >= 5 {
                    SpecialKind::PrismBomb
                } else if g.len() == 4 {
                    if horiz {
                        SpecialKind::StripeV
                    } else {
                        SpecialKind::StripeH
                    }
                } else {
                    SpecialKind::None
                };
                if sp != SpecialKind::None {
                    let spot = pivot.filter(|p| g.contains(p)).unwrap_or((r0, c0));
                    spawn_special = Some((spot.0, spot.1, cell.color, sp));
                }
            }
            all_coords.extend_from_slice(g);
        }
        // Detect L/T intersection for Wrapped special.
        if spawn_special.is_none() && groups.len() >= 2 {
            for i in 0..groups.len() {
                for j in (i + 1)..groups.len() {
                    if let Some(&inter) = groups[i].iter().find(|p| groups[j].contains(p))
                        && let Some(cell) = self.grid[self.idx(inter.0, inter.1)]
                    {
                        spawn_special = Some((inter.0, inter.1, cell.color, SpecialKind::Wrapped));
                    }
                }
            }
        }
        self.clear_coords(&all_coords, audio);
        if let Some((sr, sc, col, kind)) = spawn_special {
            let id = self.idx(sr, sc);
            self.grid[id] = Some(Cell {
                color: col,
                special: kind,
                sealed: false,
                tainted: false,
                ingot: false,
                mirror: false,
            });
            self.caption = match kind {
                SpecialKind::PrismBomb => "Prism Bomb forged! Match 5 reward.",
                SpecialKind::Wrapped => "Wrapped Core forged! L/T match reward.",
                _ => "Line Beam forged! Match 4 reward.",
            };
        }
    }

    fn extract_bottom_ingots(&mut self, audio: &mut Vec<u8>) -> bool {
        if self.world.match3_mutator() != Match3Mutator::ConveyorIngot {
            return false;
        }
        let n = self.size;
        let mut extracted = false;
        for c in 0..n {
            let id = self.idx(n - 1, c);
            if self.grid[id].is_some_and(|x| x.ingot) {
                self.grid[id] = None;
                self.score += 450;
                self.emit_burst(n - 1, c, [0.98, 0.78, 0.22], 8);
                audio.push(AudioCue::StageClear as u8);
                self.caption = "Alloy ingot extracted! Conveyor advancing.";
                extracted = true;
            }
        }
        if extracted {
            self.recount_seals();
        }
        extracted
    }

    pub fn advance_conveyor_row(&mut self, audio: &mut Vec<u8>) {
        let Some(row) = self.conveyor_row else {
            return;
        };
        let n = self.size;
        let last = self.grid[self.idx(row, n - 1)];
        for c in (1..n).rev() {
            let src = self.idx(row, c - 1);
            let dst = self.idx(row, c);
            if self.grid[src].is_none_or(|x| !x.sealed) && self.grid[dst].is_none_or(|x| !x.sealed)
            {
                self.grid[dst] = self.grid[src];
            }
        }
        let first = self.idx(row, 0);
        if self.grid[first].is_none_or(|x| !x.sealed) && last.is_none_or(|x| !x.sealed) {
            self.grid[first] = last;
        }
        self.resolve_cascades(audio);
    }

    pub fn apply_gravity_and_refill(&mut self) {
        let n = self.size;
        let mut dummy_audio = Vec::new();
        for _ in 0..n {
            for c in 0..n {
                let mut write_r = n as isize - 1;
                for r in (0..n).rev() {
                    let src = r * n + c;
                    if let Some(cell) = self.grid[src] {
                        let prev_dy = self.drop_y[src];
                        self.grid[src] = None;
                        self.drop_y[src] = 0.0;
                        let dst_r = write_r as usize;
                        let dst = dst_r * n + c;
                        self.grid[dst] = Some(cell);
                        self.drop_y[dst] = if dst_r > r {
                            ((dst_r - r) as f32 * 1.08).max(prev_dy)
                        } else {
                            prev_dy
                        };
                        write_r -= 1;
                    }
                }
                let mut spawn_count = 0usize;
                while write_r >= 0 {
                    spawn_count += 1;
                    let id = self.idx(write_r as usize, c);
                    self.grid[id] = Some(Cell {
                        color: self.rng.next_range(6) as u8,
                        special: SpecialKind::None,
                        sealed: false,
                        tainted: false,
                        ingot: false,
                        mirror: false,
                    });
                    self.drop_y[id] = (spawn_count as f32 + 0.6) * 1.08;
                    write_r -= 1;
                }
            }
            if !self.extract_bottom_ingots(&mut dummy_audio) {
                break;
            }
        }
    }

    fn resolve_cascades(&mut self, audio: &mut Vec<u8>) {
        for _ in 0..10 {
            let groups = self.find_match_groups();
            if groups.is_empty() {
                break;
            }
            self.cascade_mult = (self.cascade_mult + 1).min(8);
            audio.push(AudioCue::Cascade as u8);
            self.clear_groups(&groups, None, audio);
            self.apply_gravity_and_refill();
        }
    }

    fn finish_turn(&mut self) {
        let mut conv_audio = Vec::new();
        if self.world.match3_mutator() == Match3Mutator::ConveyorIngot {
            self.advance_conveyor_row(&mut conv_audio);
        }
        self.recount_seals();
        if self.score >= self.target_score && self.seals_left == 0 && self.ingots_left == 0 {
            self.victory = true;
            self.caption = "Vault cleared! Press Next Stage or Copy Share Card.";
            return;
        }
        if self.moves_left <= 0 {
            self.game_over = true;
            self.caption = "Out of moves. Press R to retry daily board.";
            return;
        }
        // Slowly spread taint only in ContainmentTaint biome.
        if self.world.match3_mutator() == Match3Mutator::ContainmentTaint
            && self.moves_left % 4 == 0
            && let Some(pos) = self.grid.iter().position(|c| c.is_some_and(|x| x.tainted))
        {
            let r = pos / self.size;
            let c = pos % self.size;
            if c + 1 < self.size {
                let nid = self.idx(r, c + 1);
                if let Some(next) = self.grid[nid].as_mut()
                    && !next.sealed
                {
                    next.tainted = true;
                }
            }
        }
        if !self.has_valid_move() {
            self.reshuffle();
            self.caption = "No valid moves found. Board auto-reshuffled.";
        }
    }

    pub fn has_valid_move(&mut self) -> bool {
        let n = self.size;
        for r in 0..n {
            for c in 0..n {
                for (nr, nc) in [(r, c + 1), (r + 1, c)] {
                    if nr >= n || nc >= n {
                        continue;
                    }
                    let i0 = self.idx(r, c);
                    let i1 = self.idx(nr, nc);
                    let (Some(a), Some(b)) = (self.grid[i0], self.grid[i1]) else {
                        continue;
                    };
                    if a.sealed || b.sealed {
                        continue;
                    }
                    if a.special == SpecialKind::PrismBomb
                        || b.special == SpecialKind::PrismBomb
                        || (a.special != SpecialKind::None && b.special != SpecialKind::None)
                    {
                        return true;
                    }
                    self.grid.swap(i0, i1);
                    let ok = !self.find_match_groups().is_empty();
                    self.grid.swap(i0, i1);
                    if ok {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn reshuffle(&mut self) {
        let n = self.grid.len();
        for i in (1..n).rev() {
            let j = self.rng.next_range(i + 1);
            if self.grid[i].is_some_and(|c| !c.sealed) && self.grid[j].is_some_and(|c| !c.sealed) {
                self.grid.swap(i, j);
            }
        }
    }
}

impl<W: WorldPack> FlagshipGame for Match3Game<W> {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>) {
        self.cvd_safe = input.options & OPT_CVD_SAFE != 0;
        self.reduced_motion = input.options & OPT_REDUCED_MOTION != 0;
        self.time_s += dt_s;
        self.invalid_shake_t = (self.invalid_shake_t - dt_s).max(0.0);
        self.flash_t = (self.flash_t - dt_s).max(0.0);
        if input.options & OPT_RESTART != 0 {
            *self = Self::new(self.world, self.utc_day, self.stage, input.options);
            return;
        }
        let rising = input.actions & !self.last_actions;
        self.last_actions = input.actions;
        if rising & IN_STAGE_NEXT != 0 && self.victory {
            *self = Self::new(
                self.world,
                self.utc_day,
                (self.stage + 1) % 12,
                input.options,
            );
            audio.push(AudioCue::StageClear as u8);
            return;
        }
        if rising & IN_SWAP != 0 {
            self.try_swap(
                usize::from(input.from_row),
                usize::from(input.from_col),
                usize::from(input.to_row),
                usize::from(input.to_col),
                audio,
            );
        }
        self.sel_cell =
            if usize::from(input.sel_row) < self.size && usize::from(input.sel_col) < self.size {
                Some((usize::from(input.sel_row), usize::from(input.sel_col)))
            } else {
                None
            };
        let decay = 1.0 - (dt_s * 14.0).min(0.85);
        for dy in &mut self.drop_y {
            if self.reduced_motion || *dy < 0.01 {
                *dy = 0.0;
            } else {
                *dy *= decay;
                if *dy < 0.01 {
                    *dy = 0.0;
                }
            }
        }
        for p in &mut self.particles {
            p.0 = p.0.add(p.1.scale(dt_s));
            p.1.y -= 9.8 * dt_s;
            p.2 -= dt_s;
        }
        self.particles.retain(|p| p.2 > 0.0);
        for bf in &mut self.beam_flash {
            bf.2 -= dt_s;
        }
        self.beam_flash.retain(|bf| bf.2 > 0.0);
        step_rings(&mut self.rings, dt_s, 0.38);
    }

    fn build_scene(&self, frame: &mut SceneFrame) {
        let shake = if self.reduced_motion || self.invalid_shake_t <= 0.0 {
            0.0
        } else {
            (self.time_s * 60.0).sin() * self.invalid_shake_t * 0.35
        };
        frame.setup_top(self.time_s, 2.0, [shake, 0.35, 11.4], [0.0, 0.0, 0.0], 0.96);
        frame.set_env(
            [0.04, 0.05, 0.09],
            0.006,
            [1.0, 0.96, 0.92],
            [-0.35, 0.72, 0.60],
            0.0,
        );
        frame.push_light([0.0, 2.5, 4.5], 14.0, [0.85, 0.92, 1.0], 1.5);
        if let Some(&(br, bc, _)) = self.beam_flash.first() {
            let half = (self.size as f32 - 1.0) * 0.5;
            frame.push_light(
                [(bc as f32 - half) * 1.08, (half - br as f32) * 1.08, 1.2],
                12.0,
                [0.28, 0.96, 1.0],
                2.8,
            );
        } else if let Some((sr, sc)) = self.sel_cell {
            let half = (self.size as f32 - 1.0) * 0.5;
            frame.push_light(
                [(sc as f32 - half) * 1.08, (half - sr as f32) * 1.08, 1.5],
                6.5,
                [0.98, 0.88, 0.48],
                1.35,
            );
        }
        frame.set_fx(self.reduced_motion, self.flash_t, true);
        let lpos = frame.light_dir.scale(18.0);
        frame.ortho_light(
            [-7.0, 7.0, -7.0, 7.0, 2.0, 40.0],
            lpos.to_array(),
            [0.0, 0.0, 0.0],
        );

        frame.mat_trs(
            MeshId::BoardFrame,
            [0.0, 0.0, -0.4],
            [1.0, 1.0, 1.0],
            self.world.match3_board_color(),
            0.02,
            MAT_CARBON,
        );

        let palette = self.world.match3_gem_palette(self.cvd_safe);
        let seal_col = self.world.match3_seal_color();
        let taint_col = self.world.match3_taint_color();
        let half = (self.size as f32 - 1.0) * 0.5;
        let edge = half * 1.08 + 0.68;
        for sx in [-1.0_f32, 1.0_f32] {
            for sy in [-1.0_f32, 1.0_f32] {
                frame.mat_trs(
                    MeshId::BevelCube,
                    [sx * edge, sy * edge, -0.10],
                    [0.42, 0.42, 0.32],
                    [0.76, 0.82, 0.92],
                    0.18,
                    MAT_CHROME,
                );
                frame.mat_trs(
                    MeshId::BevelCube,
                    [sx * edge, sy * edge, 0.08],
                    [0.18; 3],
                    [0.28, 0.94, 1.0],
                    1.35,
                    MAT_ENERGY,
                );
            }
        }
        if let Some(conv) = self.conveyor_row {
            let cy = (half - conv as f32) * 1.08;
            frame.trs(
                MeshId::BevelCube,
                [0.0, cy, -0.22],
                [self.size as f32 * 1.10, 0.22, 0.14],
                [0.92, 0.68, 0.20],
                0.72,
            );
        }
        for r in 0..self.size {
            for c in 0..self.size {
                let x = (c as f32 - half) * 1.08;
                let y = (half - r as f32) * 1.08;
                frame.mat_trs(
                    MeshId::BevelCube,
                    [x, y, -0.28],
                    [0.92, 0.92, 0.14],
                    [0.09, 0.11, 0.16],
                    0.0,
                    MAT_BRUSHED_STEEL,
                );
                if self.sel_cell == Some((r, c)) {
                    let pulse = if self.reduced_motion {
                        1.0
                    } else {
                        1.0 + (self.time_s * 8.0).sin() * 0.04
                    };
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [x, y, -0.06],
                        [1.06 * pulse, 1.06 * pulse, 0.12],
                        [0.98, 0.88, 0.36],
                        1.65,
                        MAT_ENERGY,
                    );
                    frame.particles.push(ParticleDraw::ring(
                        Vec3::new(x, y, 0.14),
                        0.72 * pulse,
                        [1.0, 0.92, 0.42],
                        1.75,
                    ));
                }
                let id = self.idx(r, c);
                let dy = self.drop_y[id];
                let Some(cell) = self.grid[id] else {
                    continue;
                };
                if cell.sealed {
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [x, y, 0.02],
                        [1.02, 1.02, 0.30],
                        seal_col,
                        0.35,
                        MAT_CHROME,
                    );
                }
                if cell.tainted {
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [x, y, -0.14],
                        [1.0, 1.0, 0.24],
                        taint_col,
                        0.68 + (self.time_s * 5.0).sin() * 0.16,
                        MAT_ENERGY,
                    );
                }
                if cell.mirror {
                    frame.mat_trrs(
                        MeshId::BevelCube,
                        [x, y, -0.02],
                        [0.0, 0.0, core::f32::consts::FRAC_PI_4],
                        [0.84, 0.84, 0.16],
                        [0.40, 0.94, 1.0],
                        0.95,
                        MAT_CHROME,
                    );
                }
                if cell.ingot {
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [x, y + dy, 0.16],
                        [0.84, 0.62, 0.42],
                        [1.0, 0.80, 0.24],
                        0.55,
                        MAT_CHROME,
                    );
                    frame.mat_trs(
                        MeshId::BevelCube,
                        [x, y + dy, 0.22],
                        [0.88, 0.14, 0.42],
                        [1.0, 0.92, 0.56],
                        1.45,
                        MAT_ENERGY,
                    );
                    continue;
                }
                let rgb = palette[usize::from(cell.color.min(5))];
                let mesh = GEM_MESHES[usize::from(cell.color.min(5))];
                let ry = if self.reduced_motion {
                    0.0
                } else {
                    self.time_s * 0.75 + (r as f32 * 0.4 + c as f32 * 0.3)
                };
                let sc = match cell.special {
                    SpecialKind::PrismBomb => [1.02; 3],
                    SpecialKind::Wrapped => [0.98; 3],
                    SpecialKind::StripeH => [1.05, 0.80, 0.90],
                    SpecialKind::StripeV => [0.80, 1.05, 0.90],
                    SpecialKind::None => [0.78; 3],
                };
                let gcol = if cell.special == SpecialKind::PrismBomb {
                    [1.0, 0.98, 1.0]
                } else {
                    rgb
                };
                frame.gem_trrs(
                    mesh,
                    [x, y + dy, 0.20],
                    [ry, 0.22, 0.0],
                    sc,
                    gcol,
                    if cell.special == SpecialKind::None {
                        0.88
                    } else {
                        1.35
                    },
                );
                match cell.special {
                    SpecialKind::StripeH | SpecialKind::StripeV => {
                        let s = if cell.special == SpecialKind::StripeH {
                            [0.92, 0.12, 0.18]
                        } else {
                            [0.12, 0.92, 0.18]
                        };
                        frame.mat_trs(
                            MeshId::BevelCube,
                            [x, y + dy, 0.30],
                            s,
                            [1.0, 0.96, 0.84],
                            1.75,
                            MAT_ENERGY,
                        );
                    }
                    SpecialKind::Wrapped | SpecialKind::PrismBomb => {
                        let prism = cell.special == SpecialKind::PrismBomb;
                        let (r0, r2, sz, col, em) = if prism {
                            (
                                self.time_s * 2.8,
                                self.time_s * 1.9,
                                0.62,
                                [0.96, 0.98, 1.0],
                                1.85,
                            )
                        } else {
                            (0.0, self.time_s * 2.4, 0.56, rgb, 1.55)
                        };
                        frame.mat_trrs(
                            MeshId::Ring,
                            [x, y + dy, 0.22],
                            [r0, FRAC_PI_2, r2],
                            [sz, 0.10, sz],
                            col,
                            em,
                            MAT_ENERGY,
                        );
                    }
                    SpecialKind::None => {}
                }
            }
        }
        for &(br, bc, bt) in &self.beam_flash {
            let bx = (bc as f32 - half) * 1.08;
            let by = (half - br as f32) * 1.08;
            let span = self.size as f32 * 1.08;
            let w = (bt * 0.45).max(0.08);
            frame.mat_trs(
                MeshId::BevelCube,
                [0.0, by, 0.42],
                [span, w, 0.14],
                [0.24, 0.94, 1.0],
                1.65,
                MAT_ENERGY,
            );
            frame.mat_trs(
                MeshId::BevelCube,
                [bx, 0.0, 0.42],
                [w, span, 0.14],
                [0.98, 0.34, 0.78],
                1.65,
                MAT_ENERGY,
            );
            frame.particles.push(ParticleDraw::ring(
                Vec3::new(bx, by, 0.48),
                0.7 + (0.4 - bt).max(0.0) * 4.0,
                [0.42, 0.96, 1.0],
                1.7,
            ));
        }
        frame.emit_rings(&self.rings, 0.38, 0.32, 1.85);
        frame.emit_v3_mul(&self.particles, 0.42, 1.65);
    }

    fn hud(&self) -> HudSnapshot {
        let b = if self.world.match3_mutator() == Match3Mutator::ConveyorIngot {
            ("Goals", i64::from(self.seals_left + self.ingots_left))
        } else {
            ("Seals", i64::from(self.seals_left))
        };
        let a = ("Moves", i64::from(self.moves_left));
        let ex = format!(
            "S{} | {} moves left | {} seals",
            self.stage + 1,
            self.moves_left,
            self.seals_left
        );
        HudSnapshot::make(
            self.world.match3_title(),
            self.utc_day,
            self.score,
            a,
            b,
            self.caption,
            [self.game_over, self.victory, false, false],
            ex,
        )
    }

    fn header_flags(&self) -> u32 {
        let (go, vi, rm) = (self.game_over, self.victory, self.reduced_motion);
        pack_header_flags(true, go, vi, rm, false, false)
    }
}
