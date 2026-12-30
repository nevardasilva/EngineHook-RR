//! Max Ray Tracing: the places in the title that hand its reflections over to
//! Ray Reconstruction as they were traced (`max_ray_tracing`, "Beer RR").
//!
//! They are traced at the size that is drawn, every ray of them, and neither
//! made larger nor smoothed over the screen. The rest of it is the backend's
//! (`streamline/raw.rs`) and the shader row `raw-rays`.
//!
//! The change is for the run. So it is made only where Ray Reconstruction will be
//! there to take the noise out: DLSS and it are switched on and can run, and the
//! card has room for it. Every place is compared before any is changed; if one is
//! not what it should be, or does not change, none is. The log says why.
//!
//! Order: the settings say which form the shaders have ([`asked`], before any is
//! translated); the title is changed right behind the device's start
//! ([`change`]), before its first instruction runs.
//!
//! From Tequila (`tequila-pc/src/render/raw_title.rs`, GPL-3.0-or-later), there
//! after larp-more-better v0.8.1 (Beer).

use std::sync::OnceLock;

use enginehook_d3d12::device::DeviceOpen;
use enginehook_d3d12::streamline;
use enginehook_seam::sitetable::ImageIdentity;
use enginehook_settings::model::{Settings, Upscaler};

/// The build the places are of.
pub(crate) const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
/// Less video memory than this for the program, and Ray Reconstruction may have
/// to stand back: 9.5 GiB.
const ROOM: u64 = 19 << 29;

struct Place {
    what: &'static str,
    rva: usize,
    has: &'static [u8],
    gets: &'static [u8],
    code: bool,
}

/// How often each side of the solid things', the water's and the glass's
/// reflections is halved: once.
const HALVED: &[u8] = &[1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
const WHOLE: &[u8] = &[0; 12];

const PLACES: [Place; 7] = [
    Place {
        what: "reflections are not made larger",
        rva: 0x015E_B674,
        has: &[0x0F, 0x97, 0x05, 0xDD, 0x28, 0x56, 0x05],
        gets: &[0xC6, 0x05, 0xDD, 0x28, 0x56, 0x05, 0x00],
        code: true,
    },
    Place {
        what: "nor smoothed",
        rva: 0x01EE_D726,
        has: &[0x8B, 0x8D, 0x38, 0x01, 0x00, 0x00],
        gets: &[0x31, 0xC9, 0x0F, 0x1F, 0x40, 0x00],
        code: true,
    },
    Place {
        what: "nothing of the frames before is kept",
        rva: 0x0022_AF09,
        has: &[0x0F, 0x84, 0x03, 0x01, 0x00, 0x00],
        gets: &[0x66, 0x0F, 0x1F, 0x44, 0x00, 0x00],
        code: true,
    },
    Place { what: "low reflections at the size that is drawn", rva: 0x06B4_D780, has: HALVED, gets: WHOLE, code: false },
    Place { what: "medium reflections at the size that is drawn", rva: 0x06B4_D880, has: HALVED, gets: WHOLE, code: false },
    Place { what: "high reflections at the size that is drawn", rva: 0x06B4_D980, has: HALVED, gets: WHOLE, code: false },
    Place {
        what: "every ray is traced, none looked for in the picture first",
        rva: 0x0359_2879,
        has: &[0x0F, 0x93, 0xC0],
        gets: &[0xB0, 0x00, 0x90],
        code: true,
    },
];

/// The image to change: its base, and whether it is of [`BUILD`].
static IMAGE: OnceLock<(usize, bool)> = OnceLock::new();

/// The title's image is mapped at `base`; nothing of it runs yet.
pub fn image(base: usize, observed: &ImageIdentity) {
    let _ = IMAGE.set((base, observed.blake3.eq_ignore_ascii_case(BUILD)));
}

/// Whether the settings ask for it with all it needs of them.
fn wanted(settings: &Settings) -> bool {
    settings.max_ray_tracing && settings.streamline && settings.upscaler == Upscaler::Dlss && settings.ray_reconstruction.model().is_some()
}

/// The settings are read: the form of its shaders goes by them, in the
/// preparation as in the game.
pub fn asked(settings: &Settings) {
    enginehook_d3d12::pipeline::ask_raw_rays(wanted(settings));
}

/// Changes the title for it, if the settings ask and all it needs is there.
pub fn change(open: &DeviceOpen, settings: &Settings) {
    if !settings.max_ray_tracing {
        return;
    }
    let done = ready(open, settings).and_then(|base| {
        // SAFETY: the title's own image of this very build, of which nothing runs.
        unsafe { all(base, &PLACES) }
    });
    match done {
        Ok(()) => {
            streamline::raw::arm();
            tracing::info!("max ray tracing: the game is changed for it: Ray Reconstruction gets every reflected ray as it came");
        }
        Err(why) => tracing::warn!("max ray tracing: not in this run, the rest works as without it: {why}"),
    }
}

fn ready(open: &DeviceOpen, settings: &Settings) -> Result<usize, String> {
    if settings.upscaler != Upscaler::Dlss {
        return Err("the upscaler is not DLSS".into());
    }
    if settings.ray_reconstruction.model().is_none() {
        return Err("Ray Reconstruction is off".into());
    }
    if let Some(why) = streamline::no_dlss().or(streamline::rays::missing()) {
        return Err(why.into());
    }
    let &(base, known) = IMAGE.get().ok_or("the game's program is not mapped")?;
    if !known {
        return Err("not the build of the game it is made for".into());
    }
    let budget = enginehook_d3d12::residency::Budget::for_device(open.device()).and_then(|budget| budget.read_local());
    let budget = budget.map_err(|error| format!("the card's memory cannot be read: {error:?}"))?.budget;
    if budget < ROOM {
        return Err(format!("{} MiB of video memory for the game, {} are needed", budget >> 20, ROOM >> 20));
    }
    Ok(base)
}

/// Changes all of `places` in the image at `base`, or none.
///
/// # Safety
/// The image is mapped there with all of them, and nothing of it runs.
unsafe fn all(base: usize, places: &[Place]) -> Result<(), String> {
    for place in places {
        // SAFETY: by contract.
        let there = unsafe { std::slice::from_raw_parts((base + place.rva) as *const u8, place.has.len()) };
        if there != place.has {
            return Err(format!("the game has other bytes at +{:#x} ({}): {there:02x?}", place.rva, place.what));
        }
    }
    let write = |place: &Place, from: &[u8], to: &[u8]| {
        // SAFETY: by contract; whole instructions of the same length, or a row of
        // a table; the bytes are compared once more.
        unsafe {
            if place.code { enginehook_seam::patch(base + place.rva, from, to) } else { enginehook_seam::patch_data(base + place.rva, from, to) }
        }
    };
    for (n, place) in places.iter().enumerate() {
        let Err(why) = write(place, place.has, place.gets) else { continue };
        for done in places[..n].iter().rev() {
            if let Err(why) = write(done, done.gets, done.has) {
                tracing::error!("max ray tracing: +{:#x} does not go back: {why:?}", done.rva);
            }
        }
        return Err(format!("+{:#x} ({}) does not change: {why:?}", place.rva, place.what));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: [Place; 2] = [
        Place { what: "one", rva: 1, has: &[1, 2], gets: &[7, 8], code: false },
        Place { what: "other", rva: 4, has: &[3], gets: &[9], code: false },
    ];

    #[test]
    fn every_place_gets_as_many_bytes_as_it_has() {
        assert!(PLACES.iter().all(|place| place.has.len() == place.gets.len() && place.has != place.gets));
    }

    #[test]
    fn if_one_place_is_another_none_is_changed() {
        let mut memory = [0u8, 1, 2, 0, 5, 0];
        // SAFETY: the two places are in `memory`.
        let done = unsafe { all(memory.as_mut_ptr() as usize, &TWO) };
        assert!(done.unwrap_err().contains("+0x4 (other)"));
        assert_eq!(memory, [0, 1, 2, 0, 5, 0]);
    }

    #[test]
    fn it_needs_dlss_and_ray_reconstruction() {
        use enginehook_settings::model::RayReconstruction;
        let all = Settings { max_ray_tracing: true, streamline: true, upscaler: Upscaler::Dlss, ray_reconstruction: RayReconstruction::On, ..Settings::default() };
        assert!(wanted(&all));
        assert!(!wanted(&Settings { max_ray_tracing: false, ..all.clone() }));
        assert!(!wanted(&Settings { ray_reconstruction: RayReconstruction::Off, ..all.clone() }));
        assert!(!wanted(&Settings { upscaler: Upscaler::Temporal, ..all.clone() }));
        assert!(!wanted(&Settings { streamline: false, ..all }));
    }
}
