import Foundation
import CFrostveil

/// Idiomatic Swift wrapper around the Rust `FvWorld` C-ABI handle.
final class SnowWorldBridge {
    private var handle: OpaquePointer

    init(width: CGFloat, height: CGFloat, config: FvConfig = fv_config_default()) {
        guard let ptr = fv_world_create(Float(width), Float(height), config) else {
            fatalError("Failed to allocate Frostveil Rust simulation world")
        }
        self.handle = ptr
    }

    deinit {
        fv_world_destroy(handle)
    }

    func resize(width: CGFloat, height: CGFloat) {
        fv_world_resize(handle, Float(width), Float(height))
    }

    func updateConfig(_ config: FvConfig) {
        fv_world_set_config(handle, config)
    }

    func setPaused(_ paused: Bool) {
        fv_world_set_paused(handle, paused)
    }

    func setCursor(x: CGFloat, y: CGFloat, active: Bool) {
        fv_world_set_cursor(handle, Float(x), Float(y), active)
    }

    func clearSnow() {
        fv_world_clear_snow(handle)
    }

    func seedWetWindows() {
        fv_world_seed_wet_windows(handle)
    }

    func syncSurfaces(_ surfaces: [FvWindowSurface], dt: Float) {
        surfaces.withUnsafeBufferPointer { buf in
            fv_world_sync_surfaces(handle, buf.baseAddress, buf.count, dt)
        }
    }

    func step(dt: Float) {
        fv_world_step(handle, dt)
    }

    func withParticles(_ body: (UnsafeBufferPointer<FvParticleInstance>) -> Void) {
        var count: Int = 0
        let ptr = fv_world_particles_ptr(handle, &count)
        body(UnsafeBufferPointer(start: ptr, count: count))
    }

    func withDrifts(_ body: (UnsafeBufferPointer<FvDriftColumn>) -> Void) {
        var count: Int = 0
        let ptr = fv_world_drifts_ptr(handle, &count)
        body(UnsafeBufferPointer(start: ptr, count: count))
    }

    func withRainStreaks(_ body: (UnsafeBufferPointer<FvRainStreak>) -> Void) {
        var count: Int = 0
        let ptr = fv_world_rain_streaks_ptr(handle, &count)
        body(UnsafeBufferPointer(start: ptr, count: count))
    }

    func withWetTracks(_ body: (UnsafeBufferPointer<FvWetTrackSegment>) -> Void) {
        var count: Int = 0
        let ptr = fv_world_wet_tracks_ptr(handle, &count)
        body(UnsafeBufferPointer(start: ptr, count: count))
    }

    func withWaterDrops(_ body: (UnsafeBufferPointer<FvWaterDrop>) -> Void) {
        var count: Int = 0
        let ptr = fv_world_water_drops_ptr(handle, &count)
        body(UnsafeBufferPointer(start: ptr, count: count))
    }

    func stats() -> FvStats {
        fv_world_stats(handle)
    }
}
