//! The surfaces kept and the guides made of them, on the software adapter: all
//! but NVIDIA's own part.

use windows::Win32::Foundation::RECT;
use windows::Win32::System::Threading::INFINITE;

use super::*;
use crate::console::list::ConsoleTexture;

const SIZE: [u32; 2] = [64, 40];

/// A target of the title's in the state it is drawn into.
fn target(device: &ID3D12Device, format: DXGI_FORMAT) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: SIZE[0].into(),
        Height: SIZE[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: complete descriptions and an out slot.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_RENDER_TARGET, None, &mut made) }.expect("a target");
    made.expect("a target")
}

/// Records a copy of `texture`, at [`REST`], into a buffer.
pub(in crate::streamline) unsafe fn read_later(device: &ID3D12Device, list: &ID3D12GraphicsCommandList, texture: &ID3D12Resource) -> (ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT) {
    // SAFETY: live objects and complete descriptions.
    unsafe {
        let (desc, mut place, mut bytes) = (texture.GetDesc(), D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0);
        device.GetCopyableFootprints(&desc, 0, 1, 0, Some(&mut place), None, None, Some(&mut bytes));
        let buffer = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &buffer, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut made).expect("a buffer");
        let made = made.expect("a buffer");
        list.ResourceBarrier(&[transition(texture, REST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
        let to = D3D12_TEXTURE_COPY_LOCATION { pResource: std::mem::transmute_copy(&made), Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: place } };
        let from = D3D12_TEXTURE_COPY_LOCATION { pResource: std::mem::transmute_copy(texture), Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 } };
        list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        (made, place)
    }
}

/// The texel at `at` of a read back texture of `bytes` a texel.
pub(in crate::streamline) fn texel(read: &(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT), at: [u32; 2], bytes: usize) -> Vec<u8> {
    let mut data = std::ptr::null_mut();
    // SAFETY: a readback buffer, the card is done with it.
    unsafe {
        read.0.Map(0, None, Some(&mut data)).expect("mapped");
        let offset = at[1] as usize * read.1.Footprint.RowPitch as usize + at[0] as usize * bytes;
        let out = std::slice::from_raw_parts(data.cast::<u8>().add(offset), bytes).to_vec();
        read.0.Unmap(0, None);
        out
    }
}

pub(in crate::streamline) fn halves(bytes: &[u8]) -> Vec<f32> {
    let half = |v: u16| {
        let (sign, power, rest) = (if v >> 15 == 1 { -1.0 } else { 1.0 }, i32::from(v >> 10 & 31), f32::from(v & 1023));
        sign * match power {
            0 => rest * 2f32.powi(-24),
            31 => if rest == 0.0 { f32::INFINITY } else { f32::NAN },
            _ => (1.0 + rest / 1024.0) * 2f32.powi(power - 15),
        }
    };
    bytes.chunks(2).map(|b| half(u16::from_le_bytes([b[0], b[1]]))).collect()
}

pub(in crate::streamline) fn near(got: &[f32], want: &[f32], within: f32) {
    assert!(got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() <= within), "{got:?} for {want:?}");
}

#[test]
fn the_titles_surfaces_become_what_the_model_wants_to_know() {
    let device = enginehook_contract::test_card::warp().device();
    surfaces::there(&device);
    let formats = [DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM];
    let color = target(&device, DXGI_FORMAT_R16G16B16A16_FLOAT);
    let motion = target(&device, DXGI_FORMAT_R16G16_FLOAT);
    let drawn = formats.map(|format| target(&device, format));
    // SAFETY: plain creation and recording on live objects, all of which live
    // until the queue is done.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).expect("a queue");
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
        let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).expect("a list");
        let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 8, ..Default::default() }).expect("a heap");
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize;
        let first = views.GetCPUDescriptorHandleForHeapStart();
        let slot = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first.ptr + i * step };
        for (i, texture) in drawn.iter().chain([&color, &motion]).enumerate() {
            let desc = D3D12_RENDER_TARGET_VIEW_DESC { Format: texture.GetDesc().Format, ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D, ..Default::default() };
            device.CreateRenderTargetView(texture, Some(&desc), slot(i));
            surfaces::note_target(slot(i).ptr, Some(texture), &desc);
        }
        let now = surfaces::picture(true);
        assert!(surfaces::find(SIZE).is_err(), "nothing is drawn yet");
        surfaces::bound_from(first, 6);
        // On the left a surface that faces the camera, fairly smooth; on the
        // right nothing, the sky.
        let left = [RECT { left: 0, top: 0, right: 32, bottom: 40 }];
        for i in 0..6 {
            list.ClearRenderTargetView(slot(i), &[0.0; 4], None);
        }
        list.ClearRenderTargetView(slot(0), &[0.25, 0.5, 0.75, 0.0], Some(&left));
        // Facing along +z: both halves of the 24 bits in the middle, 0x7ff.
        list.ClearRenderTargetView(slot(1), &[0.8, 255.0 / 255.0, 247.0 / 255.0, 127.0 / 255.0], Some(&left));
        list.ClearRenderTargetView(slot(2), &[0.2, 0.2, 0.2, 0.0], Some(&left));
        list.ClearRenderTargetView(slot(6), &[2.0, 1.0, 0.5, 1.0], None);
        // One broken texel in the picture and its motion.
        let one = [RECT { left: 10, top: 10, right: 11, bottom: 11 }];
        list.ClearRenderTargetView(slot(6), &[f32::INFINITY, 1.0, 0.5, 1.0], Some(&one));
        list.ClearRenderTargetView(slot(7), &[0.5, -0.25, 0.0, 0.0], None);
        list.ClearRenderTargetView(slot(7), &[f32::INFINITY, -0.25, 0.0, 0.0], Some(&one));

        // The title ends its drawing.
        let ends = |texture: &ID3D12Resource| ConsoleTexture {
            sync: [D3D12_BARRIER_SYNC_RENDER_TARGET.0 as u32, D3D12_BARRIER_SYNC_ALL_SHADING.0 as u32],
            access: [D3D12_BARRIER_ACCESS_RENDER_TARGET.0 as u32, D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0 as u32],
            layout: [D3D12_BARRIER_LAYOUT_RENDER_TARGET.0 as u32, D3D12_BARRIER_LAYOUT_SHADER_RESOURCE.0 as u32],
            resource: texture.as_raw(),
            range: [u32::MAX, 0, 0, 0, 0, 0],
            flags: 0,
        };
        let emit = |barriers: &[ConsoleTexture]| {
            let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: barriers.len() as u32, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: barriers.as_ptr().cast() } };
            list.Barrier(&[group]);
        };
        let all: Vec<_> = drawn.iter().chain([&color, &motion]).map(ends).collect();
        emit(&all);
        surfaces::after_barriers(&list, &all, emit);
        let found = surfaces::find(SIZE).expect("the surfaces");
        assert!(surfaces::find([1, 1]).is_err());

        let state = REST.0 as u32;
        let given = |texture: &ID3D12Resource| Given { resource: texture.as_raw(), state };
        let request = Request {
            color: given(&color),
            depth: given(&color),
            motion: given(&motion),
            exposure: None,
            reactive: None,
            transparency: None,
            output: given(&color),
            flags: 1 | 8 | 0x20,
            render: SIZE,
            size: [128, 80],
            jitter: [0.0; 2],
            vector_scale: [64.0, 40.0],
            pre_exposure: 1.0,
            frame_ms: 16.0,
            reset: false,
            planes: [10000.0, 0.15],
            fov: 0.8,
        };
        let view = request.view().expect("a view");
        let mut kit = Kit::create(&device).expect("the pass");
        let plain: ID3D12GraphicsCommandList = list.cast().expect("a list");
        let guides = kit.guide(&plain, now, &request, &view, &found, None).expect("the guides");
        let mut read: Vec<_> = guides.iter().map(|texture| read_later(&device, &plain, texture)).collect();
        // The same with what the title traced: on the left a ray that went far.
        let written = |format| {
            let made = kit.texture(SIZE, format).expect("a texture");
            plain.ResourceBarrier(&[transition(&made, REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
            made
        };
        let trace = raw::Trace { hit: written(DXGI_FORMAT_R16G16_FLOAT), owner: written(DXGI_FORMAT_R32_UINT) };
        let describe = |shown| D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 2, Flags: shown, NodeMask: 0 };
        let shown: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&describe(D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE)).expect("a heap");
        let hidden: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&describe(D3D12_DESCRIPTOR_HEAP_FLAG_NONE)).expect("a heap");
        plain.SetDescriptorHeaps(&[Some(shown.clone())]);
        let _held = [trace.hit.clone(), trace.owner.clone()];
        for (i, texture) in [&trace.hit, &trace.owner].into_iter().enumerate() {
            let at = i * device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let cpu = |heap: &ID3D12DescriptorHeap| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + at };
            let gpu = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: shown.GetGPUDescriptorHandleForHeapStart().ptr + at as u64 };
            device.CreateUnorderedAccessView(texture, None, None, cpu(&shown));
            device.CreateUnorderedAccessView(texture, None, None, cpu(&hidden));
            if i == 0 {
                plain.ClearUnorderedAccessViewFloat(gpu, cpu(&hidden), texture, &[12.5, 0.0, 0.0, 0.0], &[]);
            } else {
                plain.ClearUnorderedAccessViewUint(gpu, cpu(&hidden), texture, &[0x8000_0000; 4], &[]);
                // One that was not traced has its neighbour's.
                plain.ClearUnorderedAccessViewUint(gpu, cpu(&hidden), texture, &[0xA000_0000; 4], &[RECT { left: 5, top: 5, right: 6, bottom: 6 }]);
            }
        }
        let mut known = view;
        known.known = true;
        let other = Kit::create(&device).map(|mut other| {
            let guides = other.guide(&plain, now + 1, &request, &known, &found, Some(trace)).expect("the guides");
            read.push(read_later(&device, &plain, &guides[3]));
            (other, guides)
        });
        assert!(other.is_ok());
        list.Close().expect("a sound list");
        queue.ExecuteCommandLists(&[Some(list.cast().expect("a list"))]);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence");
        queue.Signal(&fence, 1).expect("a signal");
        let event = windows::Win32::System::Threading::CreateEventW(None, true, false, None).expect("an event");
        fence.SetEventOnCompletion(1, event).expect("the end");
        windows::Win32::System::Threading::WaitForSingleObject(event, INFINITE);
        device.GetDeviceRemovedReason().expect("the device is still there");

        let (at, sky) = ([16, 20], [48, 20]);
        let four = |i: usize, at| halves(&texel(&read[i], at, 8));
        near(&four(0, at), &[0.25, 0.5, 0.75, 1.0], 0.01);
        near(&four(0, sky), &[0.5, 0.5, 0.5, 1.0], 0.0);
        near(&four(2, at), &[0.0, 0.0, 1.0, 0.2], 0.01);
        near(&four(2, sky), &[0.0; 4], 0.0);
        let mirrored = four(1, at);
        assert!((0.03..0.4).contains(&mirrored[0]) && mirrored[3] == 1.0, "{mirrored:?}");
        near(&four(1, sky), &[0.0, 0.0, 0.0, 1.0], 0.0);
        near(&halves(&texel(&read[3], at, 2)), &[64.0], 0.0);
        assert_eq!(texel(&read[4], at, 1), [0], "no light of its own");
        near(&four(5, at), &[2.0, 1.0, 0.5, 1.0], 0.0);
        near(&four(5, [10, 10]), &[2.0, 1.0, 0.5, 1.0], 0.0);
        near(&halves(&texel(&read[6], at, 4)), &[0.5, -0.25], 0.0);
        near(&halves(&texel(&read[6], [10, 10], 4)), &[0.0, -0.25], 0.0);
        near(&halves(&texel(&read[7], at, 2)), &[12.5], 0.0);
        near(&halves(&texel(&read[7], [5, 5], 2)), &[12.5], 0.0);
        near(&halves(&texel(&read[7], sky, 2)), &[65504.0], 0.0);
    }
}
