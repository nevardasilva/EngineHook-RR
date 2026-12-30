//! The camera the title draws a frame with, for the frames Streamline
//! generates ([`enginehook_d3d12::streamline::camera`]). Reads only.
//!
//! The title keeps a record per camera. Which one a thread draws with it finds
//! by a flag word of the thread's own block; its passes over the finished
//! picture take the planes and the angle they tell an upscaler from there. The
//! reader checks a record against those, so a record of another camera is none.
//!
//! Where it is was found for larp (`larp_game::hooks::Viewports`, after
//! larp-dilih; GPL-3.0-or-later) and holds for the one title image below.

use std::sync::atomic::{AtomicUsize, Ordering};

use enginehook_d3d12::streamline::camera::{self, Camera};
use enginehook_seam::sitetable::ImageIdentity;
use enginehook_seam::title_tls;

/// The image the places below are of.
const IMAGE: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
/// The records, the size of one, and how many there are.
const TABLE: usize = 0xA94_BBB0;
const RECORD: usize = 0x730;
const RECORDS: i32 = 16;
/// The index of the record in use: for a thread with none of [`DRAWS`] in its
/// flags, and for one that draws.
const INDEX: [usize; 2] = [0xA21_0D10, 0xA21_0D14];
/// Title TLS: the thread's flags.
const TLS_FLAGS: usize = 0x12D8;
const DRAWS: u32 = 0x26;
/// In a record: the axes and the place, and near, far, angle and aspect.
const AXES: usize = 0xC0;
const PERSPECTIVE: usize = 0x6D0;

static BASE: AtomicUsize = AtomicUsize::new(0);

/// Offers the camera of the image at `image_base`; of another image none.
pub fn install(image_base: usize, observed: &ImageIdentity) {
    if observed.blake3 != IMAGE {
        tracing::warn!("frame camera: another title image: frames are generated without the title's camera");
        return;
    }
    BASE.store(image_base, Ordering::Release);
    camera::set_source(now);
}

/// The camera the calling thread draws with.
fn now() -> Option<Camera> {
    let (base, tls) = (BASE.load(Ordering::Acquire), title_tls::block());
    if base == 0 || tls == 0 {
        return None;
    }
    // SAFETY: a title thread's own block and the title's variables in the image
    // mapped at `base` ([`IMAGE`]); the record is one of those there are.
    unsafe {
        let flags = ((tls + TLS_FLAGS) as *const u32).read_unaligned();
        let index = ((base + INDEX[usize::from(flags & DRAWS != 0)]) as *const i32).read_volatile();
        if !(0..RECORDS).contains(&index) {
            return None;
        }
        let record = base + TABLE + index as usize * RECORD;
        let axes = ((record + AXES) as *const [[f32; 4]; 4]).read_volatile();
        let [near, far, angle, aspect] = ((record + PERSPECTIVE) as *const [f32; 4]).read_volatile();
        Some(Camera { axes, near, far, angle, aspect })
    }
}
