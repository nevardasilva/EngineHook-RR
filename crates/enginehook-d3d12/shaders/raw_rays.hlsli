// What the passes of `src/streamline/raw.rs` share. Each runs behind a dispatch of the title's,
// with the title's own root signature and tables still bound: it finds the title's textures where
// that program found them, and ours by the numbers in the first slot behind the title's views.
//
// The numbers of the slots, of the title's tables and of its constants are those of the title's
// programs (named in raw.rs); the passes come from Tequila (GPL-3.0-or-later), there after
// larp-more-better v0.8.1 (Beer).

cbuffer Table0 : register(b0, space3) { uint table0; };
cbuffer Table1 : register(b1, space3) { uint table1; };

// raw.rs, `FIRST_SLOT`.
#define OURS 999936u

struct Rows { float4 r[64]; };

uint in0(uint entry) { return (table0 >> 5) + entry; }
uint in1(uint entry) { return (table1 >> 5) + entry; }

struct Ours {
    // Nought: nothing is made yet.
    uint2 size;
    uint words;
    uint hit;
    uint owner;
};

Ours ours() {
    ByteAddressBuffer told = ResourceDescriptorHeap[OURS];
    uint4 a = told.Load4(0);
    Ours o;
    o.size = a.xy;
    o.words = a.z;
    o.hit = a.w;
    o.owner = told.Load(16);
    return o;
}

// For the log: how often a pass ran where it says so, what sizes it met and what it saw there.
void tell(uint pass, uint2 size, uint4 saw) {
    RWByteAddressBuffer seen = ResourceDescriptorHeap[OURS + 49u];
    uint before;
    seen.InterlockedAdd(pass * 32u, 1u, before);
    seen.Store2(pass * 32u + 4u, size);
    seen.Store4(pass * 32u + 12u, saw);
}

uint pack_title_rgb9e5(float3 color) {
    float peak = max(asfloat(0x37800000u), max(color.r, max(color.g, color.b)));
    uint bias_bits = (asuint(peak) + 0x07804000u) & 0x7f800000u;
    precise float3 mantissa = color + asfloat(bias_bits);
    uint3 m = asuint(mantissa) & 511u;
    uint exponent = (bias_bits << 4u) + 0x10000000u;
    return m.r | (m.g << 9u) | (m.b << 18u) | exponent;
}

// Light as the title's own program writes it there: packed in one word where the card takes that,
// else as it is. No number and less than nothing are nothing.
void write_light(uint2 p, float3 color, uint packed_slot, uint plain_slot) {
    color = float3(color.r > 0.0 ? min(color.r, 65408.0) : 0.0,
                   color.g > 0.0 ? min(color.g, 65408.0) : 0.0,
                   color.b > 0.0 ? min(color.b, 65408.0) : 0.0);
    ConstantBuffer<Rows> frame = ResourceDescriptorHeap[in0(129)];
    if (asuint(frame.r[42].x) != 0u) {
        RWTexture2D<uint> to = ResourceDescriptorHeap[in1(packed_slot)];
        to[p] = pack_title_rgb9e5(color);
    } else {
        RWTexture2D<float4> to = ResourceDescriptorHeap[in1(plain_slot)];
        to[p] = float4(color, 0.0);
    }
}
