//! The creator's screen: the appearance list at the left, the 3D preview in the middle (its rectangle only; `preview.rs` draws in it),
//! the settings by tabs at the right, and the windows (import, rename, delete, item search, swatches).
//!
//! The screen is built by regions (`rebuild_*` flags of [`Cr`]): a change of structure (another clan, another tab, a window) builds
//! its region again; a change of value only copies the values into the controls that exist ([`sync`]). Long lists are never nodes:
//! the items of a slot are searched by text and shown a page at a time, the swatches are one grid of 256 and the choices of a menu
//! live in the kit's drop-down list.

use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;
use xivsim_sim_core::TextArg;
use xivsim_xivformats::creator::{Catalog, Choice, Control, ControlKind, Field};
use xivsim_xivformats::wardrobe::presets::{Outfit, JOBS};
use xivsim_xivformats::wardrobe::GearSlot;

use super::preview::Pv;
use super::selectors::{self, StudioChoice, StudioDisplay};
use super::{Act, Cr, Modal, Show, Stage, Tab, GEAR, PAGE, VIERA};
use crate::shell::{Goto, Next, Screen};
use crate::ui::kit::dropdown::SelectorParts;
use crate::ui::kit::field::TextField;
use crate::ui::kit::input::{Device, KeyboardOwner};
use crate::ui::kit::plate::Look;
use crate::ui::kit::slider::{Checkbox, Slider};
use crate::ui::kit::text::{Style, Tr};
use crate::ui::kit::widgets::{Selected, Title};
use crate::ui::picker::Kind;
use crate::ui::kit::{self, Activate, CheckMsg, Choices, Focus, Focusable, Hint, Hints, Hit, Interact, Kit, NavMsg, PickMsg, SliderMsg, StepMsg};
use crate::ui::settings::{Dirty, UiSettings};

/// Focus layer of the page and of the windows above it.
pub(super) const LAYER: u8 = 0;
const MODAL: u8 = 30;
const SEL_W: f32 = 230.0;
const PORTRAIT_SIZE: f32 = 32.0;
const PREVIEW_PAD: f32 = 3.0;
pub(super) const SCENES: [(u8, &str); 5] = [
    (1, "ui-creator-studio-ether"),
    (5, "ui-creator-studio-coast"),
    (2, "ui-creator-studio-forest"),
    (3, "ui-creator-studio-desert"),
    (4, "ui-creator-studio-house"),
];
pub(super) const OUTFITS: [&str; 4] = ["ui-creator-studio-custom", "ui-creator-studio-racial", "ui-creator-studio-job-outfit", "ui-creator-studio-underwear"];

/// What a control of the screen stands for.
#[derive(Component, Clone, Debug, PartialEq)]
pub enum Ctl {
    Leave,
    ChangeDir,
    DirGo,
    New,
    Import,
    Rename,
    Duplicate,
    Delete,
    UseThis,
    UseNone,
    Pick(String),
    Tab(Tab),
    TogglePanels,
    Scene,
    Lighting,
    StaticPose,
    Outfit,
    PreviewJob,
    StudioChoice(StudioChoice),
    Race,
    Clan,
    Gender,
    /// a menu of the catalog (list, pictures or palette): a selector
    Field(Field),
    Slide(Field),
    /// one channel (0 red, 1 green, 2 blue) of the free colour of a field (8.0 source)
    Chan(Field, u8),
    /// option `n` (0 first) of a flag menu: the field (its bits of the face-option byte) and the option's place in it
    Flag(Field, u8),
    Switch(Field),
    /// a display switch of the character (hat, weapon, visor, Viera ears)
    Display(Show),
    PreviewWeapon,
    /// "both eyes the same"
    EyesSame,
    /// the glasses selector
    Glasses,
    /// the class selector of a converted skin
    Class,
    Swatch(Field),
    /// the thumbnail button of a picture menu (opens the grid)
    Pictures(Field),
    /// a thumbnail of the grid: the value it writes
    PicPick(Field, u8),
    Slot(GearSlot),
    SlotNone(GearSlot),
    Dye(GearSlot, usize),
    Close,
    RenameOk,
    DeleteOk,
    DatRow(u32),
    ImportChara,
    ImportClip,
    ImportFile,
    ImportSkin,
    Result(u32),
    ResultNone,
    PagePrev,
    PageNext,
    SwatchPick(Field, u8),
}

/// The text fields of the screen.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Fld {
    Dir,
    Overlay,
    Name,
    Chara,
    Design,
    /// the output folder of a converted skin
    SkinDir,
    Search,
    /// the hexadecimal colour of the colour window
    Hex,
}

/// The `#RRGGBB` text of the colour of a field.
#[derive(Component, Clone, Copy)]
struct HexText(Field);

/// Side of a thumbnail (px).
const TILE: f32 = 56.0;

/// Where a thumbnail's picture comes from.
#[derive(Clone, Copy)]
enum PicSrc {
    /// a game icon id
    Icon(u32),
    /// the icon of the current choice of a menu
    Current(Field),
}

/// A node that shows a game icon, read on demand from the player's game files ([`crate::ui::icons::GameIcons`]); the image child is
/// added once the file is read (nothing is drawn when the game has none).
#[derive(Component)]
struct Pic {
    src: PicSrc,
    /// the icon id the child shows
    drawn: u32,
    child: Option<Entity>,
}

/// The choices a picture menu lists (the barber's list for the hairstyle).
fn choices_of<'a>(cat: &'a Catalog, c: &'a Control) -> &'a [Choice] {
    if c.field == Field::Hairstyle {
        &cat.hairstyles
    } else {
        &c.choices
    }
}

/// The game gives pictures for some of this menu's choices.
fn has_icons(cat: &Catalog, c: &Control) -> bool {
    matches!(c.kind, ControlKind::List | ControlKind::Pictures) && choices_of(cat, c).iter().any(|ch| ch.icon != 0)
}

fn hex_char(c: char) -> bool {
    c.is_ascii_hexdigit() || c == '#'
}

fn hex_of(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// `RRGGBB` or `#RRGGBB`.
fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.strip_prefix('#').unwrap_or(s);
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

/// What a colour chip shows.
#[derive(Component, Clone, Copy)]
enum Chip {
    Field(Field),
    Dye(GearSlot, usize),
}

#[derive(Component)]
struct Page;
#[derive(Component)]
struct Left;
#[derive(Component)]
struct Right;
#[derive(Component)]
struct ControlStrip;
#[derive(Component)]
struct Results;
#[derive(Component)]
struct Pager;
#[derive(Component)]
struct ModalMark;
#[derive(Component)]
struct NoticeText;
#[derive(Component)]
struct TimeText;
#[derive(Component)]
struct ActiveText;
#[derive(Component)]
struct ErrorText;
#[derive(Component)]
struct LoadingText;

/// A scrolling area; `modal`: it is inside a window (the page's areas do not scroll while one is open).
#[derive(Component)]
struct Scroller {
    modal: bool,
}

pub fn setup(mut hints: ResMut<Hints>, mut owner: ResMut<KeyboardOwner>) {
    owner.menu_screen = true;
    owner.tab_targets = false;
    hints.0 = vec![Hint::Navigate, Hint::Step, Hint::Confirm, Hint::Back];
}

pub fn install_systems(app: &mut App) {
    let on = |s: Res<Screen>| *s == Screen::Creator;
    app.add_systems(
        Update,
        (pump, react, script_step, build_page, build_left, build_right, build_modal, build_results, search_text, hex_text, sync, selectors::sync, texts, wheel, follow_focus, log_focus).chain().run_if(on),
    );
    app.add_systems(Update, (bind_icons, pictures, crate::ui::icons::drain_game).chain().run_if(on));
    app.add_systems(Update, super::loading::sync.after(texts).run_if(on));
}

// ---- small builders ----

fn plain(c: char) -> bool {
    !c.is_control()
}

fn n_text(tr: &Tr, n: impl ToString) -> String {
    tr.ta("ui-creator-n", vec![("n", TextArg::Raw(n.to_string()))])
}

fn scroll_node(grow: bool) -> Node {
    Node { flex_direction: FlexDirection::Column, row_gap: px(6), overflow: Overflow::scroll_y(), min_height: px(0), flex_shrink: 1.0, flex_grow: if grow { 1.0 } else { 0.0 }, flex_basis: if grow { px(0) } else { Val::Auto }, padding: UiRect::right(px(8)), ..default() }
}

fn scroller(kit: &mut Kit, parent: Entity, grow: bool, modal: bool) -> Entity {
    let e = kit.node(parent, scroll_node(grow));
    kit.commands.entity(e).insert((ScrollPosition::default(), RelativeCursorPosition::default(), Scroller { modal }));
    e
}

fn row_with(kit: &mut Kit, parent: Entity, text: &str) -> Entity {
    let r = kit.node(parent, Node { column_gap: px(12), row_gap: px(4), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default() });
    let ink = kit.theme.ink_2;
    kit.text(r, text, Style::Label, ink);
    r
}

fn selector(kit: &mut Kit, parent: Entity, ctl: Ctl) -> Entity {
    let (s, _) = kit.selector(parent, "", LAYER, SEL_W);
    kit.commands.entity(s).insert(ctl);
    s
}

fn button(kit: &mut Kit, parent: Entity, key: &str, ctl: Ctl, primary: bool, layer: u8) -> Entity {
    let b = kit.button_ex(parent, Some(key), None, primary, layer);
    kit.commands.entity(b).insert(ctl);
    b
}

fn chip(kit: &mut Kit, parent: Entity, c: Chip) -> Entity {
    let e = kit.node(parent, Node { width: px(26), height: px(18), border: UiRect::all(px(1)), ..default() });
    let edge = kit.theme.ink_3;
    kit.commands.entity(e).insert((BackgroundColor(Color::NONE), BorderColor::all(edge), c));
    e
}

fn field(kit: &mut Kit, parent: Entity, f: Fld, hint: &str, value: &str, width: f32, layer: u8) -> Entity {
    let e = kit.field(parent, hint, value, 260, plain, false, width, layer);
    kit.commands.entity(e).insert(f);
    e
}

fn rgb(c: [u8; 3]) -> Color {
    Color::srgb_u8(c[0], c[1], c[2])
}

fn gender_key(g: u8) -> &'static str {
    if g == 0 {
        "ui-creator-gender-0"
    } else {
        "ui-creator-gender-1"
    }
}

// ---- jobs, actions ----

#[allow(clippy::too_many_arguments)]
fn pump(mut cr: ResMut<Cr>, mut s: ResMut<UiSettings>, mut dirty: ResMut<Dirty>, time: Res<Time<Real>>) {
    cr.pump(&mut s, &mut dirty, time.elapsed_secs_f64());
}

/// A text of a field of the screen.
fn field_text(fields: &Query<(&Fld, &TextField)>, f: Fld) -> String {
    fields.iter().find(|(k, _)| **k == f).map(|(_, t)| t.value.clone()).unwrap_or_default()
}

/// The races of the game, in order.
fn races(cr: &Cr) -> Vec<u8> {
    let mut v: Vec<u8> = cr.data.as_ref().map(|d| d.creator.clans().iter().map(|c| c.race).collect()).unwrap_or_default();
    v.sort_unstable();
    v.dedup();
    v
}

/// The clans of the edited appearance's race (one per tribe).
fn tribes(cr: &Cr) -> Vec<u8> {
    let r = cr.work.customize.race;
    let mut v: Vec<u8> = cr.data.as_ref().map(|d| d.creator.clans_of_race(r).iter().map(|c| c.tribe).collect()).unwrap_or_default();
    v.sort_unstable();
    v.dedup();
    v
}

/// The values a menu offers, in the order of its selector.
fn menu_values(cat: &Catalog, c: &Control) -> Vec<u8> {
    match (c.field, c.kind) {
        (Field::Hairstyle, _) => cat.hairstyles.iter().map(|h| h.value).collect(),
        (_, ControlKind::Palette) => c.palette.as_ref().map(|p| p.swatches.iter().map(|s| s.index).collect()).unwrap_or_default(),
        _ => c.choices.iter().map(|ch| ch.value).collect(),
    }
}

/// The action for choosing entry `i` in the selector `ctl` (None: nothing to do).
fn choose(cr: &Cr, ctl: &Ctl, i: usize) -> Option<Act> {
    match ctl {
        Ctl::Race => races(cr).get(i).map(|r| Act::Race(*r)),
        Ctl::Clan => tribes(cr).get(i).map(|t| Act::Clan(*t)),
        Ctl::Gender => Some(Act::Gender(i.min(1) as u8)),
        Ctl::Scene => SCENES.get(i).map(|&(id, _)| Act::Scene(id)),
        Ctl::Lighting => Some(Act::Night(i == 1)),
        Ctl::StaticPose => Some(Act::StaticPose(u8::try_from(i).ok()?)),
        Ctl::Outfit => Some(Act::Outfit(match i {
            0 => None,
            1 => Some(Outfit::Racial),
            2 => Some(Outfit::Job(cr.job)),
            3 => Some(Outfit::Underwear),
            _ => return None,
        })),
        Ctl::PreviewJob => JOBS.get(i).map(|&(job, _)| Act::PreviewJob(job)),
        Ctl::Field(f) => {
            let cat = cr.catalog.as_ref()?;
            if let Some(c) = cat.control(*f) {
                return menu_values(cat, c).get(i).map(|v| Act::Field(*f, *v));
            }
            // an extra palette (the second eye, the highlights)
            let p = cat.extras.iter().find(|e| e.field == *f)?.palette.as_ref()?;
            p.swatches.get(i).map(|s| Act::Field(*f, s.index))
        }
        Ctl::Dye(slot, which) => {
            let d = cr.data.as_ref()?;
            let id = if i == 0 { 0 } else { d.wardrobe.dyes().get(i - 1)?.id };
            Some(Act::Dye(*slot, *which, id))
        }
        Ctl::Glasses => {
            let d = cr.data.as_ref()?;
            Some(Act::Glasses(if i == 0 { None } else { Some(d.glasses.get(i - 1)?.0) }))
        }
        Ctl::Class => {
            // entry 0 = no class; the skin's own class is stored as "none" (the snippet speaks again)
            let job = i.checked_sub(1).and_then(|k| crate::ui::icons::CLASSJOBS.get(k)).copied();
            let own = cr.skin_class().1;
            Some(Act::Class(job.filter(|j| own.as_deref() != Some(*j)).map(String::from)))
        }
        _ => None,
    }
}

/// Whether the pointer is on an arrow of a selector (the click steps; it does not open the value's window).
#[derive(bevy::ecs::system::SystemParam)]
struct ArrowHit<'w, 's> {
    parts: Query<'w, 's, &'static SelectorParts>,
    nodes: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform)>,
    pointer: Res<'w, kit::input::Pointer>,
    focus: Res<'w, Focus>,
}

impl ArrowHit<'_, '_> {
    fn on_arrow(&self, sel: Entity) -> bool {
        let Ok(p) = self.parts.get(sel) else { return false };
        let Some(pt) = self.pointer.phys.filter(|_| self.focus.device == Device::Mouse) else { return false };
        [p.left, p.right].iter().any(|e| self.nodes.get(*e).is_ok_and(|(n, t)| n.contains_point(*t, pt)))
    }
}

#[allow(clippy::too_many_arguments)]
fn react(
    mut cr: ResMut<Cr>,
    mut acts: MessageReader<Activate>,
    mut steps: MessageReader<StepMsg>,
    mut picks: MessageReader<PickMsg>,
    mut slides: MessageReader<SliderMsg>,
    mut checks: MessageReader<CheckMsg>,
    mut nav: MessageReader<NavMsg>,
    ctls: Query<&Ctl>,
    sels: Query<(&Ctl, &Choices)>,
    arrows: ArrowHit,
    fields: Query<(&Fld, &TextField)>,
    tr: Res<Tr>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    mut goto: ResMut<Goto>,
    time: Res<Time<Real>>,
) {
    let now = time.elapsed_secs_f64();
    let mut todo: Vec<Act> = Vec::new();
    for a in acts.read() {
        let Ok(ctl) = ctls.get(a.0) else { continue };
        let slot_open = if let Modal::Chooser(slot) = cr.modal { Some(slot) } else { None };
        match ctl {
            Ctl::Leave => cr.leave = true,
            Ctl::ChangeDir => todo.push(Act::ChangeDir),
            Ctl::DirGo => {
                todo.push(Act::Overlay(field_text(&fields, Fld::Overlay)));
                todo.push(Act::Dir(field_text(&fields, Fld::Dir)));
            }
            Ctl::New => todo.push(Act::New),
            Ctl::Import => todo.push(Act::Open(Modal::Import)),
            Ctl::Rename => todo.push(Act::Open(Modal::Rename)),
            Ctl::Duplicate => todo.push(Act::Duplicate),
            Ctl::Delete => todo.push(Act::Open(Modal::Delete)),
            Ctl::UseThis => todo.push(Act::UseThis),
            Ctl::UseNone => todo.push(Act::UseNone),
            Ctl::Pick(id) => todo.push(Act::Select(id.clone())),
            Ctl::Tab(t) => todo.push(Act::Tab(*t)),
            Ctl::TogglePanels => todo.push(Act::TogglePanels),
            Ctl::StudioChoice(choice) => match choice {
                StudioChoice::Scene(id) => todo.push(Act::Scene(*id)),
                StudioChoice::Lighting => todo.push(Act::Night(!cr.studio.night)),
                StudioChoice::Pose(dynamic) => todo.push(Act::Dynamic(*dynamic)),
                StudioChoice::Outfit(i) => todo.extend(choose(&cr, &Ctl::Outfit, *i)),
            },
            Ctl::Swatch(f) => todo.push(Act::Open(Modal::Swatches(*f))),
            Ctl::Pictures(f) => todo.push(Act::Open(Modal::Pictures(*f))),
            Ctl::PicPick(f, v) => {
                todo.push(Act::Field(*f, *v));
                todo.push(Act::Close);
            }
            // (an arrow of the selector steps instead: the value, or Enter, opens the search window)
            Ctl::Slot(slot) => {
                if !arrows.on_arrow(a.0) {
                    todo.push(Act::Open(Modal::Chooser(*slot)));
                }
            }
            Ctl::SlotNone(slot) => todo.push(Act::Item(*slot, None)),
            Ctl::Close => todo.push(Act::Close),
            Ctl::RenameOk => todo.push(Act::Rename(field_text(&fields, Fld::Name))),
            Ctl::DeleteOk => todo.push(Act::Delete),
            Ctl::DatRow(n) => todo.push(Act::ImportDat(*n)),
            Ctl::ImportChara => todo.push(Act::ImportChara(field_text(&fields, Fld::Chara))),
            Ctl::ImportClip => todo.push(Act::ImportDesignClipboard),
            Ctl::ImportFile => todo.push(Act::ImportDesignFile(field_text(&fields, Fld::Design))),
            Ctl::ImportSkin => todo.push(Act::ImportSkin(field_text(&fields, Fld::SkinDir))),
            Ctl::Result(id) => {
                if let Some(slot) = slot_open {
                    todo.push(Act::Item(slot, Some(*id)));
                }
            }
            Ctl::ResultNone => {
                if let Some(slot) = slot_open {
                    todo.push(Act::Item(slot, None));
                }
            }
            Ctl::PagePrev => {
                cr.chooser.page = cr.chooser.page.saturating_sub(1);
                cr.rebuild_results = true;
            }
            Ctl::PageNext => {
                let last = cr.chooser.found.len().saturating_sub(1) / PAGE;
                cr.chooser.page = (cr.chooser.page + 1).min(last);
                cr.rebuild_results = true;
            }
            Ctl::SwatchPick(f, i) => {
                match rgb_swatch(&cr, *f, *i) {
                    // a free colour: the swatch fills the three sliders, the window stays open
                    Some(v) => todo.push(Act::Rgb(*f, v)),
                    None => {
                        todo.push(Act::Field(*f, *i));
                        todo.push(Act::Close);
                    }
                }
            }
            _ => {}
        }
    }
    for m in steps.read() {
        if let Ok(Ctl::Slot(slot)) = ctls.get(m.entity) {
            todo.extend(cr.step_item(*slot, m.dir));
            continue;
        }
        if let Ok((ctl, ch)) = sels.get(m.entity) {
            let n = ch.items.len() as i32;
            if n > 0 {
                let i = (ch.current as i32 + m.dir).rem_euclid(n) as usize;
                todo.extend(choose(&cr, ctl, i));
            }
        }
    }
    for m in picks.read() {
        if let Ok((ctl, _)) = sels.get(m.entity) {
            todo.extend(choose(&cr, ctl, m.index));
        }
    }
    for m in slides.read() {
        if let Ok(Ctl::Chan(f, k)) = ctls.get(m.entity) {
            let Some(mut v) = cr.catalog.as_ref().and_then(|cat| cat.rgb_read(&cr.work.customize, *f)) else { continue };
            v[*k as usize] = m.value.clamp(0, 255) as u8;
            cr.apply(Act::Rgb(*f, v), &tr, &mut s, &mut dirty, now);
        }
        if let Ok(Ctl::Slide(f)) = ctls.get(m.entity) {
            let v = m.value.clamp(0, 255) as u8;
            cr.apply(Act::Field(*f, v), &tr, &mut s, &mut dirty, now);
            // (written once the drag ends)
            if m.done {
                cr.commit();
            } else {
                cr.save_later = true;
            }
        }
    }
    for m in checks.read() {
        match ctls.get(m.entity) {
            Ok(Ctl::Switch(f)) => todo.push(Act::Field(*f, m.on as u8)),
            Ok(Ctl::Display(w)) => todo.push(Act::Show(*w, m.on)),
            Ok(Ctl::PreviewWeapon) => todo.push(Act::PreviewWeapon(m.on)),
            Ok(Ctl::EyesSame) => todo.push(Act::EyesSame(m.on)),
            Ok(Ctl::Flag(f, n)) => {
                let cur = f.read(&cr.work.customize);
                let v = if m.on { cur | (1 << n) } else { cur & !(1 << n) };
                todo.push(Act::Field(*f, v));
            }
            _ => {}
        }
    }
    for n in nav.read() {
        if *n == NavMsg::Back {
            if cr.modal != Modal::None {
                todo.push(Act::Close);
            } else if cr.stage == Stage::Ready || cr.stage == Stage::Folder {
                cr.leave = true;
            }
        }
    }
    for a in todo {
        cr.apply(a, &tr, &mut s, &mut dirty, now);
    }
    if cr.leave {
        cr.leave = false;
        goto.0 = Some(Next::Home(None));
    }
}

/// The capture aid's actions, run in step with the clock (`script.rs`).
#[allow(clippy::too_many_arguments)]
fn script_step(
    mut commands: Commands,
    mut cr: ResMut<Cr>,
    mut sc: ResMut<super::script::Script>,
    mut pv: ResMut<Pv>,
    backdrop: ResMut<crate::game::studio::Backdrop>,
    tr: Res<Tr>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    time: Res<Time<Real>>,
) {
    sc.step(&mut commands, &mut cr, &mut pv, backdrop, &tr, &mut s, &mut dirty, time.elapsed_secs_f64());
}

// ---- building ----

fn build_page(mut kit: Kit, mut cr: ResMut<Cr>, page: Query<Entity, With<Page>>, mut focus: ResMut<Focus>) {
    if !cr.rebuild_page {
        return;
    }
    cr.rebuild_page = false;
    for e in &page {
        kit.commands.entity(e).despawn();
    }
    let th = kit.theme.clone();
    let root = kit
        .commands
        .spawn((
            Page,
            Node { width: percent(100), height: percent(100), flex_direction: FlexDirection::Column,
                padding: UiRect::new(px(20), px(20), px(12), px(12.0 + th.hint_height)), row_gap: px(10), ..default() },
        ))
        .id();
    // The preview owns the entire window, including the space behind the HUD.
    let ready = cr.stage == Stage::Ready;
    if !ready {
        let tint = if cr.stage == Stage::Loading { th.bg.with_alpha(0.35) } else { th.bg };
        kit.commands.entity(root).insert(BackgroundColor(tint));
    }
    let bar = kit.node(root, Node { align_items: AlignItems::Center, column_gap: px(10), flex_shrink: 0.0, ..default() });
    let head = kit.node(bar, Node { flex_direction: FlexDirection::Column, flex_grow: 1.0, flex_basis: px(0), min_width: px(0), ..default() });
    if ready {
        let name = kit.text(head, "", Style::H2, th.head_ink);
        kit.commands.entity(name).insert((ActiveText, Node { max_width: percent(100), ..default() }));
        let time = kit.text(head, "", Style::Small, th.ink);
        kit.commands.entity(time).insert(TimeText);
        if th.game.is_some() {
            for id in [name, time] {
                kit.commands.entity(id).insert((kit::gameskin::LobbyGlow, TextColor(Color::WHITE)));
            }
        }
        let title = kit.label(bar, "ui-creator-title", false, Style::H2, th.ink);
        if th.game.is_some() {
            kit.commands.entity(title).insert((kit::gameskin::LobbyGlow, TextColor(Color::WHITE)));
        }
    } else {
        kit.label(head, "ui-home-kicker", true, Style::Label, th.accent);
        kit.label(head, "ui-creator-title", true, Style::H1, th.ink);
    }
    let actions = kit.node(bar, Node { flex_grow: if ready { 1. } else { 0. }, flex_basis: if ready { px(0) } else { Val::Auto },
        min_width: px(0), flex_wrap: FlexWrap::Wrap, justify_content: JustifyContent::End, column_gap: px(8), row_gap: px(4), ..default() });
    // the notice is a row of its own under the bar, as wide as the page: it wraps inside that width, never past the window
    let notice = kit.text(root, "", Style::Body, th.ink_2);
    kit.commands.entity(notice).insert((NoticeText, Node { max_width: vw(92), min_width: px(0), flex_shrink: 0.0, display: Display::None, ..default() }, TextLayout::default()));
    let mut first = None;
    if ready {
        let key = if cr.panels_hidden { "ui-creator-show-panels" } else { "ui-creator-hide-panels" };
        first.get_or_insert(button(&mut kit, actions, key, Ctl::TogglePanels, false, LAYER));
        button(&mut kit, actions, "ui-creator-folder-change", Ctl::ChangeDir, false, LAYER);
    }
    let back = button(&mut kit, actions, "ui-creator-back", Ctl::Leave, false, LAYER);
    first.get_or_insert(back);
    match cr.stage {
        Stage::Ready => {
            // The side windows size to their contents. Only long lists scroll.
            // Anchor the panels to a definite rectangle. A long equipment list
            // must never contribute its intrinsic height to the page or move the HUD.
            let room = kit.node(root, Node { flex_grow: 1., flex_basis: px(0), min_height: px(0), ..default() });
            let main = kit.node(room, Node { position_type: PositionType::Absolute, left: px(0), top: px(0),
                width: percent(100), height: percent(100), column_gap: px(12),
                align_items: AlignItems::Start, justify_content: JustifyContent::SpaceBetween, ..default() });
            let window = |width: f32, cap: f32| Node {
                width: px(width), max_width: percent(cap), min_height: px(0), max_height: percent(100),
                display: if cr.panels_hidden { Display::None } else { Display::Flex }, ..default()
            };
            let content = || Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(10)),
                row_gap: px(8), min_height: px(0), flex_shrink: 1.0, ..default() };
            let (_, left) = kit.panel(Some(main), Some("ui-creator-list"), Look::Panel, window(312., 26.));
            kit.commands.entity(left).insert((Left, content()));
            super::loading::preview(&mut kit, main);
            let (_, right) = kit.panel(Some(main), Some("ui-creator-settings"), Look::Panel, window(440., 36.));
            kit.commands.entity(right).insert((Right, content()));
            let foot = kit.node(root, Node { align_items: AlignItems::End, flex_shrink: 0., column_gap: px(16), ..default() });
            let help = kit.node(foot, Node { flex_grow: 1., flex_basis: px(0), min_width: px(0), padding: UiRect::bottom(px(9)), ..default() });
            let hint = kit.label(help, "ui-creator-pv-hint", false, Style::Small, th.ink);
            kit.commands.entity(hint).insert((Node { width: px(405), max_width: percent(100), ..default() }, TextLayout::default()));
            if th.game.is_some() {
                kit.commands.entity(hint).insert((kit::gameskin::LobbyGlow, TextColor(Color::WHITE)));
            }
            let strip = kit.node(foot, Node { max_width: percent(100), flex_shrink: 0., align_items: AlignItems::End, ..default() });
            kit.commands.entity(strip).insert((ControlStrip, kit::UiBlock));
            cr.rebuild_left = true;
            cr.rebuild_right = true;
        }
        Stage::Loading => {
            super::loading::indexing(&mut kit, root);
        }
        Stage::Folder => {
            let (_, body) = kit.panel(Some(root), Some("ui-creator-folder-title"), Look::Panel, Node { width: px(640), max_width: percent(96), align_self: AlignSelf::Center, ..default() });
            kit.commands.entity(body).insert(Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(16)), row_gap: px(10), ..default() });
            let t = kit.label(body, "ui-creator-folder-text", false, Style::Body, th.ink_2);
            kit.commands.entity(t).insert(TextLayout::default());
            let value = cr.dir_text.clone();
            let r = kit.node(body, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
            let f = field(&mut kit, r, Fld::Dir, "ui-creator-folder-hint", &value, 440.0, LAYER);
            kit.browse_button(r, f, Kind::Folder, "ui-pick-title-game", LAYER);
            // the benchmark folder: optional, empty by default
            let t = kit.label(body, "ui-creator-overlay-text", false, Style::Body, th.ink_2);
            kit.commands.entity(t).insert(TextLayout::default());
            let value = cr.overlay_text.clone();
            let r = kit.node(body, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
            let o = field(&mut kit, r, Fld::Overlay, "ui-creator-overlay-hint", &value, 440.0, LAYER);
            kit.browse_button(r, o, Kind::Folder, "ui-pick-title-overlay", LAYER);
            let go = button(&mut kit, body, "ui-creator-folder-ok", Ctl::DirGo, true, LAYER);
            let e = kit.text(body, "", Style::Body, th.fail);
            kit.commands.entity(e).insert((ErrorText, TextLayout::default()));
            let l = kit.label(body, "ui-creator-loading", false, Style::Body, th.ink_2);
            kit.commands.entity(l).insert((LoadingText, Node { display: Display::None, ..default() }));
            super::loading::directory(&mut kit, body);
            first = Some(f);
            let _ = go;
        }
    }
    cr.resync = true;
    if let Some(f) = first {
        focus.request = Some(f);
    }
}

fn build_left(mut kit: Kit, mut cr: ResMut<Cr>, left: Query<Entity, With<Left>>, tr: Res<Tr>) {
    if !cr.rebuild_left {
        return;
    }
    let Ok(body) = left.single() else { return };
    cr.rebuild_left = false;
    kit.commands.entity(body).despawn_children();
    let th = kit.theme.clone();
    let active = cr.lib.as_ref().and_then(|l| l.active_id()).map(str::to_string);
    let list = scroller(&mut kit, body, false, false);
    let items = cr.lib.as_ref().map(|l| l.list()).unwrap_or_default();
    if items.is_empty() {
        let t = kit.label(list, "ui-creator-list-empty", false, Style::Small, th.ink_3);
        kit.commands.entity(t).insert(TextLayout::default());
    }
    for it in &items {
        let mark = if active.as_deref() == Some(it.id.as_str()) { "\u{25CF} " } else { "" };
        let race = cr.data.as_ref().and_then(|d| d.creator.race_name(it.race, it.gender)).unwrap_or_default();
        let tribe = cr.data.as_ref().and_then(|d| d.creator.tribe_name(it.tribe, it.gender)).unwrap_or_default();
        let b = kit.button_ex(list, None, Some(&format!("{mark}{}", it.name)), false, LAYER);
        kit.commands.entity(b).insert((Ctl::Pick(it.id.clone()), Selected(cr.sel.as_deref() == Some(it.id.as_str()))));
        // (under the button, not inside it: the game theme draws the button's own text over its whole face)
        // a converted skin has no race, clan or gender to show (its entry's are the default's): its tag and its class
        let skin = cr.lib.as_ref().and_then(|l| l.get(&it.id)).filter(|a| crate::game::skinshare::folder::is_locked(a));
        let sub_text = match skin {
            Some(a) => {
                let own = crate::game::skinshare::folder::skin_dir_of(a).and_then(|d| crate::game::skinshare::folder::snippet_class(&d));
                match crate::game::skinshare::folder::class_of(a, own.as_deref()) {
                    Some(c) => format!("{} \u{00B7} {c}", tr.t("ui-creator-skin-tag")),
                    None => tr.t("ui-creator-skin-tag"),
                }
            }
            None => format!("{race} \u{00B7} {tribe} \u{00B7} {}", tr.t(gender_key(it.gender))),
        };
        let sub = kit.text(list, sub_text, Style::Small, th.ink_3);
        kit.commands.entity(sub).insert((TextLayout::default(), Node { margin: UiRect::new(px(6), px(0), px(-4), px(4)), ..default() }));
    }
    // the actions
    let grid = kit.node(body, Node { flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(8), flex_shrink: 0.0, ..default() });
    button(&mut kit, grid, "ui-creator-new", Ctl::New, false, LAYER);
    button(&mut kit, grid, "ui-creator-import", Ctl::Import, false, LAYER);
    if cr.sel.is_some() {
        button(&mut kit, grid, "ui-creator-rename", Ctl::Rename, false, LAYER);
        button(&mut kit, grid, "ui-creator-duplicate", Ctl::Duplicate, false, LAYER);
        button(&mut kit, grid, "ui-creator-delete", Ctl::Delete, false, LAYER);
        button(&mut kit, grid, "ui-creator-use", Ctl::UseThis, true, LAYER);
    }
    button(&mut kit, grid, "ui-creator-use-none", Ctl::UseNone, false, LAYER);
    let state = match active.as_ref().and_then(|id| cr.lib.as_ref().and_then(|l| l.get(id))) {
        Some(a) => tr.ta("ui-creator-active-is", vec![("name", TextArg::Raw(a.name.clone()))]),
        None => tr.t("ui-creator-active-none"),
    };
    let t = kit.text(body, state, Style::Small, th.accent);
    kit.commands.entity(t).insert(TextLayout::default());
    cr.resync = true;
}

fn build_right(
    mut kit: Kit, mut cr: ResMut<Cr>, right: Query<Entity, With<Right>>, strips: Query<Entity, With<ControlStrip>>,
    tr: Res<Tr>, mut images: ResMut<Assets<Image>>,
) {
    if !cr.rebuild_right {
        return;
    }
    let Ok(body) = right.single() else { return };
    let Ok(strip) = strips.single() else { return };
    kit.commands.entity(strip).despawn_children();
    cr.rebuild_right = false;
    kit.commands.entity(body).despawn_children();
    let th = kit.theme.clone();
    if cr.sel.is_none() {
        let t = kit.label(body, "ui-creator-pick-first", false, Style::Body, th.ink_3);
        kit.commands.entity(t).insert(TextLayout::default());
        return;
    }
    let skin = cr.is_skin();
    control_strip(&mut kit, strip, &mut cr, &mut images, &tr, skin);
    let tabs = kit.node(body, Node { column_gap: px(4), row_gap: px(4), flex_wrap: FlexWrap::Wrap, flex_shrink: 0.0, ..default() });
    let available: &[_] = if skin {
        &[(Tab::Body, "ui-creator-class"), (Tab::Studio, "ui-creator-tab-studio")]
    } else {
        &[(Tab::Body, "ui-creator-tab-body"), (Tab::Gear, "ui-creator-tab-gear"), (Tab::Weapons, "ui-creator-tab-weapons"), (Tab::Studio, "ui-creator-tab-studio")]
    };
    for &(tab, key) in available {
        let b = kit.tab(tabs, key, cr.tab == tab);
        kit.commands.entity(b).insert(Ctl::Tab(tab));
    }
    let list = scroller(&mut kit, body, false, false);
    if skin && cr.tab != Tab::Studio {
        let note = kit.label(list, "ui-creator-skin-locked", false, Style::Body, th.ink_2);
        kit.commands.entity(note).insert(TextLayout::default());
        let r = row_with(&mut kit, list, &tr.t("ui-creator-class"));
        selector(&mut kit, r, Ctl::Class);
        let hint = kit.label(list, "ui-creator-class-note", false, Style::Small, th.ink_3);
        kit.commands.entity(hint).insert(TextLayout::default());
        cr.resync = true;
        return;
    }
    match cr.tab {
        Tab::Body => build_body(&mut kit, list, &cr, &tr),
        Tab::Gear => {
            build_headwear(&mut kit, list, &cr, &tr);
            for s in GEAR {
                slot_block(&mut kit, list, GearSlot::Piece(s), &tr);
            }
        }
        Tab::Weapons => {
            let r = row_with(&mut kit, list, &tr.t("ui-creator-show-weapon"));
            check_cell(&mut kit, r, Show::Weapon.read(&cr.work), Ctl::Display(Show::Weapon));
            for s in [GearSlot::MainHand, GearSlot::OffHand] {
                slot_block(&mut kit, list, s, &tr);
            }
            let note = kit.label(list, "ui-creator-weapons-note", false, Style::Small, th.ink_3);
            kit.commands.entity(note).insert(TextLayout::default());
        }
        Tab::Studio => {
            if !skin {
                let row = row_with(&mut kit, list, &tr.t("ui-creator-studio-job"));
                selector(&mut kit, row, Ctl::PreviewJob);
                let r = row_with(&mut kit, list, &tr.t("ui-creator-show-weapon"));
                check_cell(&mut kit, r, cr.show_job_weapon, Ctl::PreviewWeapon);
            }
            let row = row_with(&mut kit, list, &tr.t("ui-creator-studio-static-pose"));
            selector(&mut kit, row, Ctl::StaticPose);
            if !skin {
                let note = kit.label(list, "ui-creator-studio-outfit-note", false, Style::Small, th.ink_2);
                kit.commands.entity(note).insert(TextLayout::default());
            }
        }
    }
    cr.resync = true;
}

/// Pose, outfit and background stay available regardless of the open editor tab.
fn control_strip(kit: &mut Kit, parent: Entity, cr: &mut Cr, images: &mut Assets<Image>, tr: &Tr, skin: bool) {
    let game = kit.theme.game.is_some();
    let node = Node {
        align_items: AlignItems::Start, column_gap: px(14), flex_shrink: 0.0, max_width: percent(100),
        padding: UiRect::axes(px(if game { 4. } else { 14. }), px(if game { 2. } else { 9. })), ..default()
    };
    let strip = if game {
        kit.node(parent, node)
    } else {
        kit.plate(Some(parent), Look::Hud, kit::widgets::cut::HUD, node)
    };
    let column = |kit: &mut Kit, width: f32| kit.node(strip, Node {
        width: px(width), flex_direction: FlexDirection::Column, row_gap: px(2), min_width: px(0), ..default()
    });
    let poses = column(kit, 120.);
    selectors::pose_radios(kit, poses, tr);
    if !skin {
        let gear = column(kit, 137.);
        selectors::outfit_radios(kit, gear, tr);
    }
    let scenes = column(kit, 342.);
    selectors::heading(kit, scenes, tr, "ui-creator-studio-scene", true);
    if !selectors::scenes(kit, scenes, cr, images, tr) {
        let row = kit.node(scenes, Node { justify_content: JustifyContent::Center, ..default() });
        selector(kit, row, Ctl::Scene);
        let row = kit.node(scenes, Node { justify_content: JustifyContent::Center, ..default() });
        kit.commands.entity(row).insert(StudioDisplay::Lighting);
        selector(kit, row, Ctl::Lighting);
    }
}

fn build_body(kit: &mut Kit, list: Entity, cr: &Cr, tr: &Tr) {
    let th = kit.theme.clone();
    // race, clan, gender
    for (key, ctl) in [("ui-creator-race", Ctl::Race), ("ui-creator-clan", Ctl::Clan), ("ui-creator-gender", Ctl::Gender)] {
        let r = row_with(kit, list, &tr.t(key));
        selector(kit, r, ctl);
    }
    let Some(cat) = cr.catalog.clone() else {
        let t = kit.label(list, "ui-creator-no-catalog", false, Style::Small, th.fail);
        kit.commands.entity(t).insert(TextLayout::default());
        return;
    };
    let mut last_group = String::new();
    let mut any_unproven = false;
    for (index, c) in cat.controls.iter().enumerate() {
        if matches!(c.field, Field::Other(_)) {
            continue;
        }
        let two_eyes = c.field == Field::EyeColor && cat.extras.iter().any(|e| e.field == Field::EyeColorLeft && e.palette.is_some());
        let mut name = if two_eyes && !cr.eyes_same {
            tr.t("ui-creator-extra-eye-right")
        } else if c.label.is_empty() {
            tr.t("ui-creator-menu-unnamed")
        } else {
            c.label.clone()
        };
        // menus that share a group (the 8.0 sheets: eyes, lips, face paints) get the group's name once, as a header
        if !c.group.is_empty() && c.group != c.label && last_group != c.group {
            // (padding of a node of its own: the game theme sets the margins of the texts)
            let h = kit.node(list, Node { padding: UiRect::new(px(0), px(0), px(8), px(6)), flex_shrink: 0.0, ..default() });
            kit.text(h, c.group.clone(), Style::Label, th.accent);
        }
        last_group = c.group.clone();
        // a byte or bits deduced, not read: marked, and explained once at the end
        if c.unproven && !is_rgb(cr, c.field) {
            name.push_str(" \u{2020}");
            any_unproven = true;
        }
        // a setting the game keeps but this program does not draw yet: the control is greyed out and says so (it would change nothing)
        let drawn = c.field.drawn(cr.work.customize.race);
        if !drawn {
            // the ears of race 8: their bones are in no skeleton file of the pack (a reason of its own)
            let why = if c.field == Field::MuscleOrTail && cr.work.customize.race == 8 { "ui-creator-not-drawn-bones" } else { "ui-creator-not-drawn" };
            name = format!("{name} ({})", tr.t(why));
        }
        match c.kind {
            ControlKind::List | ControlKind::Pictures => {
                let r = row_with(kit, list, &name);
                if has_icons(&cat, c) {
                    // the thumbnail of the current choice opens the grid; the selector (numbers, arrows) stays beside it
                    let gap = 6.0;
                    let cell = kit.node(r, Node { width: px(SEL_W), column_gap: px(gap), align_items: AlignItems::Center, ..default() });
                    let b = preview_button(kit, cell);
                    kit.commands.entity(b).insert(Ctl::Pictures(c.field));
                    let area = kit.node(b, Node { width: px(PORTRAIT_SIZE), height: px(PORTRAIT_SIZE), ..default() });
                    kit.commands.entity(area).insert(Pic { src: PicSrc::Current(c.field), drawn: 0, child: None });
                    let reserved = if kit.theme.game.is_some() { PORTRAIT_SIZE + 2.0 * PREVIEW_PAD + gap } else { 84.0 };
                    let (s, _) = kit.selector(cell, "", LAYER, SEL_W - reserved);
                    kit.commands.entity(s).insert(Ctl::Field(c.field));
                    if !drawn {
                        kit.commands.entity(s).insert(kit::input::Disabled);
                        kit.commands.entity(b).insert(kit::input::Disabled);
                    }
                } else {
                    let s = selector(kit, r, Ctl::Field(c.field));
                    if !drawn {
                        kit.commands.entity(s).insert(kit::input::Disabled);
                    }
                }
            }
            ControlKind::Palette => {
                let r = row_with(kit, list, &name);
                colour_cell(kit, r, cr, c.field);
                if two_eyes {
                    // each eye alone, or both together (ticked by default)
                    let r = row_with(kit, list, &tr.t("ui-creator-eyes-same"));
                    check_cell(kit, r, cr.eyes_same, Ctl::EyesSame);
                    if !cr.eyes_same {
                        let r = row_with(kit, list, &tr.t("ui-creator-extra-eye-left"));
                        colour_cell(kit, r, cr, Field::EyeColorLeft);
                    }
                }
            }
            ControlKind::Slider => {
                let r = row_with(kit, list, &name);
                let (lo, hi) = c.bounds();
                let s = kit.slider(r, lo as i32, hi as i32, cat.shown(&cr.work.customize, c.field).clamp(lo, hi) as i32, LAYER, SEL_W);
                kit.commands.entity(s).insert(Ctl::Slide(c.field));
                if !drawn {
                    kit.commands.entity(s).insert(kit::input::Disabled);
                }
            }
            ControlKind::Flags => {
                // each flag menu of the game is its own row, named like it (earrings, distinguishing marks...), with one numbered box per
                // option; the bits each menu owns are `assign_face_bits`
                let r = row_with(kit, list, &name);
                let boxes = kit.node(r, Node { column_gap: px(8), flex_wrap: FlexWrap::Wrap, ..default() });
                for n in 0..(c.count.min(8) as u8) {
                    let on = c.field.read(&cr.work.customize) & (1 << n) != 0;
                    let cell = kit.node(boxes, Node { column_gap: px(3), align_items: AlignItems::Center, flex_direction: FlexDirection::Column, ..default() });
                    let b = kit.checkbox(cell, on, LAYER);
                    kit.commands.entity(b).insert(Ctl::Flag(c.field, n));
                    kit.text(cell, (n + 1).to_string(), Style::Small, th.ink_3);
                }
            }
        }
        for e in cat.extras_after(index) {
            let key = match e.field {
                Field::Highlights => "ui-creator-extra-highlights",
                Field::HighlightsColor => "ui-creator-extra-highlights-color",
                Field::Lipstick => "ui-creator-extra-lipstick",
                Field::FacePaintReversed => "ui-creator-extra-paint-reversed",
                Field::LegacyTattoo => "ui-creator-extra-tattoo",
                _ => continue,
            };
            let r = row_with(kit, list, &tr.t(key));
            if e.palette.is_some() {
                colour_cell(kit, r, cr, e.field);
            } else {
                let on = e.field.read(&cr.work.customize) != 0;
                check_cell(kit, r, on, Ctl::Switch(e.field));
            }
        }
    }
    if any_unproven {
        let t = kit.label(list, "ui-creator-unproven-note", false, Style::Small, th.ink_3);
        kit.commands.entity(t).insert(TextLayout::default());
    }
}

fn build_headwear(kit: &mut Kit, list: Entity, cr: &Cr, tr: &Tr) {
    let th = kit.theme.clone();
    let h = kit.label(list, "ui-creator-display", true, Style::Label, th.accent);
    kit.commands.entity(h).insert(Node { margin: UiRect::top(px(8)), ..default() });
    for (w, key) in [(Show::Hat, "ui-creator-show-hat"), (Show::Visor, "ui-creator-show-visor"), (Show::VieraEars, "ui-creator-show-ears")] {
        if w == Show::VieraEars && cr.work.customize.race != VIERA {
            continue;
        }
        let r = row_with(kit, list, &tr.t(key));
        check_cell(kit, r, w.read(&cr.work), Ctl::Display(w));
    }
    if cr.data.as_ref().is_some_and(|d| !d.glasses.is_empty()) {
        let r = row_with(kit, list, &tr.t("ui-creator-glasses"));
        selector(kit, r, Ctl::Glasses);
    }
}

/// A check box in a row, centred under the selectors' column (the keyboard moves the focus to the nearest control in the direction
/// pressed: a box at the far edge of the row would be skipped by the selectors above and below it).
fn check_cell(kit: &mut Kit, parent: Entity, on: bool, ctl: Ctl) -> Entity {
    let cell = kit.node(parent, Node { width: px(SEL_W), justify_content: JustifyContent::Center, ..default() });
    let b = kit.checkbox(cell, on, LAYER);
    kit.commands.entity(b).insert(ctl);
    b
}

/// The colour of this field is a free RGB colour (8.0 source), not an index of the palette.
fn is_rgb(cr: &Cr, f: Field) -> bool {
    f.rgb_bytes().is_some() && cr.catalog.as_ref().is_some_and(|c| c.is_extended())
}

/// The colour a swatch of a free-colour field stands for (None: the field is an index of the palette).
fn rgb_swatch(cr: &Cr, f: Field, index: u8) -> Option<[u8; 3]> {
    if !is_rgb(cr, f) {
        return None;
    }
    palette_of(cr, f).iter().find(|s| s.index == index).map(|s| s.rgb)
}

/// A portrait or swatch is the face of the control in the game theme.
fn preview_button(kit: &mut Kit, parent: Entity) -> Entity {
    if kit.theme.game.is_none() {
        return kit.button_ex(parent, None, Some(""), false, LAYER);
    }
    let b = kit.node(parent, Node {
        padding: UiRect::all(px(PREVIEW_PAD)),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        flex_shrink: 0.0,
        ..default()
    });
    kit.commands.entity(b).insert((Hit, Focusable { layer: LAYER }, Interact::default(), BackgroundColor(Color::NONE), kit::widgets::RowBg));
    b
}

/// A colour menu of the 8.0 source: the chip and its `#RRGGBB` (the button opens the colour window); else [`palette_cell`].
fn colour_cell(kit: &mut Kit, parent: Entity, cr: &Cr, f: Field) {
    if !is_rgb(cr, f) {
        return palette_cell(kit, parent, f);
    }
    let ink = kit.theme.ink_2;
    let cell = kit.node(parent, Node { width: px(SEL_W), column_gap: px(8), align_items: AlignItems::Center, ..default() });
    let b = preview_button(kit, cell);
    kit.commands.entity(b).insert(Ctl::Swatch(f));
    chip(kit, b, Chip::Field(f));
    let t = kit.text(cell, "", Style::Label, ink);
    kit.commands.entity(t).insert(HexText(f));
}

/// A colour menu: the chip, which opens the swatches (the palette is the choice; the game's own menu has no palette number either).
fn palette_cell(kit: &mut Kit, parent: Entity, f: Field) {
    let cell = kit.node(parent, Node { width: px(SEL_W), column_gap: px(8), align_items: AlignItems::Center, ..default() });
    let b = preview_button(kit, cell);
    kit.commands.entity(b).insert(Ctl::Swatch(f));
    chip(kit, b, Chip::Field(f));
}

fn slot_block(kit: &mut Kit, list: Entity, slot: GearSlot, tr: &Tr) {
    let th = kit.theme.clone();
    // the game's themes dress the block with a section frame (the list frame of its atlas, a nine-grid); a button face stretched over a
    // block was a pill with distorted corners
    let game = th.game.is_some();
    let (_, body) = kit.panel(Some(list), None, if game { Look::List } else { Look::Cell }, Node { flex_shrink: 0.0, ..default() });
    let inset = if game { th.geo.list_inset } else { [0.0; 4] };
    let pad = UiRect { left: px(8.0 + inset[0]), top: px(8.0 + inset[1]), right: px(8.0 + inset[2]), bottom: px(8.0 + inset[3]) };
    kit.commands.entity(body).insert(Node { flex_direction: FlexDirection::Column, padding: pad, row_gap: px(6), ..default() });
    // the piece selector and the "None" button are as tall as each other
    let top = kit.node(body, Node { align_items: AlignItems::Stretch, column_gap: px(8), ..default() });
    let name = kit.node(top, Node { align_items: AlignItems::Center, ..default() });
    kit.text(name, tr.t(super::slot_key(slot)), Style::Label, th.ink_2);
    // arrows step to the previous / next piece of the slot; the value opens the search window (its choices stay empty: no list)
    let (b, _) = kit.selector(top, "", LAYER, 0.0);
    kit.commands.entity(b).insert(Ctl::Slot(slot)).queue(|mut e: EntityWorldMut| {
        if let Some(mut n) = e.get_mut::<Node>() {
            n.flex_grow = 1.0;
            n.flex_basis = px(0);
            n.min_width = px(0);
        }
    });
    let none = kit.button_ex(top, Some("ui-creator-none-btn"), None, false, LAYER);
    kit.commands.entity(none).insert(Ctl::SlotNone(slot));
    let dyes = kit.node(body, Node { column_gap: px(10), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, ..default() });
    for which in 0..2usize {
        let cell = kit.node(dyes, Node { column_gap: px(6), align_items: AlignItems::Center, ..default() });
        kit.label(cell, if which == 0 { "ui-creator-dye1" } else { "ui-creator-dye2" }, false, Style::Small, th.ink_3);
        chip(kit, cell, Chip::Dye(slot, which));
        let (s, _) = kit.selector(cell, "", LAYER, 150.0);
        kit.commands.entity(s).insert(Ctl::Dye(slot, which));
    }
}

fn build_modal(mut kit: Kit, mut cr: ResMut<Cr>, old: Query<Entity, With<ModalMark>>, tr: Res<Tr>, mut focus: ResMut<Focus>) {
    if !cr.rebuild_modal {
        return;
    }
    cr.rebuild_modal = false;
    for e in &old {
        kit.commands.entity(e).despawn();
    }
    let th = kit.theme.clone();
    let wide = Node { width: px(560), max_width: percent(94), max_height: percent(92), ..default() };
    let body_node = Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(14)), row_gap: px(10), min_height: px(0), ..default() };
    let mut first = None;
    match cr.modal.clone() {
        Modal::None => {
            // back to the page: the first button of the left column is focused again
        }
        Modal::Import => {
            let (root, body) = kit.modal_ex(Title::Key("ui-creator-import-title"), MODAL, Node { width: px(620), ..wide.clone() });
            kit.commands.entity(root).insert(ModalMark);
            kit.commands.entity(body).insert(body_node);
            kit.label(body, "ui-creator-import-dat", true, Style::Label, th.accent);
            let list = scroller(&mut kit, body, false, true);
            kit.commands.entity(list).insert(Node { max_height: px(190), ..scroll_node(false) });
            if cr.dats.is_empty() {
                kit.label(list, "ui-creator-import-dat-none", false, Style::Small, th.ink_3);
            }
            for e in cr.dats.clone() {
                let race = cr.data.as_ref().and_then(|d| d.creator.race_name(e.race, e.gender)).unwrap_or_default();
                let tribe = cr.data.as_ref().and_then(|d| d.creator.tribe_name(e.tribe, e.gender)).unwrap_or_default();
                // (the slot's number, race, clan and gender: the save's own comment is never shown)
                let text = format!("{}  \u{00B7}  {race} \u{00B7} {tribe} \u{00B7} {}", n_text(&tr, e.number), tr.t(gender_key(e.gender)));
                let b = kit.button_ex(list, None, Some(&text), false, MODAL);
                kit.commands.entity(b).insert(Ctl::DatRow(e.number));
                first.get_or_insert(b);
            }
            kit.label(body, "ui-creator-import-chara", true, Style::Label, th.accent);
            let r = kit.node(body, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
            let f = field(&mut kit, r, Fld::Chara, "ui-creator-import-chara-hint", "", 300.0, MODAL);
            first.get_or_insert(f);
            kit.browse_button(r, f, Kind::File { filter_key: "ui-pick-filter-chara", ext: &["chara"] }, "ui-pick-title-chara", MODAL);
            button(&mut kit, r, "ui-creator-import-go", Ctl::ImportChara, false, MODAL);
            kit.label(body, "ui-creator-import-design", true, Style::Label, th.accent);
            button(&mut kit, body, "ui-creator-import-clip", Ctl::ImportClip, false, MODAL);
            let r = kit.node(body, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
            let d = field(&mut kit, r, Fld::Design, "ui-creator-import-design-hint", "", 300.0, MODAL);
            kit.browse_button(r, d, Kind::File { filter_key: "ui-pick-filter-design", ext: &["json", "txt"] }, "ui-pick-title-design", MODAL);
            button(&mut kit, r, "ui-creator-import-go", Ctl::ImportFile, false, MODAL);
            kit.label(body, "ui-creator-import-skin", true, Style::Label, th.accent);
            let r = kit.node(body, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
            let s = field(&mut kit, r, Fld::SkinDir, "ui-creator-import-skin-hint", "", 300.0, MODAL);
            kit.browse_button(r, s, Kind::Folder, "ui-pick-title-skin", MODAL);
            button(&mut kit, r, "ui-creator-import-go", Ctl::ImportSkin, false, MODAL);
            button(&mut kit, body, "ui-creator-close", Ctl::Close, false, MODAL);
        }
        Modal::Rename => {
            let (root, body) = kit.modal_ex(Title::Key("ui-creator-rename-title"), MODAL, Node { width: px(460), ..wide });
            kit.commands.entity(root).insert(ModalMark);
            kit.commands.entity(body).insert(body_node);
            let f = field(&mut kit, body, Fld::Name, "ui-creator-name-hint", &cr.work.name.clone(), 400.0, MODAL);
            let r = kit.node(body, Node { column_gap: px(8), ..default() });
            button(&mut kit, r, "ui-creator-ok", Ctl::RenameOk, true, MODAL);
            button(&mut kit, r, "ui-creator-cancel", Ctl::Close, false, MODAL);
            first = Some(f);
        }
        Modal::Delete => {
            let (root, body) = kit.modal_ex(Title::Key("ui-creator-delete-title"), MODAL, Node { width: px(460), ..wide });
            kit.commands.entity(root).insert(ModalMark);
            kit.commands.entity(body).insert(body_node);
            let t = kit.text(body, tr.ta("ui-creator-delete-text", vec![("name", TextArg::Raw(cr.work.name.clone()))]), Style::Body, th.ink_2);
            kit.commands.entity(t).insert(TextLayout::default());
            let r = kit.node(body, Node { column_gap: px(8), ..default() });
            let no = button(&mut kit, r, "ui-creator-cancel", Ctl::Close, true, MODAL);
            button(&mut kit, r, "ui-creator-delete", Ctl::DeleteOk, false, MODAL);
            first = Some(no);
        }
        Modal::Chooser(slot) => {
            let (root, body) = kit.modal_ex(Title::Raw(tr.t(super::slot_key(slot))), MODAL, Node { width: px(560), ..wide });
            kit.commands.entity(root).insert(ModalMark);
            kit.commands.entity(body).insert(body_node);
            let f = field(&mut kit, body, Fld::Search, "ui-creator-search-hint", "", 500.0, MODAL);
            let res = kit.node(body, Node { flex_direction: FlexDirection::Column, row_gap: px(4), ..default() });
            kit.commands.entity(res).insert(Results);
            let pager = kit.node(body, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
            kit.commands.entity(pager).insert(Pager);
            let r = kit.node(body, Node { column_gap: px(8), ..default() });
            button(&mut kit, r, "ui-creator-none-btn", Ctl::ResultNone, false, MODAL);
            button(&mut kit, r, "ui-creator-close", Ctl::Close, false, MODAL);
            first = Some(f);
            cr.rebuild_results = true;
        }
        Modal::Pictures(f) => {
            let (root, body) = kit.modal_ex(Title::Raw(field_label(&cr, f, &tr)), MODAL, Node { width: px(560), ..wide });
            kit.commands.entity(root).insert(ModalMark);
            kit.commands.entity(body).insert(body_node);
            let scroll = scroller(&mut kit, body, false, true);
            kit.commands.entity(scroll).insert(Node { max_height: px(380), ..scroll_node(false) });
            let grid = kit.node(scroll, Node { flex_wrap: FlexWrap::Wrap, column_gap: px(6), row_gap: px(6), ..default() });
            let cur = f.read(&cr.work.customize);
            let list: Vec<Choice> = cr.catalog.as_ref().and_then(|cat| cat.control(f).map(|c| choices_of(cat, c).to_vec())).unwrap_or_default();
            for (i, ch) in list.iter().enumerate() {
                let me = ch.value == cur;
                let tile = kit
                    .commands
                    .spawn((
                        Node {
                            width: px(TILE + 8.0),
                            border: UiRect::all(px(2)),
                            padding: UiRect::all(px(2)),
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            row_gap: px(2),
                            ..default()
                        },
                        BackgroundColor(th.ink_3.with_alpha(0.12)),
                        BorderColor::all(if me { th.accent } else { Color::NONE }),
                        Hit,
                        Focusable { layer: MODAL },
                        Interact::default(),
                        Ctl::PicPick(f, ch.value),
                        ChildOf(grid),
                    ))
                    .id();
                let area = kit.node(tile, Node { width: px(TILE), height: px(TILE), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() });
                if ch.icon != 0 {
                    kit.commands.entity(area).insert(Pic { src: PicSrc::Icon(ch.icon), drawn: 0, child: None });
                    kit.text(tile, n_text(&tr, i + 1), Style::Tiny, th.ink_2);
                } else {
                    // the game gives no picture here: the number, as before
                    kit.text(area, n_text(&tr, i + 1), Style::Small, th.ink_2);
                }
                if me || first.is_none() {
                    first = Some(tile);
                }
            }
            button(&mut kit, body, "ui-creator-close", Ctl::Close, false, MODAL);
        }
        Modal::Swatches(f) => {
            let (root, body) = kit.modal_ex(Title::Raw(field_label(&cr, f, &tr)), MODAL, Node { width: px(540), ..wide });
            kit.commands.entity(root).insert(ModalMark);
            kit.commands.entity(body).insert(body_node);
            let free = is_rgb(&cr, f);
            let now = cr.catalog.as_ref().and_then(|c| c.rgb_read(&cr.work.customize, f)).unwrap_or([0, 0, 0]);
            if free {
                // the colour, its three channels and its hexadecimal text; the palette below is a shortcut that fills them
                let top = kit.node(body, Node { column_gap: px(14), align_items: AlignItems::Center, ..default() });
                let view = kit.node(top, Node { width: px(96), height: px(54), border: UiRect::all(px(1)), flex_shrink: 0.0, ..default() });
                let edge = th.ink_3;
                kit.commands.entity(view).insert((BackgroundColor(rgb(now)), BorderColor::all(edge), Chip::Field(f)));
                let col = kit.node(top, Node { flex_direction: FlexDirection::Column, row_gap: px(6), ..default() });
                for (k, key) in [(0u8, "ui-creator-rgb-r"), (1, "ui-creator-rgb-g"), (2, "ui-creator-rgb-b")] {
                    let r = kit.node(col, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
                    let l = kit.text(r, tr.t(key), Style::Label, th.ink_2);
                    kit.commands.entity(l).insert(Node { width: px(22), ..default() });
                    let s = kit.slider(r, 0, 255, now[k as usize] as i32, MODAL, 300.0);
                    kit.commands.entity(s).insert(Ctl::Chan(f, k));
                    first.get_or_insert(s);
                }
                let r = kit.node(col, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
                kit.text(r, tr.t("ui-creator-rgb-hex"), Style::Label, th.ink_2);
                let hex = hex_of(now);
                let h = kit.field(r, "ui-creator-rgb-hex", &hex, 7, hex_char, true, 110.0, MODAL);
                kit.commands.entity(h).insert(Fld::Hex);
                cr.hex_seen = hex;
                kit.label(body, "ui-creator-rgb-palette", true, Style::Label, th.accent);
            }
            let scroll = if free { scroller(&mut kit, body, false, true) } else { body };
            if free {
                kit.commands.entity(scroll).insert(Node { max_height: px(190), ..scroll_node(false) });
            }
            let grid = kit.node(scroll, Node { flex_wrap: FlexWrap::Wrap, column_gap: px(3), row_gap: px(3), ..default() });
            let swatches = palette_of(&cr, f);
            let cur = f.read(&cr.work.customize);
            for s in swatches {
                let me = if free { s.rgb == now } else { s.index == cur };
                let e = kit
                    .commands
                    .spawn((
                        Node { width: px(28), height: px(22), border: UiRect::all(px(2)), ..default() },
                        BackgroundColor(rgb(s.rgb)),
                        BorderColor::all(if me { th.accent } else { Color::NONE }),
                        Hit,
                        Focusable { layer: MODAL },
                        Interact::default(),
                        Ctl::SwatchPick(f, s.index),
                        ChildOf(grid),
                    ))
                    .id();
                if (me && !free) || first.is_none() {
                    first = Some(e);
                }
            }
            button(&mut kit, body, "ui-creator-close", Ctl::Close, false, MODAL);
        }
    }
    if let Some(f) = first {
        focus.request = Some(f);
    }
}

fn palette_of(cr: &Cr, f: Field) -> Vec<xivsim_xivformats::creator::Swatch> {
    let Some(cat) = cr.catalog.as_ref() else { return Vec::new() };
    cat.control(f).and_then(|c| c.palette.as_ref()).or_else(|| cat.extras.iter().find(|e| e.field == f).and_then(|e| e.palette.as_ref())).map(|p| p.swatches.clone()).unwrap_or_default()
}

fn field_label(cr: &Cr, f: Field, tr: &Tr) -> String {
    match cr.catalog.as_ref().and_then(|c| c.control(f)).map(|c| c.label.clone()).filter(|l| !l.is_empty()) {
        Some(l) => l,
        None => tr.t("ui-creator-swatch-title"),
    }
}

fn build_results(mut kit: Kit, mut cr: ResMut<Cr>, res: Query<Entity, With<Results>>, pager: Query<Entity, With<Pager>>, tr: Res<Tr>) {
    if !cr.rebuild_results {
        return;
    }
    let (Ok(res), Ok(pager)) = (res.single(), pager.single()) else { return };
    cr.rebuild_results = false;
    let th = kit.theme.clone();
    kit.commands.entity(res).despawn_children();
    kit.commands.entity(pager).despawn_children();
    let Modal::Chooser(slot) = cr.modal else { return };
    let worn = match slot {
        GearSlot::Piece(s) => cr.work.piece(s).map(|p| p.item),
        GearSlot::MainHand => cr.work.main_hand.as_ref().map(|w| w.item),
        GearSlot::OffHand => cr.work.off_hand.as_ref().map(|w| w.item),
    };
    let from = cr.chooser.page * PAGE;
    for (id, name) in cr.chooser.found.iter().skip(from).take(PAGE) {
        let b = kit.button_ex(res, None, Some(name), false, MODAL);
        kit.commands.entity(b).insert((Ctl::Result(*id), Selected(worn == Some(*id))));
    }
    if cr.chooser.found.is_empty() {
        kit.label(res, "ui-creator-no-result", false, Style::Small, th.ink_3);
    }
    let pages = cr.chooser.found.len().div_ceil(PAGE).max(1);
    let b = kit.button_ex(pager, Some("ui-creator-prev"), None, false, MODAL);
    kit.commands.entity(b).insert(Ctl::PagePrev);
    let b = kit.button_ex(pager, Some("ui-creator-next"), None, false, MODAL);
    kit.commands.entity(b).insert(Ctl::PageNext);
    let t = tr.ta(
        "ui-creator-page",
        vec![("page", TextArg::Raw((cr.chooser.page + 1).to_string())), ("pages", TextArg::Raw(pages.to_string())), ("count", TextArg::Raw(cr.chooser.found.len().to_string()))],
    );
    kit.text(pager, t, Style::Small, th.ink_2);
}

/// The creator's game icons read the same files as its tables (the game folder and the overlay).
fn bind_icons(cr: Res<Cr>, mut icons: ResMut<crate::ui::icons::GameIcons>) {
    if let Some(d) = &cr.dir {
        icons.bind(d.clone());
    }
}

/// Draws the icons of the thumbnails once the game files give them.
fn pictures(mut commands: Commands, cr: Res<Cr>, mut icons: ResMut<crate::ui::icons::GameIcons>, mut pics: Query<(Entity, &mut Pic)>) {
    for (e, mut p) in &mut pics {
        let want = match p.src {
            PicSrc::Icon(i) => i,
            PicSrc::Current(f) => {
                let cur = f.read(&cr.work.customize);
                cr.catalog.as_ref().and_then(|cat| cat.control(f).and_then(|c| choices_of(cat, c).iter().find(|ch| ch.value == cur))).map(|ch| ch.icon).unwrap_or(0)
            }
        };
        if want != p.drawn {
            if let Some(c) = p.child.take() {
                commands.entity(c).despawn();
            }
            p.drawn = want;
        }
        if p.child.is_none() && want != 0 {
            if let Some(h) = icons.get(want) {
                let side = match p.src {
                    PicSrc::Icon(_) => TILE,
                    PicSrc::Current(_) => PORTRAIT_SIZE,
                };
                let c = commands.spawn((ImageNode::new(h), Node { width: px(side), height: px(side), ..default() }, ChildOf(e))).id();
                p.child = Some(c);
            }
        }
    }
}

/// A hexadecimal colour typed in the colour window is applied once it is complete.
fn hex_text(mut cr: ResMut<Cr>, fields: Query<(&Fld, &TextField)>, tr: Res<Tr>, mut s: ResMut<UiSettings>, mut dirty: ResMut<Dirty>, time: Res<Time<Real>>) {
    let Modal::Swatches(f) = cr.modal else { return };
    let Some((_, t)) = fields.iter().find(|(k, _)| **k == Fld::Hex) else { return };
    if t.value == cr.hex_seen {
        return;
    }
    cr.hex_seen = t.value.clone();
    let cur = cr.catalog.as_ref().and_then(|c| c.rgb_read(&cr.work.customize, f));
    if let Some(v) = parse_hex(&t.value).filter(|v| Some(*v) != cur) {
        cr.apply(Act::Rgb(f, v), &tr, &mut s, &mut dirty, time.elapsed_secs_f64());
    }
}

/// The text typed in the search window narrows the results.
fn search_text(mut cr: ResMut<Cr>, fields: Query<(&Fld, &TextField)>) {
    let Modal::Chooser(slot) = cr.modal else { return };
    let Some((_, t)) = fields.iter().find(|(k, _)| **k == Fld::Search) else { return };
    if t.value != cr.chooser.search {
        cr.chooser.search = t.value.clone();
        cr.chooser.page = 0;
        cr.search(slot);
    }
}

// ---- values ----

#[allow(clippy::too_many_arguments)]
fn sync(
    mut cr: ResMut<Cr>,
    tr: Res<Tr>,
    mut commands: Commands,
    pv: Res<Pv>,
    mut sels: Query<(Entity, &Ctl, &mut Choices, &SelectorParts)>,
    mut slides: Query<(&Ctl, &mut Slider)>,
    mut boxes: Query<(&Ctl, &mut Checkbox)>,
    mut text: Query<&mut Text>,
    mut chips: Query<(&Chip, &mut BackgroundColor)>,
    hexes: Query<(Entity, &HexText)>,
    mut fields: Query<(&Fld, &mut TextField)>,
) {
    if !cr.resync {
        return;
    }
    cr.resync = false;
    let c = cr.work.customize.clone();
    let Some(d) = cr.data.clone() else { return };
    let set_text = |text: &mut Query<&mut Text>, e: Entity, s: String| {
        if let Ok(mut t) = text.get_mut(e) {
            if t.0 != s {
                t.0 = s;
            }
        }
    };
    for (sel, ctl, mut ch, parts) in &mut sels {
        let (items, cur): (Vec<String>, usize) = match ctl {
            Ctl::Race => {
                let rs = races(&cr);
                (rs.iter().map(|r| d.creator.race_name(*r, c.gender).unwrap_or_else(|| n_text(&tr, r))).collect(), rs.iter().position(|r| *r == c.race).unwrap_or(0))
            }
            Ctl::Clan => {
                let ts = tribes(&cr);
                (ts.iter().map(|t| d.creator.tribe_name(*t, c.gender).unwrap_or_else(|| n_text(&tr, t))).collect(), ts.iter().position(|t| *t == c.tribe).unwrap_or(0))
            }
            Ctl::Gender => (vec![tr.t("ui-creator-gender-0"), tr.t("ui-creator-gender-1")], c.gender.min(1) as usize),
            Ctl::Scene => (
                SCENES.iter().map(|&(_, key)| tr.t(key)).collect(),
                SCENES.iter().position(|&(id, _)| id == cr.studio.scene).unwrap_or(0),
            ),
            Ctl::Lighting => (selectors::lighting_keys(cr.studio.scene).map(|key| tr.t(key)).to_vec(), usize::from(cr.studio.night)),
            Ctl::StaticPose => {
                let mut poses = vec![tr.t("ui-creator-studio-default")];
                poses.extend((1..=crate::game::studio::motion::STATIC_POSES.len())
                    .map(|i| format!("{} {i}", tr.t("ui-creator-studio-pose"))));
                (poses, usize::from(cr.studio.static_pose))
            }
            Ctl::Outfit => (OUTFITS.iter().map(|key| tr.t(key)).collect(), selectors::outfit_index(cr.outfit)),
            Ctl::PreviewJob => (JOBS.iter().map(|(_, name)| name.to_string()).collect(), JOBS.iter().position(|&(id, _)| id == cr.job).unwrap_or(0)),
            Ctl::Field(f) => {
                let Some(cat) = cr.catalog.as_ref() else { continue };
                let cur = f.read(&c);
                match cat.control(*f) {
                    Some(ctrl) => {
                        let vals = menu_values(cat, ctrl);
                        let mut items: Vec<String> = (0..vals.len()).map(|i| n_text(&tr, i + 1)).collect();
                        let at = vals.iter().position(|v| *v == cur).unwrap_or_else(|| {
                            // a value the menu does not list (an imported appearance): shown by its number, kept until changed
                            items.push(n_text(&tr, cur));
                            items.len() - 1
                        });
                        (items, at)
                    }
                    None => {
                        let Some(p) = cat.extras.iter().find(|e| e.field == *f).and_then(|e| e.palette.as_ref()) else { continue };
                        (p.swatches.iter().map(|s| n_text(&tr, s.index)).collect(), p.swatches.iter().position(|s| s.index == cur).unwrap_or(0))
                    }
                }
            }
            Ctl::Dye(slot, which) => {
                // a piece whose materials have no dye table takes no dye (the preview reads them: `chara::dyeable_slots`): the control
                // is greyed out and says so, instead of a choice that changes nothing
                let takes = match slot {
                    GearSlot::Piece(s) => pv.dyeable.get(crate::game::actors::chara::slot_code(*s)) != Some(&false),
                    _ => true,
                };
                if takes {
                    commands.entity(sel).remove::<kit::input::Disabled>();
                } else {
                    commands.entity(sel).insert(kit::input::Disabled);
                }
                let (d1, d2) = cr.dyes_of(*slot);
                let id = if *which == 0 { d1 } else { d2 };
                if !takes {
                    Choices::set(&mut ch, vec![tr.t("ui-creator-not-dyeable")], 0);
                    set_text(&mut text, parts.value_text, tr.t("ui-creator-not-dyeable"));
                    continue;
                }
                let mut items = vec![tr.t("ui-creator-none")];
                items.extend(d.wardrobe.dyes().iter().map(|x| x.name(d.language).to_string()));
                (items, if id == 0 { 0 } else { d.wardrobe.dyes().iter().position(|x| x.id == id).map(|i| i + 1).unwrap_or(0) })
            }
            Ctl::Glasses => {
                let mut items = vec![tr.t("ui-creator-none")];
                items.extend(d.glasses.iter().map(|(_, n)| n.clone()));
                let worn = cr.work.extras.glasses.filter(|g| g.row != 0 || g.set != 0);
                let at = match worn {
                    None => 0,
                    Some(g) => match d.glasses.iter().position(|(r, _)| *r == g.row && g.row != 0) {
                        Some(i) => i + 1,
                        None => {
                            // a model given directly (an imported design) that the sheet does not name: shown by its numbers
                            items.push(tr.ta("ui-creator-model", vec![("set", TextArg::Raw(g.set.to_string())), ("variant", TextArg::Raw(g.variant.to_string()))]));
                            items.len() - 1
                        }
                    },
                };
                (items, at)
            }
            // the piece worn: its name in the value, no list (the search window is the list)
            Ctl::Slot(slot) => {
                set_text(&mut text, parts.value_text, cr.item_name(*slot, &tr));
                continue;
            }
            Ctl::Class => {
                let mut items = vec![tr.t("ui-creator-none")];
                items.extend(crate::ui::icons::CLASSJOBS.iter().map(|j| j.to_string()));
                let now = cr.skin_class().0;
                let at = now.and_then(|n| crate::ui::icons::CLASSJOBS.iter().position(|j| *j == n)).map_or(0, |i| i + 1);
                (items, at)
            }
            _ => continue,
        };
        let shown = items.get(cur).cloned().unwrap_or_default();
        Choices::set(&mut ch, items, cur);
        set_text(&mut text, parts.value_text, shown);
    }
    let cat = cr.catalog.clone();
    let free = |f: Field| cat.as_ref().filter(|k| k.is_extended()).and_then(|k| k.rgb_read(&c, f));
    for (ctl, mut s) in &mut slides {
        let v = match ctl {
            Ctl::Slide(f) => cat.as_ref().map_or_else(|| f.read(&c), |k| k.shown(&c, *f)) as i32,
            Ctl::Chan(f, k) => match free(*f) {
                Some(v) => v[*k as usize] as i32,
                None => continue,
            },
            _ => continue,
        };
        if s.value != v {
            s.value = v;
        }
    }
    for (e, h) in &hexes {
        set_text(&mut text, e, free(h.0).map(hex_of).unwrap_or_default());
    }
    if let Modal::Swatches(f) = cr.modal {
        if let (Some(v), Some((_, mut t))) = (free(f), fields.iter_mut().find(|(k, _)| **k == Fld::Hex)) {
            // (a colour typed by hand stays as typed until it differs from the one shown)
            if parse_hex(&t.value) != Some(v) {
                t.value = hex_of(v);
                cr.hex_seen = t.value.clone();
            }
        }
    }
    for (ctl, mut b) in &mut boxes {
        let on = match ctl {
            Ctl::Flag(f, n) => f.read(&c) & (1 << n) != 0,
            Ctl::Switch(f) => f.read(&c) != 0,
            Ctl::Display(w) => w.read(&cr.work),
            Ctl::PreviewWeapon => cr.show_job_weapon,
            Ctl::EyesSame => cr.eyes_same,
            _ => continue,
        };
        if b.on != on {
            b.on = on;
        }
    }
    for (chip, mut bg) in &mut chips {
        let want = match chip {
            Chip::Field(f) => match free(*f) {
                Some(v) => rgb(v),
                None => palette_of(&cr, *f).iter().find(|s| s.index == f.read(&c)).map(|s| rgb(s.rgb)).unwrap_or(Color::NONE),
            },
            Chip::Dye(slot, which) => {
                let (d1, d2) = cr.dyes_of(*slot);
                let id = if *which == 0 { d1 } else { d2 };
                d.wardrobe.dye(id).map(|x| rgb(x.color)).unwrap_or(Color::NONE)
            }
        };
        if bg.0 != want {
            bg.0 = want;
        }
    }
}

/// The status texts: the notice, the folder step's error, the preview's time, the appearance's name.
#[allow(clippy::too_many_arguments)]
fn texts(
    cr: Res<Cr>,
    pv: Res<Pv>,
    room: Res<crate::game::studio::Backdrop>,
    tr: Res<Tr>,
    theme: Res<kit::theme::Theme>,
    mut q: ParamSet<(
        Query<(&mut Text, &mut TextColor, &mut Node), (With<NoticeText>, Without<LoadingText>)>,
        Query<&mut Text, With<ErrorText>>,
        Query<&mut Text, With<TimeText>>,
        Query<&mut Text, With<ActiveText>>,
    )>,
    mut loading: Query<&mut Node, With<LoadingText>>,
) {
    let say = |s: &Option<super::Say>| -> String {
        match s {
            Some((k, a)) => tr.ta(k, a.iter().map(|(n, v)| (n.as_str(), TextArg::Raw(v.clone()))).collect()),
            None => String::new(),
        }
    };
    let set = |t: &mut Text, s: String| {
        if t.0 != s {
            t.0 = s;
        }
    };
    // an error key (`…-err-…`) keeps the alert colour; information is in the neutral ink
    let tone = match &cr.notice {
        Some((k, _)) if k.contains("-err-") => theme.fail,
        _ => theme.ink_2,
    };
    for (mut t, mut col, mut node) in q.p0().iter_mut() {
        set(&mut t, say(&cr.notice));
        if col.0 != tone {
            col.0 = tone;
        }
        // (no text, no row: the page's row gap does not leave a hole)
        let want = if t.0.is_empty() { Display::None } else { Display::Flex };
        if node.display != want {
            node.display = want;
        }
    }
    for mut t in q.p1().iter_mut() {
        set(&mut t, say(&cr.folder_error));
    }
    for mut t in q.p2().iter_mut() {
        let s = match (pv.busy, pv.last, pv.failed) {
            (_, _, true) => tr.t("ui-creator-pv-failed"),
            _ if room.failed(cr.studio) => tr.t("ui-creator-load-failed"),
            (true, _, _) => tr.t("ui-creator-pv-busy"),
            _ => String::new(),
        };
        set(&mut t, s);
    }
    for mut t in q.p3().iter_mut() {
        set(&mut t, cr.sel.as_ref().map(|_| cr.work.name.clone()).unwrap_or_default());
    }
    for mut n in &mut loading {
        let want = if cr.busy { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
    }
}

// ---- scrolling ----

fn wheel(
    mut wheel: MessageReader<MouseWheel>,
    cr: Res<Cr>,
    drop: Res<kit::DropState>,
    mut q: Query<(&Scroller, &RelativeCursorPosition, &mut ScrollPosition, &ComputedNode)>,
) {
    let dy: f32 = wheel.read().map(|w| if w.unit == MouseScrollUnit::Line { w.y * 40.0 } else { w.y }).sum();
    if dy == 0.0 || drop.open {
        return;
    }
    let modal = cr.modal != Modal::None;
    for (s, rel, mut sp, n) in &mut q {
        if rel.cursor_over && s.modal == modal {
            let max = ((n.content_size().y - n.size().y) * n.inverse_scale_factor()).max(0.0);
            sp.y = (sp.y - dy).clamp(0.0, max);
        }
    }
}

/// What has the focus, in the journal (the keyboard checks read it: order of the controls, nothing lost).
fn log_focus(focus: Res<Focus>, ctls: Query<&Ctl>, mut last: Local<Option<Entity>>) {
    if focus.entity == *last {
        return;
    }
    *last = focus.entity;
    if let Some(e) = focus.entity {
        info!("XIVSIM_CREATOR focus {:?}", ctls.get(e).ok());
    }
}

/// The keyboard / pad focus brings its control into view in the area that holds it.
fn follow_focus(
    focus: Res<Focus>,
    parents: Query<&ChildOf>,
    mut areas: Query<(&mut ScrollPosition, &ComputedNode, &UiGlobalTransform), With<Scroller>>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform), Without<Scroller>>,
) {
    if focus.device == Device::Mouse {
        return;
    }
    let Some(e) = focus.entity else { return };
    let Ok((n, t)) = nodes.get(e) else { return };
    let mut at = e;
    while let Ok(p) = parents.get(at) {
        at = p.parent();
        if let Ok((mut sp, an, at_t)) = areas.get_mut(at) {
            let (top, bottom) = (t.translation.y - n.size().y * 0.5, t.translation.y + n.size().y * 0.5);
            let (a_top, a_bottom) = (at_t.translation.y - an.size().y * 0.5, at_t.translation.y + an.size().y * 0.5);
            let k = an.inverse_scale_factor();
            if top < a_top {
                sp.y = (sp.y - (a_top - top) * k).max(0.0);
            } else if bottom > a_bottom {
                sp.y += (bottom - a_bottom) * k;
            }
            return;
        }
    }
}
