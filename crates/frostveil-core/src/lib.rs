//! Frostveil Core — platform-agnostic desktop weather physics simulation engine.

pub mod heightfield;
pub mod rain;
pub mod simulation;
pub mod types;
pub mod wind;

pub use rain::{GlassDrop, HangingDrop, RainSplash, RainStreak, RainSystem, WetTrackSegment};
pub use simulation::{World, GROUND_SURFACE_ID};
pub use types::{
    CursorInput, DriftColumn, FallingChunk, Flake, IntensityPreset, Rect, SimulationConfig,
    SimulationStats, SprayParticle, SurfaceKind, Vec2, WeatherMode, WindMode, WindowSurface,
};
