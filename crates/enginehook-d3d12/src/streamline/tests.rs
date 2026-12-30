//! The choice, the request's numbers and the modes: no library, no device.

use super::dlss::{Given, MODEL_K, MODEL_M, Request, jitter, mode, model, phase_count};
use super::*;

fn request() -> Request {
    let given = Given { resource: std::ptr::null_mut(), state: 0 };
    Request {
        color: given,
        depth: given,
        motion: given,
        exposure: None,
        output: given,
        flags: 1 | 8 | 0x20,
        render: [2560, 1440],
        size: [3840, 2160],
        jitter: [0.25, -0.125],
        vector_scale: [2560.0, -1440.0],
        pre_exposure: 1.0,
        frame_ms: 16.0,
        reactive: None,
        transparency: None,
        reset: false,
        planes: [10000.0, 0.15],
        fov: 0.8,
    }
}

#[test]
fn reflex_stays_on_while_frames_are_generated() {
    assert_eq!([(0, 0), (0, 2), (1, 2), (2, 0), (2, 3), (9, 0)].map(|(chosen, count)| mode_with(chosen, count)), [0, 1, 1, 2, 2, 2]);
}

#[test]
fn a_requests_numbers_are_told_in_streamlines_terms() {
    let request = request();
    let view = request.view().expect("a projection");
    let told = request.constants(&view, &view, true);
    assert_eq!(told.mvec_scale, [1.0, -1.0], "in shares of the picture");
    assert_eq!(told.jitter_offset, [0.25, -0.125], "in render pixels");
    assert_eq!((told.depth_inverted, told.reset, told.motion_vectors_jittered), (abi::TRUE, abi::TRUE, abi::FALSE));
    assert_eq!((told.camera_near, told.camera_far), (0.15, 10000.0));
    assert!(!Request { jitter: [f32::NAN, 0.0], ..request }.sound());
    assert!(!Request { render: [0, 1440], ..request }.sound());
}

#[test]
fn every_render_scale_has_its_mode_and_model() {
    let at = |percent: f32| mode([(3840.0 * percent) as u32, (2160.0 * percent) as u32], [3840, 2160]);
    let modes = [1.0, 1.0 / 1.3, 1.0 / 1.5, 1.0 / 1.7, 0.5].map(at);
    assert_eq!(modes, [abi::DLSS_DLAA, abi::DLSS_MAX_QUALITY, abi::DLSS_MAX_QUALITY, abi::DLSS_BALANCED, abi::DLSS_MAX_PERFORMANCE]);
    assert_eq!((model(0, abi::DLSS_DLAA), model(0, abi::DLSS_BALANCED), model(12, abi::DLSS_DLAA)), (MODEL_K, MODEL_M, 12));
}

#[test]
fn the_jitter_is_fidelityfxs_row() {
    assert_eq!([phase_count(3840, 3840), phase_count(2560, 3840), phase_count(1920, 3840)], [8, 18, 32]);
    assert_eq!(jitter(0, 8), [0.0, 1.0 / 3.0 - 0.5]);
    assert_eq!(jitter(8, 8), jitter(0, 8), "the row begins again");
    assert_eq!(jitter(1, 8)[0], -0.25);
}

/// Nothing was started: every question has the answer of a PC without it.
#[test]
fn without_the_library_nothing_is_there() {
    assert!(!dlss_ready() && !reflex_ready() && !chain_ready());
    assert_eq!((wanted(), numbers::presenting()), (0, 0));
    assert!(take_queue().is_none());
    numbers::begins(5);
    numbers::draws(5);
    numbers::presents(5);
    assert_eq!(numbers::presenting(), 0);
}

/// The MFG Unlocker's folder is made ready for Intel's frames, a player's own
/// settings that already say so are kept, and a missing file is named.
#[test]
fn the_unlocker_is_used_only_with_its_files_and_told_to_make_xess_frames() {
    let program = tempfile::tempdir().unwrap();
    let dir = program.path().join(FOLDER);
    std::fs::create_dir_all(dir.join("mfg/RTXMFG-XeSS")).unwrap();
    std::fs::write(dir.join(UNLOCKER), "").unwrap();
    std::fs::write(dir.join(UNLOCKER_XESS[0]), "").unwrap();
    assert!(unlocker(&dir).unwrap_err().contains("libxell.dll"));
    let settings = program.path().join("MFG-Unlocker").join("RTXMFG-Universal.json");
    assert!(!settings.exists(), "nothing is written for a tool that is not used");

    std::fs::write(dir.join(UNLOCKER_XESS[1]), "").unwrap();
    assert_eq!(unlocker(&dir), Ok(UNLOCKER));
    assert!(makes_xess(&std::fs::read_to_string(&settings).unwrap()));

    let own = "{ \"mode\": \"follow\", \"xemfgStandalone\" : 1, \"xemfgFrames\": 2 }";
    std::fs::write(&settings, own).unwrap();
    assert_eq!(unlocker(&dir), Ok(UNLOCKER));
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), own);

    std::fs::write(&settings, own.replace(": 1", ": 0")).unwrap();
    assert_eq!(unlocker(&dir), Ok(UNLOCKER));
    assert!(makes_xess(&std::fs::read_to_string(&settings).unwrap()));
}

/// The chosen tool makes the frames; the other one when only that is there.
#[test]
fn the_only_tool_there_is_used_whatever_is_chosen() {
    let program = tempfile::tempdir().unwrap();
    let dir = program.path().join(FOLDER);
    std::fs::create_dir_all(dir.join("mfg/RTXMFG-XeSS")).unwrap();
    std::fs::create_dir_all(dir.join("helper")).unwrap();
    let both = |dir: &std::path::Path| (tool(dir, Maker::Sm86), tool(dir, Maker::XeMfg));
    assert_eq!(both(&dir), (HELPER, HELPER), "none there: nothing is loaded");
    for file in UNLOCKER_XESS.iter().chain([&UNLOCKER]) {
        std::fs::write(dir.join(file), "").unwrap();
    }
    assert_eq!(both(&dir), (UNLOCKER, UNLOCKER));
    std::fs::write(dir.join(HELPER), "").unwrap();
    assert_eq!(both(&dir), (HELPER, UNLOCKER));
    std::fs::remove_file(dir.join(UNLOCKER)).unwrap();
    assert_eq!(both(&dir), (HELPER, HELPER));
}
