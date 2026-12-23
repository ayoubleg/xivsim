//! Browser character editor. The dedicated archive worker owns the catalogs and resolves the look.
//! The browser receives the appearance, model index and the studio's small UI sprites. Local file paths stay in the worker.

use std::{cell::RefCell, sync::Arc};

use serde::Deserialize;
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;
use xivsim_xivformats::{
    appearance::Appearance,
    chara::{CharaFile, CharaGlasses},
    chara_dat::CharaDat,
    creator::{Catalog, Control, ControlKind, Creator, Field},
    excel::Language,
    items::ItemSheet,
    look_design::base64_encode,
    tex::TexFile,
    uld::Uld,
    wardrobe::presets::{Outfit, JOBS},
    wardrobe::{GearSlot, Wardrobe},
    GameSource,
};

use super::actors::chara::{self, GameDir};

struct Tables {
    dir: Arc<GameDir>,
    language: Language,
    creator: Creator,
    wardrobe: Option<Wardrobe>,
    items: Option<ItemSheet>,
    glasses: Option<Vec<(u32, String)>>,
    cache: chara::FileCache,
}

thread_local! {
    static TABLES: RefCell<Option<Tables>> = const { RefCell::new(None) };
}

#[derive(Deserialize)]
struct Request {
    op: String,
    lang: Option<String>,
    appearance: Option<String>,
    chara: Option<String>,
    dat: Option<Vec<u8>>,
    name: Option<String>,
    clan: Option<[u8; 3]>,
    #[serde(default)]
    edits: Vec<(usize, u8)>,
    slot: Option<usize>,
    search: Option<String>,
    item: Option<u32>,
    dyes: Option<[u8; 2]>,
    outfit: Option<String>,
    job: Option<u32>,
    show_job_weapon: Option<bool>,
    display: Option<DisplayEdit>,
}

#[derive(Deserialize)]
struct DisplayEdit {
    hat: Option<bool>,
    visor: Option<bool>,
    ears: Option<bool>,
    weapon: Option<bool>,
    glasses: Option<u32>,
}

#[wasm_bindgen]
pub fn web_creator(request: &str) -> Result<String, JsValue> {
    let req: Request =
        serde_json::from_str(request).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let dir = super::web_sqpack::creator_game().map_err(|e| JsValue::from_str(&e))?;
    if req.op == "studio-atlas" {
        return Ok(studio_atlas(dir.as_ref()).unwrap_or(Value::Null).to_string());
    }
    let language = match req.lang.as_deref() {
        Some("fr") => Language::French,
        Some("ja") => Language::Japanese,
        Some("de") => Language::German,
        _ => Language::English,
    };
    TABLES
        .with(|cell| -> Result<String, String> {
            let mut cached = cell.borrow_mut();
            if cached
                .as_ref()
                .is_none_or(|t| t.language != language || !Arc::ptr_eq(&dir, &t.dir))
            {
                let creator = Creator::load(dir.as_ref(), language).map_err(|e| e.to_string())?;
                *cached = Some(Tables {
                    dir,
                    language,
                    creator,
                    wardrobe: None,
                    items: None,
                    glasses: None,
                    cache: Default::default(),
                });
            }
            let tables = cached.as_mut().ok_or("missing creator tables")?;
            Ok(tables.edit(req)?.to_string())
        })
        .map_err(|e| JsValue::from_str(&e))
}

/// Layout-ordered crops from CharaMake_BgSelector's third part list. Keep the unneeded parts of the local atlas in the worker.
fn studio_atlas(source: &impl GameSource) -> Option<Value> {
    let uld = Uld::load(source, "ui/uld/charamake_bgselector.uld").ok()?;
    let expected = [
        (26, 36, 288, 56, 56), (27, 92, 288, 56, 56), (28, 148, 288, 56, 56),
        (29, 204, 288, 56, 56), (30, 260, 288, 56, 56), (16, 224, 160, 68, 68), (32, 0, 288, 36, 36),
    ];
    let asset = uld.asset(uld.part(3, 26)?.asset_id)?;
    for (id, x, y, w, h) in expected {
        let part = uld.part(3, id)?;
        if (part.asset_id, part.u, part.v, part.w, part.h) != (asset.id, x, y, w, h) {
            return None;
        }
    }
    let path = asset.path.to_ascii_lowercase();
    let hr = format!("{}_hr1.tex", path.strip_suffix(".tex")?);
    for (path, scale) in [(hr.as_str(), 2), (path.as_str(), 1)] {
        let Ok(tex) = TexFile::load(source, path) else { continue };
        let width = tex.width() as usize;
        let height = tex.height() as usize;
        let crops = expected.map(|(_, x, y, w, h)| [x, y, w, h].map(|n| usize::from(n) * scale));
        if crops.iter().any(|&[x, y, w, h]| x + w > width || y + h > height) {
            continue;
        }
        let Ok(rgba) = tex.decode_rgba8(0) else { continue };
        let sprites = crops.map(|[x, y, w, h]| {
            let mut crop = Vec::with_capacity(w * h * 4);
            for y in y..y+h {
                let row = (y * width + x) * 4;
                crop.extend_from_slice(&rgba[row..row + w * 4]);
            }
            base64_encode(&crop)
        });
        return Some(json!({"scale": scale, "sprites": sprites}));
    }
    None
}

fn choices<'a>(cat: &'a Catalog, c: &'a Control) -> &'a [xivsim_xivformats::creator::Choice] {
    if c.field == Field::Hairstyle {
        &cat.hairstyles
    } else {
        &c.choices
    }
}

// Regular controls keep their indexes in the sheet. Extras use these fixed IDs even when other extras are absent.
const EXTRA_ID: usize = 0x10000;
const EXTRA_FIELDS: [Field; 5] = [
    Field::Highlights,
    Field::HighlightsColor,
    Field::Lipstick,
    Field::FacePaintReversed,
    Field::LegacyTattoo,
];

fn drawn(cat: &Catalog, field: Field) -> bool {
    !matches!(field, Field::Other(_) | Field::EyeColorLeft) && field.drawn(cat.race)
}

fn apply_color(cat: &Catalog, a: &mut Appearance, field: Field, value: u8) -> Result<(), String> {
    let swatch = cat
        .palette_of(field)
        .and_then(|p| p.swatches.iter().find(|s| s.index == value))
        .ok_or("invalid color")?;
    // Drop the corresponding direct override from .chara imports when selecting a palette entry.
    if let Some(colors) = &mut a.direct_colors {
        match field {
            Field::SkinColor => colors.skin = None,
            Field::LipColor => colors.lip = None,
            Field::HairColor => colors.hair = None,
            Field::HighlightsColor => colors.highlight = None,
            Field::FeatureColor => colors.feature = None,
            Field::FacePaintColor => colors.paint = None,
            Field::EyeColor => {
                colors.eye_right = None;
                colors.eye_left = None;
            }
            _ => {}
        }
    }
    if cat.is_extended() && a.customize.byte(26) != 0 && field.rgb_bytes().is_some() {
        cat.rgb_write(&mut a.customize, field, swatch.rgb);
        if field == Field::EyeColor {
            cat.rgb_write(&mut a.customize, Field::EyeColorLeft, swatch.rgb);
        }
    } else {
        cat.apply_field(&mut a.customize, field, value);
    }
    Ok(())
}

fn apply_field(cat: &Catalog, a: &mut Appearance, id: usize, value: u8) -> Result<(), String> {
    if let Some(extra_id) = id.checked_sub(EXTRA_ID) {
        let &field = EXTRA_FIELDS.get(extra_id).ok_or("invalid extra menu")?;
        let extra = (0..cat.controls.len()).filter(|&i| drawn(cat, cat.controls[i].field))
            .flat_map(|i| cat.extras_after(i)).find(|e| e.field == field)
            .ok_or("unsupported extra menu")?;
        if extra.palette.is_some() {
            return apply_color(cat, a, field, value);
        }
        if value > 1 {
            return Err("invalid extra menu value".into());
        }
        cat.apply_field(&mut a.customize, field, value);
        return Ok(());
    }
    let c = cat.controls.get(id).ok_or("invalid menu")?;
    if !drawn(cat, c.field) {
        return Err("unsupported menu".into());
    }
    let allowed = match c.kind {
        ControlKind::List | ControlKind::Pictures => {
            choices(cat, c).iter().any(|v| v.value == value)
        }
        ControlKind::Slider | ControlKind::Flags => value <= c.bounds().1,
        ControlKind::Palette => return apply_color(cat, a, c.field, value),
    };
    if !allowed {
        return Err("invalid menu value".into());
    }
    cat.apply_field(&mut a.customize, c.field, value);
    Ok(())
}

fn menu_colors(cat: &Catalog, a: &Appearance, field: Field, value: &mut u8) -> Option<Vec<(u8, [u8; 3])>> {
    let palette = cat.palette_of(field)?;
    if cat.is_extended() {
        if let Some(rgb) = cat.rgb_read(&a.customize, field) {
            if let Some(swatch) = palette.swatches.iter().find(|s| s.rgb == rgb) {
                *value = swatch.index;
            }
        }
    }
    Some(palette.swatches.iter().map(|s| (s.index, s.rgb)).collect())
}

fn menus(cat: &Catalog, a: &Appearance) -> Vec<Value> {
    cat.controls
        .iter()
        .enumerate()
        .filter_map(|(id, c)| {
            if !drawn(cat, c.field) {
                return None;
            }
            let mut value = cat.shown(&a.customize, c.field);
            let options: Vec<u8> = choices(cat, c).iter().map(|ch| ch.value).collect();
            let colors = menu_colors(cat, a, c.field, &mut value);
            let label = if c.label.is_empty() {
                format!("{:?}", c.field)
            } else {
                c.label.clone()
            };
            let extras: Vec<_> = cat.extras_after(id).filter_map(|extra| {
                let i = EXTRA_FIELDS.iter().position(|&f| f == extra.field)?;
                let mut value = cat.shown(&a.customize, extra.field);
                let colors = menu_colors(cat, a, extra.field, &mut value);
                let kind = if extra.palette.is_some() { "Palette" } else { "Toggle" };
                Some(json!({"id":EXTRA_ID + i, "field":format!("{:?}", extra.field),
                    "kind":kind, "value":value, "colors":colors}))
            }).collect();
            Some(json!({"id":id, "field":format!("{:?}", c.field), "label":label,
                "kind":format!("{:?}", c.kind), "value":value, "max":c.bounds().1,
                "options":options, "colors":colors, "extras":extras}))
        })
        .collect()
}

impl Tables {
    fn edit(&mut self, req: Request) -> Result<Value, String> {
        let mut a = if let Some(dat) = &req.dat {
            Appearance::from_dat(&CharaDat::parse(dat).map_err(|e| e.to_string())?, "FFXIV")
        } else if let Some(text) = &req.chara {
            Appearance::from_chara(&CharaFile::parse(text).map_err(|e| e.to_string())?, "FFXIV")
        } else if let Some(text) = &req.appearance {
            Appearance::parse(text).map_err(|e| e.to_string())?
        } else {
            Appearance::new("FFXIV", 1, 1, 0)
        };
        if let Some(name) = &req.name {
            a.name = name.trim().chars().take(64).collect();
        }
        let c = &a.customize;
        let clan = req.clan.unwrap_or([c.race, c.tribe, c.gender]);
        let cat = self
            .creator
            .catalog(clan[0], clan[1], clan[2])
            .ok_or("unknown character clan")?;
        if req.clan.is_some()
            || (req.appearance.is_none() && req.dat.is_none() && req.chara.is_none())
        {
            a.customize = cat.default_customize();
            a.direct_colors = None;
        }
        for &(id, v) in &req.edits {
            apply_field(&cat, &mut a, id, v)?;
        }
        match req.op.as_str() {
            "preview" => {
                let outfit = match req.outfit.as_deref().unwrap_or("custom") {
                    "custom" => None,
                    "racial" => Some(Outfit::Racial),
                    "job" => Some(Outfit::Job(req.job.ok_or("missing job")?)),
                    "underwear" => Some(Outfit::Underwear),
                    _ => return Err("unknown preview outfit".into()),
                };
                if let Some(outfit) = outfit {
                    if self.items.is_none() {
                        self.items = Some(ItemSheet::load(self.dir.as_ref(), Language::English).map_err(|e| e.to_string())?);
                    }
                    let items = self.items.as_ref().ok_or("missing item sheet")?;
                    super::studio::dress(&mut a, outfit, items, req.show_job_weapon.unwrap_or(true))
                        .ok_or("outfit unavailable")?;
                }
                let kept = chara::Kept { cache: &self.cache, creator: &self.creator };
                let (index, _, _) = chara::load_appearance_kept(self.dir.clone(), &a, kept)?;
                Ok(json!({"index":index.root_text()}))
            }
            "apply" => {
                let (index, _, _) = chara::load_appearance_in(self.dir.clone(), &a)?;
                Ok(json!({"index":index.root_text(), "appearance":a.to_text()}))
            }
            "export" => Ok(json!({"appearance":a.to_text()})),
            "gear" => self.gear(&req, &mut a),
            "gear-display" => {
                let change = req.display.as_ref().ok_or("missing display edit")?;
                let display = self.display(&mut a, Some(change))?;
                Ok(json!({"appearance":a.to_text(), "display":display}))
            }
            "open" => {
                let clans: Vec<_> = self
                    .creator
                    .clans()
                    .iter()
                    .map(|c| {
                        let race = self
                            .creator
                            .race_name(c.race, c.gender)
                            .unwrap_or_else(|| c.race.to_string());
                        let tribe = self
                            .creator
                            .tribe_name(c.tribe, c.gender)
                            .unwrap_or_else(|| c.tribe.to_string());
                        json!([
                            [c.race, c.tribe, c.gender],
                            format!("{race} · {tribe} {}", if c.gender == 0 { "♂" } else { "♀" })
                        ])
                    })
                    .collect();
                let display = self.display(&mut a, None)?;
                Ok(json!({"clans":clans, "jobs":JOBS, "clan":clan, "menus":menus(&cat, &a),
                    "name":a.name, "appearance":a.to_text(), "display":display}))
            }
            _ => Err("unknown creator operation".into()),
        }
    }

    fn display(&mut self, a: &mut Appearance, change: Option<&DisplayEdit>) -> Result<Value, String> {
        let rows = self.glasses.get_or_insert_with(|| super::studio::read_glasses(self.dir.as_ref(), self.language));
        let viera = a.customize.race == 8;
        if let Some(change) = change {
            if change.ears.is_some() && !viera {
                return Err("this race has no Viera ears setting".into());
            }
            if let Some(row) = change.glasses {
                if row != 0 && !rows.iter().any(|(id, _)| *id == row) {
                    return Err("unknown glasses".into());
                }
                a.extras.glasses = (row != 0).then_some(CharaGlasses { row, set: 0, variant: 0 });
            }
            a.extras.hat_visible = change.hat.or(a.extras.hat_visible);
            a.extras.visor_toggled = change.visor.or(a.extras.visor_toggled);
            a.extras.viera_ears_visible = change.ears.or(a.extras.viera_ears_visible);
            a.extras.weapon_visible = change.weapon.or(a.extras.weapon_visible);
        }
        let glasses = (!rows.is_empty()).then(|| json!({
            "options":rows,
            "row":a.extras.glasses.map_or(0, |g| g.row),
            "set":a.extras.glasses.map_or(0, |g| g.set),
        }));
        Ok(json!({
            "hat":a.extras.hat_visible != Some(false),
            "visor":a.extras.visor_toggled == Some(true),
            "ears":viera.then_some(a.extras.viera_ears_visible != Some(false)),
            "weapon":a.extras.weapon_visible != Some(false),
            "glasses":glasses,
        }))
    }

    fn gear(&mut self, req: &Request, a: &mut Appearance) -> Result<Value, String> {
        let slot = *GearSlot::ALL
            .get(req.slot.ok_or("missing slot")?)
            .ok_or("invalid slot")?;
        if self.wardrobe.is_none() {
            self.wardrobe = Some(Wardrobe::load(self.dir.as_ref()).map_err(|e| e.to_string())?);
        }
        let w = self.wardrobe.as_ref().ok_or("missing wardrobe")?;
        let current = |a: &Appearance| {
            match slot {
                GearSlot::Piece(s) => a.piece(s).map(|p| (p.item, p.dye, p.dye2)),
                GearSlot::MainHand => a.main_hand.as_ref().map(|p| (p.item, p.dye, p.dye2)),
                GearSlot::OffHand => a.off_hand.as_ref().map(|p| (p.item, p.dye, p.dye2)),
            }
            .unwrap_or_default()
        };
        let (_, d1, d2) = current(a);
        if let Some(id) = req.item {
            let item = if id == 0 {
                None
            } else {
                Some(
                    w.items(slot)
                        .find(|i| i.id == id)
                        .ok_or("item does not match this slot")?,
                )
            };
            match slot {
                GearSlot::Piece(s) => a.set_piece(s, item.map(|i| i.piece(d1, d2))),
                GearSlot::MainHand => {
                    a.main_hand = item.map(|i| {
                        let (main, other) = i.weapons(slot, d1, d2);
                        if other.is_some() || i.two_handed {
                            a.off_hand = other;
                        }
                        main
                    });
                }
                GearSlot::OffHand => a.off_hand = item.map(|i| i.weapons(slot, d1, d2).0),
            }
        }
        if let Some([one, two]) = req.dyes {
            if [one, two].iter().any(|&v| v != 0 && w.dye(v).is_none()) {
                return Err("unknown dye".into());
            }
            match slot {
                GearSlot::Piece(s) => a.set_dyes(s, one, two),
                GearSlot::MainHand | GearSlot::OffHand => {
                    let hand = if slot == GearSlot::MainHand {
                        &mut a.main_hand
                    } else {
                        &mut a.off_hand
                    };
                    if let Some(p) = hand {
                        (p.dye, p.dye2) = (one, two);
                    }
                }
            }
        }
        let (id, one, two) = current(a);
        let search = req.search.as_deref().unwrap_or("").trim();
        let items: Vec<_> = w
            .find(slot, search, self.language, true)
            .into_iter()
            .take(100)
            .map(|i| (i.id, i.name(self.language)))
            .collect();
        let dyes: Vec<_> = w
            .dyes()
            .iter()
            .map(|d| (d.id, d.name(self.language)))
            .collect();
        Ok(
            json!({"appearance":a.to_text(), "items":items, "dyes":dyes, "selected":id,
            "itemName":w.get(id).map(|i| i.name(self.language)), "one":one, "two":two}),
        )
    }
}
