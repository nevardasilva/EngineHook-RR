// What Ray Reconstruction wants to know of a picture, made of the title's own surfaces, and the
// picture and its motion without what is no number (src/streamline/rays.rs makes the root signature).
//
// From Tequila's native renderer, shaders/guides.hlsl and clean.hlsli (GPL-3.0-or-later), parts of
// them after larp-more-better v0.6.3 and NEAT v0.2.0. Left out here: how far mirrored light went,
// which is not kept yet; the model is told the steady distance Tequila gives the sky.
// EnvBRDFApprox2 is the one NVIDIA's guide for it gives (after Ray Tracing Gems, chapter 32).
#define LARP_SKY_HIT 64.0
#define LARP_ROUGH_CUTOFF 0.48
#define FIREFLY_BIAS_FIX (1u << 8)

cbuffer Constants : register(b0) {
    uint width;
    uint height;
    float nov;
    uint camera;
    float3 right;
    float scale_x;
    float3 up;
    float scale_y;
    float3 back;
    // bit 4: the title's mask; 5: its mask of what is seen through; 8: protect rough reflections
    uint flags;
};
Texture2D<float4> albedo_in : register(t0);
Texture2D<float4> normals_in : register(t1);
Texture2D<float4> specular_in : register(t2);
Texture2D<float4> color_in : register(t3);
Texture2D<float2> motion_in : register(t4);
Texture2D<float> reactive_in : register(t5);
Texture2D<float> transparency_in : register(t6);
RWTexture2D<float4> albedo_out : register(u0);
RWTexture2D<float4> specular_out : register(u1);
RWTexture2D<float4> normals_out : register(u2);
RWTexture2D<float> hit_out : register(u3);
RWTexture2D<unorm float> reactive_out : register(u4);
RWTexture2D<float4> color_out : register(u5);
RWTexture2D<float2> motion_out : register(u6);

float larp_valid(float value, float fallback)
{
    return isfinite(value) && value >= 0.0 ? value : fallback;
}

float3 larp_valid3(float3 v)
{
    return float3(larp_valid(v.x, 0.0), larp_valid(v.y, 0.0), larp_valid(v.z, 0.0));
}

// What stands in for the broken colour at `at`: the mean of the finite ones
// around it, one texel away, else two, else four; 0 where all of them are
// broken. The brightest of three or more is left out, so a lone spark beside it
// is not made wider; it never goes into the sum, where it would round the
// colours of a dark place away. `size` texels of `from` are in use.
float3 larp_around(Texture2D<float4> from, int2 at, int2 size)
{
    float4 sum = 0.0;
    [loop] for (int reach = 1; reach <= 4 && sum.w == 0.0; reach *= 2)
    {
        float3 top = 0.0;
        [loop] for (uint i = 0; i < 9; i++)
        {
            int2 beside = at + reach * (int2(i % 3, i / 3) - 1);
            if (all(beside >= 0) && all(beside < size))
            {
                float3 v = from.Load(int3(beside, 0)).rgb;
                if (all(isfinite(v)))
                {
                    v = max(v, 0.0);
                    bool brighter = dot(v, 1.0) > dot(top, 1.0);
                    sum += float4(brighter ? top : v, 1.0);
                    top = brighter ? v : top;
                }
            }
        }
        sum += sum.w > 2.0 ? float4(0.0, 0.0, 0.0, -1.0) : float4(top, 0.0);
    }
    return sum.rgb / max(sum.w, 1.0);
}

float3 oct24(float3 gba) {
    uint3 b = (uint3)round(saturate(gba) * 255.0);
    uint p = b.x | (b.y << 8) | (b.z << 16);
    float2 e = float2((float)(p & 0xfff), (float)((p >> 12) & 0xfff)) / 2047.5 - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.x -= n.x >= 0.0 ? t : -t;
    n.y -= n.y >= 0.0 ? t : -t;
    return n;
}

float3 EnvBRDFApprox2(float3 SpecularColor, float alpha, float NoV) {
    NoV = saturate(abs(NoV));
    float4 X;
    X.x = 1.f;
    X.y = NoV;
    X.z = NoV * NoV;
    X.w = NoV * X.z;
    float4 Y;
    Y.x = 1.f;
    Y.y = alpha;
    Y.z = alpha * alpha;
    Y.w = alpha * Y.z;
    float2x2 M1 = float2x2(0.99044f, -1.28514f, 1.29678f, -0.755907f);
    float3x3 M2 = float3x3(1.f, 2.92338f, 59.4188f, 20.3225f, -27.0302f, 222.592f, 121.563f, 626.13f, 316.627f);
    float2x2 M3 = float2x2(0.0365463f, 3.32707f, 9.0632f, -9.04756f);
    float3x3 M4 = float3x3(1.f, 3.59685f, -1.36772f, 9.04401f, -16.3174f, 9.22949f, 5.56589f, 19.7886f, -20.2123f);
    float bias = dot(mul(M1, X.xy), Y.xy) * rcp(dot(mul(M2, X.xyw), Y.xyw));
    float scale = dot(mul(M3, X.xy), Y.xy) * rcp(dot(mul(M4, X.xzw), Y.xyw));
    bias *= saturate(SpecularColor.g * 50);
    return mad(SpecularColor, max(0, scale), max(0, bias));
}

// N.V at `pixel`, from the camera if there is one.
float view_angle(uint2 pixel, float3 n) {
    float n_dot_v = nov;
    if (camera != 0) {
        float2 ndc = float2(((float)pixel.x + 0.5) / width * 2.0 - 1.0, 1.0 - ((float)pixel.y + 0.5) / height * 2.0);
        float3 ray = normalize(ndc.x / scale_x * right + ndc.y / scale_y * up - back);
        n_dot_v = dot(n, -ray);
    }
    return n_dot_v;
}

void write_bias(uint2 pixel, float roughness) {
    float bias;
    if ((flags & 16u) != 0u) {
        bias = saturate(reactive_in[pixel]);
    } else {
        float3 c = color_in[pixel].rgb;
        float3 safe = all(isfinite(c)) ? max(c, 0.0) : float3(0.0, 0.0, 0.0);
        float luma = dot(safe, float3(0.2126, 0.7152, 0.0722));
        bias = saturate((luma - 4.0) / 12.0) * 0.85;
        // A bright single ray is weak evidence of a changing pixel. Fade
        // out that guess by the hit filter's rough cutoff. Sky has no surface.
        if ((flags & FIREFLY_BIAS_FIX) != 0u && roughness <= 1.0) {
            bias *= 1.0 - smoothstep(0.0, LARP_ROUGH_CUTOFF, roughness);
        }
    }
    // Real particle, glass and reactive weights always take precedence.
    if ((flags & 32u) != 0u) {
        bias = max(bias, saturate(transparency_in[pixel]));
    }
    reactive_out[pixel] = bias;
}

// Return linear roughness for the hit filter and bias mask. Sky returns 2.
float convert(uint3 id) {
    float4 normal_texel = normals_in[id.xy];
    float4 albedo_texel = albedo_in[id.xy];
    float3 albedo = albedo_texel.rgb;
    float3 specular = specular_in[id.xy].rgb;
    // Wave 12B (adapted from NEAT v0.2.0, clemthohere/NEAT-Xbox-compatibility-layer,
    // GPL-3.0-or-later, `0b50429`): an OCT24 normal lives in .gba, so a written texel can have
    // .rgb all zero (its normal's low bytes) and only .a set: the whole texel decides.
    if (!any(normal_texel) && !any(albedo) && !any(specular)) {
        // No surface (the sky, a cleared texel): neutral albedo, no specular or
        // normal guide, and the sky's steady hit distance unless raw rays supply it.
        albedo_out[id.xy] = float4(0.5, 0.5, 0.5, 1.0);
        specular_out[id.xy] = float4(0.0, 0.0, 0.0, 1.0);
        normals_out[id.xy] = float4(0.0, 0.0, 0.0, 0.0);
        hit_out[id.xy] = LARP_SKY_HIT;
        return 2.0;
    }
    albedo = larp_valid3(albedo);
    specular = larp_valid3(specular);
    bool normal_ok = all(isfinite(normal_texel)) && !any(normal_texel < 0.0);
    float3 n = oct24(normal_texel.gba);
    float length_squared = dot(n, n);
    n = normal_ok && length_squared > 1e-12 ? n * rsqrt(length_squared) : float3(0.0, 0.0, 1.0);
    float rough_texel = normal_texel.r;
    float roughness = saturate(rough_texel);
    roughness = 1.0 - roughness;
    // A texel with a broken normal or roughness is guided as a rough one.
    roughness = normal_ok && isfinite(rough_texel) ? roughness : 1.0;
    // Decode the title's packed F0 before integrating the specular albedo.
    float3 x2 = saturate(specular) * saturate(specular);
    specular = x2 * (2.0 - x2);
    // Wave 12B (NEAT `0b50429`): the material id in the albedo target's alpha (low 5 bits) says
    // where the specular target holds no coloured F0: skin, hair and SSS cloth (19, 21, 22) keep
    // a grey F0 from its red; kind 6 stores a scaled reflectance, decoded as the game's lighting
    // does (0.0464609563 * max(0.5, saturate(21.5234489 * x))).
    uint mat_id = ((uint)round(saturate(albedo_texel.a) * 255.0)) & 31u;
    if (mat_id == 19u || mat_id == 21u || mat_id == 22u) {
        specular = specular.rrr;
    } else if (mat_id == 6u) {
        specular = (0.0464609563 * max(0.5, saturate(21.5234489 * specular.x))).xxx;
    }
    float n_dot_v = view_angle(id.xy, n);
    specular = EnvBRDFApprox2(specular, roughness * roughness, n_dot_v);
    albedo_out[id.xy] = float4(albedo, 1.0);
    specular_out[id.xy] = float4(larp_valid3(specular), 1.0);
    normals_out[id.xy] = float4(n, roughness);
    hit_out[id.xy] = LARP_SKY_HIT;
    return roughness;
}


[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= width || id.y >= height)
        return;
    write_bias(id.xy, convert(id));
    float4 c = color_in[id.xy];
    [branch] if (!all(isfinite(c.rgb)))
        c.rgb = larp_around(color_in, int2(id.xy), int2(width, height));
    color_out[id.xy] = float4(larp_valid3(c.rgb), larp_valid(c.a, 1.0));
    float2 m = motion_in[id.xy];
    motion_out[id.xy] = float2(isfinite(m.x) ? m.x : 0.0, isfinite(m.y) ? m.y : 0.0);
}
