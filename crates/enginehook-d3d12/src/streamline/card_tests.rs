//! The whole of it on the real card, without the game: the library, the queue
//! and the swap chain through its proxies, a picture of DLSS at every render
//! scale, and frames generated to presents of a hidden window. The folder
//! `streamline` has to be beside the test program.

use std::time::Duration;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP};
use windows::core::w;

use super::dlss::{Context, Given, Request};
use super::generation::Showing;
use super::*;
use crate::device::{AdapterRequest, DeviceRequirements};
use crate::present::swapchain::WindowChain;
use crate::present::transition;
use crate::queue::DirectQueue;

struct Bench {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    fence: ID3D12Fence,
    value: std::cell::Cell<u64>,
}

impl Bench {
    fn new(device: &ID3D12Device, queue: &ID3D12CommandQueue) -> Bench {
        // SAFETY: plain creations on a live device.
        unsafe {
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            list.Close().unwrap();
            let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            Bench { device: device.clone(), queue: queue.clone(), allocator, list, fence, value: Default::default() }
        }
    }

    /// Records with `f`, runs it and waits.
    fn run(&self, f: impl FnOnce(&ID3D12GraphicsCommandList)) {
        // SAFETY: the last list completed (this waits every time).
        unsafe {
            self.allocator.Reset().unwrap();
            self.list.Reset(&self.allocator, None).unwrap();
            f(&self.list);
            self.list.Close().unwrap();
            self.queue.ExecuteCommandLists(&[Some(self.list.cast().unwrap())]);
            self.value.set(self.value.get() + 1);
            self.queue.Signal(&self.fence, self.value.get()).unwrap();
            for _ in 0..5000 {
                if self.fence.GetCompletedValue() >= self.value.get() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(self.fence.GetCompletedValue() >= self.value.get(), "the card did not finish");
            self.device.GetDeviceRemovedReason().expect("the device is still there");
        }
    }

    fn texture(&self, size: [u32; 2], format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: size[0].into(),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: flags,
            ..Default::default()
        };
        self.made(D3D12_HEAP_TYPE_DEFAULT, &desc, state)
    }

    fn buffer(&self, bytes: u64, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        self.made(heap, &desc, state)
    }

    fn made(&self, kind: D3D12_HEAP_TYPE, desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
        let mut made = None;
        // SAFETY: complete descriptions.
        unsafe { self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) }.unwrap();
        made.unwrap()
    }

    fn footprint(&self, texture: &ID3D12Resource) -> (D3D12_PLACED_SUBRESOURCE_FOOTPRINT, u64) {
        let (mut footprint, mut total) = (D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0);
        // SAFETY: a live texture and out values.
        unsafe { self.device.GetCopyableFootprints(&texture.GetDesc(), 0, 1, 0, Some(&mut footprint), None, None, Some(&mut total)) };
        (footprint, total)
    }

    /// Fills `texture` (in `state`) with the texels `f` answers.
    fn fill<const N: usize>(&self, texture: &ID3D12Resource, state: D3D12_RESOURCE_STATES, f: impl Fn(u32, u32) -> [u8; N]) {
        let (footprint, total) = self.footprint(texture);
        let upload = self.buffer(total, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
        // SAFETY: a mapped upload buffer of `total` bytes, written inside.
        unsafe {
            let mut at = std::ptr::null_mut();
            upload.Map(0, None, Some(&mut at)).unwrap();
            for y in 0..footprint.Footprint.Height {
                for x in 0..footprint.Footprint.Width {
                    let to = at.cast::<u8>().add((y * footprint.Footprint.RowPitch) as usize + x as usize * N);
                    to.cast::<[u8; N]>().write_unaligned(f(x, y));
                }
            }
            upload.Unmap(0, None);
        }
        self.run(|list| self.copy(list, texture, &upload, footprint, state, true));
    }

    fn copy(&self, list: &ID3D12GraphicsCommandList, texture: &ID3D12Resource, buffer: &ID3D12Resource, footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT, state: D3D12_RESOURCE_STATES, up: bool) {
        // SAFETY: borrows the descriptions never release.
        let borrowed = |of: &ID3D12Resource| std::mem::ManuallyDrop::new(Some(unsafe { ID3D12Resource::from_raw(of.as_raw()) }));
        let image = D3D12_TEXTURE_COPY_LOCATION { pResource: borrowed(texture), Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 } };
        let bytes = D3D12_TEXTURE_COPY_LOCATION { pResource: borrowed(buffer), Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint } };
        let there = if up { D3D12_RESOURCE_STATE_COPY_DEST } else { D3D12_RESOURCE_STATE_COPY_SOURCE };
        // SAFETY: a recording list and live resources.
        unsafe {
            list.ResourceBarrier(&[transition(texture, state, there)]);
            if up { list.CopyTextureRegion(&image, 0, 0, 0, &bytes, None) } else { list.CopyTextureRegion(&bytes, 0, 0, 0, &image, None) };
            list.ResourceBarrier(&[transition(texture, there, state)]);
        }
    }

    /// The texels of `texture` as four floats of 16 bits each.
    fn read(&self, texture: &ID3D12Resource, state: D3D12_RESOURCE_STATES) -> Vec<[f32; 4]> {
        let (footprint, total) = self.footprint(texture);
        let back = self.buffer(total, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
        self.run(|list| self.copy(list, texture, &back, footprint, state, false));
        let f = footprint.Footprint;
        // SAFETY: a mapped readback buffer, read inside.
        unsafe {
            let mut at = std::ptr::null_mut();
            back.Map(0, None, Some(&mut at)).unwrap();
            (0..f.Height).flat_map(|y| (0..f.Width).map(move |x| (y * f.RowPitch) as usize + x as usize * 8)).map(|o| at.cast::<u8>().add(o).cast::<[u16; 4]>().read_unaligned().map(single)).collect()
        }
    }
}

fn half(v: f32) -> u16 {
    let bits = v.clamp(6.2e-5, 60000.0).to_bits();
    ((((bits >> 23) as i32 - 127 + 15) as u32) << 10 | (bits >> 13 & 0x3FF)) as u16
}

fn single(h: u16) -> f32 {
    let (e, m) = (i32::from(h >> 10 & 31), f32::from(h & 0x3FF));
    if e == 0 { m / 1024.0 * 2f32.powi(-14) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) }
}

/// A picture with soft and hard edges, at a place of 0 to 1.
fn scene(u: f32, v: f32) -> [f32; 3] {
    let tile = ((u * 16.0).floor() + (v * 9.0).floor()) as i32 & 1;
    [0.1 + 0.8 * u, 0.1 + 0.8 * v, if tile == 0 { 0.2 } else { 0.7 }]
}

enginehook_contract::test_card::card_test! {
because "DLSS, Reflex and frame generation run on NVIDIA's cards only";
/// DLSS makes the right picture at every scale, and the driver shows more
/// frames than were presented where it does so for a hidden window; whether or
/// not it does, no call is refused and the device stays.
fn dlss_and_generated_frames_on_the_card() {
    let _ = tracing_to_stderr();
    set_choice(Choice { generated: || 2, reflex: || 2, rays: || None });
    start(true, if std::env::var("ENGINEHOOK_TEST_MAKER").is_ok_and(|v| v == "xemfg") { Maker::XeMfg } else { Maker::Sm86 });
    let open = crate::device::open(AdapterRequest::Default, DeviceRequirements::NATIVE).expect("the card");
    attach(open.device());
    eprintln!("missing: dlss {:?}, generation {:?}, reflex {:?}", no_dlss(), no_generation(), no_reflex());
    assert!(dlss_ready() && reflex_ready(), "the library is there");
    let queue = match take_queue() {
        Some(queue) => DirectQueue::from_raw(queue).unwrap(),
        None => DirectQueue::create(open.device()).unwrap(),
    };
    let bench = Bench::new(open.device(), queue.raw());

    const SIZE: [u32; 2] = [1280, 720];
    const WINDOW: [u32; 2] = [1920, 1080];
    let output = bench.texture(SIZE, DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
    let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    let given = |texture: &ID3D12Resource, state: D3D12_RESOURCE_STATES| Given { resource: texture.as_raw(), state: state.0 as u32 };
    let mut last = None;
    for percent in [100.0f32, 77.0, 67.0, 59.0, 50.0] {
        let scale = match percent { 77.0 => 1.0 / 1.3, 67.0 => 1.0 / 1.5, 59.0 => 1.0 / 1.7, p => p / 100.0 };
        let render = SIZE.map(|side| (side as f32 * scale) as u32);
        let color = bench.texture(render, DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_RESOURCE_FLAG_NONE, read);
        let depth = bench.texture(render, DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_FLAG_NONE, read);
        let motion = bench.texture(render, DXGI_FORMAT_R16G16_FLOAT, D3D12_RESOURCE_FLAG_NONE, read);
        bench.fill(&depth, read, |_, _| 0.01f32.to_le_bytes());
        bench.fill(&motion, read, |_, _| [0u8; 4]);
        let context = Context::new();
        let phases = super::dlss::phase_count(render[0], SIZE[0]);
        let request = |jitter: [f32; 2], reset: bool| Request {
            color: given(&color, read),
            depth: given(&depth, read),
            motion: given(&motion, read),
            exposure: None,
            output: given(&output, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
            flags: 1 | 8 | 0x20,
            render,
            size: SIZE,
            jitter,
            vector_scale: render.map(|side| side as f32),
            pre_exposure: 1.0,
            frame_ms: 16.0,
            reactive: None,
            transparency: None,
            reset,
            planes: [10000.0, 0.15],
            fov: 0.8,
        };
        for frame in 0..16 {
            let jitter = super::dlss::jitter(frame, phases);
            bench.fill(&color, read, |x, y| {
                let [r, g, b] = scene((x as f32 + 0.5 - jitter[0]) / render[0] as f32, (y as f32 + 0.5 - jitter[1]) / render[1] as f32).map(half);
                let mut texel = [0u8; 8];
                for (to, from) in texel.chunks_exact_mut(2).zip([r, g, b, half(1.0)]) {
                    to.copy_from_slice(&from.to_le_bytes());
                }
                texel
            });
            let mut answer = Ok(());
            // SAFETY: a recording list, live textures in the states named.
            bench.run(|list| answer = unsafe { context.enlarge(list, numbers::drawing(), 0, &request(jitter, frame == 0)) });
            answer.unwrap_or_else(|why| panic!("{percent} %: {why}"));
        }
        let picture = bench.read(&output, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        let (mut squares, mut worst) = (0.0f64, 0.0f32);
        for (i, texel) in picture.iter().enumerate() {
            let (x, y) = (i as u32 % SIZE[0], i as u32 / SIZE[0]);
            let want = scene((x as f32 + 0.5) / SIZE[0] as f32, (y as f32 + 0.5) / SIZE[1] as f32);
            for (is, want) in texel.iter().zip(want) {
                squares += f64::from((is - want).powi(2));
                worst = worst.max((is - want).abs());
            }
        }
        let db = -10.0 * (squares / (picture.len() * 3) as f64).log10();
        eprintln!("{percent} %: {render:?} -> {SIZE:?}: {db:.1} dB against the true picture, worst texel {worst:.2}");
        assert!(db > 25.0, "{percent} %: not the picture that was drawn: {db:.1} dB");
        // SAFETY: every list of it completed.
        unsafe { context.free() };
        last = Some((color.clone(), depth.clone(), motion.clone(), request([0.0; 2], false)));
    }

    // A window that is never shown.
    // SAFETY: the system's own class, destroyed below.
    let hwnd: HWND = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("enginehook test"), WS_POPUP, 0, 0, WINDOW[0] as i32, WINDOW[1] as i32, None, None, None, None) }.unwrap();
    let mut chain = WindowChain::create_sized(&open, &queue, hwnd, (WINDOW[0], WINDOW[1])).expect("a swap chain");
    eprintln!("the chain is Streamline's: {}", chain.by_fence());
    if no_generation().is_none() {
        assert!(chain.by_fence() && chain_ready() && wanted() == 2);
        let bare = bench.texture(WINDOW, DXGI_FORMAT_R8G8B8A8_UNORM, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, super::generation::BARE_REST);
        let (_color, _depth, _motion, request) = last.expect("a request");
        for id in 0..240u64 {
            if id == 160 {
                // A new size in the middle, as a window gets it.
                chain.resize((1280, 720)).expect("a resize");
                chain.resize((WINDOW[0], WINDOW[1])).expect("and back");
            }
            numbers::begins(id);
            numbers::simulated(id);
            numbers::draws(id);
            let number = numbers::drawing();
            // Every fortieth frame has no upscale request, as in the title.
            if id % 40 != 39 {
                // SAFETY: a recording list and live textures.
                bench.run(|list| unsafe { inputs::keep(list, number, &request) });
            }
            numbers::presents(id);
            let of = numbers::presenting();
            assert_eq!(of, number, "one number from the request to the present");
            let inputs = inputs::take(of);
            assert_eq!(inputs.is_some(), id % 40 != 39);
            chain.chain().current_index();
            let showing = Showing { number: of, bare: inputs.is_some().then(|| bare.clone()), inputs, size: WINDOW, buffers: 3 };
            chain.call(0, chain.tearing_supported()).unwrap().with(Some(showing)).make().expect("a present");
            std::thread::sleep(Duration::from_millis(8));
            if id % 30 == 29 {
                eprintln!("after frame {id}: shown for one {:?}", generation::shown_for_one());
            }
        }
        eprintln!("generating: {}, shown for one: {:?}", generation::generating(), generation::shown_for_one());
        assert!(generation::generating(), "switched on, and eight frames of grace held it on");
        // SAFETY: a live device.
        unsafe { open.device().GetDeviceRemovedReason() }.expect("the device is still there");
    }
    drop(chain);
    // SAFETY: the window made above.
    unsafe { DestroyWindow(hwnd) }.unwrap();
}
}

/// The log on the test's own output.
fn tracing_to_stderr() -> bool {
    struct Lines;
    impl tracing::Subscriber for Lines {
        fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
            *meta.level() <= tracing::Level::INFO
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            struct Line(String);
            impl tracing::field::Visit for Line {
                fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                    use std::fmt::Write;
                    let _ = if field.name() == "message" { write!(self.0, " {value:?}") } else { write!(self.0, " {}={value:?}", field.name()) };
                }
            }
            let mut line = Line(String::new());
            event.record(&mut line);
            eprintln!("{}{}", event.metadata().level(), line.0);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }
    tracing::subscriber::set_global_default(Lines).is_ok()
}
