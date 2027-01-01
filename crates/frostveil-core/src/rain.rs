//! Realistic window-clinging rain physics:
//! - 4-tier storm-scaled falling rain streaks (Light drizzle -> Torrential storm)
//! - Power-law window glass condensation (fine mist + organic clinging beads + heavy runners)
//! - Continuous capillary wet tracks left behind sliding drops (with lubrication for following drops)
//! - Delicate true-to-scale hanging edge beads under window bottom rims
//! - Z-order occlusion, cursor wiping/smearing, window drag/shake throw-off, and close release.

use std::collections::HashMap;

use crate::heightfield::Rng;
use crate::types::{CursorInput, Rect, SimulationConfig, SurfaceKind, WindowSurface};
use crate::wind::WindField;

/// A fast-falling airborne rain streak.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RainStreak {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub length: f32,
    pub thickness: f32,
    /// Depth parallax in `[0.35, 1.0]`.
    pub depth: f32,
    pub opacity: f32,
}

/// A water bead clinging to or sliding down a window/Dock glass pane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassDrop {
    pub surface_id: u64,
    /// Position relative to the owning surface's top-left corner.
    pub local_x: f32,
    pub local_y: f32,
    /// Cached world-space coordinates for direct GPU rendering.
    pub world_x: f32,
    pub world_y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    /// Per-drop organic polar shape seed in `[0.0, TAU*10]` driving unique irregular water silhouettes.
    pub asymmetry: f32,
    /// Stochastic lateral meander bias (px/s) so running drops curve organically instead of straight lines.
    pub drift_bias: f32,
    /// Radius threshold needed to overcome static glass friction and start gliding.
    pub stick_threshold: f32,
    /// Remaining snag pause time (seconds) on microscopic glass roughness.
    pub stall_timer: f32,
    /// Previous track anchor in surface-local space for continuous capillary trails.
    pub last_track_x: f32,
    pub last_track_y: f32,
    /// Distance traveled since last Plateau-Rayleigh pinch-off micro-bead.
    pub bead_accum: f32,
    /// Horizontal weave phase while gliding down glass.
    pub wobble_phase: f32,
    /// Age in seconds (used to slowly dry micro-mist).
    pub age: f32,
    pub is_trail: bool,
    pub occluded: bool,
    pub alpha: f32,
}

/// A continuous glistening wet capillary channel segment left behind a running drop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WetTrackSegment {
    pub surface_id: u64,
    pub local_x0: f32,
    pub local_y0: f32,
    pub local_x1: f32,
    pub local_y1: f32,
    pub world_x0: f32,
    pub world_y0: f32,
    pub world_x1: f32,
    pub world_y1: f32,
    pub width: f32,
    pub age: f32,
    pub max_age: f32,
    pub alpha: f32,
    pub occluded: bool,
}

/// A delicate meniscus bead clinging underneath the bottom bezel of a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HangingDrop {
    pub surface_id: u64,
    pub local_x: f32,
    pub world_x: f32,
    pub world_y: f32,
    pub radius: f32,
    /// Vertical elongation ratio (`1.0..=1.55`) as gravity pulls the drop downward.
    pub stretch: f32,
    pub wobble_phase: f32,
    pub sway_offset: f32,
    pub occluded: bool,
    pub alpha: f32,
}

/// Short-lived splash micro-droplet or detached falling heavy droplet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RainSplash {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    pub life: f32,
    pub max_life: f32,
    pub opacity: f32,
    pub heavy_drip: bool,
    pub origin_surface_id: u64,
}

#[derive(Debug, Clone, Copy)]
struct TrackedSurface {
    rect: Rect,
    kind: SurfaceKind,
    vx: f32,
    prev_vx: f32,
}

/// Self-contained rain and photoreal window-clinging droplet simulation state.
pub struct RainSystem {
    streaks: Vec<RainStreak>,
    glass_drops: Vec<GlassDrop>,
    wet_tracks: Vec<WetTrackSegment>,
    hanging_drops: Vec<HangingDrop>,
    splashes: Vec<RainSplash>,
    tracked: HashMap<u64, TrackedSurface>,
    ordered_surfaces: Vec<WindowSurface>,
    spawn_accum: f32,
    base_max_streaks: usize,
    max_glass_drops: usize,
    max_wet_tracks: usize,
    max_hanging: usize,
    max_splashes: usize,
}

impl Default for RainSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl RainSystem {
    pub fn new() -> Self {
        Self {
            streaks: Vec::with_capacity(560),
            glass_drops: Vec::with_capacity(420),
            wet_tracks: Vec::with_capacity(560),
            hanging_drops: Vec::with_capacity(110),
            splashes: Vec::with_capacity(320),
            tracked: HashMap::new(),
            ordered_surfaces: Vec::new(),
            spawn_accum: 0.0,
            base_max_streaks: 260,
            max_glass_drops: 360,
            max_wet_tracks: 520,
            max_hanging: 90,
            max_splashes: 300,
        }
    }

    pub fn clear(&mut self) {
        self.streaks.clear();
        self.glass_drops.clear();
        self.wet_tracks.clear();
        self.hanging_drops.clear();
        self.splashes.clear();
    }

    /// Reconciles active front-to-back desktop surfaces:
    /// - Keeps glass beads, wet tracks, and hanging drops riding on moved windows.
    /// - Flings drops off when a window is dragged rapidly or shaken.
    /// - Releases all drops from closed/minimized windows into falling droplets.
    pub fn sync_surfaces(&mut self, surfaces: &[WindowSurface], dt: f32, rng: &mut Rng) {
        let clamped_dt = dt.clamp(0.0, 0.1);
        let inv_dt = if clamped_dt > 1e-4 {
            1.0 / clamped_dt
        } else {
            0.0
        };

        let mut next_tracked: HashMap<u64, TrackedSurface> = HashMap::with_capacity(surfaces.len());
        let mut shake_map: HashMap<u64, (f32, f32, f32)> = HashMap::new();

        self.ordered_surfaces.clear();
        for surf in surfaces {
            if surf.rect.width < 12.0 || surf.rect.height < 8.0 {
                continue;
            }
            self.ordered_surfaces.push(*surf);

            let (vx, prev_vx) = if let Some(old) = self.tracked.remove(&surf.id) {
                let nvx = (surf.rect.x - old.rect.x) * inv_dt;
                let nvy = (surf.rect.y - old.rect.y) * inv_dt;
                let accel_x = (nvx - old.prev_vx).abs() * inv_dt;
                let speed_factor = ((nvx.abs() - 115.0) / 400.0).clamp(0.0, 1.0);
                let shake_factor = (accel_x / 1900.0).clamp(0.0, 1.0);
                let drop_factor = ((nvy.max(0.0) - 150.0) / 360.0).clamp(0.0, 1.0);
                let intensity =
                    (speed_factor * 0.65 + shake_factor * 0.9 + drop_factor * 0.8).clamp(0.0, 1.0);
                if intensity > 0.05 {
                    shake_map.insert(surf.id, (nvx, nvy, intensity));
                }
                (nvx, old.vx)
            } else {
                (0.0, 0.0)
            };

            next_tracked.insert(
                surf.id,
                TrackedSurface {
                    rect: surf.rect,
                    kind: surf.kind,
                    vx,
                    prev_vx,
                },
            );
        }

        // Release water from any window that closed or minimized.
        let vanished_ids: Vec<u64> = self.tracked.keys().copied().collect();
        if !vanished_ids.is_empty() {
            self.wet_tracks
                .retain(|seg| !vanished_ids.contains(&seg.surface_id));

            let mut i = 0;
            while i < self.glass_drops.len() {
                if vanished_ids.contains(&self.glass_drops[i].surface_id) {
                    let d = self.glass_drops.swap_remove(i);
                    if !d.is_trail && d.radius > 1.1 && self.splashes.len() < self.max_splashes {
                        self.splashes.push(RainSplash {
                            x: d.world_x,
                            y: d.world_y,
                            vx: rng.range(-36.0, 36.0),
                            vy: rng.range(18.0, 72.0),
                            radius: d.radius.clamp(1.1, 3.2),
                            life: 0.0,
                            max_life: rng.range(0.6, 1.35),
                            opacity: 0.85,
                            heavy_drip: d.radius > 1.9,
                            origin_surface_id: d.surface_id,
                        });
                    }
                } else {
                    i += 1;
                }
            }

            let mut j = 0;
            while j < self.hanging_drops.len() {
                if vanished_ids.contains(&self.hanging_drops[j].surface_id) {
                    let h = self.hanging_drops.swap_remove(j);
                    if self.splashes.len() < self.max_splashes {
                        self.splashes.push(RainSplash {
                            x: h.world_x,
                            y: h.world_y,
                            vx: rng.range(-24.0, 24.0),
                            vy: rng.range(24.0, 62.0),
                            radius: h.radius.clamp(1.3, 3.1),
                            life: 0.0,
                            max_life: 1.5,
                            opacity: 0.9,
                            heavy_drip: true,
                            origin_surface_id: h.surface_id,
                        });
                    }
                } else {
                    j += 1;
                }
            }
        }

        // Update surviving wet tracks so they travel cleanly with dragged windows.
        let mut t_idx = 0;
        while t_idx < self.wet_tracks.len() {
            let sid = self.wet_tracks[t_idx].surface_id;
            let Some(ts) = next_tracked.get(&sid) else {
                self.wet_tracks.swap_remove(t_idx);
                continue;
            };
            let seg = &mut self.wet_tracks[t_idx];
            seg.world_x0 = ts.rect.x + seg.local_x0;
            seg.world_y0 = ts.rect.y + seg.local_y0;
            seg.world_x1 = ts.rect.x + seg.local_x1;
            seg.world_y1 = ts.rect.y + seg.local_y1;
            t_idx += 1;
        }

        // Update surviving glass drops: ride with window & apply shake throw-off.
        let mut i = 0;
        while i < self.glass_drops.len() {
            let sid = self.glass_drops[i].surface_id;
            let Some(ts) = next_tracked.get(&sid) else {
                self.glass_drops.swap_remove(i);
                continue;
            };

            let mut fling = false;
            if let Some(&(svx, svy, intensity)) = shake_map.get(&sid) {
                let d = &mut self.glass_drops[i];
                d.vx -= svx * intensity * 0.24;
                d.vy += (intensity * 105.0) + svy.max(0.0) * 0.14;
                d.stall_timer = 0.0;

                let detach_prob =
                    intensity * (if d.is_trail { 0.10 } else { 0.40 }) * (d.radius / 2.2).min(1.5);
                if rng.next_f32() < detach_prob {
                    fling = true;
                    if self.splashes.len() < self.max_splashes {
                        self.splashes.push(RainSplash {
                            x: ts.rect.x + d.local_x,
                            y: ts.rect.y + d.local_y,
                            vx: -svx * 0.35 + rng.range(-65.0, 65.0),
                            vy: -rng.range(10.0, 68.0) + svy * 0.15,
                            radius: d.radius.clamp(1.0, 3.0),
                            life: 0.0,
                            max_life: rng.range(0.42, 1.1),
                            opacity: 0.84,
                            heavy_drip: d.radius > 2.0,
                            origin_surface_id: sid,
                        });
                    }
                }
            }

            if fling {
                self.glass_drops.swap_remove(i);
            } else {
                let d = &mut self.glass_drops[i];
                d.local_x = d.local_x.clamp(2.0, (ts.rect.width - 2.0).max(2.0));
                d.local_y = d.local_y.clamp(0.0, ts.rect.height);
                d.world_x = ts.rect.x + d.local_x;
                d.world_y = ts.rect.y + d.local_y;
                i += 1;
            }
        }

        // Update surviving hanging drops: ride along bottom bezel & throw off on shake.
        let mut j = 0;
        while j < self.hanging_drops.len() {
            let sid = self.hanging_drops[j].surface_id;
            let Some(ts) = next_tracked.get(&sid) else {
                self.hanging_drops.swap_remove(j);
                continue;
            };
            if let Some(&(svx, svy, intensity)) = shake_map.get(&sid) {
                if intensity > 0.22 && rng.next_f32() < intensity * 0.68 {
                    let h = self.hanging_drops.swap_remove(j);
                    if self.splashes.len() < self.max_splashes {
                        self.splashes.push(RainSplash {
                            x: ts.rect.x + h.local_x,
                            y: ts.rect.bottom(),
                            vx: -svx * 0.3 + rng.range(-45.0, 45.0),
                            vy: svy * 0.1 + rng.range(18.0, 65.0),
                            radius: h.radius.clamp(1.3, 3.1),
                            life: 0.0,
                            max_life: 1.4,
                            opacity: 0.88,
                            heavy_drip: true,
                            origin_surface_id: sid,
                        });
                    }
                    continue;
                }
                self.hanging_drops[j].sway_offset = (-svx * 0.006).clamp(-3.0, 3.0);
            }
            let h = &mut self.hanging_drops[j];
            h.local_x = h.local_x.clamp(6.0, (ts.rect.width - 6.0).max(6.0));
            h.world_x = ts.rect.x + h.local_x + h.sway_offset;
            h.world_y = ts.rect.bottom();
            j += 1;
        }

        self.tracked = next_tracked;
        self.update_occlusion();
    }

    fn update_occlusion(&mut self) {
        let ordered = &self.ordered_surfaces;
        for d in &mut self.glass_drops {
            d.occluded = Self::point_occluded(ordered, d.surface_id, d.world_x, d.world_y);
        }
        for seg in &mut self.wet_tracks {
            let mx = (seg.world_x0 + seg.world_x1) * 0.5;
            let my = (seg.world_y0 + seg.world_y1) * 0.5;
            seg.occluded = Self::point_occluded(ordered, seg.surface_id, mx, my)
                || Self::point_occluded(ordered, seg.surface_id, seg.world_x0, seg.world_y0)
                || Self::point_occluded(ordered, seg.surface_id, seg.world_x1, seg.world_y1);
        }
        for h in &mut self.hanging_drops {
            h.occluded = Self::point_occluded(ordered, h.surface_id, h.world_x, h.world_y + 1.0);
        }
    }

    #[inline]
    fn is_point_occluded(&self, owner_id: u64, wx: f32, wy: f32) -> bool {
        Self::point_occluded(&self.ordered_surfaces, owner_id, wx, wy)
    }

    #[inline]
    fn point_occluded(ordered: &[WindowSurface], owner_id: u64, wx: f32, wy: f32) -> bool {
        for surf in ordered {
            if surf.id == owner_id {
                return false;
            }
            if surf.rect.contains_point(wx, wy) {
                return true;
            }
        }
        false
    }

    /// Advances all rain streaks, clinging glass beads, continuous wet tracks, hanging drops, and splashes.
    pub fn step(
        &mut self,
        width: f32,
        height: f32,
        cfg: &SimulationConfig,
        wind: &WindField,
        cursor: CursorInput,
        cvx: f32,
        cvy: f32,
        dt: f32,
        rng: &mut Rng,
    ) {
        self.spawn_streaks(width, height, cfg, wind, dt, rng);
        self.step_streaks(width, height, cfg, wind, dt, rng);
        self.step_wet_tracks(cfg, cursor, cvx, cvy, dt);
        self.step_glass_drops(cfg, wind, cursor, cvx, cvy, dt, rng);
        self.step_hanging_drops(cfg, wind, cursor, cvx, cvy, dt, rng);
        self.step_splashes(height, cfg, dt, rng);
        self.update_occlusion();
    }

    #[inline]
    fn target_streak_count(&self, cfg: &SimulationConfig) -> usize {
        let intensity = cfg.intensity.clamp(0.0, 1.0);
        if intensity <= 0.001 {
            return 0;
        }
        let storm_scale = 1.0 + cfg.storm_factor.clamp(0.0, 1.0) * 1.15;
        let max_cap = ((self.base_max_streaks as f32) * storm_scale) as usize;
        // Nonlinear curve so Light (0.22) feels genuinely gentle while Storm (1.0) feels torrential.
        let shaped = intensity.powf(1.35);
        ((max_cap as f32) * (0.08 + 0.92 * shaped)) as usize
    }

    fn make_streak(
        &self,
        width: f32,
        height: f32,
        cfg: &SimulationConfig,
        wind: &WindField,
        rng: &mut Rng,
    ) -> RainStreak {
        let depth = rng.range(0.35, 1.0);
        let storm = cfg.storm_factor.clamp(0.0, 1.0);
        let speed_boost = 0.84 + storm * 0.48;
        let vy = (600.0 + depth * 410.0) * speed_boost * rng.range(0.9, 1.12);
        let vx = wind.velocity_at(0.1, depth) * 1.45 + rng.range(-14.0, 14.0);

        // When wind blows strongly left or right, spawn a proportional share along the upwind side edge.
        let w_cur = wind.current_wind();
        let side_prob = (w_cur.abs() * 0.34).clamp(0.0, 0.32);
        let (x, y) = if side_prob > 0.06 && rng.next_f32() < side_prob {
            let sx = if w_cur > 0.0 {
                rng.range(-48.0, -4.0)
            } else {
                rng.range(width + 4.0, width + 48.0)
            };
            (sx, rng.range(0.0, height * 0.85))
        } else {
            let margin = 220.0;
            (rng.range(-margin, width + margin), rng.range(-70.0, -8.0))
        };

        RainStreak {
            x,
            y,
            vx,
            vy,
            length: (12.0 + depth * 20.0 + storm * 12.0) * rng.range(0.85, 1.2),
            thickness: (0.65 + depth * 0.72 + storm * 0.35),
            depth,
            opacity: (0.18 + depth * 0.44 + storm * 0.14).clamp(0.16, 0.82),
        }
    }

    fn spawn_streaks(
        &mut self,
        width: f32,
        height: f32,
        cfg: &SimulationConfig,
        wind: &WindField,
        dt: f32,
        rng: &mut Rng,
    ) {
        let target = self.target_streak_count(cfg);
        if target == 0 || self.streaks.len() >= target {
            return;
        }
        let storm = cfg.storm_factor.clamp(0.0, 1.0);
        let rate = (width / 1200.0).clamp(0.6, 2.4)
            * (65.0 + cfg.intensity * 320.0 + storm * 340.0);
        self.spawn_accum += rate * dt;
        let to_spawn = (self.spawn_accum as usize).min(target - self.streaks.len());
        self.spawn_accum -= to_spawn as f32;

        for _ in 0..to_spawn {
            self.streaks
                .push(self.make_streak(width, height, cfg, wind, rng));
        }
    }

    fn spawn_impact_splash(
        &mut self,
        x: f32,
        y: f32,
        count: usize,
        origin_surface_id: u64,
        rng: &mut Rng,
    ) {
        for _ in 0..count {
            if self.splashes.len() >= self.max_splashes {
                break;
            }
            self.splashes.push(RainSplash {
                x: x + rng.range(-3.0, 3.0),
                y: y - 1.0,
                vx: rng.range(-78.0, 78.0),
                vy: -rng.range(45.0, 132.0),
                radius: rng.range(0.8, 1.6),
                life: 0.0,
                max_life: rng.range(0.15, 0.34),
                opacity: 0.72,
                heavy_drip: false,
                origin_surface_id,
            });
        }
    }

    fn try_spawn_glass_drop(
        &mut self,
        surf: &WindowSurface,
        local_x: f32,
        local_y: f32,
        radius: f32,
        is_trail: bool,
        rng: &mut Rng,
    ) {
        if self.glass_drops.len() >= self.max_glass_drops {
            if let Some(pos) = self.glass_drops.iter().position(|d| d.is_trail) {
                self.glass_drops.swap_remove(pos);
            } else if let Some(pos) = self.glass_drops.iter().position(|d| d.radius < 1.15) {
                self.glass_drops.swap_remove(pos);
            } else {
                return;
            }
        }
        let lx = local_x.clamp(4.0, (surf.rect.width - 4.0).max(4.0));
        let ly = local_y.clamp(2.0, (surf.rect.height - 2.0).max(2.0));
        let wx = surf.rect.x + lx;
        let wy = surf.rect.y + ly;
        if self.is_point_occluded(surf.id, wx, wy) {
            return;
        }
        self.glass_drops.push(GlassDrop {
            surface_id: surf.id,
            local_x: lx,
            local_y: ly,
            world_x: wx,
            world_y: wy,
            vx: 0.0,
            vy: 0.0,
            radius,
            asymmetry: rng.range(0.0, std::f32::consts::TAU * 10.0),
            drift_bias: rng.range(-24.0, 24.0),
            stick_threshold: rng.range(2.55, 3.55),
            stall_timer: rng.range(0.08, 0.55),
            last_track_x: lx,
            last_track_y: ly,
            bead_accum: 0.0,
            wobble_phase: rng.range(0.0, std::f32::consts::TAU),
            age: 0.0,
            is_trail,
            occluded: false,
            alpha: if is_trail { 0.52 } else { 0.90 },
        });
    }

    fn push_wet_track_segment(
        &mut self,
        surface_id: u64,
        rect: Rect,
        lx0: f32,
        ly0: f32,
        lx1: f32,
        ly1: f32,
        width: f32,
    ) {
        if self.wet_tracks.len() >= self.max_wet_tracks {
            // Drop oldest segment.
            self.wet_tracks.remove(0);
        }
        let max_age = 6.5;
        self.wet_tracks.push(WetTrackSegment {
            surface_id,
            local_x0: lx0,
            local_y0: ly0,
            local_x1: lx1,
            local_y1: ly1,
            world_x0: rect.x + lx0,
            world_y0: rect.y + ly0,
            world_x1: rect.x + lx1,
            world_y1: rect.y + ly1,
            width: width.clamp(0.65, 1.85),
            age: 0.0,
            max_age,
            alpha: 0.36,
            occluded: false,
        });
    }

    fn step_wet_tracks(
        &mut self,
        cfg: &SimulationConfig,
        cursor: CursorInput,
        cvx: f32,
        cvy: f32,
        dt: f32,
    ) {
        let cursor_speed = (cvx * cvx + cvy * cvy).sqrt();
        let dry_mult = if cfg.melt_enabled { 1.0 } else { 0.45 };
        let mut i = 0;
        while i < self.wet_tracks.len() {
            let sid = self.wet_tracks[i].surface_id;
            let Some(ts) = self.tracked.get(&sid) else {
                self.wet_tracks.swap_remove(i);
                continue;
            };
            let allowed = match ts.kind {
                SurfaceKind::Window => cfg.accumulate_windows,
                SurfaceKind::Dock => cfg.accumulate_dock,
                SurfaceKind::Ground => cfg.accumulate_ground,
            };
            if !allowed {
                self.wet_tracks.swap_remove(i);
                continue;
            }

            let seg = &mut self.wet_tracks[i];
            seg.age += dt * dry_mult;

            // Wiping cursor over glass dries/smears away old wet track lines.
            if cursor.active && !seg.occluded && cursor_speed > 30.0 {
                let mx = (seg.world_x0 + seg.world_x1) * 0.5;
                let my = (seg.world_y0 + seg.world_y1) * 0.5;
                if (mx - cursor.x).powi(2) + (my - cursor.y).powi(2) < 24.0 * 24.0 {
                    seg.age += dt * 14.0;
                }
            }

            if seg.age >= seg.max_age {
                self.wet_tracks.swap_remove(i);
            } else {
                let frac = 1.0 - (seg.age / seg.max_age);
                seg.alpha = frac * frac * 0.36;
                i += 1;
            }
        }
    }

    fn step_streaks(
        &mut self,
        width: f32,
        height: f32,
        cfg: &SimulationConfig,
        wind: &WindField,
        dt: f32,
        rng: &mut Rng,
    ) {
        let target = self.target_streak_count(cfg);
        let storm = cfg.storm_factor.clamp(0.0, 1.0);
        let surfaces_snapshot = self.ordered_surfaces.clone();

        let mut i = 0;
        while i < self.streaks.len() {
            let mut s = self.streaks[i];
            let prev_y = s.y;
            let target_vx =
                wind.velocity_at((s.y / height.max(1.0)).clamp(0.0, 1.0), s.depth) * 1.45;
            s.vx += (target_vx - s.vx) * (dt * 4.0).min(1.0);
            s.x += s.vx * dt;
            s.y += s.vy * dt;

            let margin = 230.0;
            if s.x < -margin {
                s.x += width + margin * 2.0;
            } else if s.x > width + margin {
                s.x -= width + margin * 2.0;
            }

            let mut impacted = false;

            for surf in &surfaces_snapshot {
                let enabled = match surf.kind {
                    SurfaceKind::Window => cfg.accumulate_windows,
                    SurfaceKind::Dock => cfg.accumulate_dock,
                    SurfaceKind::Ground => cfg.accumulate_ground,
                };
                if !enabled {
                    continue;
                }
                if s.x < surf.rect.x || s.x > surf.rect.right() {
                    continue;
                }

                // 1. Hit exposed top edge of floating window/Dock: gentle splash + rare top bead
                //    (kept low so drops never crowd artificially in a dense band along the titlebar).
                if !surf.top_edge_blocked && prev_y <= surf.rect.y + 4.5 && s.y >= surf.rect.y {
                    if !self.is_point_occluded(surf.id, s.x, surf.rect.y + 1.0) {
                        let splash_n = if storm > 0.5 { 2 } else { 1 };
                        self.spawn_impact_splash(s.x, surf.rect.y, splash_n, surf.id, rng);
                        if s.depth > 0.55 && rng.next_f32() < (0.06 + storm * 0.08) {
                            let local_x = s.x - surf.rect.x;
                            let local_y = rng.range(6.0, (surf.rect.height * 0.16).clamp(12.0, 56.0));
                            let roll = rng.next_f32();
                            let r = if roll < 0.45 {
                                rng.range(1.15, 1.95)
                            } else if roll < 0.82 {
                                rng.range(2.0, 3.1)
                            } else {
                                rng.range(3.15, 4.1)
                            };
                            self.try_spawn_glass_drop(surf, local_x, local_y, r, false, rng);
                        }
                        impacted = true;
                        break;
                    }
                } else if surf.kind == SurfaceKind::Window
                    && s.y > surf.rect.y + 8.0
                    && s.y < surf.rect.bottom() - 8.0
                    && s.depth > 0.52
                {
                    // 2. Natural wind-driven rain striking exposed glass pane evenly across full height.
                    let hit_prob = dt * (1.25 + cfg.intensity * 1.85 + storm * 1.45);
                    if rng.next_f32() < hit_prob && !self.is_point_occluded(surf.id, s.x, s.y) {
                        let local_x = s.x - surf.rect.x;
                        let local_y = s.y - surf.rect.y;
                        let roll = rng.next_f32();
                        let r = if roll < 0.45 {
                            rng.range(1.15, 1.95)
                        } else if roll < 0.83 {
                            rng.range(2.0, 3.15)
                        } else {
                            rng.range(3.2, 4.25)
                        };
                        self.try_spawn_glass_drop(surf, local_x, local_y, r, false, rng);
                        impacted = true;
                        break;
                    }
                }
            }

            if !impacted && s.y >= height {
                let splash_n = if storm > 0.55 { 3 } else { 2 };
                self.spawn_impact_splash(s.x, height, splash_n, 0, rng);
                impacted = true;
            }

            if impacted {
                if self.streaks.len() <= target && cfg.intensity > 0.001 {
                    self.streaks[i] = self.make_streak(width, height, cfg, wind, rng);
                    i += 1;
                } else {
                    self.streaks.swap_remove(i);
                }
            } else {
                self.streaks[i] = s;
                i += 1;
            }
        }
    }

    fn is_on_wet_track(&self, surface_id: u64, local_x: f32, local_y: f32) -> bool {
        self.wet_tracks.iter().any(|seg| {
            seg.surface_id == surface_id
                && (seg.local_x1 - local_x).abs() < 4.5
                && (seg.local_y1 - local_y).abs() < 8.0
        })
    }

    /// Subtle lateral capillary pull toward a nearby smaller bead just below a gliding drop,
    /// producing realistic meandering paths instead of parallel ruler-straight vertical streaks.
    fn nearby_bead_steer(&self, idx: usize) -> f32 {
        let cur = &self.glass_drops[idx];
        if cur.is_trail || cur.radius < cur.stick_threshold * 0.82 {
            return 0.0;
        }
        let mut best_dx = 0.0f32;
        let mut best_dist_sq = 26.0 * 26.0;
        for (j, other) in self.glass_drops.iter().enumerate() {
            if j == idx || other.surface_id != cur.surface_id {
                continue;
            }
            let dy = other.local_y - cur.local_y;
            if dy < 3.0 || dy > 26.0 {
                continue;
            }
            let dx = other.local_x - cur.local_x;
            if dx.abs() > 15.0 {
                continue;
            }
            let d2 = dx * dx + dy * dy;
            if d2 < best_dist_sq {
                best_dist_sq = d2;
                best_dx = dx;
            }
        }
        (best_dx * 2.4).clamp(-32.0, 32.0)
    }

    fn step_glass_drops(
        &mut self,
        cfg: &SimulationConfig,
        wind: &WindField,
        cursor: CursorInput,
        cvx: f32,
        cvy: f32,
        dt: f32,
        rng: &mut Rng,
    ) {
        let cursor_speed = (cvx * cvx + cvy * cvy).sqrt();
        let wind_bias = wind.velocity_at(0.5, 0.8) * 0.06;

        let mut new_trails: Vec<(WindowSurface, f32, f32, f32)> = Vec::new();
        let mut new_segments: Vec<(u64, Rect, f32, f32, f32, f32, f32)> = Vec::new();
        let mut to_hang: Vec<(u64, f32, f32, f32, f32)> = Vec::new();

        let mut i = 0;
        while i < self.glass_drops.len() {
            let sid = self.glass_drops[i].surface_id;
            let Some(ts) = self.tracked.get(&sid).copied() else {
                self.glass_drops.swap_remove(i);
                continue;
            };
            let surf_enabled = match ts.kind {
                SurfaceKind::Window => cfg.accumulate_windows,
                SurfaceKind::Dock => cfg.accumulate_dock,
                SurfaceKind::Ground => cfg.accumulate_ground,
            };
            if !surf_enabled {
                self.glass_drops.swap_remove(i);
                continue;
            }

            let on_wet_track = {
                let d_ro = &self.glass_drops[i];
                !d_ro.is_trail && self.is_on_wet_track(sid, d_ro.local_x, d_ro.local_y)
            };
            let bead_steer = self.nearby_bead_steer(i);

            let d = &mut self.glass_drops[i];
            d.age += dt;

            if d.is_trail {
                let life = 6.5;
                if d.age > life {
                    self.glass_drops.swap_remove(i);
                    continue;
                }
                d.alpha = (1.0 - (d.age / life)).clamp(0.0, 1.0) * 0.50;
            } else if cfg.melt_enabled && d.age > 24.0 && d.vy < 1.0 {
                d.radius -= dt * 0.09;
                if d.radius < 0.75 {
                    self.glass_drops.swap_remove(i);
                    continue;
                }
            }

            // Cursor smearing/wiping across window glass.
            if cursor.active && !d.occluded && cursor_speed > 20.0 {
                let dx = d.world_x - cursor.x;
                let dy = d.world_y - cursor.y;
                let smear_r = 26.0;
                let dist_sq = dx * dx + dy * dy;
                if dist_sq < smear_r * smear_r {
                    let dist = dist_sq.sqrt();
                    let factor = 1.0 - dist / smear_r;
                    d.vx += cvx * factor * 0.36;
                    d.vy += (cvy * factor * 0.36).max(20.0 * factor);
                    d.stall_timer = 0.0;
                    d.is_trail = false;
                    if d.radius > 2.2 && factor > 0.45 && rng.next_f32() < 0.30 {
                        d.radius *= 0.85;
                        new_trails.push((
                            WindowSurface {
                                id: sid,
                                kind: ts.kind,
                                rect: ts.rect,
                                corner_radius: 10.0,
                                top_edge_blocked: false,
                            },
                            d.local_x + rng.range(-5.0, 5.0),
                            d.local_y + rng.range(-5.0, 5.0),
                            rng.range(0.8, 1.35),
                        ));
                    }
                }
            }

            // Organic stick-slip gravity gliding with meandering random-walk lateral drift.
            if !d.is_trail {
                if d.stall_timer > 0.0 {
                    d.stall_timer = (d.stall_timer - dt).max(0.0);
                    d.vy *= (1.0 - dt * 10.0).max(0.0);
                } else if d.radius >= d.stick_threshold
                    || (on_wet_track && d.radius >= d.stick_threshold * 0.82)
                {
                    let excess = (d.radius - d.stick_threshold + 0.65).clamp(0.15, 3.6);
                    let wet_boost = if on_wet_track { 1.38 } else { 1.0 };
                    let target_vy = (18.0 + excess * 36.0) * wet_boost;
                    d.vy += (target_vy - d.vy) * (dt * 3.8).min(1.0);

                    // Stochastic deflection shifts on microscopic glass irregularities -> curved paths!
                    if rng.next_f32() < dt * 1.8 {
                        d.drift_bias = rng.range(-28.0, 28.0);
                    }
                    d.wobble_phase += dt * (2.6 + excess * 1.1);
                    let weave = d.drift_bias * 0.65
                        + d.wobble_phase.sin() * (if on_wet_track { 8.0 } else { 18.0 })
                        + bead_steer
                        + wind_bias;
                    d.vx += (weave - d.vx) * (dt * 4.5).min(1.0);

                    // Microscopic glass roughness catch (much rarer on already-wet tracks).
                    let snag_prob = if on_wet_track { 0.20 } else { 0.65 };
                    if d.radius < 4.1 && rng.next_f32() < dt * snag_prob {
                        d.stall_timer = rng.range(0.18, 0.85);
                        d.drift_bias = rng.range(-28.0, 28.0);
                    }
                } else {
                    d.vy *= (1.0 - dt * 8.0).max(0.0);
                }
            } else {
                d.vy *= (1.0 - dt * 9.0).max(0.0);
            }

            d.vx *= (1.0 - dt * 3.8).max(0.0);

            let dy = d.vy * dt;
            let dx = d.vx * dt;
            d.local_x += dx;
            d.local_y += dy;

            // Emit fine curved capillary track segments + occasional irregular pinch-off micro-beads.
            if !d.is_trail && d.radius > 1.85 {
                let seg_dist = ((d.local_x - d.last_track_x).powi(2)
                    + (d.local_y - d.last_track_y).powi(2))
                .sqrt();
                if seg_dist >= 3.5 {
                    new_segments.push((
                        sid,
                        ts.rect,
                        d.last_track_x,
                        d.last_track_y,
                        d.local_x,
                        d.local_y,
                        d.radius * 0.44,
                    ));
                    d.last_track_x = d.local_x;
                    d.last_track_y = d.local_y;
                }

                if dy > 0.05 {
                    d.bead_accum += dy;
                    // Irregular spacing (18..38px) avoids robotic dotted-line artifacts!
                    if d.bead_accum >= rng.range(18.0, 38.0) {
                        d.bead_accum = 0.0;
                        d.radius = (d.radius - 0.035).max(1.25);
                        new_trails.push((
                            WindowSurface {
                                id: sid,
                                kind: ts.kind,
                                rect: ts.rect,
                                corner_radius: 10.0,
                                top_edge_blocked: false,
                            },
                            d.local_x + rng.range(-0.9, 0.9),
                            (d.local_y - d.radius * 1.35).max(2.0),
                            rng.range(0.75, 1.35),
                        ));
                    }
                }
            }

            // Reached the bottom bezel of the window -> feed hanging meniscus drop!
            if d.local_y >= ts.rect.height - 2.0 {
                let lx = d.local_x.clamp(6.0, (ts.rect.width - 6.0).max(6.0));
                let radius = d.radius;
                self.glass_drops.swap_remove(i);
                if radius > 1.25 {
                    to_hang.push((sid, lx, ts.rect.x + lx, ts.rect.bottom(), radius));
                }
                continue;
            }

            if d.local_x < 1.0 || d.local_x > ts.rect.width - 1.0 {
                let world_x = ts.rect.x + d.local_x;
                let world_y = ts.rect.y + d.local_y;
                let r = d.radius;
                let vx = d.vx;
                self.glass_drops.swap_remove(i);
                if self.splashes.len() < self.max_splashes {
                    self.splashes.push(RainSplash {
                        x: world_x,
                        y: world_y,
                        vx: vx * 0.5,
                        vy: 30.0,
                        radius: r.clamp(1.1, 3.2),
                        life: 0.0,
                        max_life: 0.9,
                        opacity: 0.84,
                        heavy_drip: r > 2.2,
                        origin_surface_id: sid,
                    });
                }
                continue;
            }

            d.world_x = ts.rect.x + d.local_x;
            d.world_y = ts.rect.y + d.local_y;
            i += 1;
        }

        // Coalescence: overlapping drops merge organically (reshaping contour & nudging direction!).
        let mut a = 0;
        while a < self.glass_drops.len() {
            let mut b = a + 1;
            while b < self.glass_drops.len() {
                if self.glass_drops[a].surface_id != self.glass_drops[b].surface_id {
                    b += 1;
                    continue;
                }
                let dx = self.glass_drops[a].local_x - self.glass_drops[b].local_x;
                let dy = self.glass_drops[a].local_y - self.glass_drops[b].local_y;
                let merge_dist = (self.glass_drops[a].radius + self.glass_drops[b].radius) * 1.04;
                if dx * dx + dy * dy <= merge_dist * merge_dist {
                    let ra = self.glass_drops[a].radius;
                    let rb = self.glass_drops[b].radius;
                    // Realistic glass puddle ceiling ~4.65px radius.
                    let merged_r = (ra * ra + rb * rb).sqrt().min(4.65);
                    let keep_a = ra >= rb;
                    let (keeper, absorbed) = if keep_a { (a, b) } else { (b, a) };
                    let abs_vy = self.glass_drops[absorbed].vy;
                    let k = &mut self.glass_drops[keeper];
                    k.radius = merged_r;
                    k.is_trail = false;
                    k.alpha = 0.92;
                    k.age = 0.0;
                    k.stall_timer = 0.0;
                    k.asymmetry = (k.asymmetry + rng.range(0.7, 2.6)) % (std::f32::consts::TAU * 10.0);
                    k.drift_bias = rng.range(-26.0, 26.0);
                    k.vy = k.vy.max(abs_vy) + 14.0;

                    if keep_a {
                        self.glass_drops.swap_remove(b);
                    } else {
                        self.glass_drops.swap_remove(a);
                        break;
                    }
                } else {
                    b += 1;
                }
            }
            a += 1;
        }

        for (sid, rect, x0, y0, x1, y1, w) in new_segments {
            self.push_wet_track_segment(sid, rect, x0, y0, x1, y1, w);
        }

        for (surf, lx, ly, r) in new_trails {
            self.try_spawn_glass_drop(&surf, lx, ly, r, true, rng);
        }

        // Feed bottom-bezel meniscus hanging drops (compact realistic scale!).
        for (sid, lx, wx, wy, r) in to_hang {
            if let Some(existing) = self
                .hanging_drops
                .iter_mut()
                .find(|h| h.surface_id == sid && (h.local_x - lx).abs() < (h.radius + r) * 1.5)
            {
                existing.radius = (existing.radius * existing.radius + r * r * 0.55)
                    .sqrt()
                    .min(3.8);
                existing.alpha = 0.92;
            } else if self.hanging_drops.len() < self.max_hanging {
                self.hanging_drops.push(HangingDrop {
                    surface_id: sid,
                    local_x: lx,
                    world_x: wx,
                    world_y: wy,
                    radius: (r * 0.78).clamp(1.25, 2.75),
                    stretch: 1.05,
                    wobble_phase: rng.range(0.0, std::f32::consts::TAU),
                    sway_offset: 0.0,
                    occluded: false,
                    alpha: 0.90,
                });
            }
        }
    }

    fn step_hanging_drops(
        &mut self,
        cfg: &SimulationConfig,
        wind: &WindField,
        cursor: CursorInput,
        cvx: f32,
        cvy: f32,
        dt: f32,
        rng: &mut Rng,
    ) {
        let cursor_speed = (cvx * cvx + cvy * cvy).sqrt();
        let wind_x = wind.velocity_at(0.6, 0.9) * 0.008;
        let max_hang_radius = 3.15;

        let mut i = 0;
        while i < self.hanging_drops.len() {
            let sid = self.hanging_drops[i].surface_id;
            let Some(ts) = self.tracked.get(&sid).copied() else {
                self.hanging_drops.swap_remove(i);
                continue;
            };

            let h = &mut self.hanging_drops[i];
            if cfg.intensity > 0.05 {
                h.radius += dt * (0.09 + 0.24 * cfg.intensity + 0.14 * cfg.storm_factor);
            }
            h.wobble_phase += dt * 4.2;
            let target_sway = wind_x + h.wobble_phase.sin() * 0.45;
            h.sway_offset += (target_sway - h.sway_offset) * (dt * 6.0).min(1.0);
            h.world_x = ts.rect.x + h.local_x + h.sway_offset;
            h.world_y = ts.rect.bottom();

            let load = ((h.radius - 1.25) / (max_hang_radius - 1.25)).clamp(0.0, 1.15);
            h.stretch = 1.0 + load * load * 0.72;

            let mut detach = h.radius >= max_hang_radius;

            if !detach && cursor.active && !h.occluded && cursor_speed > 24.0 {
                let dist = ((h.world_x - cursor.x).powi(2) + (h.world_y - cursor.y).powi(2)).sqrt();
                if dist < 22.0 {
                    detach = true;
                }
            }

            if detach {
                let drop_item = self.hanging_drops.swap_remove(i);
                if self.splashes.len() < self.max_splashes {
                    self.splashes.push(RainSplash {
                        x: drop_item.world_x,
                        y: drop_item.world_y + drop_item.radius * drop_item.stretch * 0.45,
                        vx: wind_x * 16.0 + rng.range(-8.0, 8.0),
                        vy: 48.0,
                        radius: (drop_item.radius * 0.72).clamp(1.3, 2.5),
                        life: 0.0,
                        max_life: 1.8,
                        opacity: 0.90,
                        heavy_drip: true,
                        origin_surface_id: sid,
                    });
                }
            } else {
                i += 1;
            }
        }
    }

    fn step_splashes(&mut self, height: f32, cfg: &SimulationConfig, dt: f32, rng: &mut Rng) {
        const GRAVITY: f32 = 560.0;
        let surfaces_snapshot = self.ordered_surfaces.clone();

        let mut i = 0;
        while i < self.splashes.len() {
            let mut p = self.splashes[i];
            let prev_y = p.y;
            p.life += dt;
            if p.life >= p.max_life {
                self.splashes.swap_remove(i);
                continue;
            }

            p.vy += GRAVITY * dt;
            p.x += p.vx * dt;
            p.y += p.vy * dt;

            let mut hit_lower = false;
            if p.heavy_drip && p.vy > 0.0 {
                for surf in &surfaces_snapshot {
                    if surf.id == p.origin_surface_id {
                        continue;
                    }
                    let enabled = match surf.kind {
                        SurfaceKind::Window => cfg.accumulate_windows,
                        SurfaceKind::Dock => cfg.accumulate_dock,
                        SurfaceKind::Ground => cfg.accumulate_ground,
                    };
                    if !enabled {
                        continue;
                    }
                    if p.x >= surf.rect.x
                        && p.x <= surf.rect.right()
                        && prev_y <= surf.rect.y + 4.5
                        && p.y >= surf.rect.y
                        && !self.is_point_occluded(surf.id, p.x, surf.rect.y + 1.0)
                    {
                        self.spawn_impact_splash(p.x, surf.rect.y, 3, surf.id, rng);
                        self.try_spawn_glass_drop(
                            surf,
                            p.x - surf.rect.x,
                            rng.range(4.0, 12.0),
                            p.radius.clamp(1.6, 2.8),
                            false,
                            rng,
                        );
                        hit_lower = true;
                        break;
                    }
                }
            }

            if !hit_lower && p.y >= height {
                if p.heavy_drip {
                    self.spawn_impact_splash(p.x, height, 3, 0, rng);
                }
                hit_lower = true;
            }

            if hit_lower {
                self.splashes.swap_remove(i);
            } else {
                let progress = (p.life / p.max_life).clamp(0.0, 1.0);
                p.opacity = if p.heavy_drip {
                    0.88
                } else {
                    (1.0 - progress) * 0.78
                };
                self.splashes[i] = p;
                i += 1;
            }
        }
    }

    pub fn streaks(&self) -> &[RainStreak] {
        &self.streaks
    }

    pub fn glass_drops(&self) -> &[GlassDrop] {
        &self.glass_drops
    }

    pub fn wet_tracks(&self) -> &[WetTrackSegment] {
        &self.wet_tracks
    }

    pub fn hanging_drops(&self) -> &[HangingDrop] {
        &self.hanging_drops
    }

    pub fn splashes(&self) -> &[RainSplash] {
        &self.splashes
    }

    /// Seeds realistic power-law condensation (fine micro-mist + natural resting beads + few active runners).
    pub fn seed_wet_windows(&mut self, cfg: &SimulationConfig, rng: &mut Rng) {
        let snapshot = self.ordered_surfaces.clone();
        for surf in &snapshot {
            let allow = match surf.kind {
                SurfaceKind::Window => cfg.accumulate_windows,
                SurfaceKind::Dock => cfg.accumulate_dock,
                SurfaceKind::Ground => false,
            };
            if !allow {
                continue;
            }
            let drop_count =
                ((surf.rect.width * surf.rect.height) / 3000.0).clamp(12.0, 42.0) as usize;
            for _ in 0..drop_count {
                let lx = rng.range(8.0, (surf.rect.width - 8.0).max(9.0));
                let ly = rng.range(8.0, (surf.rect.height - 10.0).max(9.0));
                let roll = rng.next_f32();
                let r = if roll < 0.45 {
                    rng.range(1.15, 1.95)
                } else if roll < 0.80 {
                    rng.range(2.0, 3.15)
                } else {
                    rng.range(3.25, 4.35)
                };
                self.try_spawn_glass_drop(surf, lx, ly, r, false, rng);
            }
            if surf.kind == SurfaceKind::Window {
                let hang_count = (surf.rect.width / 68.0).clamp(2.0, 7.0) as usize;
                for _ in 0..hang_count {
                    if self.hanging_drops.len() >= self.max_hanging {
                        break;
                    }
                    let lx = rng.range(16.0, (surf.rect.width - 16.0).max(17.0));
                    let wx = surf.rect.x + lx;
                    let wy = surf.rect.bottom();
                    if !self.is_point_occluded(surf.id, wx, wy + 1.0) {
                        self.hanging_drops.push(HangingDrop {
                            surface_id: surf.id,
                            local_x: lx,
                            world_x: wx,
                            world_y: wy,
                            radius: rng.range(1.45, 2.55),
                            stretch: 1.15,
                            wobble_phase: rng.range(0.0, std::f32::consts::TAU),
                            sway_offset: 0.0,
                            occluded: false,
                            alpha: 0.90,
                        });
                    }
                }
            }
        }
        self.update_occlusion();
    }
}
