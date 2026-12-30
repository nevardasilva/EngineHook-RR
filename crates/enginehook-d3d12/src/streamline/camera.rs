//! The title's camera as Streamline takes it: how the view moved between two
//! frames, so that what a moving thing uncovers is generated in its place.
//!
//! Where the title keeps it is the adapter's to know ([`set_source`]). What is
//! read is checked against what the same frame's upscale request says of its
//! planes and its angle: another camera's record is no camera.

use std::sync::OnceLock;

use super::abi::Float4x4;

/// The title's record of a camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Its axes in the world: right, up and back; then its place.
    pub axes: [[f32; 4]; 4],
    pub near: f32,
    pub far: f32,
    /// Vertical, in degrees.
    pub angle: f32,
    /// Width by height.
    pub aspect: f32,
}

/// The camera the calling thread draws with.
pub type Source = fn() -> Option<Camera>;

static SOURCE: OnceLock<Source> = OnceLock::new();

/// Says where the camera is read, once, at boot.
pub fn set_source(source: Source) {
    let _ = SOURCE.set(source);
}

pub(super) fn now() -> Option<Camera> {
    SOURCE.get().and_then(|source| source())
}

type M4 = [[f64; 4]; 4];

const ONE: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

fn mul(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..4).map(|k| a[i][k] * b[k][j]).sum()))
}

fn single(m: &M4) -> Float4x4 {
    m.map(|row| row.map(|v| v as f32))
}

/// A frame's view. Vectors are rows and a matrix stands to their right, as in
/// the title: the translation is the fourth row.
#[derive(Clone, Copy, Debug)]
pub(super) struct View {
    to_world: M4,
    from_world: M4,
    /// Camera space to clip space without the jitter, and back.
    to_clip: M4,
    from_clip: M4,
    pub near: f32,
    pub far: f32,
    /// Radians.
    pub fov: f32,
    pub aspect: f32,
    /// The title's camera; else only its projection is known.
    pub known: bool,
}

/// The matrices of two frames as Streamline wants them.
pub(super) struct Matrices {
    pub view_to_clip: Float4x4,
    pub clip_to_view: Float4x4,
    pub clip_to_previous: Float4x4,
    pub previous_to_clip: Float4x4,
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    pub position: [f32; 3],
}

fn projection(near: f64, far: f64, fov: f64, aspect: f64, inverted: bool) -> Option<(M4, M4)> {
    let sound = near > 0.0 && near.is_finite() && far > near && fov > 0.01 && fov < 3.1 && aspect > 0.1 && aspect < 10.0;
    if !sound {
        return None;
    }
    let y = 1.0 / (fov / 2.0).tan();
    let x = y / aspect;
    // The camera looks down its negative third axis.
    let (a, b) = match (far.is_finite() && far < 1e30, inverted) {
        (true, true) => (near / (far - near), near * far / (far - near)),
        (true, false) => (far / (near - far), near * far / (near - far)),
        (false, true) => (0.0, near),
        (false, false) => (-1.0, -near),
    };
    let to = [[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]];
    let from = [[1.0 / x, 0.0, 0.0, 0.0], [0.0, 1.0 / y, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / b], [0.0, 0.0, -1.0, a / b]];
    Some((to, from))
}

impl View {
    /// The title's camera, if it is this picture's (`planes` in either order,
    /// `fov` in radians); else a still camera at the origin with the picture's
    /// projection, its motion left to the motion vectors.
    pub fn of(camera: Option<&Camera>, planes: [f32; 2], fov: f32, picture: [u32; 2], inverted: bool) -> Option<View> {
        let of_the_title = camera.and_then(|camera| Self::title(camera, planes, fov, inverted));
        of_the_title.or_else(|| {
            let (near, far) = (f64::from(planes[0].min(planes[1])), f64::from(planes[0].max(planes[1])));
            let aspect = f64::from(picture[0].max(1)) / f64::from(picture[1].max(1));
            let (to_clip, from_clip) = projection(near, far, f64::from(fov), aspect, inverted)?;
            Some(View { to_world: ONE, from_world: ONE, to_clip, from_clip, near: near as f32, far: far as f32, fov, aspect: aspect as f32, known: false })
        })
    }

    /// From the world to the camera, and from there to the picture, as Ray
    /// Reconstruction takes them: rows, neither with the jitter.
    pub(super) fn for_rays(&self) -> (Float4x4, Float4x4) {
        (single(&self.from_world), single(&self.to_clip))
    }

    /// The camera's axes in the world, right, up and back, and how it makes a
    /// picture of them.
    pub(super) fn lens(&self) -> ([[f32; 3]; 3], [f32; 2]) {
        let axis = |i: usize| [0, 1, 2].map(|j| self.to_world[i][j] as f32);
        ([axis(0), axis(1), axis(2)], [self.to_clip[0][0] as f32, self.to_clip[1][1] as f32])
    }

    /// `[scale, bias]`: what is seen at the depth `d` is `scale / (d + bias)` away.
    pub(super) fn depth_to_distance(&self) -> [f32; 2] {
        [self.to_clip[3][2] as f32, self.to_clip[2][2] as f32]
    }

    fn title(camera: &Camera, planes: [f32; 2], fov_given: f32, inverted: bool) -> Option<View> {
        let axis = |i: usize| [0, 1, 2].map(|j| f64::from(camera.axes[i][j]));
        let [right, up, back, at] = [0, 1, 2, 3].map(axis);
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        if ![right, up, back, at].iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        let unit = |a| (dot(a, a) - 1.0).abs() < 0.02;
        let square = |a, b| dot(a, b).abs() < 0.02;
        if !(unit(right) && unit(up) && unit(back) && square(right, up) && square(up, back) && square(back, right)) {
            return None;
        }
        let (near, far) = (f64::from(camera.near.min(camera.far)), f64::from(camera.near.max(camera.far)));
        let fov = f64::from(camera.angle).to_radians();
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(b.abs());
        let (least, most) = (f64::from(planes[0].min(planes[1])), f64::from(planes[0].max(planes[1])));
        if !(close(near, least) && close(far, most) && close(fov, f64::from(fov_given))) {
            return None;
        }
        let (to_clip, from_clip) = projection(near, far, fov, f64::from(camera.aspect), inverted)?;
        let line = |a: [f64; 3], w: f64| [a[0], a[1], a[2], w];
        let to_world = [line(right, 0.0), line(up, 0.0), line(back, 0.0), line(at, 1.0)];
        // The inverse of a rotation and a translation.
        let from_world = [
            [right[0], up[0], back[0], 0.0],
            [right[1], up[1], back[1], 0.0],
            [right[2], up[2], back[2], 0.0],
            [-dot(at, right), -dot(at, up), -dot(at, back), 1.0],
        ];
        Some(View { to_world, from_world, to_clip, from_clip, near: near as f32, far: far as f32, fov: fov as f32, aspect: camera.aspect, known: true })
    }

    /// This frame's clip space to `other`'s.
    fn to_clip_of(&self, other: &View) -> M4 {
        mul(&mul(&self.from_clip, &mul(&self.to_world, &other.from_world)), &other.to_clip)
    }

    /// Against the frame before (`self` where there is none).
    pub fn matrices(&self, before: &View) -> Matrices {
        // A camera that came or went has no step between the two.
        let before = if before.known == self.known { before } else { self };
        let axis = |i: usize, sign: f64| [0, 1, 2].map(|j| (self.to_world[i][j] * sign) as f32);
        Matrices {
            view_to_clip: single(&self.to_clip),
            clip_to_view: single(&self.from_clip),
            clip_to_previous: single(&self.to_clip_of(before)),
            previous_to_clip: single(&before.to_clip_of(self)),
            right: axis(0, 1.0),
            up: axis(1, 1.0),
            forward: axis(2, -1.0),
            position: axis(3, 1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: [u32; 2] = [1920, 1080];

    fn at(x: f32) -> Camera {
        let axes = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [x, 0.0, 0.0, 1.0]];
        Camera { axes, near: 0.1, far: 1000.0, angle: 60.0, aspect: 16.0 / 9.0 }
    }

    fn view(x: f32) -> View {
        View::of(Some(&at(x)), [1000.0, 0.1], 60f32.to_radians(), PICTURE, true).expect("a view")
    }

    fn through(p: [f64; 4], m: &M4) -> [f64; 4] {
        std::array::from_fn(|j| (0..4).map(|i| p[i] * m[i][j]).sum())
    }

    #[test]
    fn a_point_is_found_where_it_was_the_frame_before() {
        let (now, before) = (view(1.0), view(0.0));
        assert!(now.known);
        let seen = |view: &View| {
            let v = through([2.0, 1.0, -10.0, 1.0], &mul(&view.from_world, &view.to_clip));
            [v[0] / v[3], v[1] / v[3], v[2] / v[3]]
        };
        let [x, y, z] = seen(&now);
        let there = through([x, y, z, 1.0], &now.to_clip_of(&before));
        let was = seen(&before);
        assert!((0..3).all(|i| (there[i] / there[3] - was[i]).abs() < 1e-6), "{there:?} {was:?}");
        assert!(was[0] > x, "further to the right before the camera went there");
    }

    #[test]
    fn another_pictures_camera_leaves_the_projection_only() {
        for (planes, angle) in [([0.1, 500.0], 60f32), ([0.1, 1000.0], 50.0)] {
            let view = View::of(Some(&at(5.0)), planes, angle.to_radians(), PICTURE, true).expect("a view");
            assert!(!view.known);
            assert_eq!(view.matrices(&view).position, [0.0; 3]);
        }
        assert!(View::of(None, [f32::NAN, 1.0], 1.0, PICTURE, true).is_none());
        assert!(View::of(None, [0.1, f32::INFINITY], 1.0, PICTURE, true).is_some(), "an endless projection is one");
    }

    #[test]
    fn a_camera_that_came_or_went_makes_no_step() {
        let still = View::of(None, [1000.0, 0.1], 60f32.to_radians(), PICTURE, true).unwrap();
        let m = view(100.0).matrices(&still);
        let off = (0..4).flat_map(|i| (0..4).map(move |j| (i, j))).map(|(i, j)| (m.clip_to_previous[i][j] - ONE[i][j] as f32).abs()).fold(0.0, f32::max);
        assert!(off < 1e-4, "{off}");
    }
}
