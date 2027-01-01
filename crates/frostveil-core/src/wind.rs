//! Organic wind field supporting Calm, Left, Right, Custom, and smoothly wandering Random modes,
//! combined with storm-scaled turbulence surges.

use crate::types::WindMode;

/// Smooth multi-harmonic wind oscillator with directional control.
#[derive(Debug, Clone, Copy)]
pub struct WindField {
    time: f32,
    smoothed_wind: f32,
    smoothed_storm: f32,
    mode: WindMode,
}

impl Default for WindField {
    fn default() -> Self {
        Self::new()
    }
}

impl WindField {
    pub const fn new() -> Self {
        Self {
            time: 0.0,
            smoothed_wind: 0.0,
            smoothed_storm: 0.0,
            mode: WindMode::Right,
        }
    }

    /// Advances the wind clock and eases smoothly toward the active wind mode and target vector.
    pub fn step(&mut self, mode: WindMode, target_wind: f32, storm_factor: f32, dt: f32) {
        self.time += dt;
        self.mode = mode;
        let clamped_s = storm_factor.clamp(0.0, 1.0);

        let effective_target = match mode {
            WindMode::Calm => 0.0,
            WindMode::Left => -target_wind.abs().clamp(0.0, 1.0),
            WindMode::Right => target_wind.abs().clamp(0.0, 1.0),
            WindMode::Random => {
                // Smoothly wanders left <-> calm <-> right over ~18-30 second cycles.
                let base_amp = target_wind.abs().clamp(0.18, 1.0);
                let wave = (self.time * 0.21).sin() * 0.68
                    + (self.time * 0.095 + 1.35).cos() * 0.42;
                (wave * base_amp).clamp(-1.0, 1.0)
            }
            WindMode::Custom => target_wind.clamp(-1.0, 1.0),
        };

        let blend = (dt * 2.6).min(1.0);
        self.smoothed_wind += (effective_target - self.smoothed_wind) * blend;
        self.smoothed_storm += (clamped_s - self.smoothed_storm) * blend;
    }

    /// Returns instantaneous smoothed wind strength & direction in `[-1.0, 1.0]`.
    #[inline]
    pub fn current_wind(&self) -> f32 {
        self.smoothed_wind
    }

    /// Returns horizontal wind target velocity in logical pixels per second
    /// at a vertical screen fraction `y_norm` and parallax `depth`.
    #[inline]
    pub fn velocity_at(&self, y_norm: f32, depth: f32) -> f32 {
        if self.mode == WindMode::Calm {
            // Very soft vertical sway when Calm is selected.
            let whisper = (self.time * 0.45 + y_norm * 1.8).sin() * 4.5;
            return whisper * (0.5 + 0.5 * depth);
        }
        let storm_amp = 1.0 + self.smoothed_storm * 2.2;
        let gust = ((self.time * 0.43 + y_norm * 2.1).sin() * 13.0
            + (self.time * 0.91 - y_norm * 1.3).cos() * 7.0
            + (self.time * 1.85 + y_norm * 3.4).sin() * (17.0 * self.smoothed_storm))
            * storm_amp;
        let directed = self.smoothed_wind * (210.0 + 145.0 * self.smoothed_storm);
        let depth_scale = 0.55 + 0.55 * depth;
        (directed + gust) * depth_scale
    }

    #[inline]
    pub fn storm_factor(&self) -> f32 {
        self.smoothed_storm
    }

    /// Returns current global clock in seconds.
    #[inline]
    pub fn time(&self) -> f32 {
        self.time
    }
}
