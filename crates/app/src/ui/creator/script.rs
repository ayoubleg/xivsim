//! Capture aid: `--creator-do "<s>:<verb>[:<arg>[:<arg>]],..."` drives the creator by the actions its buttons run ([`Act`]), at real
//! seconds since the start of the process; nothing here touches the mouse or the keyboard. `--exit-after <s>` ends the run.
//!
//! Verbs: `dir:<path>`, `tab:body|gear|weapons`, `new`, `dup`, `rename:<name>`, `delete`, `use`, `none`, `select:<name>`, `dat:<n>`, `chara:<file>`,
//! `design:<file>`, `race:<n>`, `clan:<n>`, `gender:<0|1>`, `field:<name>:<value>`, `item:<slot>:<text>`, `noitem:<slot>`, `dye:<slot>:<0|1>:<id>`,
//! `open:import|rename|delete`, `chooser:<slot>[:<text>]`, `swatches:<field>`, `close`, `orbit:<degrees>`, `zoom:<factor>`, `leave`,
//! `overlay:<path>` (the benchmark folder text, read by the next `dir`), `hat|weapon|visor|ears:<0|1>`, `glasses:<row>` (0 = none),
//! `eyes:same|apart`, `rgb:<skin|hair|highlights|eye|lefteye>:<RRGGBB>` (8.0 source), `swatches:<field>` opens the colour window, `skin:<folder>` (import a converted skin), `pictures:<field>` the thumbnail grid (face, hairstyle, tail, paint), `field:features|lefteye|paintrev:<value>` (more `field` names),
//! `shot:<file>` (waits for the preview to settle), `exit`.

use bevy::prelude::*;
use xivsim_xivformats::chara::CharaSlot;
use xivsim_xivformats::creator::Field;
use xivsim_xivformats::wardrobe::GearSlot;

use super::preview::Pv;
use super::{Act, Cr, Modal, Show, Stage, Tab};
use crate::ui::kit::text::Tr;
use crate::ui::settings::{Dirty, UiSettings};

enum Verb {
    Act(Act),
    Select(String),
    /// the first item whose name holds the text
    Item(GearSlot, String),
    Chooser(GearSlot, String),
    Orbit(f32),
    Zoom(f32),
    Leave,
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
        _ => return None,
    })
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
            _ => Tab::Body,
        })),
        "overlay" => Verb::Act(Act::Overlay(format!("{a}{}{b}", if b.is_empty() { "" } else { ":" }))),
        "skin" => Verb::Act(Act::ImportSkin(format!("{a}{}{b}", if b.is_empty() { "" } else { ":" }))),
        "clip" => Verb::Act(Act::ImportDesignClipboard),
        "hat" =>Verb::Act(Act::Show(Show::Hat, num(a)? != 0)),
        "weapon" => Verb::Act(Act::Show(Show::Weapon, num(a)? != 0)),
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
        "zoom" => Verb::Zoom(a.parse().ok()?),
        "leave" => Verb::Leave,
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
            for item in list.split(',').map(str::trim).filter(|i| !i.is_empty()) {
                let Some((t, v)) = item.split_once(':') else { continue };
                match (t.parse::<f64>(), parse(v)) {
                    (Ok(t), Some(verb)) => s.steps.push((t, verb)),
                    _ => warn!("XIVSIM_CREATOR script: {item:?} is not understood"),
                }
            }
            s.steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        s
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, commands: &mut Commands, cr: &mut Cr, pv: &mut Pv, tr: &Tr, s: &mut UiSettings, dirty: &mut Dirty, now: f64) {
        // the capture of a `shot` verb: once the preview settled, a moment for the frame to be drawn
        if let Some(at) = self.shot_at {
            if now < at {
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
            if !ready && !matches!(verb, Verb::Act(Act::Dir(_)) | Verb::Act(Act::Overlay(_)) | Verb::Exit | Verb::Shot(_)) {
                break;
            }
            match verb {
                Verb::Act(a) => cr.apply(a.clone(), tr, s, dirty, now),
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
                Verb::Orbit(d) => pv.nudge(*d, 1.0),
                Verb::Zoom(f) => pv.nudge(0.0, *f),
                Verb::Leave => cr.leave = true,
                Verb::Shot(path) => {
                    // wait for the character the screen asks for
                    if ready && cr.sel.is_some() && !pv.settled(cr.rev) {
                        break;
                    }
                    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
                    info!("XIVSIM_SHOT {path}");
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
        if self.exit_after.is_some_and(|t| now >= t) {
            commands.write_message(AppExit::Success);
        }
    }
}
