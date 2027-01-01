//! C-ABI bridge exposing `frostveil_core::World` with zero-copy GPU instance buffers
//! for both Snow and Rain (optical window-clinging droplets + wet tracks) modes.

use std::slice;

use frostveil_core::{
    CursorInput, IntensityPreset, Rect, SimulationConfig, SurfaceKind, WeatherMode, WindMode,
    WindowSurface, World,
};

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FvConfig {
    pub mode: u32,
    pub wind_mode: u32,
    pub intensity: f32,
    pub wind: f32,
    pub storm_factor: f32,
    pub opacity: f32,
    pub melt_enabled: bool,
    pub melt_rate: f32,
    pub accumulate_ground: bool,
    pub accumulate_dock: bool,
    pub accumulate_windows: bool,
    pub max_window_drift: f32,
    pub max_ground_drift: f32,
    pub cell_width: f32,
    pub max_flakes: u32,
    pub max_spray: u32,
}

impl From<SimulationConfig> for FvConfig {
    fn from(c: SimulationConfig) -> Self {
        Self {
            mode: c.mode as u32,
            wind_mode: c.wind_mode as u32,
            intensity: c.intensity,
            wind: c.wind,
            storm_factor: c.storm_factor,
            opacity: c.opacity,
            melt_enabled: c.melt_enabled,
            melt_rate: c.melt_rate,
            accumulate_ground: c.accumulate_ground,
            accumulate_dock: c.accumulate_dock,
            accumulate_windows: c.accumulate_windows,
            max_window_drift: c.max_window_drift,
            max_ground_drift: c.max_ground_drift,
            cell_width: c.cell_width,
            max_flakes: c.max_flakes as u32,
            max_spray: c.max_spray as u32,
        }
    }
}

impl From<FvConfig> for SimulationConfig {
    fn from(c: FvConfig) -> Self {
        let mode = match c.mode {
            1 => WeatherMode::Rain,
            _ => WeatherMode::Snow,
        };
        let wind_mode = match c.wind_mode {
            0 => WindMode::Calm,
            1 => WindMode::Left,
            2 => WindMode::Right,
            3 => WindMode::Random,
            _ => WindMode::Custom,
        };
        Self {
            mode,
            wind_mode,
            intensity: c.intensity,
            wind: c.wind,
            storm_factor: c.storm_factor,
            opacity: c.opacity,
            melt_enabled: c.melt_enabled,
            melt_rate: c.melt_rate,
            accumulate_ground: c.accumulate_ground,
            accumulate_dock: c.accumulate_dock,
            accumulate_windows: c.accumulate_windows,
            max_window_drift: c.max_window_drift,
            max_ground_drift: c.max_ground_drift,
            cell_width: c.cell_width.max(1.0),
            max_flakes: c.max_flakes as usize,
            max_spray: c.max_spray as usize,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FvWindowSurface {
    pub id: u64,
    pub kind: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
    pub top_edge_blocked: bool,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FvParticleInstance {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub alpha: f32,
    pub depth: f32,
    pub kind: u32,
    pub _pad: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FvDriftColumn {
    pub x: f32,
    pub base_y: f32,
    pub height: f32,
    pub width: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FvRainStreak {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub length: f32,
    pub thickness: f32,
    pub alpha: f32,
    pub depth: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FvWaterDrop {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub stretch: f32,
    pub alpha: f32,
    pub velocity_y: f32,
    pub asymmetry: f32,
    pub kind: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FvWetTrackSegment {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub width: f32,
    pub alpha: f32,
    pub _pad0: f32,
    pub _pad1: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct FvStats {
    pub flake_count: u32,
    pub spray_count: u32,
    pub chunk_count: u32,
    pub surface_count: u32,
    pub total_drift_mass: f32,
    pub rain_streak_count: u32,
    pub glass_drop_count: u32,
    pub hanging_drop_count: u32,
}

/// Opaque simulation handle holding `World` plus reusable GPU-packed output buffers.
pub struct FvWorld {
    inner: World,
    particles_buf: Vec<FvParticleInstance>,
    drifts_buf: Vec<FvDriftColumn>,
    rain_streaks_buf: Vec<FvRainStreak>,
    water_drops_buf: Vec<FvWaterDrop>,
    wet_tracks_buf: Vec<FvWetTrackSegment>,
    scratch_surfaces: Vec<WindowSurface>,
}

impl FvWorld {
    fn refresh_gpu_buffers(&mut self) {
        let global_opacity = self.inner.config().opacity.clamp(0.0, 1.0);

        self.particles_buf.clear();
        self.drifts_buf.clear();
        self.rain_streaks_buf.clear();
        self.water_drops_buf.clear();
        self.wet_tracks_buf.clear();

        if self.inner.config().mode == WeatherMode::Rain {
            for s in self.inner.rain_streaks() {
                self.rain_streaks_buf.push(FvRainStreak {
                    x: s.x,
                    y: s.y,
                    vx: s.vx,
                    vy: s.vy,
                    length: s.length,
                    thickness: s.thickness,
                    alpha: (s.opacity * global_opacity).clamp(0.0, 1.0),
                    depth: s.depth,
                });
            }

            for seg in self.inner.wet_tracks() {
                if seg.occluded || seg.alpha <= 0.01 {
                    continue;
                }
                self.wet_tracks_buf.push(FvWetTrackSegment {
                    x0: seg.world_x0,
                    y0: seg.world_y0,
                    x1: seg.world_x1,
                    y1: seg.world_y1,
                    width: seg.width,
                    alpha: (seg.alpha * global_opacity).clamp(0.0, 1.0),
                    _pad0: 0.0,
                    _pad1: 0.0,
                });
            }

            for d in self.inner.glass_drops() {
                if d.occluded {
                    continue;
                }
                // Subtle natural elongation for gliding beads (avoid robotic cartoon teardrops).
                let elongation = 1.0 + (d.vy / 210.0).clamp(0.0, 0.36);
                self.water_drops_buf.push(FvWaterDrop {
                    x: d.world_x,
                    y: d.world_y,
                    radius: d.radius,
                    stretch: elongation,
                    alpha: (d.alpha * global_opacity).clamp(0.0, 1.0),
                    velocity_y: d.vy,
                    asymmetry: d.asymmetry,
                    kind: if d.is_trail { 1 } else { 0 },
                });
            }

            for h in self.inner.hanging_drops() {
                if h.occluded {
                    continue;
                }
                self.water_drops_buf.push(FvWaterDrop {
                    x: h.world_x,
                    y: h.world_y,
                    radius: h.radius,
                    stretch: h.stretch.min(1.48),
                    alpha: (h.alpha * global_opacity).clamp(0.0, 1.0),
                    velocity_y: 0.0,
                    asymmetry: h.wobble_phase,
                    kind: 2,
                });
            }

            for sp in self.inner.rain_splashes() {
                self.water_drops_buf.push(FvWaterDrop {
                    x: sp.x,
                    y: sp.y,
                    radius: sp.radius,
                    stretch: if sp.heavy_drip { 1.25 } else { 1.0 },
                    alpha: (sp.opacity * global_opacity).clamp(0.0, 1.0),
                    velocity_y: sp.vy,
                    asymmetry: (sp.x * 0.17 + sp.y * 0.11),
                    kind: 3,
                });
            }
            return;
        }

        for f in self.inner.flakes() {
            let d = f.radius * 2.0;
            self.particles_buf.push(FvParticleInstance {
                x: f.x,
                y: f.y,
                width: d,
                height: d,
                alpha: (f.opacity * global_opacity).clamp(0.0, 1.0),
                depth: f.depth,
                kind: 0,
                _pad: 0,
            });
        }
        for s in self.inner.spray() {
            let d = s.radius * 2.0;
            self.particles_buf.push(FvParticleInstance {
                x: s.x,
                y: s.y,
                width: d,
                height: d,
                alpha: (s.opacity * global_opacity).clamp(0.0, 1.0),
                depth: 1.0,
                kind: 1,
                _pad: 0,
            });
        }
        for c in self.inner.chunks() {
            self.particles_buf.push(FvParticleInstance {
                x: c.x,
                y: c.y,
                width: c.width,
                height: c.height,
                alpha: (0.95 * global_opacity).clamp(0.0, 1.0),
                depth: 1.0,
                kind: 2,
                _pad: 0,
            });
        }

        for col in self.inner.drift_columns() {
            self.drifts_buf.push(FvDriftColumn {
                x: col.x,
                base_y: col.base_y,
                height: col.height,
                width: col.width,
            });
        }
    }
}

#[no_mangle]
pub extern "C" fn fv_config_default() -> FvConfig {
    SimulationConfig::default().into()
}

#[no_mangle]
pub extern "C" fn fv_config_with_preset(config: FvConfig, preset: u32) -> FvConfig {
    let mut core_cfg: SimulationConfig = config.into();
    let p = match preset {
        0 => IntensityPreset::Light,
        1 => IntensityPreset::Moderate,
        2 => IntensityPreset::Heavy,
        _ => IntensityPreset::Storm,
    };
    core_cfg.apply_preset(p);
    core_cfg.into()
}

#[no_mangle]
pub extern "C" fn fv_config_with_wind_mode(config: FvConfig, wind_mode: u32) -> FvConfig {
    let mut core_cfg: SimulationConfig = config.into();
    let m = match wind_mode {
        0 => WindMode::Calm,
        1 => WindMode::Left,
        2 => WindMode::Right,
        3 => WindMode::Random,
        _ => WindMode::Custom,
    };
    core_cfg.apply_wind_mode(m);
    core_cfg.into()
}

#[no_mangle]
pub extern "C" fn fv_config_with_custom_wind(config: FvConfig, wind: f32) -> FvConfig {
    let mut core_cfg: SimulationConfig = config.into();
    core_cfg.set_custom_wind(wind);
    core_cfg.into()
}

#[no_mangle]
pub extern "C" fn fv_world_create(width: f32, height: f32, config: FvConfig) -> *mut FvWorld {
    let inner = World::new(width, height, config.into());
    let mut handle = Box::new(FvWorld {
        inner,
        particles_buf: Vec::with_capacity(config.max_flakes as usize + config.max_spray as usize),
        drifts_buf: Vec::with_capacity(1024),
        rain_streaks_buf: Vec::with_capacity(560),
        water_drops_buf: Vec::with_capacity(780),
        wet_tracks_buf: Vec::with_capacity(640),
        scratch_surfaces: Vec::with_capacity(32),
    });
    handle.refresh_gpu_buffers();
    Box::into_raw(handle)
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_destroy(world: *mut FvWorld) {
    if !world.is_null() {
        drop(Box::from_raw(world));
    }
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_resize(world: *mut FvWorld, width: f32, height: f32) {
    if let Some(w) = world.as_mut() {
        w.inner.resize(width, height);
    }
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_set_config(world: *mut FvWorld, config: FvConfig) {
    if let Some(w) = world.as_mut() {
        w.inner.set_config(config.into());
    }
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_set_paused(world: *mut FvWorld, paused: bool) {
    if let Some(w) = world.as_mut() {
        w.inner.set_paused(paused);
    }
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_set_cursor(
    world: *mut FvWorld,
    x: f32,
    y: f32,
    active: bool,
) {
    if let Some(w) = world.as_mut() {
        w.inner.set_cursor(CursorInput { x, y, active });
    }
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_clear_snow(world: *mut FvWorld) {
    if let Some(w) = world.as_mut() {
        w.inner.clear_snow();
        w.refresh_gpu_buffers();
    }
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_seed_wet_windows(world: *mut FvWorld) {
    if let Some(w) = world.as_mut() {
        w.inner.seed_wet_windows();
        w.refresh_gpu_buffers();
    }
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_sync_surfaces(
    world: *mut FvWorld,
    surfaces: *const FvWindowSurface,
    count: usize,
    dt: f32,
) {
    let Some(w) = world.as_mut() else {
        return;
    };
    w.scratch_surfaces.clear();
    if !surfaces.is_null() && count > 0 {
        let input = slice::from_raw_parts(surfaces, count);
        for s in input {
            let kind = match s.kind {
                0 => SurfaceKind::Ground,
                1 => SurfaceKind::Dock,
                _ => SurfaceKind::Window,
            };
            w.scratch_surfaces.push(WindowSurface {
                id: s.id,
                kind,
                rect: Rect::new(s.x, s.y, s.width, s.height),
                corner_radius: s.corner_radius,
                top_edge_blocked: s.top_edge_blocked,
            });
        }
    }
    w.inner.sync_surfaces(&w.scratch_surfaces, dt);
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_step(world: *mut FvWorld, dt: f32) {
    if let Some(w) = world.as_mut() {
        w.inner.step(dt);
        w.refresh_gpu_buffers();
    }
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_particles_ptr(
    world: *const FvWorld,
    out_count: *mut usize,
) -> *const FvParticleInstance {
    let Some(w) = world.as_ref() else {
        if !out_count.is_null() {
            *out_count = 0;
        }
        return std::ptr::null();
    };
    if !out_count.is_null() {
        *out_count = w.particles_buf.len();
    }
    w.particles_buf.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_drifts_ptr(
    world: *const FvWorld,
    out_count: *mut usize,
) -> *const FvDriftColumn {
    let Some(w) = world.as_ref() else {
        if !out_count.is_null() {
            *out_count = 0;
        }
        return std::ptr::null();
    };
    if !out_count.is_null() {
        *out_count = w.drifts_buf.len();
    }
    w.drifts_buf.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_rain_streaks_ptr(
    world: *const FvWorld,
    out_count: *mut usize,
) -> *const FvRainStreak {
    let Some(w) = world.as_ref() else {
        if !out_count.is_null() {
            *out_count = 0;
        }
        return std::ptr::null();
    };
    if !out_count.is_null() {
        *out_count = w.rain_streaks_buf.len();
    }
    w.rain_streaks_buf.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_water_drops_ptr(
    world: *const FvWorld,
    out_count: *mut usize,
) -> *const FvWaterDrop {
    let Some(w) = world.as_ref() else {
        if !out_count.is_null() {
            *out_count = 0;
        }
        return std::ptr::null();
    };
    if !out_count.is_null() {
        *out_count = w.water_drops_buf.len();
    }
    w.water_drops_buf.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_wet_tracks_ptr(
    world: *const FvWorld,
    out_count: *mut usize,
) -> *const FvWetTrackSegment {
    let Some(w) = world.as_ref() else {
        if !out_count.is_null() {
            *out_count = 0;
        }
        return std::ptr::null();
    };
    if !out_count.is_null() {
        *out_count = w.wet_tracks_buf.len();
    }
    w.wet_tracks_buf.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_current_wind(world: *const FvWorld) -> f32 {
    let Some(w) = world.as_ref() else {
        return 0.0;
    };
    w.inner.current_wind()
}

#[no_mangle]
pub unsafe extern "C" fn fv_world_stats(world: *const FvWorld) -> FvStats {
    let Some(w) = world.as_ref() else {
        return FvStats::default();
    };
    let s = w.inner.stats();
    FvStats {
        flake_count: s.flake_count as u32,
        spray_count: s.spray_count as u32,
        chunk_count: s.chunk_count as u32,
        surface_count: s.surface_count as u32,
        total_drift_mass: s.total_drift_mass,
        rain_streak_count: s.rain_streak_count as u32,
        glass_drop_count: s.glass_drop_count as u32,
        hanging_drop_count: s.hanging_drop_count as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_roundtrip_step_and_read_buffers() {
        unsafe {
            let mut cfg = fv_config_with_preset(fv_config_default(), 2); // Heavy
            cfg.melt_enabled = false;
            let world = fv_world_create(1280.0, 800.0, cfg);
            assert!(!world.is_null());

            let win = FvWindowSurface {
                id: 1,
                kind: 2,
                x: 200.0,
                y: 260.0,
                width: 500.0,
                height: 300.0,
                corner_radius: 10.0,
                top_edge_blocked: false,
            };
            fv_world_sync_surfaces(world, &win, 1, 1.0 / 60.0);

            for _ in 0..300 {
                fv_world_step(world, 1.0 / 60.0);
            }

            let mut p_count = 0usize;
            let p_ptr = fv_world_particles_ptr(world, &mut p_count);
            assert!(!p_ptr.is_null() && p_count > 0);

            let mut d_count = 0usize;
            let d_ptr = fv_world_drifts_ptr(world, &mut d_count);
            assert!(!d_ptr.is_null() && d_count > 0);

            // Switch to Storm Rain via FFI preset helper.
            cfg.mode = 1;
            cfg = fv_config_with_preset(cfg, 3); // Storm
            fv_world_set_config(world, cfg);
            fv_world_seed_wet_windows(world);

            let mut saw_tracks = false;
            for _ in 0..240 {
                fv_world_step(world, 1.0 / 60.0);
                let mut t_count = 0usize;
                let _ = fv_world_wet_tracks_ptr(world, &mut t_count);
                if t_count > 0 {
                    saw_tracks = true;
                }
            }

            let mut s_count = 0usize;
            let s_ptr = fv_world_rain_streaks_ptr(world, &mut s_count);
            assert!(!s_ptr.is_null() && s_count > 0);

            let mut w_count = 0usize;
            let w_ptr = fv_world_water_drops_ptr(world, &mut w_count);
            assert!(!w_ptr.is_null() && w_count > 0);
            assert!(saw_tracks, "expected wet capillary tracks via FFI");

            fv_world_destroy(world);
        }
    }
}
