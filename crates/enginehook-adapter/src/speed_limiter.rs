//! The PS5 build's Adaptive Speed Limiter and its notch in R2 (`speed_limiter`),
//! for a pad whose triggers push back.
//!
//! **The notch.** Both builds have a routine that says, once a frame, what the
//! triggers do in a vehicle. The PS5's gives R2 a bump on its way for cars; the
//! Xbox's has the same profile and the same source for it and only turns it off.
//! [`producer`] runs the title's routine and then does what the PS5's does.
//!
//! **The limiter.** Both builds can hold a car to the speed of its road: with
//! the flag "limit speed" the title works out the gas for it. Only the PS5
//! switches the flag on, while R2 is pulled no further than the notch and the
//! brake is free. The Xbox build calls the kill switch of that place and drops
//! its answer; that call comes to [`stub`]. The brake stays the player's.
//!
//! Behind a full pull or the brake the title waits 1750 ms before the limiter
//! may come back; its own stamp for that must not be written anew meanwhile.
//!
//! From Darner (`ps5_speed_limiter.rs`, `vehicle_notch.rs`), there after
//! StuartVoid's dualsense-ps5-compatibility and Chris346logo's
//! dualsense-ps5-parity (all GPL-3.0-or-later).

use std::sync::atomic::{AtomicI32, AtomicU8, AtomicU32, AtomicUsize, Ordering};

use enginehook_seam::call_site;
use enginehook_seam::sitetable::ImageIdentity;

use crate::max_ray_tracing::BUILD;

/// Where the driving routine calls its kill switch, and what it calls there.
const DRIVING_CALL: usize = 0x381_FEE6;
const DRIVING_BYTES: [u8; 5] = [0xE8, 0xA5, 0x75, 0x78, 0x01];
/// `mov rcx, rdi` and the stamp of the wait, `mov [rsi+114h], ebp`.
const STAMP: [u8; 9] = [0x48, 0x89, 0xF9, 0x89, 0xAE, 0x14, 0x01, 0x00, 0x00];
/// Behind the stamp: the call of [`UPDATE_CONTROLS`].
const PAST_STAMP: usize = DRIVING_CALL + 5 + STAMP.len();
const PAST_STAMP_BYTES: [u8; 5] = call_bytes(PAST_STAMP, UPDATE_CONTROLS);
/// Behind the pedals: `vmovss xmm6, [r15]`, the cap by the target speed.
const PAST_PEDALS: usize = 0x381_FF77;
const PAST_PEDALS_BYTES: [u8; 5] = [0xC4, 0xC1, 0x7A, 0x10, 0x37];

const KILL_SWITCH: usize = 0x4FA_7490;
const VEHICLE_SLOT_18: usize = 0x505_72A0;
const SET_FLAG: usize = 0x1A7_B4D0;
const UPDATE_CONTROLS: usize = 0x2E1_6180;
const DRIVER_CHECK: usize = 0x4FE_3840;
const VEHICLE_CHECK: usize = 0x4EB_36C0;

/// Where the routine of the vehicle's triggers is called, and it.
const PRODUCER_CALL: usize = 0xD1_AB6A;
const PRODUCER: usize = 0xD1_B510;
const PLAYER_VEHICLE: usize = 0x4DD_7540;
const CONTROL_MODE: usize = 0x74_F3B0;
const PROFILE_CHOOSER: usize = 0xD1_BC90;
const PRODUCER_GATE: usize = 0xD1_BAB0;
const SOURCE_FIND: usize = 0xD1_B0B0;
const SOURCE_GET: usize = 0xD1_B010;
const COMPONENT_12: usize = 0x4EC_2D10;
const COMPONENT_17: usize = 0x4E2_4670;
/// The name of the source with the notch, and the type its object answers to.
const NOTCH_SOURCE: u32 = 1_937_662_562;
const SOURCE_TYPE: u32 = 3_185_043_843;

type Plain = extern "system" fn() -> u8;
type Lookup = extern "system" fn(u32) -> usize;
type SetFlag = extern "system" fn(usize, u32, u8);
type Update = extern "system" fn(usize);
type Check = extern "system" fn(usize, u8) -> u8;
type CheckId = extern "system" fn(u32, u8) -> u8;
type Producer = extern "system" fn(usize, usize) -> u8;
type Mode = extern "system" fn(usize) -> u32;
type Chooser = extern "system" fn(usize, *mut u32, *mut u32, u8) -> u64;
type Gate = extern "system" fn(u32, u64, u8) -> u8;
type Find = extern "system" fn(usize, *mut [u8; 4], u32) -> u64;
type Get = extern "system" fn(usize, *mut [usize; 2], *const [u8; 4]) -> u64;
type IsType = extern "system" fn(usize, u32) -> u8;
type SetKey = extern "system" fn(usize, u32);

static BASE: AtomicUsize = AtomicUsize::new(0);

/// `call to` at `at`.
const fn call_bytes(at: usize, to: usize) -> [u8; 5] {
    let relative = (to as isize - (at + 5) as isize) as i32;
    let b = relative.to_le_bytes();
    [0xE8, b[0], b[1], b[2], b[3]]
}

fn at<T: Copy>(rva: usize) -> T {
    const { assert!(size_of::<T>() == size_of::<usize>()) };
    let address = BASE.load(Ordering::Relaxed) + rva;
    // SAFETY: `T` is the type of the title's function at `rva` (above).
    unsafe { std::mem::transmute_copy(&address) }
}

/// Puts both parts in; a part whose code is another stays out, and the log
/// says so. Nothing of the title runs yet.
pub fn install(base: usize, observed: &ImageIdentity) {
    if !observed.blake3.eq_ignore_ascii_case(BUILD) {
        tracing::warn!("speed limiter: not for this build of the game");
        return;
    }
    BASE.store(base, Ordering::Release);
    let has = |rva: usize, bytes: &[u8]| {
        // SAFETY: inside the mapped image of the very build the places are of.
        unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) == bytes }
    };
    let whole = has(DRIVING_CALL + 5, &STAMP) && has(PAST_STAMP, &PAST_STAMP_BYTES) && has(PAST_PEDALS, &PAST_PEDALS_BYTES);
    let put = |rva: usize, bytes: [u8; 5], ours: usize| {
        // SAFETY: a direct call whose bytes are compared, to a function that
        // stands in for the one it names; the title has not started.
        unsafe { call_site(base + rva, &bytes, ours) }.map_err(|why| format!("+{rva:#x}: {why:?}"))
    };
    let limiter = if whole { put(DRIVING_CALL, DRIVING_BYTES, stub as *const () as usize) } else { Err("the driving code is another".into()) };
    let notch = limiter.and_then(|()| put(PRODUCER_CALL, call_bytes(PRODUCER_CALL, PRODUCER), producer as *const () as usize));
    match notch {
        Ok(()) => tracing::info!("speed limiter: in the game's driving and in R2 of a DualSense"),
        Err(why) => tracing::warn!("speed limiter: not whole, the car drives as the game has it: {why}"),
    }
}

/// Whether the player wants it and has the pad for it.
fn wanted() -> bool {
    enginehook_settings::hub::speed_limiter() && enginehook_pads::orders::any_felt()
}

// ---- The limiter ----

/// What the driving routine holds where it is redirected.
#[repr(C)]
struct Frame {
    gas: *mut f32,
    brake: *const f32,
    out: *mut f32,
    accelerate: f32,
    braking: f32,
}

/// At the call: the state (rsi), the controls (rdi), the slots of gas, brake
/// and brake output (r15, r14, rbx), how far the pedals are pressed (xmm7,
/// xmm6). [`drive`] says where the routine goes on; 0: as if nothing were here.
#[unsafe(naked)]
extern "system" fn stub() {
    core::arch::naked_asm!(
        "sub rsp, 0x48",
        "mov [rsp + 0x20], r15",
        "mov [rsp + 0x28], r14",
        "mov [rsp + 0x30], rbx",
        "movss [rsp + 0x38], xmm7",
        "movss [rsp + 0x3c], xmm6",
        "mov rcx, rsi",
        "mov rdx, rdi",
        "lea r8, [rsp + 0x20]",
        "call {drive}",
        "add rsp, 0x48",
        "test rax, rax",
        "jnz 2f",
        "ret",
        "2:",
        "add rsp, 8",
        "mov rcx, rdi",
        "jmp rax",
        drive = sym drive,
    )
}

/// Not a full pull, and no brake (a number that is none fails both).
fn light_pull(accelerate: f32, braking: f32) -> bool {
    accelerate < 0.88 && braking <= 0.0
}

/// Where the routine goes on while the pull is light: the limiter holds, or the
/// title's wait still runs and is not begun anew.
fn goes_on(waits: u32) -> usize {
    if waits == 0 { PAST_PEDALS } else { PAST_STAMP }
}

unsafe extern "system" fn drive(state: usize, controls: usize, frame: *const Frame) -> usize {
    at::<Plain>(KILL_SWITCH)();
    // SAFETY: the routine's own state, controls and slots, live for the frame;
    // the calls are the title's, on its thread, with the PS5 code's arguments.
    unsafe {
        let frame = &*frame;
        if !wanted() || !light_pull(frame.accelerate, frame.braking) || *((state + 0x28) as *const u8) != 0 {
            return 0;
        }
        let driving = *((state + 8) as *const usize);
        if driving == 0 || *((driving + 0x14D) as *const u8) != 1 {
            return 0;
        }
        let vehicle = *((driving + 8) as *const usize) & !0xF;
        if vehicle == 0 {
            return 0;
        }
        let slot = at::<Lookup>(VEHICLE_SLOT_18)(*((vehicle + 0x9C) as *const u32));
        if slot != 0 && *((slot + 0x12) as *const u8) & 0x10 != 0 {
            return 0;
        }
        let on = goes_on(*((state + 0x114) as *const u32));
        if on == PAST_PEDALS {
            at::<SetFlag>(SET_FLAG)(controls, 0x20, 1);
            at::<Update>(UPDATE_CONTROLS)(controls);
            pedals(state, controls, frame);
            once(HELD, "speed limiter: holds a car to its road's speed (first time)");
        }
        BASE.load(Ordering::Relaxed) + on
    }
}

/// The title's gas for the speed, never more than the player gives where he has
/// the say.
fn gas(accelerate: f32, titles: f32, bounded: bool) -> f32 {
    if bounded && accelerate < titles { accelerate } else { titles }
}

/// The PS5's pedals for a frame with the limiter on.
///
/// # Safety
/// As in [`drive`], behind the update of the controls.
unsafe fn pedals(state: usize, controls: usize, frame: &Frame) {
    // SAFETY: by contract.
    unsafe {
        if *((controls + 0x44) as *const u8) != 1 {
            return;
        }
        let titles = *((controls + 0x38) as *const f32);
        let bounded = *((controls + 0x204) as *const u32) & 0x20004 == 0 && {
            let driving = *((state + 8) as *const usize);
            let vehicle = *((driving + 8) as *const usize) & !0xF;
            at::<Check>(DRIVER_CHECK)(vehicle, 0) == 0 || at::<CheckId>(VEHICLE_CHECK)(*((vehicle + 0x9C) as *const u32), 0) != 0
        };
        *frame.gas = gas(frame.accelerate, titles, bounded);
        *frame.out = *frame.brake;
    }
}

// ---- The notch ----

/// The pull the PS5 remembers, as bits; -1: none.
static PULL: AtomicU32 = AtomicU32::new((-1f32).to_bits());

/// Whether R2 has the notch in this frame. `driving`: the car is in gear;
/// without that the notch stays only while the pull hardly changes.
fn notched(class: u8, open: bool, driving: bool, pull: f32, last: &mut f32) -> bool {
    if !open {
        return false;
    }
    if (9..=11).contains(&class) {
        return true;
    }
    if driving {
        *last = pull;
        return true;
    }
    if *last + 0.1 > pull && pull > *last - 0.1 {
        return true;
    }
    *last = -1.0;
    false
}

/// In place of the title's call of its [`PRODUCER`].
extern "system" fn producer(owner: usize, player: usize) -> u8 {
    let answer = at::<Producer>(PRODUCER)(owner, player);
    if owner != 0 && player != 0 && wanted() {
        // SAFETY: where the title calls its own, with its arguments.
        unsafe { notch(owner, player) };
    }
    answer
}

/// # Safety
/// `owner` and `player` are what the title hands its producer, on its thread.
unsafe fn notch(owner: usize, player: usize) {
    // SAFETY: the reads and calls are those of the title's producer and of the
    // PS5's lines for this source, with the arguments they have there.
    unsafe {
        let player_id = *((player + 156) as *const u32);
        let holder = at::<Lookup>(PLAYER_VEHICLE)(player_id);
        if holder == 0 || *((holder + 16) as *const u8) & 0x20 == 0 {
            return;
        }
        let vehicle = *((holder + 2200) as *const usize);
        if vehicle == 0 {
            return;
        }
        let class = *((vehicle + 250) as *const u8);
        if class == 8 {
            return;
        }
        let vehicle_id = *((vehicle + 156) as *const u32);
        let mode = at::<Mode>(CONTROL_MODE)(player);
        let simple = mode & !2 == 0 || mode == 3;
        let (mut key, mut other) = (0u32, 0u32);
        at::<Chooser>(PROFILE_CHOOSER)(vehicle, &mut key, &mut other, u8::from(simple));
        let gate = at::<Gate>(PRODUCER_GATE)(player_id, u64::from(vehicle_id), class) != 0;
        let allowed = match at::<Lookup>(COMPONENT_12)(vehicle_id) {
            0 => true,
            c => *((c + 0x14D) as *const u8) != 0,
        };
        let driving = match at::<Lookup>(COMPONENT_17)(vehicle_id) {
            0 => false,
            c => *((c + 0x5D0) as *const u16) != 0xFFFF && *((c + 0x5D8) as *const u16) != 0xFFFF,
        };
        let mut last = f32::from_bits(PULL.load(Ordering::Relaxed));
        let apply = notched(class, gate && allowed, driving, crate::pad_effects::right_trigger(), &mut last);
        PULL.store(last.to_bits(), Ordering::Relaxed);

        let sources = owner + 704;
        let mut handle = [0u8; 4];
        at::<Find>(SOURCE_FIND)(sources, &mut handle, NOTCH_SOURCE);
        if handle[2] == 0 || u16::from_le_bytes([handle[0], handle[1]]) == 0 {
            once(NO_SOURCE, "speed limiter: the game has no source for the notch in R2");
            return;
        }
        handle[3] = 0;
        let mut got = [0usize; 2];
        at::<Get>(SOURCE_GET)(sources, &mut got, &handle);
        let [references, source] = got;
        if source == 0 {
            return;
        }
        let table = *(source as *const *const usize);
        let is_type: IsType = std::mem::transmute(*table);
        let known = is_type(source, SOURCE_TYPE) != 0;
        let busy = &*((owner + 744) as *const AtomicI32);
        if known {
            busy.fetch_add(1, Ordering::SeqCst);
        }
        (*(references as *const AtomicI32)).fetch_sub(1, Ordering::SeqCst);
        if known {
            if apply {
                let set_key: SetKey = std::mem::transmute(*table.add(10));
                set_key(source, key);
                once(NOTCHED, "speed limiter: R2 has its notch in a car (first time)");
            } else {
                *((source + 24) as *mut u8) = 0;
            }
            busy.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

const HELD: u8 = 1;
const NOTCHED: u8 = 2;
const NO_SOURCE: u8 = 4;
static SAID: AtomicU8 = AtomicU8::new(0);

fn once(bit: u8, line: &'static str) {
    if SAID.load(Ordering::Relaxed) & bit == 0 && SAID.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        tracing::info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calls_go_where_they_are_said_to() {
        assert_eq!(DRIVING_BYTES, call_bytes(DRIVING_CALL, KILL_SWITCH));
        assert_eq!(PAST_STAMP, 0x381_FEF4);
    }

    #[test]
    fn a_full_pull_or_the_brake_frees_the_car() {
        assert!(light_pull(0.0, 0.0) && light_pull(0.879, 0.0));
        assert!(!light_pull(0.88, 0.0) && !light_pull(0.7, 0.01));
        assert!(!light_pull(f32::NAN, 0.0) && !light_pull(0.7, f32::NAN));
        assert_eq!((goes_on(0), goes_on(4200)), (PAST_PEDALS, PAST_STAMP));
    }

    #[test]
    fn the_gas_is_the_lesser_and_the_brake_the_players() {
        let mut controls = [0u32; 0x208 / 4];
        controls[0x204 / 4] = 4;
        let (mut out_gas, mut out) = (0.7f32, -1.0f32);
        for (ready, titles, automatic, brake, want) in [
            (1, 0.6f32, 0.0f32, 0.0f32, (0.6, 0.0)),
            (1, 0.0, 0.8, 0.2, (0.0, 0.2)),
            (0, 0.5, 0.0, 0.0, (0.0, 0.2)),
        ] {
            controls[0x44 / 4] = ready;
            controls[0x38 / 4] = titles.to_bits();
            controls[0x3C / 4] = automatic.to_bits();
            let frame = Frame { gas: &raw mut out_gas, brake: &raw const brake, out: &raw mut out, accelerate: 0.7, braking: 0.0 };
            // SAFETY: the array has every field that is read on this way.
            unsafe { pedals(0, controls.as_ptr() as usize, &frame) };
            assert_eq!((out_gas, out), want);
        }
        assert_eq!((gas(0.4, 0.7, true), gas(0.4, 0.2, true), gas(0.4, 0.7, false)), (0.4, 0.2, 0.7));
    }

    #[test]
    fn the_notch_is_there_in_gear_and_else_while_the_pull_stays() {
        let mut last = -1.0;
        assert!(!notched(0, false, true, 0.5, &mut last) && last == -1.0);
        assert!(notched(10, true, false, 0.9, &mut last) && last == -1.0);
        assert!(notched(0, true, true, 0.4, &mut last) && last == 0.4);
        assert!(notched(0, true, false, 0.45, &mut last) && notched(0, true, false, 0.35, &mut last));
        assert!(!notched(0, true, false, 0.55, &mut last) && last == -1.0);
    }

    /// The stub hands on the registers the routine has them in, keeps those it
    /// must, and leaves as [`drive`] says: here 0, by the setting that is off.
    #[test]
    fn the_stub_comes_back_with_every_register_as_it_was() {
        extern "system" fn switch() -> u8 {
            CALLED.fetch_add(1, Ordering::Relaxed);
            0
        }
        static CALLED: AtomicU32 = AtomicU32::new(0);
        // `at` adds the place to the base: a base that makes the kill switch ours.
        BASE.store((switch as *const () as usize).wrapping_sub(KILL_SWITCH), Ordering::Relaxed);
        let (mut a, mut b, mut c, mut d, mut e): (usize, usize, usize, usize, usize) = (11, 22, 33, 44, 55);
        let (mut x, mut y) = (0.5f32, 0.25f32);
        // SAFETY: as the title's routine calls it; everything else is given up.
        unsafe {
            std::arch::asm!(
                "push rbx", "push rbp", "mov rbp, rsp", "and rsp, -16", "sub rsp, 32",
                "mov rbx, rax",
                "call {stub}",
                "mov rax, rbx",
                "mov rsp, rbp", "pop rbp", "pop rbx",
                stub = sym stub,
                inout("rax") e,
                inout("rsi") a, inout("rdi") b, inout("r14") c, inout("r15") d,
                inout("xmm7") x, inout("xmm6") y,
                clobber_abi("win64"),
            );
        }
        assert_eq!((a, b, c, d, e, x, y), (11, 22, 33, 44, 55, 0.5, 0.25));
        assert_eq!(CALLED.load(Ordering::Relaxed), 1);
    }
}
