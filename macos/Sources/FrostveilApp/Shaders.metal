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

    float feather = (in.kind == 2u) ? smoothstep(1.0, 0.35, dist) : smoothstep(1.0, 0.12, dist);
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

    float3 color = mix(float3(0.76, 0.87, 0.98), float3(0.96, 0.99, 1.0), tipGlow + in.depth * 0.35);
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

    float halfW = max(t.width * 0.85, 0.75);
    float2 pos = mix(p0, p1, corner.y) + perp * ((corner.x * 2.0 - 1.0) * halfW);

    WetTrackVaryings out;
    out.position = float4(toNDC(pos, uniforms.viewportSize), 0.0, 1.0);
    out.uv = corner;
    out.alpha = t.alpha;
    return out;
}

fragment float4 wetTrackFragment(WetTrackVaryings in [[stage_in]]) {
    // Whisper-thin glossy capillary channel: faint dark edge meniscus + soft center sheen.
    float rx = abs(in.uv.x * 2.0 - 1.0);
    float core = 1.0 - smoothstep(0.1, 0.75, rx);
    float meniscusEdge = smoothstep(0.45, 0.82, rx) * (1.0 - smoothstep(0.82, 1.0, rx));

    float sheenA = core * 0.16 * in.alpha;
    float edgeA = meniscusEdge * 0.14 * in.alpha;
    float3 sheenCol = float3(0.82, 0.91, 1.0);
    float3 edgeCol = float3(0.03, 0.07, 0.14);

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

    float rx = d.radius * 1.45;
    float ry = d.radius * max(d.stretch, 1.0) * 1.45;
    float2 center = float2(d.x, d.y);
    if (d.kind == 2u) {
        // Hanging bezel drop: pin top tightly underneath window bottom edge.
        center.y = d.y + ry * 0.56;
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

fragment float4 waterDropFragment(WaterDropVaryings in [[stage_in]]) {
    float2 p = in.uv;

    // Shape distortion: organic bottom-heavy pear silhouette for resting beads,
    // tapered tear head for fast runners, and tight pinched meniscus for hanging bezel drops.
    if (in.kind == 2u) {
        float neck = mix(0.42, 1.04, smoothstep(-0.92, 0.35, p.y));
        p.x /= max(neck, 0.25);
    } else if (in.kind == 0u) {
        float runnerPinch = mix(0.76, 1.05, smoothstep(-0.85, 0.45, p.y));
        float taper = mix(1.0, runnerPinch, clamp((in.stretch - 1.0) * 1.4, 0.0, 1.0));
        // Subtle gravity sag & horizontal organic asymmetry.
        p.x = (p.x - in.asymmetry * 0.14 * (1.0 - p.y * p.y)) / max(taper, 0.35);
    }

    // Tight dark underside contact meniscus shadow (anchors clear water onto glass).
    float shadowDist = length(p - float2(0.05, 0.13));
    float contactShadow = (in.kind != 3u)
        ? (1.0 - smoothstep(0.62, 0.90, shadowDist)) * 0.44 * in.alpha
        : 0.0;

    float dist = length(p);
    if (dist > 0.94 && contactShadow <= 0.002) {
        discard_fragment();
    }

    float bodyMask = 1.0 - smoothstep(0.74, 0.88, dist);

    // True clear-water lens optics (NOT milky blue paint!):
    // 1. Dark upper refracted lens interior (inverted dark glass/sky reflection)
    float upperDark = smoothstep(0.25, -0.78, p.y) * bodyMask * 0.36 * in.alpha;
    // 2. Delicate Fresnel rim around perimeter
    float rim = smoothstep(0.58, 0.82, dist) * bodyMask * 0.22 * in.alpha;
    // 3. Focused lower caustic crescent (light bent through curved water meniscus)
    float caustic = smoothstep(0.16, 0.78, p.y) * smoothstep(0.26, 0.80, dist) * bodyMask * 0.56 * in.alpha;
    // 4. Razor-sharp micro specular pin-glint at top-left
    float specDist = length((p - float2(-0.30, -0.34)) * float2(1.0, 1.35));
    float spec = (1.0 - smoothstep(0.02, 0.17, specDist)) * bodyMask * 0.85 * in.alpha;

    if (in.kind == 3u) {
        // Crisp airborne splash micro-droplet
        float splashA = bodyMask * 0.68 * in.alpha;
        float3 splashCol = float3(0.84, 0.93, 1.0);
        return float4(splashCol * splashA, splashA);
    }

    // Composite optical layers in premultiplied alpha:
    // Start with dark contact meniscus + dark upper lens refraction, then add bright caustic & glint.
    float darkA = clamp(contactShadow + upperDark * (1.0 - contactShadow), 0.0, 0.72);
    float3 darkRGB = float3(0.02, 0.05, 0.11) * darkA;

    float lightA = clamp(rim + caustic + spec, 0.0, 0.92);
    float3 lightCol = mix(float3(0.76, 0.88, 0.99), float3(1.0, 1.0, 1.0), clamp(spec * 1.4, 0.0, 1.0));
    float3 lightRGB = lightCol * lightA;

    float3 outRGB = lightRGB + darkRGB * (1.0 - lightA);
    float outA = lightA + darkA * (1.0 - lightA);
    return float4(outRGB, outA);
}
