// Behind the first pass over traced reflections: keeps how far each ray went and whose it is.
#include "raw_rays.hlsli"

// Where that pass has the distances: the dispatched one, and the drawn one (raw_trace_drawn.hlsl).
#ifndef FAR
#define FAR 2
#endif

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    Ours o = ours();
    if (any(id.xy >= o.size)) return;
    Texture2D<float4> far = ResourceDescriptorHeap[in1(FAR)];
    Texture2D<uint4> owners = ResourceDescriptorHeap[in1(4)];
    Texture2D<uint4> depth = ResourceDescriptorHeap[in0(94)];
    uint2 a, b, c;
    far.GetDimensions(a.x, a.y);
    owners.GetDimensions(b.x, b.y);
    depth.GetDimensions(c.x, c.y);
    if (all(id.xy == o.size / 2u)) tell(3u, a, uint4(asuint(far.Load(int3(id.xy, 0)).x), owners.Load(int3(id.xy, 0)).x, c));
    // Another picture's: a mirror, a phone.
    if (any(a != o.size) || any(b != o.size) || any(c != o.size)) return;
    RWTexture2D<float2> hit = ResourceDescriptorHeap[o.hit];
    RWTexture2D<uint> owner = ResourceDescriptorHeap[o.owner];
    hit[id.xy] = far.Load(int3(id.xy, 0)).xy;
    owner[id.xy] = owners.Load(int3(id.xy, 0)).x;
}
