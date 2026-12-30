use super::*;
use crate::menu::Tab;
use crate::menu_view::refused_now;
use crate::model::{Applies, Field, InternalResolution, Settings, Upscaler};
use crate::{file, knobs, layout};

fn dlss() -> Settings {
    Settings { upscaler: Upscaler::Dlss, internal: InternalResolution::P2160, render_scale: 67, ..Settings::default() }
}

#[test]
fn every_choice_is_a_row_and_a_key_of_the_file() {
    let rows = Tab::Display.own_rows();
    for field in [Field::DlssModel, Field::RayReconstruction, Field::MaxRayTracing, Field::FrameGeneration, Field::FrameMaker, Field::Reflex] {
        assert!(rows.contains(&field), "{field:?}");
        let about = layout::about_text(&dlss(), field);
        assert!(!about.is_empty() && about.len() <= knobs::ABOUT_MAX, "{about}");
        for settings in dlss().choices(field) {
            assert_eq!(file::parse(&file::render(&settings)), Ok(settings.clone()));
            assert_ne!(layout::value_text(&settings, field), "");
        }
        let mut settings = dlss();
        settings.step(field, true);
        assert!(settings.changed(field));
        settings.reset(field);
        assert_eq!(settings, dlss());
    }
    assert_eq!(file::parse("upscaler = dlss").map(|s| s.upscaler), Ok(Upscaler::Dlss));
    for bad in ["dlss_model = z", "ray_reconstruction = g", "max_ray_tracing = 1", "frame_generation = 5x", "frame_maker = both", "reflex = maybe", "streamline = 1"] {
        assert!(file::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn an_older_file_has_no_generated_frames_and_reflex_on() {
    let old = file::parse("upscaler = fsr\nrender_scale = 67").expect("an older file");
    assert_eq!((old.frame_generation, old.reflex, old.dlss_model, old.streamline), (FrameGeneration::Off, Reflex::On, DlssModel::Auto, true));
    assert!(!file::render(&old).contains("streamline ="), "written only when off");
    let off = Settings { streamline: false, ..old };
    assert_eq!(file::parse(&file::render(&off)), Ok(off));
}

#[test]
fn frame_generation_and_reflex_change_at_once_and_the_model_with_the_picture() {
    assert_eq!(Field::FrameGeneration.applies(), Applies::Now);
    assert_eq!(Field::Reflex.applies(), Applies::Now);
    assert_eq!(Field::FrameMaker.applies(), Applies::NextLaunch, "a tool is loaded once");
    assert_eq!(Field::DlssModel.applies(), Applies::TitleReset);
    assert_eq!(FrameGeneration::ALL.map(FrameGeneration::generated), [0, 1, 2, 3]);
    assert_eq!(Reflex::ALL.map(Reflex::number), [0, 1, 2]);
}

#[test]
fn dlss_draws_at_the_render_scale() {
    assert_eq!(dlss().render_size(), (2560, 1440));
    assert_eq!(Settings { render_scale: 100, ..dlss() }.render_size(), (3840, 2160), "DLAA");
    assert_eq!(dlss().scaling_summary(), "Render 2560x1440 -> Output 3840x2160 (DLSS auto, 67 %)");
}

#[test]
fn a_row_without_effect_says_why() {
    let native = Settings { upscaler: Upscaler::Native, ..dlss() };
    let fsr = Settings { upscaler: Upscaler::Temporal, ..dlss() };
    for field in [Field::RenderScale, Field::DlssModel, Field::FrameGeneration, Field::Fsr4Model] {
        assert!(refused_now(&native, field).is_some(), "{field:?} without an upscaler");
    }
    assert!(refused_now(&native, Field::Reflex).is_none(), "Reflex needs no upscaler");
    for field in [Field::RenderScale, Field::DlssModel, Field::FrameGeneration] {
        assert_eq!(refused_now(&dlss(), field), None, "{field:?} with DLSS");
    }
    assert!(refused_now(&dlss(), Field::Fsr4Model).is_some());
    assert!(refused_now(&fsr, Field::DlssModel).is_some());
    assert_eq!(refused_now(&fsr, Field::FrameGeneration), None);
}

#[test]
fn each_model_counts_under_its_own_upscaler() {
    use crate::upscaling::Upscaling;
    let same = |a: &Settings, b: &Settings| Upscaling::of(a).same_picture(Upscaling::of(b));
    let other = Settings { dlss_model: DlssModel::K, ..dlss() };
    assert!(!same(&dlss(), &other));
    let fsr = |s: Settings| Settings { upscaler: Upscaler::Temporal, ..s };
    assert!(same(&fsr(dlss()), &fsr(other)), "DLSS's model says nothing under FSR 4");
    assert!(same(&dlss(), &Settings { fsr4_model: crate::model::Fsr4Model::Int8, ..dlss() }));
}
