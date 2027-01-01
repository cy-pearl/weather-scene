#ifndef FROSTVEIL_H
#define FROSTVEIL_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct FvWorld FvWorld;

typedef enum FvWeatherMode {
    FV_WEATHER_SNOW = 0,
    FV_WEATHER_RAIN = 1
} FvWeatherMode;

typedef enum FvIntensityPreset {
    FV_INTENSITY_LIGHT = 0,
    FV_INTENSITY_MODERATE = 1,
    FV_INTENSITY_HEAVY = 2,
    FV_INTENSITY_STORM = 3
} FvIntensityPreset;

typedef enum FvWindMode {
    FV_WIND_CALM = 0,
    FV_WIND_LEFT = 1,
    FV_WIND_RIGHT = 2,
    FV_WIND_RANDOM = 3,
    FV_WIND_CUSTOM = 4
} FvWindMode;

typedef enum FvSurfaceKind {
    FV_SURFACE_GROUND = 0,
    FV_SURFACE_DOCK = 1,
    FV_SURFACE_WINDOW = 2
} FvSurfaceKind;

typedef enum FvParticleKind {
    FV_PARTICLE_FLAKE = 0,
    FV_PARTICLE_SPRAY = 1,
    FV_PARTICLE_CHUNK = 2
} FvParticleKind;

typedef enum FvWaterDropKind {
    FV_WATER_GLASS = 0,
    FV_WATER_TRAIL = 1,
    FV_WATER_HANGING = 2,
    FV_WATER_SPLASH = 3
} FvWaterDropKind;

typedef struct FvConfig {
    uint32_t mode;
    uint32_t wind_mode;
    float intensity;
    float wind;
    float storm_factor;
    float opacity;
    bool melt_enabled;
    float melt_rate;
    bool accumulate_ground;
    bool accumulate_dock;
    bool accumulate_windows;
    float max_window_drift;
    float max_ground_drift;
    float cell_width;
    uint32_t max_flakes;
    uint32_t max_spray;
} FvConfig;

typedef struct FvWindowSurface {
    uint64_t id;
    uint32_t kind;
    float x;
    float y;
    float width;
    float height;
    float corner_radius;
    bool top_edge_blocked;
} FvWindowSurface;

/* 32-byte aligned GPU-ready snow particle instance (flake, spray, or falling snow chunk). */
typedef struct FvParticleInstance {
    float x;
    float y;
    float width;
    float height;
    float alpha;
    float depth;
    uint32_t kind;
    uint32_t _pad;
} FvParticleInstance;

/* 16-byte GPU-ready snow drift column directly uploadable to Metal MTLBuffer. */
typedef struct FvDriftColumn {
    float x;
    float base_y;
    float height;
    float width;
} FvDriftColumn;

/* 32-byte aligned GPU-ready angled rain streak. */
typedef struct FvRainStreak {
    float x;
    float y;
    float vx;
    float vy;
    float length;
    float thickness;
    float alpha;
    float depth;
} FvRainStreak;

/* 32-byte aligned GPU-ready water droplet (glass bead, pinch-off micro-bead, hanging meniscus, or splash). */
typedef struct FvWaterDrop {
    float x;
    float y;
    float radius;
    float stretch;
    float alpha;
    float velocity_y;
    float asymmetry;
    uint32_t kind;
} FvWaterDrop;

/* 32-byte aligned GPU-ready wet capillary track segment left behind sliding window drops. */
typedef struct FvWetTrackSegment {
    float x0;
    float y0;
    float x1;
    float y1;
    float width;
    float alpha;
    float _pad0;
    float _pad1;
} FvWetTrackSegment;

typedef struct FvStats {
    uint32_t flake_count;
    uint32_t spray_count;
    uint32_t chunk_count;
    uint32_t surface_count;
    float total_drift_mass;
    uint32_t rain_streak_count;
    uint32_t glass_drop_count;
    uint32_t hanging_drop_count;
} FvStats;

FvConfig fv_config_default(void);
FvConfig fv_config_with_preset(FvConfig config, uint32_t preset);
FvConfig fv_config_with_wind_mode(FvConfig config, uint32_t wind_mode);
FvConfig fv_config_with_custom_wind(FvConfig config, float wind);

FvWorld *fv_world_create(float width, float height, FvConfig config);
void fv_world_destroy(FvWorld *world);

void fv_world_resize(FvWorld *world, float width, float height);
void fv_world_set_config(FvWorld *world, FvConfig config);
void fv_world_set_paused(FvWorld *world, bool paused);
void fv_world_set_cursor(FvWorld *world, float x, float y, bool active);
void fv_world_clear_snow(FvWorld *world);
void fv_world_seed_wet_windows(FvWorld *world);

void fv_world_sync_surfaces(
    FvWorld *world,
    const FvWindowSurface *surfaces,
    size_t count,
    float dt
);

void fv_world_step(FvWorld *world, float dt);

const FvParticleInstance *fv_world_particles_ptr(const FvWorld *world, size_t *out_count);
const FvDriftColumn *fv_world_drifts_ptr(const FvWorld *world, size_t *out_count);
const FvRainStreak *fv_world_rain_streaks_ptr(const FvWorld *world, size_t *out_count);
const FvWaterDrop *fv_world_water_drops_ptr(const FvWorld *world, size_t *out_count);
const FvWetTrackSegment *fv_world_wet_tracks_ptr(const FvWorld *world, size_t *out_count);
float fv_world_current_wind(const FvWorld *world);
FvStats fv_world_stats(const FvWorld *world);

#ifdef __cplusplus
}
#endif

#endif /* FROSTVEIL_H */
