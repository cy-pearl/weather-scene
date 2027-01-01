#include <metal_stdlib>
using namespace metal;

struct ViewportUniforms {
    float2 viewportSize;
    float opacity;
    float _pad;
};

struct ParticleInstance {
    float x;
    float y;
    float width;
    float height;
    float alpha;
    float depth;
    uint kind;
    uint _pad;
};

struct DriftColumn {
    float x;
    float base_y;
    float height;
    float width;
};

struct RainStreakInstance {
    float x;
    float y;
    float vx;
    float vy;
    float length;
    float thickness;
    float alpha;
    float depth;
};

struct WaterDropInstance {
    float x;
    float y;
    float radius;
    float stretch;
    float alpha;
    float velocity_y;
    float asymmetry;
    uint kind;
};

struct WetTrackInstance {
    float x0;
    float y0;
    float x1;
    float y1;
    float width;
    float alpha;
    float _pad0;
    float _pad1;
};

struct ParticleVaryings {
    float4 position [[position]];
    float2 uv;
    float alpha;
    float depth;
    uint kind;
};

struct DriftVaryings {
    float4 position [[position]];
    float2 uv;
    float columnHeight;
    float opacity;
};

struct RainStreakVaryings {
    float4 position [[position]];
    float2 uv;
    float alpha;
    float depth;
};

struct WetTrackVaryings {
    float4 position [[position]];
    float2 uv;
    float alpha;
};

struct WaterDropVaryings {
    float4 position [[position]];
    float2 uv;
    float alpha;
    float stretch;
    float asymmetry;
    uint kind;
};

constant float2 kQuadVertices[6] = {
    float2(0.0, 0.0),
    float2(1.0, 0.0),
    float2(0.0, 1.0),
    float2(1.0, 0.0),
    float2(1.0, 1.0),
    float2(0.0, 1.0),
};

static inline float2 toNDC(float2 pixelPos, float2 viewportSize) {
    float2 norm = pixelPos / max(viewportSize, float2(1.0));
    return float2(norm.x * 2.0 - 1.0, 1.0 - norm.y * 2.0);
}

// ============================================================================
// Snow Particles & Drifts
// ============================================================================

vertex ParticleVaryings particleVertex(
    uint vertexID [[vertex_id]],
    uint instanceID [[instance_id]],
    constant ParticleInstance *instances [[buffer(0)]],
    constant ViewportUniforms &uniforms [[buffer(1)]]
) {
    ParticleInstance inst = instances[instanceID];
    float2 corner = kQuadVertices[vertexID];
    float2 size = float2(inst.width, inst.height);
    float2 topLeft = float2(inst.x, inst.y) - size * 0.5;
    float2 pos = topLeft + corner * size;

    ParticleVaryings out;
    out.position = float4(toNDC(pos, uniforms.viewportSize), 0.0, 1.0);
    out.uv = corner * 2.0 - 1.0;
    out.alpha = inst.alpha;
    out.depth = inst.depth;
    out.kind = inst.kind;
    return out;
}

fragment float4 particleFragment(ParticleVaryings in [[stage_in]]) {
    float dist = length(in.uv);
    if (dist > 1.0) {
        discard_fragment();
    }

    float feather = (in.kind == 2u)
        ? (1.0 - smoothstep(0.35, 1.0, dist))
        : (1.0 - smoothstep(0.12, 1.0, dist));
    float alpha = feather * in.alpha;

    float3 farColor = float3(0.86, 0.92, 1.0);
    float3 nearColor = float3(0.98, 0.99, 1.0);
    float3 color = mix(farColor, nearColor, clamp(in.depth, 0.0, 1.0));

    return float4(color * alpha, alpha);
}

vertex DriftVaryings driftVertex(
    uint vertexID [[vertex_id]],
    uint instanceID [[instance_id]],
    constant DriftColumn *columns [[buffer(0)]],
    constant ViewportUniforms &uniforms [[buffer(1)]]
) {
    DriftColumn col = columns[instanceID];
    float2 corner = kQuadVertices[vertexID];
    float drawWidth = col.width + 0.85;
    float drawHeight = col.height + 1.5;
    float2 topLeft = float2(col.x - 0.425, col.base_y - col.height - 1.5);
    float2 pos = topLeft + corner * float2(drawWidth, drawHeight);

    DriftVaryings out;
    out.position = float4(toNDC(pos, uniforms.viewportSize), 0.0, 1.0);
    out.uv = corner;
    out.columnHeight = col.height;
    out.opacity = uniforms.opacity;
    return out;
}

fragment float4 driftFragment(DriftVaryings in [[stage_in]]) {
    float topFade = smoothstep(0.0, 0.22, in.uv.y);
    float3 highlight = float3(0.99, 1.0, 1.0);
    float3 baseTint = float3(0.84, 0.90, 0.97);
    float3 color = mix(highlight, baseTint, smoothstep(0.18, 1.0, in.uv.y) * 0.65);

    float alpha = topFade * 0.94 * in.opacity;
    return float4(color * alpha, alpha);
}

// ============================================================================
// Rain Streaks, Capillary Wet Tracks & Optical Refractive Water Beads
// ============================================================================

vertex RainStreakVaryings rainStreakVertex(
    uint vertexID [[vertex_id]],
    uint instanceID [[instance_id]],
    constant RainStreakInstance *streaks [[buffer(0)]],
    constant ViewportUniforms &uniforms [[buffer(1)]]
) {
    RainStreakInstance s = streaks[instanceID];
    float2 corner = kQuadVertices[vertexID];

    float2 vel = float2(s.vx, max(s.vy, 1.0));
    float2 dir = normalize(vel);
    float2 perp = float2(-dir.y, dir.x);

    float along = (corner.y - 1.0) * s.length;
    float across = (corner.x - 0.5) * (s.thickness * 1.8);
    float2 pos = float2(s.x, s.y) + dir * along + perp * across;

    RainStreakVaryings out;
    out.position = float4(toNDC(pos, uniforms.viewportSize), 0.0, 1.0);
    out.uv = corner;
    out.alpha = s.alpha;
    out.depth = s.depth;
    return out;
}

fragment float4 rainStreakFragment(RainStreakVaryings in [[stage_in]]) {
    float radialX = abs(in.uv.x * 2.0 - 1.0);
    float edgeSoft = 1.0 - smoothstep(0.2, 1.0, radialX);
    float tailFade = smoothstep(0.0, 0.85, in.uv.y);
    float tipGlow = smoothstep(0.75, 1.0, in.uv.y) * 0.35;
    float alpha = edgeSoft * tailFade * in.alpha;

    float3 color = mix(float3(0.84, 0.90, 0.96), float3(0.99, 1.0, 1.0), tipGlow + in.depth * 0.35);
    return float4(color * alpha, alpha);
}

vertex WetTrackVaryings wetTrackVertex(
    uint vertexID [[vertex_id]],
    uint instanceID [[instance_id]],
    constant WetTrackInstance *tracks [[buffer(0)]],
    constant ViewportUniforms &uniforms [[buffer(1)]]
) {
    WetTrackInstance t = tracks[instanceID];
    float2 corner = kQuadVertices[vertexID];

    float2 p0 = float2(t.x0, t.y0);
    float2 p1 = float2(t.x1, t.y1);
    float2 delta = p1 - p0;
    float len = max(length(delta), 0.001);
    float2 dir = delta / len;
    float2 perp = float2(-dir.y, dir.x);

    float halfW = max(t.width * 0.72, 0.65);
    float2 pos = mix(p0, p1, corner.y) + perp * ((corner.x * 2.0 - 1.0) * halfW);

    WetTrackVaryings out;
    out.position = float4(toNDC(pos, uniforms.viewportSize), 0.0, 1.0);
    out.uv = corner;
    out.alpha = t.alpha;
    return out;
}

fragment float4 wetTrackFragment(WetTrackVaryings in [[stage_in]]) {
    // Whisper-delicate clear water trail: neutral pearly edge + soft white sheen (never dark gray lines on white).
    float rx = abs(in.uv.x * 2.0 - 1.0);
    float core = 1.0 - smoothstep(0.08, 0.70, rx);
    float meniscusEdge = smoothstep(0.48, 0.84, rx) * (1.0 - smoothstep(0.84, 1.0, rx));

    float sheenA = core * 0.14 * in.alpha;
    float edgeA = meniscusEdge * 0.095 * in.alpha;
    float3 sheenCol = float3(1.0, 1.0, 1.0);
    float3 edgeCol = float3(0.52, 0.56, 0.61);

    float outA = sheenA + edgeA * (1.0 - sheenA);
    float3 outRGB = sheenCol * sheenA + edgeCol * edgeA * (1.0 - sheenA);
    return float4(outRGB, outA);
}

vertex WaterDropVaryings waterDropVertex(
    uint vertexID [[vertex_id]],
    uint instanceID [[instance_id]],
    constant WaterDropInstance *drops [[buffer(0)]],
    constant ViewportUniforms &uniforms [[buffer(1)]]
) {
    WaterDropInstance d = drops[instanceID];
    float2 corner = kQuadVertices[vertexID];

    // Generous quad padding (1.72x) so organic multi-harmonic lobes & soft exterior micro-shadow never clip.
    float rx = d.radius * 1.72;
    float ry = d.radius * max(d.stretch, 1.0) * 1.72;
    float2 center = float2(d.x, d.y);
    if (d.kind == 2u) {
        // Hanging bezel drop: pin top tightly underneath window bottom edge.
        center.y = d.y + ry * 0.44;
    }

    float2 pos = center + (corner * 2.0 - 1.0) * float2(rx, ry);

    WaterDropVaryings out;
    out.position = float4(toNDC(pos, uniforms.viewportSize), 0.0, 1.0);
    out.uv = corner * 2.0 - 1.0;
    out.alpha = d.alpha;
    out.stretch = d.stretch;
    out.asymmetry = d.asymmetry;
    out.kind = d.kind;
    return out;
}

static inline float organicDropRadius(float theta, float seed, float blobAmp, uint kind) {
    // 3 incommensurate angular harmonics create genuinely unique, non-uniform water silhouettes:
    // flattened pillows, lopsided beans, subtle kidneys, oblique beads — zero uniform cartoon teardrops.
    float h2 = 0.115 * sin(2.0 * theta + seed * 1.13);
    float h3 = 0.078 * cos(3.0 * theta - seed * 1.71);
    float h4 = 0.040 * sin(4.0 * theta + seed * 2.39);
    float sag = (kind == 0u) ? (0.032 * sin(theta)) : 0.0;
    return 0.64 + (h2 + h3 + h4) * blobAmp + sag;
}

fragment float4 waterDropFragment(WaterDropVaryings in [[stage_in]]) {
    float2 p = in.uv;
    float seed = in.asymmetry;
    float moveFactor = clamp((in.stretch - 1.0) / 0.36, 0.0, 1.0);

    if (in.kind == 2u) {
        // Hanging bezel bead: gently pinched contact neck at top, rounded gravity belly below.
        float neck = mix(0.58, 1.06, smoothstep(-0.88, 0.25, p.y));
        p.x /= max(neck, 0.35);
    } else if (in.kind == 0u || in.kind == 1u) {
        // Organic slant & sinuous wiggle for moving beads (avoid stiff symmetrical teardrop cones).
        float slant = sin(seed * 1.37) * 0.11;
        p.x += slant * p.y;
        p.x += sin(p.y * 2.4 + seed) * 0.065 * moveFactor;
        float belly = mix(0.92, 1.08, smoothstep(-0.72, 0.55, p.y));
        p.x /= mix(1.0, belly, moveFactor * 0.7);
    }

    float blobAmp = (in.kind == 3u) ? 0.08 : ((in.kind == 2u) ? 0.18 : 1.0);
    float rawDist = length(p);
    float theta = atan2(p.y, p.x);
    float organicR = organicDropRadius(theta, seed, blobAmp, in.kind);
    float u = rawDist / max(organicR, 0.30);

    // Matching organic exterior micro-shadow shifted subtly down-right (ONLY outside drop interior!).
    float2 sp = p - float2(0.055, 0.095);
    float sOrganicR = organicDropRadius(atan2(sp.y, sp.x), seed, blobAmp, in.kind);
    float su = length(sp) / max(sOrganicR, 0.30);

    if (u > 1.06 && su > 1.16) {
        discard_fragment();
    }

    float bodyMask = 1.0 - smoothstep(0.91, 1.02, u);

    if (in.kind == 3u) {
        // Crisp clear airborne splash micro-droplet
        float splashA = bodyMask * 0.55 * in.alpha;
        float3 splashCol = float3(0.95, 0.98, 1.0);
        return float4(splashCol * splashA, splashA);
    }

    float2 dir = (rawDist > 1e-4) ? (p / rawDist) : float2(0.0, 0.0);

    // Crystal-clear transparent water optics engineered for BOTH pure white (#FFF) and dark windows:
    // 1. Interior stays ~97.5% see-through (zero blue-black pigment filling the droplet!).
    float interiorGlassA = bodyMask * 0.022 * in.alpha;

    // 2. Neutral pearly silver-gray Fresnel meniscus rim (delicate along lower-right contour)
    //    + whisper-soft exterior drop shadow strictly outside the transparent center.
    float shadeBias = mix(0.35, 1.0, smoothstep(-0.30, 0.72, dir.y * 0.78 + dir.x * 0.45));
    float meniscusRimA = smoothstep(0.70, 0.95, u) * bodyMask * shadeBias * 0.30 * in.alpha;
    float outerShadowA = (1.0 - smoothstep(0.84, 1.14, su)) * (1.0 - bodyMask * 0.92) * 0.17 * in.alpha;
    float shadeA = clamp(meniscusRimA + outerShadowA * (1.0 - meniscusRimA), 0.0, 0.38);
    float3 shadeCol = float3(0.46, 0.50, 0.55);

    // 3. Pure-white optical highlights: upper-left Fresnel catchlight, lower refracted caustic arc,
    //    and a crisp off-center pinpoint specular glint evaluated at fixed top-left organic radius.
    float topCatchA = smoothstep(0.72, 0.96, u)
        * (1.0 - smoothstep(-0.75, 0.15, dir.y * 0.75 + dir.x * 0.65))
        * bodyMask * 0.36 * in.alpha;
    float causticA = smoothstep(0.14, 0.88, dir.y)
        * smoothstep(0.34, 0.88, u)
        * (1.0 - smoothstep(0.88, 0.99, u))
        * bodyMask * 0.54 * in.alpha;
    float specR = organicDropRadius(-2.35619, seed, blobAmp, in.kind);
    float2 specPos = float2(-0.34, -0.36) * specR;
    float specDist = length((p - specPos) * float2(1.0, 1.32)) / max(specR, 0.30);
    float specA = (1.0 - smoothstep(0.02, 0.21, specDist)) * bodyMask * 0.88 * in.alpha;

    float lightA = clamp(interiorGlassA + topCatchA + causticA + specA, 0.0, 0.94);
    float3 lightCol = float3(0.99, 0.995, 1.0);

    // Premultiplied alpha composite: bright optical highlights over delicate neutral glass rim/shadow.
    float3 outRGB = lightCol * lightA + (shadeCol * shadeA) * (1.0 - lightA);
    float outA = lightA + shadeA * (1.0 - lightA);
    return float4(outRGB, outA);
}
