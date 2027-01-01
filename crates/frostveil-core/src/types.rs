//! Core geometry, configuration, and simulation particle/surface data types.

/// 2D vector in logical screen pixels (origin at top-left, +X right, +Y down).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[inline]
    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
}

/// Axis-aligned rectangle in logical screen coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[inline]
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    #[inline]
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// Returns true if point `(px, py)` lies inside this rectangle.
    #[inline]
    pub fn contains_point(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }
}

/// Category of surface on which snow can accumulate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum SurfaceKind {
    Ground = 0,
    Dock = 1,
    Window = 2,
}

/// Snapshot of an OS desktop surface (window or Dock) passed in top-to-bottom Z-order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowSurface {
    /// Stable platform identifier (e.g. `CGWindowID` on macOS, or reserved ID for Dock).
    pub id: u64,
    pub kind: SurfaceKind,
    pub rect: Rect,
    /// Top-corner radius in logical pixels (e.g. ~10px on modern macOS windows).
    pub corner_radius: f32,
    /// True when the window's top edge touches the menu bar / screen top so it has no
    /// room for top-edge snow drifts, while STILL occluding all windows behind it.
    pub top_edge_blocked: bool,
}

/// Active weather precipitation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum WeatherMode {
    Snow = 0,
    Rain = 1,
}

/// Four-tier meteorological intensity presets (Light / Moderate / Heavy / Storm).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum IntensityPreset {
    /// 小雪 / 小雨: sparse, calm, gentle breeze.
    Light = 0,
    /// 中雪 / 中雨: balanced everyday rhythm.
    Moderate = 1,
    /// 大雪 / 大雨: dense precipitation, brisk gusts, active runoff/drifts.
    Heavy = 2,
    /// 暴雪 / 暴雨: dramatic storm gusts, heavy driving particles, rapid buildup.
    Storm = 3,
}

/// Wind direction control mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum WindMode {
    /// No directional drift; precipitation falls vertically with gentle ambient sway.
    Calm = 0,
    /// Wind blows right-to-left (negative horizontal velocity).
    Left = 1,
    /// Wind blows left-to-right (positive horizontal velocity).
    Right = 2,
    /// Wind organically wanders between left, calm, and right over time.
    Random = 3,
    /// User-specified exact continuous horizontal wind value in `[-1.0, 1.0]`.
    Custom = 4,
}

/// User-facing simulation settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimulationConfig {
    /// Active weather mode (Snow or Rain).
    pub mode: WeatherMode,
    /// Active wind direction mode.
    pub wind_mode: WindMode,
    /// Precipitation intensity in `[0.0, 1.0]`.
    pub intensity: f32,
    /// Base horizontal wind force in `[-1.0, 1.0]` (negative blows left, positive blows right).
    pub wind: f32,
    /// Extra storm turbulence & particle capacity multiplier in `[0.0, 1.0]`.
    pub storm_factor: f32,
    /// Global rendering opacity multiplier in `[0.0, 1.0]`.
    pub opacity: f32,
    /// Gradually thaws accumulated snow drifts (or evaporates old static beads in rain mode).
    pub melt_enabled: bool,
    /// Vertical thaw rate in logical pixels per second when `melt_enabled` is true.
    pub melt_rate: f32,
    /// Allow snow to pile along the bottom edge of the screen.
    pub accumulate_ground: bool,
    /// Allow precipitation to interact with the Dock / taskbar surface.
    pub accumulate_dock: bool,
    /// Allow snow to settle on or rain to cling to visible windows.
    pub accumulate_windows: bool,
    /// Maximum drift thickness in logical pixels on windows/Dock.
    pub max_window_drift: f32,
    /// Maximum drift thickness in logical pixels on the ground.
    pub max_ground_drift: f32,
    /// Horizontal heightfield resolution per column in logical pixels.
    pub cell_width: f32,
    /// Upper bound on active falling snowflakes.
    pub max_flakes: usize,
    /// Upper bound on active spray / powder particles.
    pub max_spray: usize,
}

impl SimulationConfig {
    /// Applies a wind direction mode while scaling strength smoothly with current storm level.
    pub fn apply_wind_mode(&mut self, mode: WindMode) {
        self.wind_mode = mode;
        let mag = self.wind.abs().max(0.18 + self.storm_factor * 0.48).min(0.95);
        match mode {
            WindMode::Calm => self.wind = 0.0,
            WindMode::Left => self.wind = -mag,
            WindMode::Right => self.wind = mag,
            WindMode::Random => self.wind = mag,
            WindMode::Custom => {}
        }
    }

    /// Sets an exact manual wind vector in `[-1.0, 1.0]` and switches to `WindMode::Custom`.
    pub fn set_custom_wind(&mut self, wind: f32) {
        self.wind = wind.clamp(-1.0, 1.0);
        self.wind_mode = if self.wind.abs() < 0.015 {
            WindMode::Calm
        } else {
            WindMode::Custom
        };
    }

    /// Applies calibrated meteorological parameters for Light / Moderate / Heavy / Storm,
    /// strictly preserving the user's selected wind direction mode (`Calm`, `Left`, `Right`, `Random`, `Custom`).
    pub fn apply_preset(&mut self, preset: IntensityPreset) {
        let wind_mag = match preset {
            IntensityPreset::Light => {
                self.intensity = 0.22;
                self.storm_factor = 0.0;
                self.max_flakes = 220;
                self.max_spray = 280;
                self.max_window_drift = 14.0;
                self.max_ground_drift = 24.0;
                0.08
            }
            IntensityPreset::Moderate => {
                self.intensity = 0.52;
                self.storm_factor = 0.18;
                self.max_flakes = 420;
                self.max_spray = 440;
                self.max_window_drift = 22.0;
                self.max_ground_drift = 36.0;
                0.20
            }
            IntensityPreset::Heavy => {
                self.intensity = 0.80;
                self.storm_factor = 0.55;
                self.max_flakes = 680;
                self.max_spray = 560;
                self.max_window_drift = 28.0;
                self.max_ground_drift = 46.0;
                0.42
            }
            IntensityPreset::Storm => {
                self.intensity = 1.0;
                self.storm_factor = 1.0;
                self.max_flakes = 1050;
                self.max_spray = 720;
                self.max_window_drift = 34.0;
                self.max_ground_drift = 56.0;
                0.76
            }
        };

        match self.wind_mode {
            WindMode::Calm => self.wind = 0.0,
            WindMode::Left => self.wind = -wind_mag,
            WindMode::Right => self.wind = wind_mag,
            WindMode::Random => self.wind = wind_mag,
            WindMode::Custom => {
                // Keep exact user-selected wind direction and angle untouched.
            }
        }
    }
}

impl Default for SimulationConfig {
    fn default() -> Self {
        let mut cfg = Self {
            mode: WeatherMode::Snow,
            wind_mode: WindMode::Right,
            intensity: 0.52,
            wind: 0.20,
            storm_factor: 0.18,
            opacity: 1.0,
            melt_enabled: true,
            melt_rate: 0.28,
            accumulate_ground: true,
            accumulate_dock: true,
            accumulate_windows: true,
            max_window_drift: 22.0,
            max_ground_drift: 36.0,
            cell_width: 3.0,
            max_flakes: 420,
            max_spray: 440,
        };
        cfg.apply_preset(IntensityPreset::Moderate);
        cfg
    }
}

/// Instantaneous cursor state in logical screen coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CursorInput {
    pub x: f32,
    pub y: f32,
    pub active: bool,
}

/// An airborne snowflake with depth parallax attributes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flake {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    /// Depth layer in `[0.3, 1.0]` where `1.0` is closest to the viewer.
    pub depth: f32,
    pub phase: f32,
    pub sway_freq: f32,
    pub opacity: f32,
}

/// Short-lived snow spray kicked up by cursor sweeping, window shaking, or chunk impact.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SprayParticle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    pub life: f32,
    pub max_life: f32,
    pub opacity: f32,
}

/// A clump of snow dropped when a window closes, minimizes, or sheds heavily.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FallingChunk {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub width: f32,
    pub height: f32,
    pub mass: f32,
    pub origin_surface_id: u64,
}

/// Flat renderable column describing a slice of a snow drift on a surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriftColumn {
    pub x: f32,
    pub base_y: f32,
    pub height: f32,
    pub width: f32,
    pub surface_id: u64,
    pub surface_kind: SurfaceKind,
}

/// Runtime telemetry useful for diagnostics and HUD overlays.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SimulationStats {
    pub flake_count: usize,
    pub spray_count: usize,
    pub chunk_count: usize,
    pub surface_count: usize,
    pub total_drift_mass: f32,
    pub rain_streak_count: usize,
    pub glass_drop_count: usize,
    pub hanging_drop_count: usize,
}
