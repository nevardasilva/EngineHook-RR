// Behind the passes that lay the reflections of water and of glass over those before: this frame's
// samples in their place, over the same tiles.
#include "raw_rays.hlsli"

[numthreads(8, 8, 1)]
void main(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID) {
    // Four groups a tile of 16 by 16.
    Buffer<uint4> tiles = ResourceDescriptorHeap[in1(0)];
    uint tile = tiles[group.x >> 2u].x;
    uint2 p = uint2((tile & 0xffffu) + ((group.x << 3u) & 8u), (tile >> 16u) + ((group.x << 2u) & 8u)) + thread.xy;
    Texture2D<float4> samples = ResourceDescriptorHeap[in1(9)];
    Texture2D<uint4> owners = ResourceDescriptorHeap[in1(5)];
    uint2 a, b;
    samples.GetDimensions(a.x, a.y);
    owners.GetDimensions(b.x, b.y);
    if (group.x == 0u && all(thread.xy == 0u)) tell(2u, a, uint4(b, p));
    if (any(a != b) || any(p >= a)) return;
    if (owners.Load(int3(p, 0)).x == 0xffffffffu) return;
    float3 color = samples.Load(int3(p, 0)).rgb;
    // Only what is no number is dropped: a sky by day is bright and has to stay lit.
    if (!(all(color > -65000.0) && all(color <= 65504.0))) color = 0.0;
    write_light(p, color, 11, 10);
}
