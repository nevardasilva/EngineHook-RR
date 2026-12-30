// Behind the program that thins the rays of reflections out: keeps the word of each pixel's ray for
// the solid things, before those of water and glass are written over them.
#include "raw_rays.hlsli"

cbuffer Kind : register(b2, space2) { uint kind; };

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    Ours o = ours();
    if (kind != 0u || any(id.xy >= o.size)) return;
    RWTexture2D<uint> from = ResourceDescriptorHeap[in1(9)];
    RWTexture2D<uint> to = ResourceDescriptorHeap[o.words];
    uint2 size;
    from.GetDimensions(size.x, size.y);
    if (all(id.xy == o.size / 2u)) tell(0u, size, uint4(from[id.xy], 0u, 0u, 0u));
    // Of another size it is not this picture's: no ray anywhere.
    to[id.xy] = all(size == o.size) ? from[id.xy] : 0xffffffffu;
}
