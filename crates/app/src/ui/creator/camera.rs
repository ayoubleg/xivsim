//! The preview camera's rules, without any input or GPU: an orbit around a point on the character's vertical axis. That point moves
//! from the ground to the top of the model (its real height, so a short and a tall race both reach the face and the feet), the
//! distance may shrink until the face fills the view, and the pitch keeps the camera above the ground.

use bevy::prelude::*;

use crate::game::actors::viewer::CamView;

/// Full-body lens and starting distance. Lobby 1904 and 1901 are stored
/// in tenths, see docs/tech/creator-benchmark.md.
pub const FOV: f32 = 42.0;
const BODY_DISTANCE: f32 = 3.3;
/// Near plane (metres): a close-up of the face at the smallest distance is far beyond it.
pub const NEAR: f32 = 0.02;
/// The smallest distance, as a fraction of the model's height: the view then spans about the face.
const MIN_DIST: f32 = 0.25;
/// The camera stays this far above the ground.
const FLOOR: f32 = 0.03;
const MAX_DIST: f32 = 5.5;
const MIN_PITCH: f32 = -0.6;
const MAX_PITCH: f32 = std::f32::consts::FRAC_PI_4;

#[derive(Clone, Copy)]
pub struct Rig {
    pub view: CamView,
    /// the starting framing: whole body
    pub home: CamView,
    /// the loaded model's height (metres, scale applied)
    pub height: f32,
    targets: Option<[f32; 2]>,
    manual: bool,
}

impl Rig {
    /// Frames the whole body of a model `height` metres tall.
    pub fn new(height: f32) -> Rig {
        let h = height.max(0.5);
        let dist = BODY_DISTANCE;
        let home = CamView {
            look: Vec3::new(0.0, h * 0.5, 0.0),
            bearing: 0.0,
            pitch: 0.0,
            dist,
        };
        Rig {
            view: home,
            home,
            height: h,
            targets: None,
            manual: false,
        }
    }

    /// Body zoom: the lobby interpolates three (distance, height) pairs.
    /// EID 48 is the full-body pivot, EID 51 the face. The independent manual
    /// lift remains available for checking a specific item or the character's feet.
    pub fn use_targets(&mut self, marks: Option<[f32; 2]>) -> bool {
        if self.targets == marks {
            return false;
        }
        self.targets = marks;
        self.home.look.y = marks.map_or(self.height * 0.5, |[body, _]| body).clamp(0.0, self.height);
        self.follow_zoom();
        true
    }

    fn follow_zoom(&mut self) {
        if !self.manual {
            let aim = self.targets.map_or(self.home.look.y, |[body, face]| {
                // Lobby 1908, 1901, 1903 form the equally spaced knots
                // 1.1, 3.3, 5.5. Lobby 1909 scales the third ordinate.
                let t = ((self.view.dist - BODY_DISTANCE) / 2.2).clamp(-1.0, 1.0);
                let far = body - (face - body) * 0.32;
                face * 0.5 * t * (t - 1.0) + body * (1.0 - t * t) + far * 0.5 * t * (t + 1.0)
            });
            self.view.look.y = aim.clamp(0.0, self.height);
        }
    }

    pub fn min_dist(&self) -> f32 {
        self.height * MIN_DIST
    }

    /// The aimed point's height, from the ground (0) to the top of the model (1).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_aim(&mut self, fraction: f32) {
        self.manual = true;
        self.view.look.y = fraction.clamp(0.0, 1.0) * self.height;
        self.fix();
    }

    #[cfg(test)]
    pub fn aim(&self) -> f32 {
        self.view.look.y / self.height
    }

    /// Moves the aimed point up (metres, negative goes down), bounded.
    pub fn lift(&mut self, dy: f32) {
        if dy == 0.0 {
            return;
        }
        self.manual = true;
        self.view.look.y = (self.view.look.y + dy).clamp(0.0, self.height);
        self.fix();
    }

    /// Moves the aimed point by a drag of `px` pixels (down is positive: the picture follows the hand) in a viewport `viewport_h` pixels
    /// tall: the point under the cursor stays under it.
    pub fn drag(&mut self, px: f32, viewport_h: f32) {
        let span = 2.0 * self.view.dist * (FOV.to_radians() * 0.5).tan();
        self.lift(px * span / viewport_h.max(1.0) / self.view.pitch.cos().max(0.2));
    }

    pub fn turn(&mut self, bearing: f32, pitch: f32) {
        self.view.bearing += bearing;
        self.view.pitch += pitch;
        self.fix();
    }

    /// Multiplies the distance to the aimed point (below 1 comes closer), bounded.
    pub fn zoom(&mut self, factor: f32) {
        self.view.dist = (self.view.dist * factor).clamp(self.min_dist(), MAX_DIST);
        self.follow_zoom();
        self.fix();
    }

    pub fn reset(&mut self) {
        self.manual = false;
        self.view = self.home;
    }

    /// The model's height changed (a setting: the height slider, a hairstyle with another top) but it is the same character: the bounds
    /// and the framing a double click returns to follow it, the camera itself does not move (a camera that scaled with the character would
    /// keep it the same size on the screen, and the slider would seem to do nothing).
    pub fn rescale(&mut self, height: f32) {
        let h = height.max(0.5);
        self.height = h;
        self.home = Rig::new(h).home;
        self.home.look.y = self.targets.map_or(h * 0.5, |[body, _]| body).clamp(0., h);
        self.fix();
    }

    /// Brings every value back in its bounds.
    pub fn fix(&mut self) {
        let min = self.min_dist();
        let v = &mut self.view;
        v.look.y = v.look.y.clamp(0.0, self.height);
        v.dist = v.dist.clamp(min, MAX_DIST);
        let floor = ((FLOOR - v.look.y) / v.dist).clamp(-1.0, 1.0).asin();
        v.pitch = v.pitch.clamp(floor.max(MIN_PITCH), MAX_PITCH);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_camera_interpolates_real_lobby_pivots_and_keeps_manual_lift() {
        let mut r = Rig::new(1.7);
        let marks = [0.868, 1.451];
        r.use_targets(Some(marks));
        assert_eq!((r.view.pitch, r.view.dist, r.view.look.y), (0., 3.3, marks[0]));
        r.zoom(1.1 / 3.3);
        assert!((r.view.look.y - marks[1]).abs() < 1e-5);
        r.zoom(5.5 / 1.1);
        assert!((r.view.look.y - (marks[0] - 0.32 * (marks[1] - marks[0]))).abs() < 1e-5);
        r.set_aim(0.0);
        r.zoom(0.5);
        assert_eq!(r.view.look.y, 0.0);
        r.reset();
        assert_eq!(r.view.look.y, marks[0]);
    }

    #[test]
    fn aim_stays_between_the_ground_and_the_top() {
        for h in [0.9, 1.4, 2.4] {
            let mut r = Rig::new(h);
            r.lift(100.0);
            assert_eq!(r.view.look.y, r.height);
            r.lift(-100.0);
            assert_eq!(r.view.look.y, 0.0);
            r.set_aim(0.5);
            assert!((r.view.look.y - r.height * 0.5).abs() < 1e-6);
            r.set_aim(7.0);
            assert_eq!(r.aim(), 1.0);
        }
    }

    #[test]
    fn zoom_is_bounded_by_the_model_height() {
        let mut r = Rig::new(1.0);
        r.zoom(0.0001);
        assert!((r.view.dist - r.min_dist()).abs() < 1e-6);
        // the face then fills the view and sits beyond the near plane
        assert!(r.view.dist > NEAR * 10.0);
        let span = 2.0 * r.view.dist * (FOV.to_radians() * 0.5).tan();
        assert!(span < 0.2 * r.height, "{span}");
        r.zoom(1e9);
        assert_eq!(r.view.dist, MAX_DIST);
        // taller models can come closer in metres, not in proportion
        assert!(Rig::new(2.4).min_dist() > Rig::new(1.0).min_dist());
    }

    #[test]
    fn camera_stays_above_the_ground() {
        let mut r = Rig::new(1.7);
        r.set_aim(0.0);
        r.zoom(0.3);
        r.turn(0.0, -5.0);
        assert!(r.view.transform().translation.y >= FLOOR - 1e-4, "{}", r.view.transform().translation.y);
        r.turn(0.0, 5.0);
        assert!(r.view.pitch <= MAX_PITCH);
    }

    #[test]
    fn drag_follows_the_hand_and_reset_restores_the_framing() {
        let mut r = Rig::new(1.7);
        let y = r.view.look.y;
        r.drag(40.0, 800.0);
        assert!(r.view.look.y > y);
        r.drag(-4000.0, 800.0);
        assert_eq!(r.view.look.y, 0.0);
        r.turn(1.0, 0.3);
        r.zoom(0.5);
        r.reset();
        assert_eq!(r.view.look, r.home.look);
        assert_eq!(r.view.dist, r.home.dist);
    }

    #[test]
    fn a_change_of_height_does_not_move_the_camera() {
        let mut r = Rig::new(1.7);
        r.turn(0.7, 0.2);
        r.zoom(0.6);
        r.set_aim(0.8);
        let before = r.view;
        // a taller and a shorter character of the same appearance: the camera stays where it is in the world
        for h in [1.9, 1.5, 1.72] {
            r.rescale(h);
            assert_eq!(
                (r.view.look, r.view.dist, r.view.bearing, r.view.pitch),
                (before.look, before.dist, before.bearing, before.pitch),
                "height {h}"
            );
            assert!((r.height - h).abs() < 1e-6);
        }
        // the framing a double click returns to is the one of the new height
        r.rescale(2.0);
        r.reset();
        assert_eq!(r.view.dist, Rig::new(2.0).home.dist);
    }

    #[test]
    fn the_start_frames_the_whole_body() {
        let r = Rig::new(1.7);
        let span = 2.0 * r.home.dist * (FOV.to_radians() * 0.5).tan();
        assert!(span > r.height);
    }
}
