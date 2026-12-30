//! The choices of NVIDIA Streamline: the model DLSS runs, how many frames are
//! generated, and Reflex; and why a row of them cannot be used here.

use std::sync::OnceLock;

use enginehook_text::t;

/// The DLSS model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DlssModel {
    /// K at the full size, M below it: what each is made for.
    #[default]
    Auto,
    K,
    L,
    M,
}

impl DlssModel {
    pub const ALL: [DlssModel; 4] = [DlssModel::Auto, DlssModel::K, DlssModel::L, DlssModel::M];

    pub const fn key(self) -> &'static str {
        match self {
            DlssModel::Auto => "auto",
            DlssModel::K => "k",
            DlssModel::L => "l",
            DlssModel::M => "m",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DlssModel::Auto => t::F10_AUTO.get(),
            DlssModel::K => "K",
            DlssModel::L => "L",
            DlssModel::M => "M",
        }
    }

    /// NVIDIA's number of it; 0: by the size.
    pub const fn number(self) -> u32 {
        match self {
            DlssModel::Auto => 0,
            DlssModel::K => 11,
            DlssModel::L => 12,
            DlssModel::M => 13,
        }
    }
}

/// DLSS Ray Reconstruction in DLSS's place, and the model it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RayReconstruction {
    #[default]
    Off,
    /// E from Balanced up, F below it.
    On,
    D,
    E,
    F,
}

impl RayReconstruction {
    pub const ALL: [RayReconstruction; 5] =
        [RayReconstruction::Off, RayReconstruction::On, RayReconstruction::D, RayReconstruction::E, RayReconstruction::F];

    pub const fn key(self) -> &'static str {
        match self {
            RayReconstruction::Off => "off",
            RayReconstruction::On => "on",
            RayReconstruction::D => "d",
            RayReconstruction::E => "e",
            RayReconstruction::F => "f",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RayReconstruction::Off => t::COMMON_OFF.get(),
            RayReconstruction::On => t::COMMON_ON.get(),
            RayReconstruction::D => "D",
            RayReconstruction::E => "E",
            RayReconstruction::F => "F",
        }
    }

    /// `None`: off; else NVIDIA's number of the model, 0: by the size.
    pub const fn model(self) -> Option<u32> {
        match self {
            RayReconstruction::Off => None,
            RayReconstruction::On => Some(0),
            RayReconstruction::D => Some(4),
            RayReconstruction::E => Some(5),
            RayReconstruction::F => Some(6),
        }
    }
}

/// How many frames are shown for each the game draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameGeneration {
    #[default]
    Off,
    X2,
    X3,
    X4,
}

impl FrameGeneration {
    pub const ALL: [FrameGeneration; 4] = [FrameGeneration::Off, FrameGeneration::X2, FrameGeneration::X3, FrameGeneration::X4];

    pub const fn key(self) -> &'static str {
        match self {
            FrameGeneration::Off => "off",
            FrameGeneration::X2 => "2x",
            FrameGeneration::X3 => "3x",
            FrameGeneration::X4 => "4x",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FrameGeneration::Off => t::COMMON_OFF.get(),
            other => other.key(),
        }
    }

    /// Frames generated to each of the game's.
    pub const fn generated(self) -> u32 {
        self as u32
    }
}

/// What makes the generated frames where NVIDIA's own part alone makes one: a
/// tool of others beside its files, loaded at the start. One of them only: the
/// two crash together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameMaker {
    /// "DLSSG SM86", with the engine its own settings file names.
    #[default]
    Sm86,
    /// The MFG Unlocker with its "XeMFG standalone": Intel XeSS frames.
    XeMfg,
}

impl FrameMaker {
    pub const ALL: [FrameMaker; 2] = [FrameMaker::Sm86, FrameMaker::XeMfg];

    pub const fn key(self) -> &'static str {
        match self {
            FrameMaker::Sm86 => "sm86",
            FrameMaker::XeMfg => "xemfg",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            FrameMaker::Sm86 => "SM86",
            FrameMaker::XeMfg => "XeMFG",
        }
    }
}

/// NVIDIA Reflex.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reflex {
    Off,
    #[default]
    On,
    Boost,
}

impl Reflex {
    pub const ALL: [Reflex; 3] = [Reflex::Off, Reflex::On, Reflex::Boost];

    pub const fn key(self) -> &'static str {
        match self {
            Reflex::Off => "off",
            Reflex::On => "on",
            Reflex::Boost => "boost",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Reflex::Off => t::COMMON_OFF.get(),
            Reflex::On => t::COMMON_ON.get(),
            Reflex::Boost => t::F10_REFLEX_BOOST.get(),
        }
    }

    /// The driver's number of it.
    pub const fn number(self) -> u32 {
        self as u32
    }
}

/// Why each cannot run here, set once the device is made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Missing {
    pub dlss: Option<&'static str>,
    pub rays: Option<&'static str>,
    pub generation: Option<&'static str>,
    pub reflex: Option<&'static str>,
}

static MISSING: OnceLock<Missing> = OnceLock::new();

/// Records what cannot run; the first word stays.
pub fn set_missing(missing: Missing) {
    let _ = MISSING.set(missing);
}

/// What cannot run; nothing before the device is made.
pub fn missing() -> Missing {
    MISSING.get().copied().unwrap_or_default()
}

#[cfg(test)]
#[path = "nvidia_tests.rs"]
mod tests;
