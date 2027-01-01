//! Per-surface 1D snow drift heightfield with rounded-corner shaping,
//! angle-of-repose slumping, cursor sweeping, drag shedding, and chunk extraction.

use crate::types::{DriftColumn, FallingChunk, Rect, SprayParticle, SurfaceKind};

/// Deterministic fast PRNG (xorshift64*) used across simulation & tests.
#[derive(Debug, Clone, Copy)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub const fn new(seed: u64) -> Self {
        let s = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
        Self { state: s }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_1DD1)
    }

    /// Uniform random f32 in `[0.0, 1.0)`.
    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        // Use upper 24 bits for uniform mantissa precision.
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    /// Uniform random f32 in `[min, max)`.
    #[inline]
    pub fn range(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.next_f32()
    }
}

/// Snow accumulation strip attached to a single surface's top edge.
#[derive(Debug, Clone)]
pub struct SurfaceDrift {
    pub surface_id: u64,
    pub kind: SurfaceKind,
    pub rect: Rect,
    pub corner_radius: f32,
    pub cell_width: f32,
    pub heights: Vec<f32>,
    pub occluded: Vec<bool>,
    pub vx: f32,
    pub vy: f32,
    prev_vx: f32,
}

impl SurfaceDrift {
    pub fn new(
        surface_id: u64,
        kind: SurfaceKind,
        rect: Rect,
        corner_radius: f32,
        cell_width: f32,
    ) -> Self {
        let cell_width = cell_width.max(1.0);
        let cols = ((rect.width.max(0.0) / cell_width).ceil() as usize).max(1);
        Self {
            surface_id,
            kind,
            rect,
            corner_radius: corner_radius.max(0.0),
            cell_width,
            heights: vec![0.0; cols],
            occluded: vec![false; cols],
            vx: 0.0,
            vy: 0.0,
            prev_vx: 0.0,
        }
    }

    /// Syncs surface geometry with the latest OS frame, remapping heightfield columns
    /// on resize and shedding snow when dragged or shaken sharply.
    pub fn sync_rect(
        &mut self,
        new_rect: Rect,
        corner_radius: f32,
        dt: f32,
        rng: &mut Rng,
        spray_out: &mut Vec<SprayParticle>,
        max_spray: usize,
    ) {
        let inv_dt = if dt > 1e-4 { 1.0 / dt } else { 0.0 };
        let dx = new_rect.x - self.rect.x;
        let dy = new_rect.y - self.rect.y;

        let new_vx = dx * inv_dt;
        let new_vy = dy * inv_dt;
        let accel_x = (new_vx - self.prev_vx).abs() * inv_dt;

        self.prev_vx = self.vx;
        self.vx = new_vx;
        self.vy = new_vy;
        self.corner_radius = corner_radius.max(0.0);

        // Resize heightfield preserving existing snow distribution proportionally.
        let new_cols = ((new_rect.width.max(0.0) / self.cell_width).ceil() as usize).max(1);
        if new_cols != self.heights.len() {
            let old_len = self.heights.len().max(1);
            let mut resized = vec![0.0; new_cols];
            for (i, slot) in resized.iter_mut().enumerate() {
                let src = (i * old_len) / new_cols;
                *slot = self.heights[src.min(old_len - 1)];
            }
            self.heights = resized;
            self.occluded.resize(new_cols, false);
        }

        // Inertial shedding on fast drag, horizontal shake, or rapid downward drop.
        let horizontal_speed = new_vx.abs();
        let downward_speed = new_vy.max(0.0);
        let shake_factor = (accel_x / 2400.0).clamp(0.0, 1.0);
        let speed_factor = ((horizontal_speed - 110.0) / 480.0).clamp(0.0, 1.0);
        let drop_factor = ((downward_speed - 140.0) / 400.0).clamp(0.0, 1.0);

        let shed_intensity = (speed_factor * 0.65 + shake_factor * 0.85 + drop_factor * 0.9)
            .clamp(0.0, 1.0);

        if shed_intensity > 0.04 {
            let shed_fraction = (shed_intensity * dt * 6.5).clamp(0.0, 0.72);
            let n = self.heights.len();
            // Shift a fraction of remaining snow opposite to drag direction (slide effect).
            if horizontal_speed > 95.0 && n > 2 {
                let shift_dir: isize = if new_vx > 0.0 { -1 } else { 1 };
                let slide_ratio = (speed_factor * dt * 5.0).clamp(0.0, 0.35);
                let snapshot = self.heights.clone();
                for i in 0..n {
                    let h = snapshot[i];
                    if h <= 0.05 {
                        continue;
                    }
                    let moved = h * slide_ratio;
                    self.heights[i] -= moved;
                    let target = i as isize + shift_dir;
                    if target >= 0 && (target as usize) < n {
                        self.heights[target as usize] += moved * 0.82;
                    } else if spray_out.len() < max_spray {
                        // Snow slipped right over the window edge!
                        let edge_x = if shift_dir < 0 {
                            new_rect.x
                        } else {
                            new_rect.right()
                        };
                        spray_out.push(SprayParticle {
                            x: edge_x,
                            y: new_rect.y - h * 0.5,
                            vx: -new_vx * 0.28 + rng.range(-30.0, 30.0),
                            vy: rng.range(-15.0, 25.0),
                            radius: rng.range(1.6, 3.2),
                            life: 0.0,
                            max_life: rng.range(0.7, 1.5),
                            opacity: 0.92,
                        });
                    }
                }
            }

            // Convert shed volume into airborne snow spray particles.
            for (i, h) in self.heights.iter_mut().enumerate() {
                if *h <= 0.2 {
                    continue;
                }
                let removed = *h * shed_fraction;
                *h = (*h - removed).max(0.0);

                // Emit proportional particles without overloading the budget.
                if removed > 0.12 && spray_out.len() < max_spray && rng.next_f32() < 0.45 {
                    let col_x = new_rect.x + (i as f32 + 0.5) * self.cell_width;
                    let launch_vx = -new_vx * 0.32 + rng.range(-48.0, 48.0);
                    let launch_vy = -downward_speed * 0.15 + rng.range(-55.0, 15.0);
                    spray_out.push(SprayParticle {
                        x: col_x,
                        y: new_rect.y - *h - rng.range(0.0, 3.0),
                        vx: launch_vx,
                        vy: launch_vy,
                        radius: (1.4 + removed.min(3.0) * 0.55).clamp(1.3, 3.6),
                        life: 0.0,
                        max_life: rng.range(0.55, 1.35),
                        opacity: 0.9,
                    });
                }
            }
        }

        self.rect = new_rect;
    }

    /// Marks heightfield columns occluded by windows sitting in front of this surface,
    /// or blocks the entire top edge when the window touches the menu bar.
    pub fn apply_occlusion(&mut self, in_front_rects: &[Rect], top_edge_blocked: bool) {
        if top_edge_blocked {
            self.occluded.fill(true);
            self.heights.fill(0.0);
            return;
        }
        let probe_y_below = self.rect.y + 1.0;
        for (i, occ) in self.occluded.iter_mut().enumerate() {
            let cx = self.rect.x + (i as f32 + 0.5) * self.cell_width;
            let snow_top_y = self.rect.y - self.heights[i];
            let covered = in_front_rects.iter().any(|r| {
                cx >= r.x
                    && cx <= r.right()
                    && r.y <= probe_y_below
                    && r.bottom() >= snow_top_y
            });
            *occ = covered;
        }
    }

    /// Computes maximum allowed snow thickness at column `idx`, tapering softly around
    /// window rounded corners so snow follows rounded window edges naturally.
    #[inline]
    pub fn max_height_at(&self, idx: usize, max_height: f32) -> f32 {
        if self.kind == SurfaceKind::Ground {
            return max_height;
        }
        let local_x = (idx as f32 + 0.5) * self.cell_width;
        let dist_from_edge = local_x.min((self.rect.width - local_x).max(0.0));
        let taper_span = (self.corner_radius * 1.45).max(6.0);
        if dist_from_edge >= taper_span {
            max_height
        } else {
            let t = (dist_from_edge / taper_span).clamp(0.0, 1.0);
            // Smoothstep curve for rounded pillow taper.
            let smooth = t * t * (3.0 - 2.0 * t);
            max_height * (0.12 + 0.88 * smooth)
        }
    }

    /// Returns the world-space Y coordinate of the top of the snow drift at `world_x`,
    /// or `None` if `world_x` is outside this surface or occluded by a front window.
    #[inline]
    pub fn landing_y_at(&self, world_x: f32) -> Option<f32> {
        if world_x < self.rect.x || world_x > self.rect.right() || self.heights.is_empty() {
            return None;
        }
        let idx = (((world_x - self.rect.x) / self.cell_width) as usize)
            .min(self.heights.len() - 1);
        if self.occluded[idx] {
            return None;
        }
        Some(self.rect.y - self.heights[idx])
    }

    /// Deposits snow at `world_x` using a soft 3-column kernel so drifts look organic.
    pub fn deposit_at(&mut self, world_x: f32, amount: f32, max_height: f32) -> bool {
        if world_x < self.rect.x || world_x > self.rect.right() || self.heights.is_empty() {
            return false;
        }
        let center = (((world_x - self.rect.x) / self.cell_width) as usize)
            .min(self.heights.len() - 1);
        if self.occluded[center] {
            return false;
        }

        let kernel: [(isize, f32); 3] = [(-1, 0.24), (0, 0.52), (1, 0.24)];
        let len = self.heights.len() as isize;
        for (offset, weight) in kernel {
            let idx = center as isize + offset;
            if idx >= 0 && idx < len {
                let u = idx as usize;
                if !self.occluded[u] {
                    let cap = self.max_height_at(u, max_height);
                    self.heights[u] = (self.heights[u] + amount * weight).min(cap);
                }
            }
        }
        true
    }

    /// Relaxes steep slopes toward a natural snow angle of repose and gently tapers edges.
    pub fn slump(&mut self, max_height: f32, passes: usize) {
        let n = self.heights.len();
        if n < 2 {
            return;
        }
        // Max vertical difference between adjacent columns (~32-38° natural snow slope).
        let max_slope = self.cell_width * 0.68;

        for _ in 0..passes {
            for i in 0..(n - 1) {
                let diff = self.heights[i] - self.heights[i + 1];
                if diff.abs() > max_slope {
                    let transfer = (diff.abs() - max_slope) * 0.38;
                    if diff > 0.0 {
                        self.heights[i] -= transfer;
                        self.heights[i + 1] += transfer;
                    } else {
                        self.heights[i] += transfer;
                        self.heights[i + 1] -= transfer;
                    }
                }
            }
            for i in 0..n {
                let cap = self.max_height_at(i, max_height);
                if self.heights[i] > cap {
                    self.heights[i] = cap;
                }
                if self.heights[i] < 0.01 {
                    self.heights[i] = 0.0;
                }
            }
        }
    }

    /// Gradually thaws snow drift vertically.
    pub fn melt(&mut self, rate: f32, dt: f32) {
        let delta = rate * dt;
        if delta <= 0.0 {
            return;
        }
        for h in &mut self.heights {
            if *h > 0.0 {
                *h = (*h - delta).max(0.0);
            }
        }
    }

    /// Sweeps snow aside when the user's cursor moves through the drift, spawning spray.
    pub fn sweep_cursor(
        &mut self,
        cx: f32,
        cy: f32,
        cvx: f32,
        cvy: f32,
        brush_radius: f32,
        rng: &mut Rng,
        spray_out: &mut Vec<SprayParticle>,
        max_spray: usize,
    ) {
        let speed = (cvx * cvx + cvy * cvy).sqrt();
        if speed < 15.0 || self.heights.is_empty() {
            return;
        }
        // Quick vertical reject before iterating columns.
        if cy > self.rect.y + brush_radius || cy < self.rect.y - 60.0 - brush_radius {
            return;
        }
        if cx < self.rect.x - brush_radius || cx > self.rect.right() + brush_radius {
            return;
        }

        let start_col = (((cx - brush_radius - self.rect.x) / self.cell_width).floor() as isize)
            .max(0) as usize;
        let end_col = (((cx + brush_radius - self.rect.x) / self.cell_width).ceil() as isize)
            .min(self.heights.len() as isize - 1)
            .max(0) as usize;

        let n = self.heights.len();
        let push_dir: isize = if cvx >= 0.0 { 1 } else { -1 };
        let strength = (speed / 450.0).clamp(0.18, 1.0);

        for i in start_col..=end_col {
            if self.occluded[i] || self.heights[i] <= 0.25 {
                continue;
            }
            let col_x = self.rect.x + (i as f32 + 0.5) * self.cell_width;
            let top_y = self.rect.y - self.heights[i];
            let dx = col_x - cx;
            // Distance from cursor to vertical snow segment `[top_y, rect.y]`.
            let closest_y = cy.clamp(top_y, self.rect.y);
            let dy = closest_y - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > brush_radius {
                continue;
            }

            let falloff = 1.0 - (dist / brush_radius);
            let carve = self.heights[i] * (0.28 + 0.55 * strength) * falloff;
            let actual = carve.min(self.heights[i]);
            self.heights[i] -= actual;

            // Pile a small portion ahead of the cursor sweep for tactile snowplowing.
            let ahead = i as isize + push_dir * 2;
            if ahead >= 0 && (ahead as usize) < n && !self.occluded[ahead as usize] {
                self.heights[ahead as usize] += actual * 0.22;
            }

            if actual > 0.35 && spray_out.len() < max_spray {
                spray_out.push(SprayParticle {
                    x: col_x,
                    y: top_y + rng.range(0.0, actual.min(6.0)),
                    vx: cvx * 0.38 + rng.range(-55.0, 55.0),
                    vy: (cvy * 0.25).min(-20.0) - rng.range(35.0, 115.0) * strength,
                    radius: (1.5 + actual * 0.22).clamp(1.4, 3.8),
                    life: 0.0,
                    max_life: rng.range(0.45, 1.15),
                    opacity: 0.95,
                });
            }
        }
    }

    /// Converts all accumulated snow on this surface into falling chunks (used when a
    /// window is closed or minimized).
    pub fn extract_falling_chunks(&self, rng: &mut Rng) -> Vec<FallingChunk> {
        let mut chunks = Vec::new();
        let n = self.heights.len();
        let cols_per_chunk = 5usize;
        let mut i = 0;

        while i < n {
            let end = (i + cols_per_chunk).min(n);
            let mut sum_h = 0.0;
            let mut count = 0usize;
            for j in i..end {
                if self.heights[j] > 0.35 && !self.occluded[j] {
                    sum_h += self.heights[j];
                    count += 1;
                }
            }
            if count > 0 {
                let avg_h = sum_h / count as f32;
                let width = count as f32 * self.cell_width;
                let center_x = self.rect.x + ((i + end) as f32 * 0.5) * self.cell_width;
                chunks.push(FallingChunk {
                    x: center_x,
                    y: self.rect.y - avg_h * 0.5,
                    vx: self.vx * 0.15 + rng.range(-22.0, 22.0),
                    vy: rng.range(10.0, 45.0),
                    width: width.max(4.0),
                    height: avg_h.max(2.5),
                    mass: sum_h,
                    origin_surface_id: self.surface_id,
                });
            }
            i = end;
        }
        chunks
    }

    /// Appends non-zero, unoccluded drift columns for GPU/canvas rendering.
    pub fn emit_columns(&self, out: &mut Vec<DriftColumn>) {
        for (i, &h) in self.heights.iter().enumerate() {
            if h > 0.15 && !self.occluded[i] {
                out.push(DriftColumn {
                    x: self.rect.x + i as f32 * self.cell_width,
                    base_y: self.rect.y,
                    height: h,
                    width: self.cell_width,
                    surface_id: self.surface_id,
                    surface_kind: self.kind,
                });
            }
        }
    }

    /// Sum of snow heights across all columns (proportional to snow volume).
    pub fn total_snow(&self) -> f32 {
        self.heights.iter().sum()
    }

    pub fn clear(&mut self) {
        self.heights.fill(0.0);
    }
}
