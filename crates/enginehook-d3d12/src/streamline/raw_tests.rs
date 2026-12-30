//! The passes behind the title's dispatches on the software adapter, with a root
//! signature and tables of the title's form and pipelines that stand for its own.

use windows::Win32::Foundation::RECT;
use windows::Win32::System::Threading::INFINITE;

use super::super::rays::on_a_device::{halves, near, read_later, texel};
use super::*;
use crate::present::transition;

const SIZE: [u32; 2] = [48, 40];
const VIEWS_OF_TITLE: u32 = 999_424;
const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
const WRITE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;

fn root(device: &ID3D12Device) -> ID3D12RootSignature {
    let words = |register, space, count| D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: register, RegisterSpace: space, Num32BitValues: count } },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let parameters = [words(0, 3, 1), words(1, 3, 1), words(2, 2, 4)];
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: 3,
        pParameters: parameters.as_ptr(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED,
        ..Default::default()
    };
    let mut blob = None;
    // SAFETY: a complete description, alive for the call.
    unsafe {
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).expect("serialized");
        let blob = blob.expect("a blob");
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        device.CreateRootSignature(0, bytes).expect("a root signature")
    }
}

fn texture(device: &ID3D12Device, format: DXGI_FORMAT) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: SIZE[0].into(),
        Height: SIZE[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    committed(device, D3D12_HEAP_TYPE_DEFAULT, &desc, WRITE).expect("a texture")
}

fn buffer(device: &ID3D12Device, words: &[u32]) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: 1024,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let made = committed(device, D3D12_HEAP_TYPE_UPLOAD, &desc, D3D12_RESOURCE_STATE_GENERIC_READ).expect("a buffer");
    let mut to = std::ptr::null_mut();
    // SAFETY: an upload buffer larger than the words.
    unsafe {
        made.Map(0, None, Some(&mut to)).expect("mapped");
        to.cast::<u32>().copy_from_nonoverlapping(words.as_ptr(), words.len());
        made.Unmap(0, None);
    }
    made
}

fn word(read: &(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT), at: [u32; 2]) -> u32 {
    u32::from_le_bytes(texel(read, at, 4).try_into().expect("four bytes"))
}

#[test]
fn the_rays_of_a_picture_come_through_as_they_were() {
    let device = enginehook_contract::test_card::warp().device();
    let heap = identity::create(&device, 0x7_0000_0000, u64::from(VIEWS_OF_TITLE) * 32, VIEWS_OF_TITLE).expect("the view heap");
    let root = root(&device);
    assert!(picture(SIZE, 1).is_none(), "not armed");
    arm();
    assert!(picture(SIZE, 2).is_none() && size() == SIZE, "nothing traced, but textures are there");

    // The title's pipelines: any with its root signature.
    let title = BEHIND.map(|(digest, pass)| {
        let code = Pass::Trace.code();
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            // SAFETY: a borrowed pointer nobody counts.
            pRootSignature: unsafe { std::mem::transmute_copy(&root) },
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        // SAFETY: a complete description.
        let made: ID3D12PipelineState = unsafe { device.CreateComputePipelineState(&desc) }.expect("a pipeline");
        note_pipeline(&device, &[&[0; 4][..], &digest, &[0; 8]].concat(), &root, &made);
        (pass, made)
    });
    assert_eq!(COUNT.load(Relaxed), BEHIND.len(), "every pass is made");
    let of = |pass| title.iter().find(|(own, _)| *own == pass).expect("a pipeline").1.clone();

    let [words, owners] = [(); 2].map(|()| texture(&device, DXGI_FORMAT_R32_UINT));
    let [samples, solid, water, material] =
        [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM].map(|f| texture(&device, f));
    let [far, nearer] = [(); 2].map(|()| texture(&device, DXGI_FORMAT_R16G16_FLOAT));
    let [exposure, depth] = [(); 2].map(|()| texture(&device, DXGI_FORMAT_R32_FLOAT));
    // Light is stored at a half and shown at three times that.
    let scales = buffer(&device, &[2.0f32.to_bits(), 1.5f32.to_bits()]);
    let mut rows = [0f32; 256];
    (rows[25 * 4], rows[9 * 4], rows[7 * 4 + 1]) = (0.5, 0.25, 8.0);
    let frame = buffer(&device, &rows.map(f32::to_bits));
    // One tile of the picture, the one at 16, 16.
    let tiles = buffer(&device, &[16 | 16 << 16]);

    const T0: u32 = 1000;
    let table = |pass: Pass| 2000 + 100 * pass as u32;
    let texture_view = |texture: &ID3D12Resource, slot: u32| {
        // SAFETY: a live texture and a slot of the live heap.
        unsafe { device.CreateShaderResourceView(texture, None, heap.visible_cpu(slot)) };
    };
    let written_view = |texture: &ID3D12Resource, slot: u32| {
        // SAFETY: as above.
        unsafe { device.CreateUnorderedAccessView(texture, None, None, heap.visible_cpu(slot)) };
    };
    texture_view(&exposure, T0 + 86);
    texture_view(&depth, T0 + 94);
    let raw = |format, count, flags| D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Buffer: D3D12_BUFFER_SRV { FirstElement: 0, NumElements: count, StructureByteStride: 0, Flags: flags } },
    };
    // SAFETY: live buffers and slots.
    unsafe {
        device.CreateShaderResourceView(&scales, Some(&raw(DXGI_FORMAT_R32_TYPELESS, 256, D3D12_BUFFER_SRV_FLAG_RAW)), heap.visible_cpu(T0 + 22));
        device.CreateShaderResourceView(&tiles, Some(&raw(DXGI_FORMAT_R32_UINT, 256, D3D12_BUFFER_SRV_FLAG_NONE)), heap.visible_cpu(table(Pass::Layers)));
        let constants = D3D12_CONSTANT_BUFFER_VIEW_DESC { BufferLocation: frame.GetGPUVirtualAddress(), SizeInBytes: 1024 };
        device.CreateConstantBufferView(Some(&constants), heap.visible_cpu(T0 + 129));
    }
    written_view(&words, table(Pass::Words) + 9);
    texture_view(&samples, table(Pass::Energy) + 6);
    texture_view(&material, table(Pass::Energy) + 12);
    written_view(&solid, table(Pass::Energy) + 15);
    texture_view(&samples, table(Pass::Layers) + 9);
    texture_view(&owners, table(Pass::Layers) + 5);
    written_view(&water, table(Pass::Layers) + 10);
    texture_view(&far, table(Pass::Trace) + 2);
    texture_view(&owners, table(Pass::Trace) + 4);
    texture_view(&nearer, table(Pass::Drawn) + 1);
    texture_view(&owners, table(Pass::Drawn) + 4);

    // SAFETY: plain recording on live objects, all of which live until the queue
    // is done.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).expect("a queue");
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).expect("a list");
        list.SetDescriptorHeaps(&[Some(heap.visible_heap().clone())]);

        // What the title's programs wrote: clears need a view in both heaps.
        let mut slot = 5000;
        let mut clear = |texture: &ID3D12Resource, words: Option<u32>, values: [f32; 4], rect: Option<RECT>| {
            device.CreateUnorderedAccessView(texture, None, None, heap.visible_cpu(slot));
            device.CreateUnorderedAccessView(texture, None, None, heap.staging_cpu(slot));
            let gpu = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: heap.gpu_start() + u64::from(slot) * 32 };
            let rects: Vec<_> = rect.into_iter().collect();
            match words {
                Some(word) => list.ClearUnorderedAccessViewUint(gpu, heap.staging_cpu(slot), texture, &[word; 4], &rects),
                None => list.ClearUnorderedAccessViewFloat(gpu, heap.staging_cpu(slot), texture, &values, &rects),
            }
            slot += 1;
        };
        let right = Some(RECT { left: 32, top: 0, right: 48, bottom: 40 });
        let low = Some(RECT { left: 0, top: 32, right: 48, bottom: 40 });
        clear(&words, Some(0x8000_0000), [0.0; 4], None);
        // On the right no ray at all, below one that was not traced.
        clear(&words, Some(0xA000_0000), [0.0; 4], low);
        clear(&words, Some(u32::MAX), [0.0; 4], right);
        clear(&owners, Some(0x8000_0000), [0.0; 4], None);
        clear(&owners, Some(u32::MAX), [0.0; 4], right);
        clear(&samples, None, [1.0, 0.5, 0.25, 0.0], None);
        clear(&material, None, [0.5, 0.5, 0.5, 0.75], None);
        clear(&exposure, None, [1.0; 4], None);
        clear(&far, None, [12.5, 0.0, 0.0, 0.0], None);
        clear(&nearer, None, [7.5, 0.0, 0.0, 0.0], None);
        clear(&solid, None, [9.0; 4], None);
        clear(&water, None, [9.0; 4], None);
        list.ResourceBarrier(&[&samples, &material, &exposure, &owners, &far, &nearer, &depth].map(|t| transition(t, WRITE, READ)));

        list.SetComputeRootSignature(&root);
        list.SetComputeRoot32BitConstant(0, T0 << 5, 0);
        let run = |pass: Pass, kind: u32| {
            let pipeline = of(pass);
            list.SetComputeRoot32BitConstant(1, table(pass) << 5, 0);
            list.SetComputeRoot32BitConstant(2, kind, 0);
            list.SetPipelineState(&pipeline);
            let drawn = follow(&list, pipeline.as_raw() as usize, &|list| list.Dispatch(4, 1, 1), || Some([T0 << 5, table(pass) << 5]));
            assert_eq!(drawn, pass == Pass::Drawn);
            if drawn {
                list.SetComputeRootSignature(&root);
                list.SetComputeRoot32BitConstant(0, T0 << 5, 0);
            }
        };
        run(Pass::Words, 0);
        // Water's words lie over them now: they are not taken.
        clear(&words, Some(u32::MAX), [0.0; 4], None);
        run(Pass::Words, 1);
        run(Pass::Trace, 0);
        // The drawn one has another distance in its table: it is the last.
        run(Pass::Drawn, 0);
        run(Pass::Energy, 0);
        run(Pass::Layers, 1);
        assert!(!follow(&list, 77, &|_| panic!("another pipeline of the title's"), || None));

        let trace = picture(SIZE, surfaces::now().max(1) + 1);
        let trace = trace.or_else(|| {
            // (No picture was counted in this process: the number was 0.)
            TRACED.store(1, Relaxed);
            picture(SIZE, 2)
        });
        let trace = trace.expect("what was traced");
        list.ResourceBarrier(&[&solid, &water, &trace.hit, &trace.owner].map(|t| transition(t, WRITE, super::super::inputs::REST)));
        let read = [&solid, &water, &trace.hit, &trace.owner].map(|t| read_later(&device, &list, t));
        list.Close().expect("a sound list");
        queue.ExecuteCommandLists(&[Some(list.cast().expect("a list"))]);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence");
        queue.Signal(&fence, 1).expect("a signal");
        let event = windows::Win32::System::Threading::CreateEventW(None, true, false, None).expect("an event");
        fence.SetEventOnCompletion(1, event).expect("the end");
        windows::Win32::System::Threading::WaitForSingleObject(event, INFINITE);
        device.GetDeviceRemovedReason().expect("the device is still there");

        let four = |i: usize, at| halves(&texel(&read[i], at, 8));
        // A ray like all around it weighs as they do: the two scales are left.
        near(&four(0, [20, 20]), &[3.0, 1.5, 0.75, 0.0], 0.02);
        near(&four(0, [4, 36]), &[0.0; 4], 0.0);
        near(&four(0, [40, 8]), &[1.0, 0.5, 0.25, 0.0], 0.0);
        near(&four(1, [16, 16]), &[1.0, 0.5, 0.25, 0.0], 0.0);
        near(&four(1, [31, 31]), &[1.0, 0.5, 0.25, 0.0], 0.0);
        near(&four(1, [15, 16]), &[9.0; 4], 0.0);
        near(&four(1, [32, 31]), &[9.0; 4], 0.0);
        near(&halves(&texel(&read[2], [20, 20], 4)), &[7.5, 0.0], 0.0);
        assert_eq!(word(&read[3], [20, 20]), 0x8000_0000);
        assert_eq!(word(&read[3], [40, 20]), u32::MAX);
        let ours = held(&OURS);
        let left = |pass| ours.as_ref().expect("ours").left(pass);
        assert_eq!(left(Pass::Words)[..4], [1, 48, 40, 0x8000_0000]);
        assert_eq!(left(Pass::Energy)[..7], [1, 48, 40, 2.0f32.to_bits(), 1.5f32.to_bits(), 1.0f32.to_bits(), 0]);
        assert_eq!(left(Pass::Layers)[..7], [1, 48, 40, 48, 40, 16, 16]);
        assert_eq!(left(Pass::Trace)[..7], [2, 48, 40, 7.5f32.to_bits(), 0x8000_0000, 48, 40]);
    }
}
