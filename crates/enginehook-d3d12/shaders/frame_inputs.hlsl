// Copies a frame's depth and motion for frame generation (src/streamline/inputs.rs, which
// makes the root signature).
Texture2D<float> depth_in : register(t0);
Texture2D<float2> motion_in : register(t1);
RWTexture2D<float> depth_out : register(u0);
RWTexture2D<float2> motion_out : register(u1);
cbuffer Sizes : register(b0) { uint2 depth_size; uint2 motion_size; };
[numthreads(8, 8, 1)]
void main(uint2 at : SV_DispatchThreadID) {
    if (all(at < depth_size)) depth_out[at] = depth_in[at];
    if (all(at < motion_size)) motion_out[at] = motion_in[at];
}
