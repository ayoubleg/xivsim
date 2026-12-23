//! Studio controls. The FFXIV thumbnails are cropped from the player's local benchmark or game.

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use xivsim_xivformats::tex::TexFile;
use xivsim_xivformats::uld::{Part, Uld};
use xivsim_xivformats::wardrobe::presets::Outfit;
use xivsim_xivformats::GameSource;

use super::view::{Ctl, LAYER, OUTFITS, SCENES};
use super::Cr;
use crate::ui::kit::text::{Style, Tr};
use crate::ui::kit::{Focusable, Hit, Interact, Kit, Tooltip};

const ULD: &str = "ui/uld/charamake_bgselector.uld";
const PART_LIST: u32 = 3;
const THUMBNAILS: [u32; 5] = [26, 27, 28, 29, 30];
const HALO: u32 = 16;
const CLOCK: u32 = 32;

// The bounding box of the five component 1009 instances and the component 1006 clock.
// Coordinates begin at the top of the thumbnail row (widget node 9, y = 26).
const ROW_WIDTH: f32 = 342.0;
const ROW_HEIGHT: f32 = 68.0;
const STEP: f32 = 60.0;

pub(super) struct StudioAtlas {
    image: Image,
    thumbnails: [Rect; 5],
    halo: Rect,
    clock: Rect,
}

fn region(part: &Part, scale: u16) -> Rect {
    let scale = f32::from(scale);
    let x = f32::from(part.u) * scale;
    let y = f32::from(part.v) * scale;
    Rect::new(x, y, x + f32::from(part.w) * scale, y + f32::from(part.h) * scale)
}

impl StudioAtlas {
    pub(super) fn load(source: &impl GameSource) -> Option<Self> {
        let uld = Uld::load(source, ULD).ok()?;
        let [Some(aether), Some(coast), Some(forest), Some(desert), Some(house)] = THUMBNAILS.map(|id| uld.part(PART_LIST, id)) else { return None };
        let thumbnails = [aether, coast, forest, desert, house];
        let halo = uld.part(PART_LIST, HALO)?;
        let clock = uld.part(PART_LIST, CLOCK)?;
        let asset = uld.asset(aether.asset_id)?;

        // Verify the benchmark layout before assigning scene IDs to the parts of a local installation.
        for (i, thumb) in thumbnails.iter().enumerate() {
            if thumb.asset_id != asset.id || (thumb.u, thumb.v, thumb.w, thumb.h) != (36 + 56 * i as u16, 288, 56, 56) {
                return None;
            }
        }
        if halo.asset_id != asset.id || (halo.u, halo.v, halo.w, halo.h) != (224, 160, 68, 68)
            || clock.asset_id != asset.id || (clock.u, clock.v, clock.w, clock.h) != (0, 288, 36, 36)
        {
            return None;
        }

        let path = asset.path.to_ascii_lowercase();
        let hr = format!("{}_hr1.tex", path.strip_suffix(".tex")?);
        for (path, scale) in [(hr.as_str(), 2), (path.as_str(), 1)] {
            let Ok(tex) = TexFile::load(source, path) else { continue };
            let thumbnails = thumbnails.map(|part| region(part, scale));
            let halo = region(halo, scale);
            let clock = region(clock, scale);
            let width = tex.width();
            let height = tex.height();
            if thumbnails.iter().chain([&halo, &clock]).any(|r| r.max.x > width as f32 || r.max.y > height as f32) {
                continue;
            }
            let Ok(rgba) = tex.decode_rgba8(0) else { continue };
            let mut image = Image::new(
                Extent3d { width, height, depth_or_array_layers: 1 }, TextureDimension::D2, rgba,
                TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD,
            );
            image.sampler = ImageSampler::linear();
            return Some(Self { image, thumbnails, halo, clock });
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioChoice {
    Scene(u8),
    Lighting,
    Pose(bool),
    Outfit(usize),
}

#[derive(Component)]
pub(super) enum StudioDisplay {
    Lighting,
    Halo(u8),
    PoseDot(bool),
    OutfitDot(usize),
}

#[derive(Component)]
pub(super) struct StudioClock;

pub(super) fn lighting_keys(scene: u8) -> [&'static str; 2] {
    if scene == 1 {
        ["ui-creator-studio-lighting-1", "ui-creator-studio-lighting-2"]
    } else {
        ["ui-creator-studio-day", "ui-creator-studio-night"]
    }
}

pub(super) fn outfit_index(outfit: Option<Outfit>) -> usize {
    match outfit {
        None => 0,
        Some(Outfit::Racial) => 1,
        Some(Outfit::Job(_)) => 2,
        Some(Outfit::Underwear) => 3,
    }
}

fn row_box(x: f32, y: f32, width: f32, height: f32) -> Node {
    Node {
        position_type: PositionType::Absolute, left: percent(x * 100.0 / ROW_WIDTH), top: percent(y * 100.0 / ROW_HEIGHT),
        width: percent(width * 100.0 / ROW_WIDTH), height: percent(height * 100.0 / ROW_HEIGHT), ..default()
    }
}

fn sprite(kit: &mut Kit, parent: Entity, image: &Handle<Image>, rect: Rect, layout: Node) -> Entity {
    let mut node = ImageNode::new(image.clone());
    node.rect = Some(rect);
    kit.commands.spawn((node, layout, ChildOf(parent))).id()
}

fn target(kit: &mut Kit, entity: Entity, choice: StudioChoice) {
    kit.commands.entity(entity).insert((Hit, Focusable { layer: LAYER }, Interact::default(), Ctl::StudioChoice(choice)));
}

/// Returns false when this installation cannot supply the benchmark atlas.
pub(super) fn scenes(kit: &mut Kit, list: Entity, cr: &mut Cr, images: &mut Assets<Image>, tr: &Tr) -> bool {
    let Some(data) = cr.data.clone() else { return false };
    let Some(atlas) = data.studio_atlas.as_ref() else { return false };
    let image = cr.studio_atlas_image.get_or_insert_with(|| images.add(atlas.image.clone()));
    let row = kit.node(list, Node {
        width: px(ROW_WIDTH), max_width: percent(100), aspect_ratio: Some(ROW_WIDTH / ROW_HEIGHT),
        align_self: AlignSelf::Center, flex_shrink: 0.0, ..default()
    });
    for (i, ((id, key), thumbnail)) in SCENES.into_iter().zip(atlas.thumbnails).enumerate() {
        let x = STEP * i as f32;
        let halo = sprite(kit, row, image, atlas.halo, row_box(x, 0.0, 68.0, 68.0));
        kit.commands.entity(halo).insert(StudioDisplay::Halo(id));
        sprite(kit, row, image, thumbnail, row_box(x + 6.0, 6.0, 56.0, 56.0));
        let button = kit.node(row, row_box(x + 4.0, 7.0, 61.0, 54.0));
        target(kit, button, StudioChoice::Scene(id));
        kit.commands.entity(button).insert(Tooltip(tr.t(key)));
    }
    let clock = sprite(kit, row, image, atlas.clock, row_box(306.0, 1.0, 36.0, 36.0));
    kit.commands.entity(clock).insert(StudioDisplay::Lighting);
    let button = kit.node(row, row_box(310.0, 5.0, 28.0, 28.0));
    target(kit, button, StudioChoice::Lighting);
    kit.commands.entity(button).insert((Tooltip(String::new()), StudioDisplay::Lighting, StudioClock));
    true
}

/// The benchmark uses white letters with a cyan halo directly on the scene.
fn caption(kit: &mut Kit, parent: Entity, key: &str, title: Option<&Tr>) -> Entity {
    let header = title.is_some();
    let game = kit.theme.game.is_some();
    let ink = if game { Color::WHITE } else if header { kit.theme.accent } else { kit.theme.ink };
    let style = if header { Style::Label } else { Style::Small };
    let label = match title {
        Some(tr) => kit.text(parent, tr.t(key).to_uppercase(), style, ink),
        None => kit.label(parent, key, false, style, ink),
    };
    if game {
        kit.commands.entity(label).insert((crate::ui::kit::gameskin::LobbyGlow, crate::ui::kit::gameskin::GameFontSize(14)));
    }
    label
}

pub(super) fn heading(kit: &mut Kit, column: Entity, tr: &Tr, key: &str, centered: bool) {
    let head = caption(kit, column, key, Some(tr));
    if centered {
        kit.commands.entity(head).insert(Node { align_self: AlignSelf::Center, margin: UiRect::right(px(34)), ..default() });
    }
}

fn radio(kit: &mut Kit, list: Entity, label: &str, choice: StudioChoice, display: StudioDisplay) {
    let game = kit.theme.game.is_some();
    let button = kit.node(list, Node { align_items: AlignItems::Center, align_self: AlignSelf::Start, column_gap: px(5),
        min_height: px(20), padding: UiRect::right(px(4)), ..default() });
    target(kit, button, choice);
    let radius = if game { BorderRadius::MAX } else { BorderRadius::all(px(2)) };
    let circle = kit.node(button, Node {
        width: px(17), height: px(17), border: UiRect::all(px(1.7)), border_radius: radius,
        align_items: AlignItems::Center, justify_content: JustifyContent::Center, flex_shrink: 0.0, ..default()
    });
    let ink = if game { Color::WHITE } else { kit.theme.accent };
    kit.commands.entity(circle).insert(BorderColor::all(ink));
    if game {
        kit.commands.entity(circle).insert((
            BackgroundColor(Color::srgba(0., 0.44, 0.85, 0.38)),
            BoxShadow::new(Color::srgba(0., 0.64, 1., 0.94), px(0.), px(0.), px(1.), px(4.)),
        ));
    }
    kit.commands.spawn((
        Node { width: px(9), height: px(9), border_radius: radius, ..default() },
        BackgroundColor(ink), display, ChildOf(circle),
    ));
    caption(kit, button, label, None);
}

pub(super) fn pose_radios(kit: &mut Kit, list: Entity, tr: &Tr) {
    heading(kit, list, tr, "ui-creator-studio-pose", false);
    for (dynamic, key) in [(false, "ui-creator-studio-static"), (true, "ui-creator-studio-dynamic")] {
        radio(kit, list, key, StudioChoice::Pose(dynamic), StudioDisplay::PoseDot(dynamic));
    }
}

pub(super) fn outfit_radios(kit: &mut Kit, list: Entity, tr: &Tr) {
    heading(kit, list, tr, "ui-creator-studio-attire", false);
    // Keep the benchmark's three choices together. The simulator also lets
    // the player return to their saved gear without editing any slot.
    for i in [1, 2, 3, 0] {
        let label = if i == 2 { "ui-creator-studio-job" } else { OUTFITS[i] };
        radio(kit, list, label, StudioChoice::Outfit(i), StudioDisplay::OutfitDot(i));
    }
}

pub(super) fn sync(cr: Res<Cr>, tr: Res<Tr>, mut nodes: Query<(&StudioDisplay, &mut Node)>, mut clock: Query<&mut Tooltip, With<StudioClock>>) {
    let outfit = outfit_index(cr.outfit);
    for (control, mut node) in &mut nodes {
        let shown = match *control {
            StudioDisplay::Lighting => cr.studio.scene != 4,
            StudioDisplay::Halo(id) => cr.studio.scene == id,
            StudioDisplay::PoseDot(dynamic) => cr.studio.dynamic == dynamic,
            StudioDisplay::OutfitDot(i) => outfit == i,
        };
        let display = if shown { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    if let Ok(mut tooltip) = clock.single_mut() {
        let key = lighting_keys(cr.studio.scene)[usize::from(cr.studio.night)];
        let label = format!("{} · {}", tr.t("ui-creator-studio-lighting"), tr.t(key));
        if tooltip.0 != label {
            tooltip.0 = label;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn benchmark_atlas_order_preserves_scene_ids() {
        assert_eq!(SCENES.map(|(id, _)| id), [1, 5, 2, 3, 4]);
        assert_eq!(THUMBNAILS, [26, 27, 28, 29, 30]);
        let clock = Part { asset_id: 3, u: 0, v: 288, w: 36, h: 36 };
        assert_eq!(region(&clock, 2), Rect::new(0.0, 576.0, 72.0, 648.0));
    }
}
