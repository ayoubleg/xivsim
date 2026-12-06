//! Camera tool: while the free camera is on, a small panel shows its pose live (position and aimed point in the pack's
//! world units, yaw / pitch in degrees, distance to the aimed point, vertical FOV), and one key copies it as a TOML block
//! (`[camera] pos / look_at / fov_deg`) that `--cam-pose "x,y,z;x,y,z;fov"` (`?cam-pose=` on the web) takes back. The
//! panel is drawn only while the HUD is shown (F6 hides it with the rest).

use bevy::prelude::*;

use super::super::kit::widgets::Title;
use super::super::kit::{Kit, Look, Style, ToastMsg};
use crate::game::control::{aim_point, to_pack, GameCamera, Rig};
use crate::ui::keys::{Act, Bindings};

/// The panel.
#[derive(Component)]
pub struct CamPanel;

/// One live value of the panel.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum CamVal {
    Pos,
    Aim,
    Yaw,
    Pitch,
    Dist,
    Fov,
}

/// The pose as numbers: eye and aimed point in the pack's world, yaw (compass bearing) and pitch (below the horizon)
/// in degrees, distance eye -> aimed point, vertical FOV in degrees.
struct Pose {
    pos: Vec3,
    look_at: Vec3,
    yaw: f32,
    pitch: f32,
    dist: f32,
    fov: f32,
}

fn pose(rig: &Rig, fov_deg: f32) -> Pose {
    let eye = rig.free_pos;
    let aim = aim_point(eye, rig.bearing, rig.pitch);
    Pose { pos: to_pack(eye), look_at: to_pack(aim), yaw: rig.bearing, pitch: rig.pitch, dist: eye.distance(aim), fov: fov_deg }
}

fn triple(v: Vec3) -> String {
    format!("{:.2}, {:.2}, {:.2}", v.x, v.y, v.z)
}

/// The TOML block copied by the camera tool.
fn toml(p: &Pose) -> String {
    format!("[camera]\npos = [{}]\nlook_at = [{}]\nfov_deg = {:.1}\n", triple(p.pos), triple(p.look_at), p.fov)
}

fn value(kind: CamVal, p: &Pose) -> String {
    match kind {
        CamVal::Pos => triple(p.pos),
        CamVal::Aim => triple(p.look_at),
        CamVal::Yaw => format!("{:.1}\u{b0}", p.yaw),
        CamVal::Pitch => format!("{:.1}\u{b0}", p.pitch),
        CamVal::Dist => format!("{:.2}", p.dist),
        CamVal::Fov => format!("{:.1}\u{b0}", p.fov),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    mut kit: Kit,
    rig: Res<Rig>,
    cams: Query<&Projection, With<GameCamera>>,
    panels: Query<Entity, With<CamPanel>>,
    mut vals: Query<(&CamVal, &mut Text)>,
    keys: Res<ButtonInput<KeyCode>>,
    binds: Res<Bindings>,
    hidden: Res<super::HudHidden>,
    mut toast: MessageWriter<ToastMsg>,
) {
    let show = rig.free && !hidden.0;
    if !show {
        // nothing is drawn once the free camera is off (or the HUD hidden)
        for e in &panels {
            kit.commands.entity(e).despawn();
        }
        return;
    }
    let fov = cams.single().ok().and_then(|p| if let Projection::Perspective(p) = p { Some(p.fov.to_degrees()) } else { None }).unwrap_or(0.0);
    let p = pose(&rig, fov);
    if panels.is_empty() {
        let th = kit.theme.clone();
        let (root, body) = kit.panel_ex(None, Some(Title::Key("ui-cam-title")), Look::Panel, Node { position_type: PositionType::Absolute, left: px(th.pad), top: percent(th.cam_panel_top), width: px(th.cam_panel_w), ..default() });
        kit.commands.entity(root).insert(CamPanel);
        kit.commands.entity(body).insert(Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(th.pad)), row_gap: px(th.gap * 0.5), ..default() });
        for (key, kind) in [("ui-cam-pos", CamVal::Pos), ("ui-cam-aim", CamVal::Aim), ("ui-cam-yaw", CamVal::Yaw), ("ui-cam-pitch", CamVal::Pitch), ("ui-cam-dist", CamVal::Dist), ("ui-cam-fov", CamVal::Fov)] {
            let row = kit.node(body, Node { column_gap: px(th.gap), justify_content: JustifyContent::SpaceBetween, align_items: AlignItems::Center, ..default() });
            kit.label(row, key, false, Style::Small, th.ink_3);
            let t = kit.text(row, value(kind, &p), Style::Body, th.ink);
            kit.commands.entity(t).insert(kind);
        }
    } else {
        for (kind, mut t) in &mut vals {
            let v = value(*kind, &p);
            if t.0 != v {
                t.0 = v;
            }
        }
    }
    if binds.just_pressed(Act::CamCopy, &keys) {
        let text = toml(&p);
        if super::super::kit::field::set_clipboard_text(&text) {
            info!("XIVSIM_INPUT camera pose copied: {}", text.replace('\n', " | "));
            toast.write(ToastMsg(kit.tr.t("ui-cam-copied")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::control::{bearing_pitch, from_pack, parse_cam_pose};

    #[test]
    fn the_copied_block_is_what_cam_pose_reads_back() {
        let mut rig = Rig::default();
        rig.free_pos = from_pack(Vec3::new(104.0, 12.5, 118.0));
        rig.bearing = 215.0;
        rig.pitch = 33.0;
        let p = pose(&rig, 45.0);
        let t = toml(&p);
        assert!(t.starts_with("[camera]\npos = [104.00, 12.50, 118.00]\nlook_at = ["));
        // the same numbers as the launch parameter
        let arg = format!("{};{};{:.1}", triple(p.pos).replace(' ', ""), triple(p.look_at).replace(' ', ""), p.fov);
        let (pos, look, fov) = parse_cam_pose(&arg).unwrap();
        let (b, pi) = bearing_pitch(from_pack(pos), from_pack(look));
        assert!((b - 215.0).abs() < 0.3 && (pi - 33.0).abs() < 0.3, "{b} {pi}");
        assert_eq!(fov, 45.0);
    }

    #[test]
    fn cam_pose_refuses_what_is_not_a_pose() {
        assert!(parse_cam_pose("1,2,3;4,5,6").is_none());
        assert!(parse_cam_pose("1,2;4,5,6;45").is_none());
        assert!(parse_cam_pose("1,2,3;4,5,6;0").is_none());
        assert!(parse_cam_pose("1,2,3;4,5,6;45;7").is_none());
    }
}
