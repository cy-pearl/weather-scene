//! Main desktop snow simulation world tying together wind, falling flakes,
//! surface heightfields, cursor sweeping, window motion shedding, and chunk bursts.

use std::collections::HashMap;

use crate::heightfield::{Rng, SurfaceDrift};
use crate::rain::{GlassDrop, HangingDrop, RainSplash, RainStreak, RainSystem, WetTrackSegment};
use crate::types::{
    CursorInput, DriftColumn, FallingChunk, Flake, IntensityPreset, Rect, SimulationConfig,
    SimulationStats, SprayParticle, SurfaceKind, WeatherMode, WindowSurface,
};
use crate::wind::WindField;

/// Reserved surface ID for the bottom edge of the display.
pub const GROUND_SURFACE_ID: u64 = 0;

/// Stateful physics world for a single display (or virtual viewport).
pub struct World {
    width: f32,
    height: f32,
    config: SimulationConfig,
    wind: WindField,
    rng: Rng,
    flakes: Vec<Flake>,
    spray: Vec<SprayParticle>,
    chunks: Vec<FallingChunk>,
    /// Ordered front-to-back windows/Dock followed by Ground at the end.
    drifts: Vec<SurfaceDrift>,
    /// Cached renderable columns refreshed after each `step`.
    render_columns: Vec<DriftColumn>,
    rain: RainSystem,
    cursor: CursorInput,
    prev_cursor: CursorInput,
    spawn_accumulator: f32,
    paused: bool,
}

impl World {
    /// Creates a new simulation world for a viewport of `(width, height)` logical pixels.
    pub fn new(width: f32, height: f32, config: SimulationConfig) -> Self {
        Self::with_seed(width, height, config, 0xF057_7E11_2026_0101)
    }

    /// Creates a deterministic simulation world with an explicit PRNG seed.
    pub fn with_seed(width: f32, height: f32, config: SimulationConfig, seed: u64) -> Self {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let mut world = Self {
            width,
            height,
            config,
            wind: WindField::new(),
            rng: Rng::new(seed),
            flakes: Vec::with_capacity(config.max_flakes),
            spray: Vec::with_capacity(config.max_spray),
            chunks: Vec::new(),
            drifts: Vec::new(),
            render_columns: Vec::new(),
            rain: RainSystem::new(),
            cursor: CursorInput::default(),
            prev_cursor: CursorInput::default(),
            spawn_accumulator: 0.0,
            paused: false,
        };
        world.ensure_ground_surface();
        if config.mode == WeatherMode::Snow {
            world.seed_initial_flakes();
        }
        world
    }

    /// Pre-populates airborne snow across the viewport so snow feels alive immediately.
    fn seed_initial_flakes(&mut self) {
        let target = ((self.config.max_flakes as f32) * self.config.intensity * 0.55) as usize;
        for _ in 0..target {
            let mut flake = self.make_flake();
            flake.y = self.rng.range(0.0, self.height);
            self.flakes.push(flake);
        }
    }

    fn ensure_ground_surface(&mut self) {
        let ground_rect = Rect::new(0.0, self.height, self.width, 4.0);
        if let Some(existing) = self
            .drifts
            .iter_mut()
            .find(|d| d.surface_id == GROUND_SURFACE_ID)
        {
            let mut dummy = Vec::new();
            existing.sync_rect(
                ground_rect,
                0.0,
                0.0,
                &mut self.rng,
                &mut dummy,
                0,
            );
        } else {
            self.drifts.push(SurfaceDrift::new(
                GROUND_SURFACE_ID,
                SurfaceKind::Ground,
                ground_rect,
                0.0,
                self.config.cell_width,
            ));
        }
    }

    /// Updates viewport dimensions (e.g. display resolution change or window resize).
    pub fn resize(&mut self, width: f32, height: f32) {
        self.width = width.max(1.0);
        self.height = height.max(1.0);
        self.ensure_ground_surface();
    }

    pub fn set_config(&mut self, config: SimulationConfig) {
        let old_mode = self.config.mode;
        let old_windows = self.config.accumulate_windows;
        let old_dock = self.config.accumulate_dock;
        let old_ground = self.config.accumulate_ground;
        self.config = config;

        if old_mode != config.mode {
            match config.mode {
                WeatherMode::Rain => {
                    self.flakes.clear();
                    self.chunks.clear();
                    self.spray.clear();
                    for drift in &mut self.drifts {
                        drift.clear();
                    }
                    self.render_columns.clear();
                }
                WeatherMode::Snow => {
                    self.rain.clear();
                    self.seed_initial_flakes();
                }
            }
        }

        // If user turns off an accumulation category, release its existing snow naturally.
        for drift in &mut self.drifts {
            match drift.kind {
                SurfaceKind::Window if old_windows && !config.accumulate_windows => {
                    let mut dropped = drift.extract_falling_chunks(&mut self.rng);
                    self.chunks.append(&mut dropped);
                    drift.clear();
                }
                SurfaceKind::Dock if old_dock && !config.accumulate_dock => {
                    drift.clear();
                }
                SurfaceKind::Ground if old_ground && !config.accumulate_ground => {
                    drift.clear();
                }
                _ => {}
            }
        }
    }

    pub fn config(&self) -> SimulationConfig {
        self.config
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn set_cursor(&mut self, cursor: CursorInput) {
        self.cursor = cursor;
    }

    /// Clears all accumulated snow drifts, rain glass drops, hanging drops, chunks, and spray.
    pub fn clear_snow(&mut self) {
        for drift in &mut self.drifts {
            drift.clear();
        }
        self.chunks.clear();
        self.spray.clear();
        self.render_columns.clear();
        self.rain.clear();
    }

    /// Seeds realistic clinging and hanging raindrops across currently tracked windows.
    pub fn seed_wet_windows(&mut self) {
        self.rain.seed_wet_windows(&self.config, &mut self.rng);
    }

    /// Synchronizes OS desktop surfaces (ordered front-to-back in Z-order).
    ///
    /// - Surviving surfaces retain and slide/shed their snow based on motion.
    /// - Disappeared window surfaces drop their accumulated snow as `FallingChunk`s.
    /// - Occluded top-edge segments are automatically masked by windows in front.
    pub fn sync_surfaces(&mut self, surfaces: &[WindowSurface], dt: f32) {
        let clamped_dt = dt.clamp(0.0, 0.1);

        // Extract existing drifts by surface ID for O(1) reconciliation.
        let mut previous: HashMap<u64, SurfaceDrift> =
            HashMap::with_capacity(self.drifts.len());
        let mut ground = None;
        for d in self.drifts.drain(..) {
            if d.surface_id == GROUND_SURFACE_ID {
                ground = Some(d);
            } else {
                previous.insert(d.surface_id, d);
            }
        }

        let mut next_drifts = Vec::with_capacity(surfaces.len() + 1);
        let mut front_rects: Vec<Rect> = Vec::with_capacity(surfaces.len());

        for surf in surfaces {
            if surf.id == GROUND_SURFACE_ID || surf.rect.width < 12.0 || surf.rect.height < 4.0 {
                continue;
            }
            let allow_kind = match surf.kind {
                SurfaceKind::Window => self.config.accumulate_windows,
                SurfaceKind::Dock => self.config.accumulate_dock,
                SurfaceKind::Ground => self.config.accumulate_ground,
            };

            let mut drift = if let Some(mut old) = previous.remove(&surf.id) {
                old.kind = surf.kind;
                old.sync_rect(
                    surf.rect,
                    surf.corner_radius,
                    clamped_dt,
                    &mut self.rng,
                    &mut self.spray,
                    self.config.max_spray,
                );
                if !allow_kind {
                    old.clear();
                }
                old
            } else {
                SurfaceDrift::new(
                    surf.id,
                    surf.kind,
                    surf.rect,
                    surf.corner_radius,
                    self.config.cell_width,
                )
            };

            drift.apply_occlusion(&front_rects, surf.top_edge_blocked);
            front_rects.push(surf.rect);
            next_drifts.push(drift);
        }

        // Any previously tracked window that disappeared (closed or minimized) drops its snow!
        for (_, vanished) in previous {
            if vanished.kind == SurfaceKind::Window && vanished.total_snow() > 0.5 {
                let mut dropped = vanished.extract_falling_chunks(&mut self.rng);
                self.chunks.append(&mut dropped);
            }
        }

        let mut ground_drift = ground.unwrap_or_else(|| {
            SurfaceDrift::new(
                GROUND_SURFACE_ID,
                SurfaceKind::Ground,
                Rect::new(0.0, self.height, self.width, 4.0),
                0.0,
                self.config.cell_width,
            )
        });
        if !self.config.accumulate_ground {
            ground_drift.clear();
        }
        next_drifts.push(ground_drift);
        self.drifts = next_drifts;

        // Keep rain surface tracking synchronized in lockstep so mode switches & shakes work instantly.
        self.rain.sync_surfaces(surfaces, clamped_dt, &mut self.rng);
    }

    /// Advances the entire physics world by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        if self.paused {
            return;
        }
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 {
            return;
        }

        self.wind.step(
            self.config.wind_mode,
            self.config.wind,
            self.config.storm_factor,
            dt,
        );

        // Compute cursor velocity for snow sweeping, rain smearing & air wake.
        let (cvx, cvy) = if self.cursor.active && self.prev_cursor.active {
            (
                (self.cursor.x - self.prev_cursor.x) / dt,
                (self.cursor.y - self.prev_cursor.y) / dt,
            )
        } else {
            (0.0, 0.0)
        };
        self.prev_cursor = self.cursor;

        if self.config.mode == WeatherMode::Rain {
            self.rain.step(
                self.width,
                self.height,
                &self.config,
                &self.wind,
                self.cursor,
                cvx,
                cvy,
                dt,
                &mut self.rng,
            );
            self.render_columns.clear();
            return;
        }

        // 1. Spawn new snowflakes according to intensity.
        self.spawn_flakes(dt);

        // 2. Step airborne snowflakes & handle landing on surfaces.
        self.step_flakes(dt, cvx, cvy);

        // 3. Step falling snow chunks (from closed/minimized windows) & burst on impact.
        self.step_chunks(dt);

        // 4. Step spray particles.
        self.step_spray(dt);

        // 5. Cursor sweeping, slumping, and melting on drifts.
        for drift in &mut self.drifts {
            let max_h = match drift.kind {
                SurfaceKind::Ground => self.config.max_ground_drift,
                SurfaceKind::Dock | SurfaceKind::Window => self.config.max_window_drift,
            };
            if self.cursor.active {
                drift.sweep_cursor(
                    self.cursor.x,
                    self.cursor.y,
                    cvx,
                    cvy,
                    26.0,
                    &mut self.rng,
                    &mut self.spray,
                    self.config.max_spray,
                );
            }
            drift.slump(max_h, 2);
            if self.config.melt_enabled {
                drift.melt(self.config.melt_rate, dt);
            }
        }

        // 6. Rebuild flat render column cache.
        self.render_columns.clear();
        for drift in &self.drifts {
            drift.emit_columns(&mut self.render_columns);
        }
    }

    fn make_flake(&mut self) -> Flake {
        let depth = self.rng.range(0.30, 1.0);
        let storm = self.config.storm_factor.clamp(0.0, 1.0);
        let size_scale = 0.84 + 0.34 * storm;
        let radius = (1.1 + depth * 2.95) * size_scale + self.rng.range(-0.2, 0.35);

        let w_cur = self.wind.current_wind();
        let side_prob = (w_cur.abs() * 0.38).clamp(0.0, 0.36);
        let (x, y) = if side_prob > 0.06 && self.rng.next_f32() < side_prob {
            let sx = if w_cur > 0.0 {
                self.rng.range(-44.0, -4.0)
            } else {
                self.rng.range(self.width + 4.0, self.width + 44.0)
            };
            (sx, self.rng.range(0.0, self.height * 0.9))
        } else {
            let margin = 130.0 + storm * 140.0;
            (
                self.rng.range(-margin, self.width + margin),
                self.rng.range(-30.0, -4.0),
            )
        };

        let speed_scale = 0.82 + 0.62 * storm;
        let vy = (26.0 + depth * 54.0) * speed_scale * self.rng.range(0.85, 1.15);
        Flake {
            x,
            y,
            vx: w_cur * (65.0 + storm * 95.0) * depth,
            vy,
            radius: radius.max(0.95),
            depth,
            phase: self.rng.range(0.0, std::f32::consts::TAU),
            sway_freq: self.rng.range(0.8, 2.2 + storm * 1.4),
            opacity: (0.35 + depth * 0.60).clamp(0.25, 0.98),
        }
    }

    fn spawn_flakes(&mut self, dt: f32) {
        let intensity = self.config.intensity.clamp(0.0, 1.0);
        if intensity <= 0.001 {
            return;
        }
        let target_count = ((self.config.max_flakes as f32) * intensity) as usize;
        if self.flakes.len() >= target_count {
            return;
        }
        let storm = self.config.storm_factor.clamp(0.0, 1.0);
        let rate = (self.width / 1280.0).clamp(0.5, 2.5)
            * (14.0 + intensity * 120.0 + storm * 165.0);
        self.spawn_accumulator += rate * dt;
        let to_spawn = (self.spawn_accumulator as usize).min(target_count - self.flakes.len());
        self.spawn_accumulator -= to_spawn as f32;

        for _ in 0..to_spawn {
            let flake = self.make_flake();
            self.flakes.push(flake);
        }
    }

    fn step_flakes(&mut self, dt: f32, cvx: f32, cvy: f32) {
        let t = self.wind.time();
        let inv_h = 1.0 / self.height.max(1.0);
        let cursor_speed = (cvx * cvx + cvy * cvy).sqrt();

        let mut i = 0;
        while i < self.flakes.len() {
            let mut flake = self.flakes[i];
            let prev_y = flake.y;

            let wind_vx = self.wind.velocity_at((flake.y * inv_h).clamp(0.0, 1.0), flake.depth);
            let sway = (t * flake.sway_freq + flake.phase).sin() * (14.0 + 16.0 * flake.depth);
            let target_vx = wind_vx + sway;
            flake.vx += (target_vx - flake.vx) * (dt * 3.0).min(1.0);

            // Subtle air wake when cursor moves near airborne flakes.
            if self.cursor.active && cursor_speed > 40.0 {
                let dx = flake.x - self.cursor.x;
                let dy = flake.y - self.cursor.y;
                let dist_sq = dx * dx + dy * dy;
                let wake_r = 52.0;
                if dist_sq < wake_r * wake_r {
                    let factor = (1.0 - dist_sq.sqrt() / wake_r) * dt * 4.5;
                    flake.vx += cvx * factor * 0.28;
                    flake.vy += cvy * factor * 0.12;
                }
            }

            flake.x += flake.vx * dt;
            flake.y += flake.vy * dt;

            // Wrap horizontally across padded screen margins.
            let margin = 130.0;
            if flake.x < -margin {
                flake.x += self.width + margin * 2.0;
            } else if flake.x > self.width + margin {
                flake.x -= self.width + margin * 2.0;
            }

            // Check landing on visible surfaces (only foreground-ish flakes settle prominently,
            // deep background flakes can pass gently or settle lightly).
            let mut landed = false;
            if flake.y >= 0.0 && flake.vy > 0.0 {
                for drift in &mut self.drifts {
                    let enabled = match drift.kind {
                        SurfaceKind::Ground => self.config.accumulate_ground,
                        SurfaceKind::Dock => self.config.accumulate_dock,
                        SurfaceKind::Window => self.config.accumulate_windows,
                    };
                    if !enabled {
                        continue;
                    }
                    // Far background flakes pass behind windows and only hit the ground.
                    if drift.kind == SurfaceKind::Window && flake.depth < 0.48 {
                        continue;
                    }

                    if let Some(surface_y) = drift.landing_y_at(flake.x) {
                        if prev_y <= surface_y + 2.5 && flake.y >= surface_y {
                            let max_h = match drift.kind {
                                SurfaceKind::Ground => self.config.max_ground_drift,
                                SurfaceKind::Dock | SurfaceKind::Window => {
                                    self.config.max_window_drift
                                }
                            };
                            let amount = 0.55 + flake.radius * 0.28;
                            drift.deposit_at(flake.x, amount, max_h);
                            landed = true;
                            break;
                        }
                    }
                }
            }

            if landed || flake.y > self.height + 16.0 {
                // Recycle or retire flake depending on current intensity target.
                let target_count =
                    ((self.config.max_flakes as f32) * self.config.intensity.clamp(0.0, 1.0))
                        as usize;
                if self.flakes.len() <= target_count && self.config.intensity > 0.001 {
                    self.flakes[i] = self.make_flake();
                    i += 1;
                } else {
                    self.flakes.swap_remove(i);
                }
            } else {
                self.flakes[i] = flake;
                i += 1;
            }
        }
    }

    fn step_chunks(&mut self, dt: f32) {
        const GRAVITY: f32 = 620.0;
        let mut i = 0;
        while i < self.chunks.len() {
            let mut chunk = self.chunks[i];
            let prev_y = chunk.y;
            chunk.vy += GRAVITY * dt;
            chunk.vx *= (1.0 - dt * 0.8).max(0.0);
            chunk.x += chunk.vx * dt;
            chunk.y += chunk.vy * dt;

            let mut impacted = false;
            for drift in &mut self.drifts {
                if drift.surface_id == chunk.origin_surface_id {
                    continue;
                }
                let enabled = match drift.kind {
                    SurfaceKind::Ground => self.config.accumulate_ground,
                    SurfaceKind::Dock => self.config.accumulate_dock,
                    SurfaceKind::Window => self.config.accumulate_windows,
                };
                if !enabled {
                    continue;
                }
                if let Some(surface_y) = drift.landing_y_at(chunk.x) {
                    if prev_y <= surface_y + 6.0 && chunk.y >= surface_y {
                        let max_h = match drift.kind {
                            SurfaceKind::Ground => self.config.max_ground_drift,
                            SurfaceKind::Dock | SurfaceKind::Window => self.config.max_window_drift,
                        };
                        // Deposit part of the chunk and burst the rest into powder!
                        drift.deposit_at(chunk.x, (chunk.height * 0.45).min(6.0), max_h);
                        let burst_n = ((chunk.mass * 0.35) as usize).clamp(3, 10);
                        for _ in 0..burst_n {
                            if self.spray.len() >= self.config.max_spray {
                                break;
                            }
                            self.spray.push(SprayParticle {
                                x: chunk.x + self.rng.range(-chunk.width * 0.5, chunk.width * 0.5),
                                y: surface_y - 1.5,
                                vx: chunk.vx * 0.35 + self.rng.range(-95.0, 95.0),
                                vy: -self.rng.range(45.0, 145.0),
                                radius: self.rng.range(1.4, 3.2),
                                life: 0.0,
                                max_life: self.rng.range(0.45, 1.05),
                                opacity: 0.92,
                            });
                        }
                        impacted = true;
                        break;
                    }
                }
            }

            if impacted || chunk.y > self.height + 30.0 {
                self.chunks.swap_remove(i);
            } else {
                self.chunks[i] = chunk;
                i += 1;
            }
        }
    }

    fn step_spray(&mut self, dt: f32) {
        const GRAVITY: f32 = 340.0;
        let wind_x = self.wind.velocity_at(0.5, 0.9) * 0.4;
        let mut i = 0;
        while i < self.spray.len() {
            let mut p = self.spray[i];
            p.life += dt;
            if p.life >= p.max_life || p.y > self.height + 20.0 {
                self.spray.swap_remove(i);
                continue;
            }
            p.vy += GRAVITY * dt;
            p.vx += (wind_x - p.vx) * (dt * 1.4).min(1.0);
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            let progress = (p.life / p.max_life).clamp(0.0, 1.0);
            p.opacity = (1.0 - progress) * (1.0 - progress);
            self.spray[i] = p;
            i += 1;
        }
    }

    pub fn flakes(&self) -> &[Flake] {
        &self.flakes
    }

    pub fn spray(&self) -> &[SprayParticle] {
        &self.spray
    }

    pub fn chunks(&self) -> &[FallingChunk] {
        &self.chunks
    }

    pub fn drift_columns(&self) -> &[DriftColumn] {
        &self.render_columns
    }

    pub fn apply_intensity_preset(&mut self, preset: IntensityPreset) {
        let mut cfg = self.config;
        cfg.apply_preset(preset);
        self.set_config(cfg);
    }

    pub fn apply_wind_mode(&mut self, mode: crate::types::WindMode) {
        let mut cfg = self.config;
        cfg.apply_wind_mode(mode);
        self.set_config(cfg);
    }

    /// Returns instantaneous smoothed wind direction/strength in `[-1.0, 1.0]`.
    pub fn current_wind(&self) -> f32 {
        self.wind.current_wind()
    }

    pub fn rain_streaks(&self) -> &[RainStreak] {
        self.rain.streaks()
    }

    pub fn glass_drops(&self) -> &[GlassDrop] {
        self.rain.glass_drops()
    }

    pub fn wet_tracks(&self) -> &[WetTrackSegment] {
        self.rain.wet_tracks()
    }

    pub fn hanging_drops(&self) -> &[HangingDrop] {
        self.rain.hanging_drops()
    }

    pub fn rain_splashes(&self) -> &[RainSplash] {
        self.rain.splashes()
    }

    pub fn stats(&self) -> SimulationStats {
        let total_drift_mass: f32 = self.drifts.iter().map(SurfaceDrift::total_snow).sum();
        SimulationStats {
            flake_count: self.flakes.len(),
            spray_count: self.spray.len(),
            chunk_count: self.chunks.len(),
            surface_count: self.drifts.len(),
            total_drift_mass,
            rain_streak_count: self.rain.streaks().len(),
            glass_drop_count: self.rain.glass_drops().len(),
            hanging_drop_count: self.rain.hanging_drops().len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_window(id: u64, x: f32, y: f32, w: f32, h: f32) -> WindowSurface {
        WindowSurface {
            id,
            kind: SurfaceKind::Window,
            rect: Rect::new(x, y, w, h),
            corner_radius: 10.0,
            top_edge_blocked: false,
        }
    }

    #[test]
    fn snow_accumulates_on_window_and_ground() {
        let mut cfg = SimulationConfig::default();
        cfg.intensity = 1.0;
        cfg.melt_enabled = false;
        let mut world = World::with_seed(800.0, 600.0, cfg, 42);
        let win = test_window(101, 150.0, 220.0, 400.0, 260.0);
        world.sync_surfaces(&[win], 1.0 / 60.0);

        for _ in 0..480 {
            world.step(1.0 / 60.0);
        }

        let window_cols: Vec<_> = world
            .drift_columns()
            .iter()
            .filter(|c| c.surface_id == 101)
            .collect();
        let ground_cols: Vec<_> = world
            .drift_columns()
            .iter()
            .filter(|c| c.surface_id == GROUND_SURFACE_ID)
            .collect();

        assert!(
            !window_cols.is_empty(),
            "expected snow drift to settle on window top edge"
        );
        assert!(
            !ground_cols.is_empty(),
            "expected snow drift to settle on screen bottom"
        );
    }

    #[test]
    fn occluded_window_top_does_not_collect_snow() {
        let mut cfg = SimulationConfig::default();
        cfg.intensity = 1.0;
        cfg.melt_enabled = false;
        let mut world = World::with_seed(800.0, 600.0, cfg, 7);

        // Front window completely covers the top edge of the back window.
        let front = test_window(1, 100.0, 120.0, 500.0, 350.0);
        let back = test_window(2, 180.0, 240.0, 300.0, 200.0);
        world.sync_surfaces(&[front, back], 1.0 / 60.0);

        for _ in 0..360 {
            world.step(1.0 / 60.0);
        }

        let back_cols = world
            .drift_columns()
            .iter()
            .filter(|c| c.surface_id == 2)
            .count();
        let front_cols = world
            .drift_columns()
            .iter()
            .filter(|c| c.surface_id == 1)
            .count();

        assert_eq!(back_cols, 0, "fully occluded window top should stay bare");
        assert!(front_cols > 0, "front window should accumulate snow");
    }

    #[test]
    fn closing_window_drops_snow_chunks_that_burst_into_powder() {
        let mut cfg = SimulationConfig::default();
        cfg.intensity = 1.0;
        cfg.melt_enabled = false;
        let mut world = World::with_seed(800.0, 600.0, cfg, 99);

        let win = test_window(55, 200.0, 200.0, 320.0, 200.0);
        world.sync_surfaces(&[win], 1.0 / 60.0);
        for _ in 0..420 {
            world.step(1.0 / 60.0);
        }

        let before_mass = world.stats().total_drift_mass;
        assert!(before_mass > 10.0);

        // Remove window (simulate close or minimize).
        world.sync_surfaces(&[], 1.0 / 60.0);
        assert!(
            !world.chunks().is_empty(),
            "closing a snow-covered window should spawn falling snow chunks"
        );

        let mut saw_spray_burst = false;
        for _ in 0..180 {
            world.step(1.0 / 60.0);
            if !world.spray().is_empty() {
                saw_spray_burst = true;
            }
        }
        assert!(
            saw_spray_burst,
            "falling snow chunks should burst into powder spray upon landing"
        );
    }

    #[test]
    fn dragging_window_fast_sheds_snow_as_spray() {
        let mut cfg = SimulationConfig::default();
        cfg.intensity = 1.0;
        cfg.melt_enabled = false;
        let mut world = World::with_seed(900.0, 600.0, cfg, 123);

        let mut win = test_window(77, 150.0, 220.0, 360.0, 200.0);
        world.sync_surfaces(&[win], 1.0 / 60.0);
        for _ in 0..420 {
            world.step(1.0 / 60.0);
        }

        let snow_before: f32 = world
            .drift_columns()
            .iter()
            .filter(|c| c.surface_id == 77)
            .map(|c| c.height)
            .sum();
        assert!(snow_before > 15.0);

        // Rapidly drag/shake the window horizontally.
        for step in 0..16 {
            let dir = if step % 2 == 0 { 1.0 } else { -1.0 };
            win.rect.x += dir * 24.0;
            world.sync_surfaces(&[win], 1.0 / 60.0);
            world.step(1.0 / 60.0);
        }

        let snow_after: f32 = world
            .drift_columns()
            .iter()
            .filter(|c| c.surface_id == 77)
            .map(|c| c.height)
            .sum();
        assert!(
            snow_after < snow_before * 0.75,
            "shaking window should shed significant snow (before={snow_before}, after={snow_after})"
        );
        assert!(
            !world.spray().is_empty(),
            "shed snow should spawn visible spray particles"
        );
    }

    #[test]
    fn cursor_sweep_parts_drift_and_creates_spray() {
        let mut cfg = SimulationConfig::default();
        cfg.intensity = 1.0;
        cfg.melt_enabled = false;
        let mut world = World::with_seed(600.0, 400.0, cfg, 555);
        for _ in 0..450 {
            world.step(1.0 / 60.0);
        }

        let mass_before = world.stats().total_drift_mass;
        assert!(mass_before > 20.0);

        // Sweep cursor briskly across the bottom drift.
        for k in 0..20 {
            world.set_cursor(CursorInput {
                x: 80.0 + k as f32 * 22.0,
                y: 392.0,
                active: true,
            });
            world.step(1.0 / 60.0);
        }

        assert!(
            world.stats().total_drift_mass < mass_before,
            "sweeping cursor through drift should reduce snow volume"
        );
        assert!(
            !world.spray().is_empty(),
            "sweeping cursor should kick up snow spray"
        );
    }

    #[test]
    fn melting_thaws_accumulated_snow_to_zero() {
        let mut cfg = SimulationConfig::default();
        cfg.intensity = 1.0;
        cfg.melt_enabled = false;
        let mut world = World::with_seed(500.0, 400.0, cfg, 888);
        for _ in 0..360 {
            world.step(1.0 / 60.0);
        }
        assert!(world.stats().total_drift_mass > 10.0);

        // Turn off snowfall and enable fast melting.
        cfg.intensity = 0.0;
        cfg.melt_enabled = true;
        cfg.melt_rate = 12.0;
        world.set_config(cfg);

        // Allow slow airborne flakes to finish falling, retire, and melt away.
        for _ in 0..900 {
            world.step(1.0 / 60.0);
        }
        assert!(
            world.flakes().is_empty(),
            "all airborne flakes should retire when intensity is 0"
        );
        assert!(
            world.stats().total_drift_mass < 0.01,
            "snow should fully melt when snowfall stops (remaining={})",
            world.stats().total_drift_mass
        );
    }

    #[test]
    fn simulation_stays_finite_over_long_run() {
        let mut world = World::with_seed(1440.0, 900.0, SimulationConfig::default(), 2026);
        let win = test_window(10, 200.0, 180.0, 640.0, 420.0);
        world.sync_surfaces(&[win], 1.0 / 60.0);

        for _ in 0..2000 {
            world.step(1.0 / 60.0);
        }

        for f in world.flakes() {
            assert!(f.x.is_finite() && f.y.is_finite() && f.radius.is_finite());
        }
        for c in world.drift_columns() {
            assert!(c.x.is_finite() && c.base_y.is_finite() && c.height.is_finite());
        }
    }

    #[test]
    fn rain_clings_to_window_glass_and_hangs_under_bottom_edge() {
        let mut cfg = SimulationConfig::default();
        cfg.mode = WeatherMode::Rain;
        cfg.intensity = 1.0;
        let mut world = World::with_seed(900.0, 640.0, cfg, 701);

        let win = test_window(201, 180.0, 140.0, 460.0, 220.0);
        world.sync_surfaces(&[win], 1.0 / 60.0);

        let mut saw_streaks = false;
        let mut saw_glass_drops = false;
        let mut saw_trails = false;
        let mut saw_hanging = false;

        for _ in 0..720 {
            world.step(1.0 / 60.0);
            if !world.rain_streaks().is_empty() {
                saw_streaks = true;
            }
            if !world.glass_drops().is_empty() {
                saw_glass_drops = true;
            }
            if world.glass_drops().iter().any(|d| d.is_trail) {
                saw_trails = true;
            }
            if !world.hanging_drops().is_empty() {
                saw_hanging = true;
            }
        }

        assert!(saw_streaks, "rain mode should spawn falling rain streaks");
        assert!(saw_glass_drops, "rain should cling as beads on window glass");
        assert!(
            saw_trails,
            "running glass drops should leave behind micro-droplet trails"
        );
        assert!(
            saw_hanging,
            "running glass drops reaching window bottom should hang under the edge"
        );
    }

    #[test]
    fn rain_respects_window_z_occlusion() {
        let mut cfg = SimulationConfig::default();
        cfg.mode = WeatherMode::Rain;
        cfg.intensity = 1.0;
        let mut world = World::with_seed(900.0, 640.0, cfg, 702);

        // Front window completely covers back window.
        let front = test_window(1, 100.0, 100.0, 600.0, 400.0);
        let back = test_window(2, 180.0, 160.0, 320.0, 220.0);
        world.sync_surfaces(&[front, back], 1.0 / 60.0);

        for _ in 0..360 {
            world.step(1.0 / 60.0);
        }

        let visible_back_drops = world
            .glass_drops()
            .iter()
            .filter(|d| d.surface_id == 2 && !d.occluded)
            .count();
        let visible_front_drops = world
            .glass_drops()
            .iter()
            .filter(|d| d.surface_id == 1 && !d.occluded)
            .count();

        assert_eq!(
            visible_back_drops, 0,
            "occluded back window should not show clinging drops"
        );
        assert!(
            visible_front_drops > 0,
            "exposed front window should collect glass drops"
        );
    }

    #[test]
    fn shaking_and_closing_wet_window_throws_off_drops() {
        let mut cfg = SimulationConfig::default();
        cfg.mode = WeatherMode::Rain;
        cfg.intensity = 0.8;
        let mut world = World::with_seed(900.0, 640.0, cfg, 703);

        let mut win = test_window(301, 200.0, 150.0, 400.0, 220.0);
        world.sync_surfaces(&[win], 1.0 / 60.0);
        world.seed_wet_windows();

        let before = world.glass_drops().len() + world.hanging_drops().len();
        assert!(before > 10, "expected seeded wet window drops");

        // Shake window vigorously to fling clinging/hanging drops off.
        for step in 0..14 {
            let dir = if step % 2 == 0 { 1.0 } else { -1.0 };
            win.rect.x += dir * 28.0;
            world.sync_surfaces(&[win], 1.0 / 60.0);
            world.step(1.0 / 60.0);
        }
        assert!(
            !world.rain_splashes().is_empty(),
            "shaking a wet window should fling droplets off as splashes"
        );

        // Close the window completely: all remaining drops should detach.
        world.sync_surfaces(&[], 1.0 / 60.0);
        assert!(
            world.glass_drops().is_empty() && world.hanging_drops().is_empty(),
            "closing window should release all attached glass and hanging drops"
        );
    }

    #[test]
    fn cursor_smears_glass_drops_along_pointer_velocity() {
        let mut cfg = SimulationConfig::default();
        cfg.mode = WeatherMode::Rain;
        cfg.intensity = 0.0;
        let mut world = World::with_seed(900.0, 640.0, cfg, 704);

        let win = test_window(401, 200.0, 140.0, 380.0, 240.0);
        world.sync_surfaces(&[win], 1.0 / 60.0);
        world.seed_wet_windows();

        // Sweep horizontally across the middle of the window pane.
        let mut smeared_vx_peak = 0.0f32;
        for k in 0..18 {
            world.set_cursor(CursorInput {
                x: 210.0 + k as f32 * 20.0,
                y: 250.0,
                active: true,
            });
            world.step(1.0 / 60.0);
            for d in world.glass_drops() {
                smeared_vx_peak = smeared_vx_peak.max(d.vx.abs());
            }
        }

        assert!(
            smeared_vx_peak > 40.0,
            "cursor sweep should impart lateral smear velocity to glass drops (peak={smeared_vx_peak})"
        );
    }

    #[test]
    fn intensity_presets_scale_snow_and_rain_monotonically() {
        let mut counts_snow = Vec::new();
        for preset in [
            IntensityPreset::Light,
            IntensityPreset::Moderate,
            IntensityPreset::Heavy,
            IntensityPreset::Storm,
        ] {
            let mut cfg = SimulationConfig::default();
            cfg.mode = WeatherMode::Snow;
            cfg.apply_preset(preset);
            let mut world = World::with_seed(1200.0, 720.0, cfg, 901);
            for _ in 0..300 {
                world.step(1.0 / 60.0);
            }
            counts_snow.push(world.flakes().len());
        }
        assert!(
            counts_snow[0] < counts_snow[1]
                && counts_snow[1] < counts_snow[2]
                && counts_snow[2] < counts_snow[3],
            "expected Snow presets Light < Moderate < Heavy < Storm, got {counts_snow:?}"
        );

        let mut counts_rain = Vec::new();
        for preset in [
            IntensityPreset::Light,
            IntensityPreset::Moderate,
            IntensityPreset::Heavy,
            IntensityPreset::Storm,
        ] {
            let mut cfg = SimulationConfig::default();
            cfg.mode = WeatherMode::Rain;
            cfg.apply_preset(preset);
            let mut world = World::with_seed(1200.0, 720.0, cfg, 902);
            for _ in 0..180 {
                world.step(1.0 / 60.0);
            }
            counts_rain.push(world.rain_streaks().len());
        }
        assert!(
            counts_rain[0] < counts_rain[1]
                && counts_rain[1] < counts_rain[2]
                && counts_rain[2] < counts_rain[3],
            "expected Rain presets Light < Moderate < Heavy < Storm, got {counts_rain:?}"
        );
    }

    #[test]
    fn running_glass_drops_leave_continuous_wet_capillary_tracks() {
        let mut cfg = SimulationConfig::default();
        cfg.mode = WeatherMode::Rain;
        cfg.apply_preset(IntensityPreset::Heavy);
        let mut world = World::with_seed(900.0, 640.0, cfg, 903);

        let win = test_window(501, 180.0, 120.0, 460.0, 240.0);
        world.sync_surfaces(&[win], 1.0 / 60.0);
        world.seed_wet_windows();

        let mut saw_wet_tracks = false;
        for _ in 0..360 {
            world.step(1.0 / 60.0);
            if !world.wet_tracks().is_empty() {
                saw_wet_tracks = true;
            }
        }
        assert!(
            saw_wet_tracks,
            "sliding glass drops should emit continuous wet capillary track segments"
        );
    }

    #[test]
    fn wind_modes_control_direction_and_survive_intensity_preset_changes() {
        use crate::types::WindMode;

        // 1. WindMode::Left produces negative horizontal velocities & survives preset change.
        let mut cfg = SimulationConfig::default();
        cfg.mode = WeatherMode::Rain;
        cfg.apply_wind_mode(WindMode::Left);
        cfg.apply_preset(IntensityPreset::Storm);
        assert_eq!(cfg.wind_mode, WindMode::Left);
        assert!(cfg.wind < -0.5, "Storm preset should preserve Left wind direction");

        let mut left_world = World::with_seed(1000.0, 600.0, cfg, 910);
        for _ in 0..120 {
            left_world.step(1.0 / 60.0);
        }
        assert!(left_world.current_wind() < -0.4);
        let avg_vx: f32 = left_world.rain_streaks().iter().map(|s| s.vx).sum::<f32>()
            / left_world.rain_streaks().len().max(1) as f32;
        assert!(avg_vx < -50.0, "Left wind should blow rain strongly leftward (avg_vx={avg_vx})");

        // 2. WindMode::Calm stays vertical even after switching presets.
        cfg.apply_wind_mode(WindMode::Calm);
        cfg.apply_preset(IntensityPreset::Heavy);
        assert_eq!(cfg.wind_mode, WindMode::Calm);
        assert_eq!(cfg.wind, 0.0);

        // 3. WindMode::Random smoothly reverses between positive and negative over time.
        cfg.apply_wind_mode(WindMode::Random);
        cfg.apply_preset(IntensityPreset::Heavy);
        let mut rand_world = World::with_seed(1000.0, 600.0, cfg, 911);
        let mut min_w = f32::INFINITY;
        let mut max_w = f32::NEG_INFINITY;
        for _ in 0..1600 {
            rand_world.step(1.0 / 60.0);
            let w = rand_world.current_wind();
            min_w = min_w.min(w);
            max_w = max_w.max(w);
        }
        assert!(
            min_w < -0.15 && max_w > 0.15,
            "Random wind mode should oscillate across both left and right (min={min_w}, max={max_w})"
        );
    }

    #[test]
    fn maximized_front_window_occludes_background_windows_snow_and_rain() {
        let mut cfg = SimulationConfig::default();
        cfg.intensity = 1.0;
        cfg.melt_enabled = false;
        let mut world = World::with_seed(1440.0, 900.0, cfg, 950);

        // Background windows A & B sit open and collect snow first.
        let win_a = test_window(10, 140.0, 110.0, 820.0, 520.0);
        let win_b = test_window(20, 320.0, 540.0, 680.0, 260.0);
        world.sync_surfaces(&[win_a, win_b], 1.0 / 60.0);
        for _ in 0..360 {
            world.step(1.0 / 60.0);
        }
        assert!(
            world.drift_columns().iter().any(|c| c.surface_id == 10),
            "background window A should have snow before C is focused"
        );
        assert!(
            world.drift_columns().iter().any(|c| c.surface_id == 20),
            "background window B should have snow before C is focused"
        );

        // Now user activates maximized foreground window C touching the menu bar (top_edge_blocked = true).
        let win_c = WindowSurface {
            id: 30,
            kind: SurfaceKind::Window,
            rect: Rect::new(0.0, 28.0, 1440.0, 872.0),
            corner_radius: 10.0,
            top_edge_blocked: true,
        };
        world.sync_surfaces(&[win_c, win_a, win_b], 1.0 / 60.0);
        for _ in 0..60 {
            world.step(1.0 / 60.0);
        }

        let visible_a = world.drift_columns().iter().filter(|c| c.surface_id == 10).count();
        let visible_b = world.drift_columns().iter().filter(|c| c.surface_id == 20).count();
        let visible_c = world.drift_columns().iter().filter(|c| c.surface_id == 30).count();
        assert_eq!(visible_a, 0, "maximized C must completely occlude background window A snow");
        assert_eq!(visible_b, 0, "maximized C must completely occlude background window B snow");
        assert_eq!(visible_c, 0, "menu-bar-blocked C must not pile snow on its blocked top edge");

        // Switch to Rain mode with the same [C, A, B] stack and verify background rain is 100% hidden.
        cfg.mode = WeatherMode::Rain;
        cfg.apply_preset(IntensityPreset::Heavy);
        world.set_config(cfg);
        world.sync_surfaces(&[win_c, win_a, win_b], 1.0 / 60.0);
        world.seed_wet_windows();
        for _ in 0..180 {
            world.step(1.0 / 60.0);
        }

        let bg_drops = world
            .glass_drops()
            .iter()
            .filter(|d| (d.surface_id == 10 || d.surface_id == 20) && !d.occluded)
            .count();
        let bg_tracks = world
            .wet_tracks()
            .iter()
            .filter(|t| (t.surface_id == 10 || t.surface_id == 20) && !t.occluded)
            .count();
        let bg_hanging = world
            .hanging_drops()
            .iter()
            .filter(|h| (h.surface_id == 10 || h.surface_id == 20) && !h.occluded)
            .count();
        let fg_drops = world
            .glass_drops()
            .iter()
            .filter(|d| d.surface_id == 30 && !d.occluded)
            .count();

        assert_eq!(bg_drops, 0, "maximized C must occlude all background glass raindrops");
        assert_eq!(bg_tracks, 0, "maximized C must occlude all background wet tracks");
        assert_eq!(bg_hanging, 0, "maximized C must occlude all background hanging drops");
        assert!(fg_drops > 0, "maximized C's own exposed glass should still collect raindrops");
    }
}
