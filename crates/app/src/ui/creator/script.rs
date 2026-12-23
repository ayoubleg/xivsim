//! Capture aid: `--creator-do "<s>:<verb>[:<arg>[:<arg>]],..."` drives the creator by the actions its buttons run ([`Act`]), at real
//! seconds since the start of the process; nothing here touches the mouse or the keyboard. `--exit-after <s>` ends the run.
//! `XIVSIM_CREATOR_LOAD_SHOTS` adds diagnostic screenshots at the first observed loading stages, using its value as a filename prefix.
//!
//! Verbs: `dir:<path>`, `tab:body|gear|weapons`, `new`, `dup`, `rename:<name>`, `delete`, `use`, `none`, `select:<name>`, `dat:<n>`, `chara:<file>`,
//! `design:<file>`, `race:<n>`, `clan:<n>`, `gender:<0|1>`, `field:<name>:<value>`, `item:<slot>:<text>`, `noitem:<slot>`, `dye:<slot>:<0|1>:<id>`,
//! `open:import|rename|delete`, `chooser:<slot>[:<text>]`, `swatches:<field>`, `close`, `orbit:<degrees>`, `pitch:<degrees>`, `zoom:<factor>`, `aim:<0..1>` (height of the aimed point), `leave`, `notice:<message key>` (shows that notice),
//! `overlay:<path>` (the benchmark folder text, read by the next `dir`), `hat|weapon|visor|ears:<0|1>`, `glasses:<row>` (0 = none),
//! `eyes:same|apart`, `rgb:<skin|hair|highlights|eye|lefteye>:<RRGGBB>` (8.0 source), `swatches:<field>` opens the colour window, `skin:<folder>` (import a converted skin), `class:<ABBR|none>` (the class of the selected converted skin), `pictures:<field>` the thumbnail grid (face, hairstyle, tail, paint), `field:features|lefteye|paintrev:<value>` (more `field` names: `lipstick`, `pupil`, `tailsize`, `eyehl`, `lipopacity`, `eyelash`, `paint2`, `bits<hex mask>`, ...),
//! `tab:studio`, `scene:<1..5>`, `night:<0|1>`, `pose:static|dynamic`, `static-pose:<0..6>`, `outfit:racial|job|underwear|custom`, `job:<ABBR>`, `job-weapon:<0|1>`,
//! `scene-view:<x/y/z>:<target_x/target_y/target_z>` (fixed world view) or `scene-view:auto` (return to the character),
//! `frame:<n>` (step a frozen scene forward, set XIVSIM_STUDIO_FREEZE_FRAME=0 before launch),
//! `panels` (toggles the side panels), `shot:<file>` (waits for the character and scenery), `exit`.

use bevy::prelude::*;
use xivsim_xivformats::chara::CharaSlot;
use xivsim_xivformats::creator::Field;
use xivsim_xivformats::wardrobe::presets::{Outfit, JOBS};
use xivsim_xivformats::wardrobe::GearSlot;

use super::preview::Pv;
use super::{Act, Cr, Modal, Show, Stage, Tab};
use crate::game::studio::Backdrop;
use crate::ui::kit::text::Tr;
use crate::ui::settings::{Dirty, UiSettings};

enum Verb {
    Act(Act),
    JobOutfit,
    Select(String),
    /// the first item whose name holds the text
    Item(GearSlot, String),
    Chooser(GearSlot, String),
    Orbit(f32),
    Pitch(f32),
    Zoom(f32),
    /// the aimed height of the body, 0 (ground) to 1 (top of the model)
    Aim(f32),
    SceneView(Option<Transform>),
    Frame(u32),
    InvalidCapture(String),
    Leave,
    Notice(String),
    Shot(String),
    Exit,
}

#[derive(Resource, Default)]
pub struct Script {
    steps: Vec<(f64, Verb)>,
    next: usize,
    exit_after: Option<f64>,
    /// a shot waits for this real second (the preview settled, then a moment for the frame)
    shot_at: Option<f64>,
    /// Let submitted drawing commands reach the GPU, including a new shader variant.
    settled_since: Option<f64>,
    captured: bool,
    load_shots: Option<LoadShots>,
}

/// One diagnostic image can show several stages first observed on the same update.
struct LoadShots {
    prefix: std::ffi::OsString,
    seen: std::collections::BTreeSet<(&'static str, String)>,
    count: usize,
}

fn slot(s: &str) -> Option<GearSlot> {
    Some(match s {
        "head" => GearSlot::Piece(CharaSlot::Head),
        "body" => GearSlot::Piece(CharaSlot::Body),
        "hands" => GearSlot::Piece(CharaSlot::Hands),
        "legs" => GearSlot::Piece(CharaSlot::Legs),
        "feet" => GearSlot::Piece(CharaSlot::Feet),
        "ears" => GearSlot::Piece(CharaSlot::Ears),
        "neck" => GearSlot::Piece(CharaSlot::Neck),
        "wrists" => GearSlot::Piece(CharaSlot::Wrists),
        "ringl" => GearSlot::Piece(CharaSlot::LeftRing),
        "ringr" => GearSlot::Piece(CharaSlot::RightRing),
        "main" => GearSlot::MainHand,
        "off" => GearSlot::OffHand,
        _ => return None,
    })
}

fn field(s: &str) -> Option<Field> {
    Some(match s {
        "height" => Field::Height,
        "face" => Field::Face,
        "hairstyle" => Field::Hairstyle,
        "skin" => Field::SkinColor,
        "eye" => Field::EyeColor,
        "hair" => Field::HairColor,
        "feature" => Field::FeatureColor,
        "eyebrows" => Field::Eyebrows,
        "iris" => Field::IrisSize,
        "eyeshape" => Field::EyeShape,
        "nose" => Field::Nose,
        "jaw" => Field::Jaw,
        "mouth" => Field::Mouth,
        "lip" => Field::LipColor,
        "tail" => Field::TailEars,
        "bust" => Field::Bust,
        "paint" => Field::FacePaint,
        "paintcolor" => Field::FacePaintColor,
        "highlights" => Field::HighlightsColor,
        "features" => Field::FacialFeatures,
        "lefteye" => Field::EyeColorLeft,
        "paintrev" => Field::FacePaintReversed,
        "lipstick" => Field::Lipstick,
        "pupil" => Field::Pupil,
        "strands" => Field::Highlights,
        "tailsize" | "muscle" => Field::MuscleOrTail,
        "eyehl" => Field::EyeHighlights,
        "lipopacity" => Field::LipOpacity,
        "lipgloss" => Field::LipGloss,
        "lipcontour" => Field::LipContour,
        "eyelash" => Field::EyelashColor,
        "browcolor" => Field::EyebrowColor,
        "paintopacity" => Field::FacePaintOpacity,
        "paint2" => Field::FacePaint2,
        "paintcolor2" => Field::FacePaintColor2,
        "paintopacity2" => Field::FacePaintOpacity2,
        "paint3" => Field::FacePaint3,
        "paintcolor3" => Field::FacePaintColor3,
        "paintopacity3" => Field::FacePaintOpacity3,
        // the bits of the face-feature byte one menu owns: `bits<hex mask>` (`bits1f`, `bits60`, `bitsf0`, `bits0f`)
        _ => Field::FaceBits(u8::from_str_radix(s.strip_prefix("bits")?, 16).ok()?),
    })
}

fn scene_view(eye: &str, target: &str) -> Option<Transform> {
    fn point(s: &str) -> Option<Vec3> {
        let mut v = s.split('/');
        let p = Vec3::new(v.next()?.parse().ok()?, v.next()?.parse().ok()?, v.next()?.parse().ok()?);
        (v.next().is_none() && p.is_finite()).then_some(p)
    }
    let eye = point(eye)?;
    let dir = (point(target)? - eye).try_normalize()?;
    if dir.cross(Vec3::Y).length_squared() < 1e-8 {
        return None;
    }
    Some(Transform::from_translation(eye).looking_to(dir, Vec3::Y))
}

fn parse(v: &str) -> Option<Verb> {
    let mut it = v.splitn(3, ':');
    let verb = it.next()?;
    let a = it.next().unwrap_or("");
    let b = it.next().unwrap_or("");
    let num = |s: &str| s.parse::<u32>().ok();
    Some(match verb {
        "dir" => Verb::Act(Act::Dir(format!("{a}{}{b}", if b.is_empty() { "" } else { ":" }))),
        "tab" => Verb::Act(Act::Tab(match a {
            "gear" => Tab::Gear,
            "weapons" => Tab::Weapons,
            "studio" => Tab::Studio,
            _ => Tab::Body,
        })),
        "static-pose" => Verb::Act(Act::StaticPose(a.parse().ok().filter(|i| *i <= 6)?)),
        "panels" => Verb::Act(Act::TogglePanels),
        "scene" => Verb::Act(Act::Scene(a.parse().ok().filter(|scene| (1..=5).contains(scene))?)),
        "night" => Verb::Act(Act::Night(match a {
            "0" => false,
            "1" => true,
            _ => return None,
        })),
        "pose" => Verb::Act(Act::Dynamic(match a {
            "static" => false,
            "dynamic" => true,
            _ => return None,
        })),
        "outfit" => match a {
            "custom" => Verb::Act(Act::Outfit(None)),
            "racial" => Verb::Act(Act::Outfit(Some(Outfit::Racial))),
            "underwear" => Verb::Act(Act::Outfit(Some(Outfit::Underwear))),
            "job" => Verb::JobOutfit,
            _ => return None,
        },
        "job" => Verb::Act(Act::PreviewJob(JOBS.iter().find(|(_, name)| name.eq_ignore_ascii_case(a))?.0)),
        "overlay" => Verb::Act(Act::Overlay(format!("{a}{}{b}", if b.is_empty() { "" } else { ":" }))),
        "skin" => Verb::Act(Act::ImportSkin(format!("{a}{}{b}", if b.is_empty() { "" } else { ":" }))),
        "clip" => Verb::Act(Act::ImportDesignClipboard),
        "class" => Verb::Act(Act::Class(Some(a.to_string()).filter(|j| !j.is_empty() && j != "none"))),
        "hat" =>Verb::Act(Act::Show(Show::Hat, num(a)? != 0)),
        "weapon" => Verb::Act(Act::Show(Show::Weapon, num(a)? != 0)),
        "job-weapon" => Verb::Act(Act::PreviewWeapon(num(a)? != 0)),
        "visor" => Verb::Act(Act::Show(Show::Visor, num(a)? != 0)),
        "ears" => Verb::Act(Act::Show(Show::VieraEars, num(a)? != 0)),
        "glasses" => Verb::Act(Act::Glasses(Some(num(a)?).filter(|r| *r != 0))),
        "eyes" => Verb::Act(Act::EyesSame(a == "same")),
        "new" => Verb::Act(Act::New),
        "dup" => Verb::Act(Act::Duplicate),
        "rename" => Verb::Act(Act::Rename(format!("{a}{}{b}", if b.is_empty() { "" } else { ":" }))),
        "delete" => Verb::Act(Act::Delete),
        "use" => Verb::Act(Act::UseThis),
        "none" => Verb::Act(Act::UseNone),
        "select" => Verb::Select(a.to_string()),
        "dat" => Verb::Act(Act::ImportDat(num(a)?)),
        "chara" => Verb::Act(Act::ImportChara(format!("{a}{}{b}", if b.is_empty() { "" } else { ":" }))),
        "design" => Verb::Act(Act::ImportDesignFile(format!("{a}{}{b}", if b.is_empty() { "" } else { ":" }))),
        "race" => Verb::Act(Act::Race(num(a)? as u8)),
        "clan" => Verb::Act(Act::Clan(num(a)? as u8)),
        "gender" => Verb::Act(Act::Gender(num(a)? as u8)),
        "field" => Verb::Act(Act::Field(field(a)?, num(b)? as u8)),
        // a free colour of the 8.0 source: `rgb:skin|hair|highlights|eye|lefteye:RRGGBB`
        "rgb" => {
            let hex = b.trim_start_matches('#');
            let v = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6)?;
            Verb::Act(Act::Rgb(field(a)?, [(v >> 16) as u8, (v >> 8) as u8, v as u8]))
        }
        "item" => Verb::Item(slot(a)?, b.to_string()),
        "noitem" => Verb::Act(Act::Item(slot(a)?, None)),
        "dye" => {
            let (w, id) = b.split_once(':')?;
            Verb::Act(Act::Dye(slot(a)?, num(w)? as usize, num(id)? as u8))
        }
        "open" => Verb::Act(Act::Open(match a {
            "rename" => Modal::Rename,
            "delete" => Modal::Delete,
            _ => Modal::Import,
        })),
        "chooser" => Verb::Chooser(slot(a)?, b.to_string()),
        "swatches" => Verb::Act(Act::Open(Modal::Swatches(field(a)?))),
        "pictures" => Verb::Act(Act::Open(Modal::Pictures(field(a)?))),
        "close" => Verb::Act(Act::Close),
        "orbit" => Verb::Orbit(a.parse().ok()?),
        "pitch" => Verb::Pitch(a.parse().ok()?),
        "zoom" => Verb::Zoom(a.parse().ok()?),
        "aim" => Verb::Aim(a.parse().ok()?),
        "scene-view" if a == "auto" && b.is_empty() => Verb::SceneView(None),
        "scene-view" => Verb::SceneView(Some(scene_view(a, b)?)),
        "frame" if b.is_empty() => Verb::Frame(num(a)?),
        "leave" => Verb::Leave,
        // shows the notice of a message key (`ui-creator-overlay-items-fallback`, ...) as the screen would: a capture aid for the texts
        "notice" => Verb::Notice(a.to_string()),
        "shot" => Verb::Shot(format!("{a}{}{b}", if b.is_empty() { "" } else { ":" })),
        "exit" => Verb::Exit,
        _ => return None,
    })
}

impl Script {
    pub fn from_args() -> Script {
        let args = crate::game::args::raw_args();
        let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
        let mut s = Script { exit_after: get("--exit-after").and_then(|v| v.parse().ok()), ..default() };
        if let Some(list) = get("--creator-do") {
            s.load_shots = std::env::var_os("XIVSIM_CREATOR_LOAD_SHOTS").filter(|prefix| !prefix.is_empty())
                .map(|prefix| LoadShots { prefix, seen: Default::default(), count: 0 });
            for item in list.split(',').map(str::trim).filter(|i| !i.is_empty()) {
                let Some((t, v)) = item.split_once(':') else { continue };
                match (t.parse::<f64>(), parse(v)) {
                    (Ok(t), Some(verb)) if t.is_finite() => s.steps.push((t, verb)),
                    _ if matches!(v.split(':').next(), Some("frame" | "scene-view")) => {
                        // Never label a capture with the wrong time or camera after a typo.
                        s.steps.push((0.0, Verb::InvalidCapture(item.to_owned())));
                    }
                    _ => warn!("XIVSIM_CREATOR script: {item:?} is not understood"),
                }
            }
            s.steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        s
    }

    fn capture_load_shot(&mut self, commands: &mut Commands, cr: &Cr, pv: &Pv, backdrop: &Backdrop, now: f64) {
        const LIMIT: usize = 16;
        let Some(shots) = self.load_shots.as_mut().filter(|shots| shots.count < LIMIT) else { return };
        let snapshots = [
            ("tables", Some(cr.tables_progress.snapshot())),
            ("character", Some(pv.progress.snapshot())),
            ("decor", backdrop.progress(&cr.studio)),
        ];
        let mut new_stage = false;
        for (source, snapshot) in &snapshots {
            if let Some(snapshot) = snapshot {
                new_stage |= shots.seen.insert((*source, snapshot.step.key().to_owned()));
            }
        }
        if !new_stage {
            return;
        }
        shots.count += 1;
        let mut path = shots.prefix.clone();
        path.push(format!("-{:02}.png", shots.count));
        let path = std::path::PathBuf::from(path);
        let states = snapshots.iter().map(|(source, snapshot)| match snapshot {
            Some(snapshot) => format!("{source}={}:{}/{}", snapshot.step.key(), snapshot.done, snapshot.total),
            None => format!("{source}=idle"),
        }).collect::<Vec<_>>().join(" ");
        info!(
            "XIVSIM_CREATOR_LOAD_SHOT {:?} real_t={now:.3} {states} tables_ready={} camera={} decor_settled={}",
            path, cr.stage == Stage::Ready, pv.has_camera(), backdrop.settled(cr.studio)
        );
        use bevy::render::view::screenshot::{save_to_disk, Screenshot};
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, commands: &mut Commands, cr: &mut Cr, pv: &mut Pv, mut backdrop: ResMut<Backdrop>, tr: &Tr, s: &mut UiSettings, dirty: &mut Dirty, now: f64) {
        // the capture of a `shot` verb: once the preview settled, a moment for the frame to be drawn
        if let Some(at) = self.shot_at {
            if now < at {
                self.capture_load_shot(commands, cr, pv, &backdrop, now);
                return;
            }
            self.shot_at = None;
        }
        while let Some((t, verb)) = self.steps.get(self.next) {
            if *t > now {
                break;
            }
            let ready = cr.stage == Stage::Ready;
            // everything but the folder step waits for the tables
            if !ready && !matches!(verb, Verb::Act(Act::Dir(_)) | Verb::Act(Act::Overlay(_)) | Verb::Exit | Verb::Shot(_) | Verb::InvalidCapture(_)) {
                break;
            }
            match verb {
                Verb::Act(a) => cr.apply(a.clone(), tr, s, dirty, now),
                Verb::JobOutfit => cr.apply(Act::Outfit(Some(Outfit::Job(cr.job))), tr, s, dirty, now),
                Verb::Select(name) => {
                    let id = cr.lib.as_ref().and_then(|l| l.find_by_name(name).map(str::to_string));
                    match id {
                        Some(id) => cr.apply(Act::Select(id), tr, s, dirty, now),
                        None => warn!("XIVSIM_CREATOR script: no appearance named {name:?}"),
                    }
                }
                Verb::Item(slot, text) => {
                    let found = cr.data.as_ref().and_then(|d| d.wardrobe.find(*slot, text, d.language, true).first().map(|i| i.id));
                    match found {
                        Some(id) => cr.apply(Act::Item(*slot, Some(id)), tr, s, dirty, now),
                        None => warn!("XIVSIM_CREATOR script: no item matches {text:?}"),
                    }
                }
                Verb::Chooser(slot, text) => {
                    cr.apply(Act::Open(Modal::Chooser(*slot)), tr, s, dirty, now);
                    cr.chooser.search = text.clone();
                    cr.search(*slot);
                }
                // the camera exists once the first character is on the screen
                Verb::Orbit(_) | Verb::Pitch(_) | Verb::Zoom(_) | Verb::Aim(_) if ready && cr.sel.is_some() && !pv.has_camera() => break,
                Verb::Orbit(d) => pv.nudge(*d, 0.0, 1.0),
                Verb::Pitch(d) => pv.nudge(0.0, *d, 1.0),
                Verb::Zoom(f) => pv.nudge(0.0, 0.0, *f),
                Verb::Aim(f) => pv.aim(*f),
                Verb::SceneView(view) => pv.scene_view = *view,
                Verb::InvalidCapture(item) => {
                    error!("XIVSIM_CREATOR invalid capture step {item:?}");
                    commands.write_message(AppExit::error());
                    return;
                }
                Verb::Frame(frame) => {
                    if cr.sel.is_some() && !backdrop.settled(cr.studio) {
                        break;
                    }
                    if let Err(why) = backdrop.advance_capture(cr.studio, *frame) {
                        error!("XIVSIM_CREATOR cannot capture frame {frame}: {why}");
                        commands.write_message(AppExit::error());
                        return;
                    }
                }
                Verb::Leave => cr.leave = true,
                Verb::Notice(key) => cr.say(key, &[("why", "x".repeat(60))]),
                Verb::Shot(path) => {
                    // Wait for the requested character and scenery.
                    if ready && cr.sel.is_some() && (!pv.settled(cr.rev) || !backdrop.settled(cr.studio)) {
                        self.settled_since = None;
                        break;
                    }
                    // On the first load the skinned material may finish compiling
                    // a few frames after the scene's post and VFX pipelines.
                    let wait = if self.captured { 0.6 } else { 1.65 };
                    if now - *self.settled_since.get_or_insert(now) < wait {
                        break;
                    }
                    self.settled_since = None;
                    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
                    info!("XIVSIM_SHOT {path}");
                    self.captured = true;
                    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path.clone()));
                    self.next += 1;
                    self.shot_at = Some(now + 1.0);
                    return;
                }
                Verb::Exit => {
                    commands.write_message(AppExit::Success);
                }
            }
            self.next += 1;
        }
        self.capture_load_shot(commands, cr, pv, &backdrop, now);
        if self.exit_after.is_some_and(|t| now >= t) {
            commands.write_message(AppExit::Success);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_view_accepts_level_points_and_can_return_to_the_avatar() {
        let Some(Verb::SceneView(Some(view))) = parse("scene-view:-1/2/3:1/2/3") else { panic!() };
        assert_eq!(view.translation, Vec3::new(-1., 2., 3.));
        assert!(view.forward().as_vec3().abs_diff_eq(Vec3::X, 1e-5));
        assert!(matches!(parse("scene-view:auto"), Some(Verb::SceneView(None))));
        for bad in ["0/0/0:0/0/0", "0/0/0:0/2/0", "NaN/0/0:1/2/3", "0/0:1/2/3", "0/0/0:1/2/3/4"] {
            assert!(parse(&format!("scene-view:{bad}")).is_none());
        }
        assert!(matches!(parse("frame:35"), Some(Verb::Frame(35))));
        assert!(parse("frame:-1").is_none());
    }
}
