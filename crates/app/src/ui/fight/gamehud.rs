//! The combat HUD drawn with the game's own interface layouts (theme "ffxiv" with the game files, docs/tech/ui-game-assets.md):
//! player cast bar (`castbar.uld`), target bar with its cast bar and statuses (`targetinfo.uld`), party list without a frame
//! (`partylist.uld`, one member component per seat), enmity list (`enemylist.uld`), action bar with icon frames and the
//! game's recast frames (`actionbar.uld`). Every element is an instance of the ULD's node tree (`kit::gfx::spawn_uld`):
//! relative positions, sizes, parts and fonts are the ULD's; this module only decides which nodes show and fills them
//! from the client's view. Widgets are placed by the ULD's own position (per mille of the screen, anchored by its
//! alignment). These anchors are inferred. The crops in ref/ui_hud constrain the contents of the widgets.
//!
//! While this HUD is active the kit keeps only shells for the replaced panels (party, enmity, target,
//! actions). The focus target, encounter info and timeline panels are shared by both themes.

use std::collections::HashMap;

use bevy::prelude::*;
use xivsim_sim_core::{EntityRef, GameSheet, Slot};

use super::super::icons::Icons;
use super::super::kit::gfx::{self, GameGfx, GameText, IconSlot, Opts, Root, Spawned, UldImage};
use super::super::kit::input::{Disabled, Hit, Interact, Pointer, UiBlock};
use super::super::kit::text::{self, Style};
use super::super::kit::touch::Compact;
use super::super::kit::{Activate, Theme};
use super::hud::{lb_label, HudPanel};
use super::hudlayout::Elem;
use super::{cast_of, find_npc, game_name, npc_name, role_short, seat_job, Memo, Targeting};
use crate::game::{Outbox, Shown, Static};
use crate::ui::keys::{Act, Bindings};

mod status;
mod target;

/// Measure a name once for a given game font, label and seat. A slow
/// font load must still replace an initially unmeasured name.
#[derive(Default)]
struct PartyLabel {
    key: Option<PartyLabelKey>,
    lang: String,
    nick: Option<String>,
    text: String,
}

#[derive(Clone, Copy, PartialEq)]
struct PartyLabelKey {
    bot: bool,
    sign_text: Option<super::nameplates::PartySign>,
    job: Option<u32>,
    level: Option<u8>,
    scale: f32,
}

impl PartyLabel {
    fn fitted(
        &mut self, st: &Static, shown: &Shown, tr: &super::super::kit::Tr,
        player: &xivsim_sim_core::view::PlayerView, gfx: &mut GameGfx, sign_text: Option<super::nameplates::PartySign>,
    ) -> &str {
        let nick = &shown.seat_nicks[player.slot.index()];
        let key = PartyLabelKey {
            sign_text,
            bot: player.pilot == xivsim_sim_core::Pilot::Bot, job: seat_job(st, player.slot),
            level: st.pack.manifest.pack.level, scale: gfx.sc,
        };
        if self.key == Some(key) && self.lang == tr.lang && self.nick == *nick {
            return &self.text;
        }
        let mut name = super::nameplates::player_label(st, shown, tr, player);
        if let Some(sign) = sign_text {
            name = format!("{} {name}", sign.text(tr));
        }
        self.key = Some(key);
        self.lang.clone_from(&tr.lang);
        self.nick.clone_from(nick);
        // As on PartyList, the boxed rank is followed by a space, Lv80
        // (axis_14 private glyphs) and the name clipped to node 17.
        self.text = if let Some(level) = key.level {
            let digits: String = level.to_string().chars().filter_map(|d| char::from_u32(0xE060 + d.to_digit(10)?)).collect();
            let head = format!(" \u{E06A}{digits} ");
            let width = gfx.drawn_width("axis_14", &head).unwrap_or_else(|| {
                self.key = None;
                0.
            });
            format!("{head}{}", gfx.ellipsize("axis_14", &name, 184. - width))
        } else {
            name
        };
        &self.text
    }
}

/// Entities of the built HUD.
#[derive(Resource, Default)]
pub struct GameHud {
    root: Option<Entity>,
    cast: Option<Spawned>,
    target: Option<Spawned>,
    party: Option<Spawned>,
    enemy_root: Option<Entity>,
    bar: Option<Entity>,
    /// enmity rows: npc -> (entities of the spawned entry, signature)
    enemies: Vec<(xivsim_sim_core::NpcId, Spawned)>,
    enemy_sig: Vec<(xivsim_sim_core::NpcId, bool)>,
    /// rows drawn dimmed (the enemy cannot be targeted)
    enemy_dim: HashMap<xivsim_sim_core::NpcId, bool>,
    slots: Vec<GSlot>,
    slot_sig: Option<(Option<Slot>, Vec<(u32, bool)>, String)>,
    strips: HashMap<Entity, status::Strip>,
    party_sig: [Option<Slot>; 8],
    party_labels: [PartyLabel; 8],
    party_signs: [Option<Entity>; 8],
    party_strips: [Option<Entity>; 8],
    /// party rows drawn greyed (KO member), by row
    party_dim: [bool; 8],
}

struct GSlot {
    aid: u32,
    key: String,
    total: f64,
    hit: Entity,
    lb_label: Option<(Entity, Entity)>,
    spawned: Spawned,
    shown: i32,
    disabled: bool,
}

// The ordinary cooldown ring has a bright orange finish at frame 80. A limit
// break outside its mechanic has no countdown, so give it a neutral tile.
fn lb_colors(blocked: bool) -> (BackgroundColor, TextColor) {
    if blocked {
        (BackgroundColor(Color::srgb(0.19, 0.20, 0.22)), TextColor(Color::srgb(0.72, 0.73, 0.74)))
    } else {
        (BackgroundColor(Color::NONE), TextColor(Color::WHITE))
    }
}

/// Click target of an action slot / party row / enmity row.
#[derive(Component)]
struct ActSlot(u32);
#[derive(Component)]
struct PartyHit(Slot);
#[derive(Component)]
struct EnemyHit(xivsim_sim_core::NpcId);

fn path(parts: &[u32]) -> Vec<u32> {
    parts.to_vec()
}

/// Node placed by the widget's own position: per mille of the screen, the corner / edge named by its alignment.
fn placed(align: u32, x: f32, y: f32, w: f32, h: f32) -> Node {
    let mut n = Node { position_type: PositionType::Absolute, width: px(w), height: px(h), ..default() };
    let (ax, ay) = (x / 10.0, y / 10.0);
    match align % 3 {
        0 => n.left = percent(ax),
        1 => {
            n.left = percent(ax);
            n.margin.left = px(-w / 2.0);
        }
        _ => {
            n.left = percent(ax);
            n.margin.left = px(-w);
        }
    }
    n.top = percent(ay);
    match align / 3 {
        0 => {}
        1 => n.margin.top = px(-h / 2.0),
        _ => n.margin.top = px(-h),
    }
    n
}

fn set_text(q: &mut Query<&mut GameText>, e: Option<Entity>, s: &str) {
    if let Some(mut t) = e.and_then(|e| q.get_mut(e).ok()) {
        if t.text != s {
            t.set(s);
        }
    }
}

fn show(q: &mut Query<&mut Node>, e: Option<Entity>, on: bool) {
    if let Some(mut n) = e.and_then(|e| q.get_mut(e).ok()) {
        let d = if on { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    }
}

/// Changes a node through `f`, touching it (and so re-running the layout) only when something differs.
fn edit(q: &mut Query<&mut Node>, e: Option<Entity>, f: impl FnOnce(&mut Node)) {
    if let Some(mut n) = e.and_then(|e| q.get_mut(e).ok()) {
        let mut c = n.clone();
        f(&mut c);
        if c != *n {
            *n = c;
        }
    }
}

fn set_width(q: &mut Query<&mut Node>, e: Option<Entity>, w: f32) {
    if let Some(mut n) = e.and_then(|e| q.get_mut(e).ok()) {
        if n.width != px(w) {
            n.width = px(w);
        }
    }
}

/// Row input and the queries of [`update`] (a system takes 16 parameters at most).
#[derive(bevy::ecs::system::SystemParam)]
pub struct Qs<'w, 's> {
    texts: Query<'w, 's, &'static mut GameText>,
    nodes: Query<'w, 's, &'static mut Node>,
    slots_img: Query<'w, 's, &'static mut ImageNode, With<IconSlot>>,
    uimg: Query<'w, 's, &'static mut UldImage>,
    party_hits: Query<'w, 's, &'static PartyHit>,
    enemy_hits: Query<'w, 's, &'static EnemyHit>,
    act_hits: Query<'w, 's, &'static ActSlot>,
    pointer: ResMut<'w, Pointer>,
}

/// Builds the HUD once the game theme is on and the ULD files have arrived; hides / shows it with the theme.
#[allow(clippy::too_many_arguments)]
pub fn build(mut commands: Commands, theme: Res<Theme>, mut gfx: ResMut<GameGfx>, mut hud: ResMut<GameHud>, mut roots: Query<&mut Node>, st: Option<Res<Static>>, hidden: Res<super::HudHidden>, compact: Res<Compact>) {
    let on = visible_when_game(&theme, &compact) && !hidden.0;
    if let Some(r) = hud.root {
        if let Ok(mut n) = roots.get_mut(r) {
            let d = if on { Display::Flex } else { Display::None };
            if n.display != d {
                n.display = d;
            }
        }
    }
    if !on || hud.root.is_some() || st.is_none() {
        return;
    }
    let Some(skin) = theme.game else { return };
    // every ULD is needed before anything is built (the HUD appears whole)
    let names = [skin.cast_bar, skin.target_info, skin.party_list, skin.enemy_list, skin.action_bar];
    let mut ready = true;
    for n in names {
        ready &= gfx.uld(n).is_some();
    }
    if !ready {
        return;
    }
    let root = commands.spawn((Node { position_type: PositionType::Absolute, left: px(0), right: px(0), top: px(0), bottom: px(0), ..default() }, GlobalZIndex(90))).id();
    hud.root = Some(root);

    // --- player cast bar: gauge nodes are hidden in the file and shown by the addon; the fill is the orange part
    let mut o = Opts::default();
    o.show = vec![path(&[3, 9, 10]), path(&[3, 9, 11]), path(&[3, 9, 12])];
    o.hide = vec![path(&[2]), path(&[3, 5]), path(&[3, 8, 2, 3]), path(&[3, 8, 2, 4]), path(&[3, 8, 2, 7])];
    o.parts = vec![(path(&[3, 9, 11]), 2, 4)];
    if let Some(s) = gfx::spawn_uld(&mut commands, &mut gfx, skin.cast_bar, Root::Widget(0), root, &o) {
        commands.entity(s.root).insert(placed(7, 510.0, 670.0, 218.0, 52.0));
        commands.entity(s.root).insert((Visibility::Inherited, Elem::new("g-cast"), UiTransform::default()));
        hud.cast = Some(s);
    }

    // --- target bar
    let mut o = Opts::default();
    // The target-of-target group [3], cast [10] and expected HP [21] are shown
    // by the addon according to the current view. [18] is a separate state icon.
    o.hide = vec![path(&[3]), path(&[10]), path(&[21]), path(&[18]), path(&[2])];
    // [10,11] uses Addon 1099 ("Interrupted"). It is not a countdown.
    // The target addon binds [10,12] to the action and [10,13] to progress.
    o.skip = vec![path(&[23]), path(&[10, 11])];
    if let Some(s) = gfx::spawn_uld(&mut commands, &mut gfx, skin.target_info, Root::Widget(0), root, &o) {
        commands.entity(s.root).insert((placed(1, 568.0, 70.0, 640.0, 132.0), Elem::new("g-target"), UiTransform::default()));
        target::mirror_arrow(&mut commands, &s);
        hud.target = Some(s);
    }

    // --- party list: a member per seat (shown as the seats are known)
    let mut o = Opts::default();
    // [2, 20] is the dark gradient behind the module (PartyList_Bg) and [2, 6] its title line: both shown
    o.hide = vec![path(&[2, 3]), path(&[2, 9, 18]), path(&[2, 9, 19]), path(&[21])];
    for k in 0..8u32 {
        let m = 10 + k;
        // Part 0 of PartyList_GaugeHP is the navy track with its light-blue rim.
        o.show.push(vec![2, 9, m, 12, 4, 12]);
        o.show.push(vec![2, 9, m, 13, 7]);
        // the fills (part 2 of the gauges: node 11 of the HP gauge, node 6 of the MP gauge), width set below
        o.show.push(vec![2, 9, m, 12, 4, 11]);
        o.show.push(vec![2, 9, m, 13, 6]);
        // the fills keep the file's own colours (multiply 100 %, no darkening): in combat the game's full gauge is a light
        // blue-white over the whole width (`ref/ui_hud/partylist_game_combat.png`), the empty part shows the dark track
        // [7] (21,36, 38 x 16: track = part 3 (node 9), fill = part 2 (node 8)) is the small bar under the job icon, the enmity
        // gauge: hidden here, shown at run time on the row of the aggro holder of the target only (user ruling 04/12), with
        // its rank text [2] ("A") hidden the same way. The white fill is tinted red (relevé sur capture du jeu).
        o.show.push(vec![2, 9, m, 7, 8]);
        o.show.push(vec![2, 9, m, 7, 9]);
        o.tint.push((vec![2, 9, m, 7, 8], ENMITY_TINT));
        for tail in [[3].as_slice(), &[7], &[8], &[10], &[12, 3], &[12, 4, 2], &[12, 4, 5], &[12, 4, 8], &[13, 4], &[13, 5], &[18], &[19], &[2]] {
            let mut p = vec![2, 9, m];
            p.extend_from_slice(tail);
            o.hide.push(p);
        }
        o.skip.push(vec![2, 9, m, 18]);
    }
    if let Some(s) = gfx::spawn_uld(&mut commands, &mut gfx, skin.party_list, Root::Widget(0), root, &o) {
        commands.entity(s.root).insert((placed(0, 22.0, 80.0, 380.0, 408.0), Elem::new("g-party"), UiTransform::default()));
        // each member's status strip sits where the component's own status cell is (263, 12)
        for k in 0..hud.party_strips.len() {
            if let Some(m) = s.get(&[2, 9, 10 + k as u32]) {
                let c = commands.spawn((Node { position_type: PositionType::Absolute, left: px(263), top: px(12), width: px(150), height: px(41), ..default() }, ChildOf(m))).id();
                hud.party_strips[k] = Some(c);
                let sign = Node {
                    position_type: PositionType::Absolute, display: Display::None,
                    left: px(0), top: px(16), width: px(28), height: px(28), ..default()
                };
                hud.party_signs[k] = Some(commands.spawn((sign, IconSlot, ImageNode::default(), ChildOf(m))).id());
            }
        }
        hud.party = Some(s);
    }

    // --- enmity list: entries are added as enemies appear. It hangs under the party list (a child of its box, below its
    // 408 px height plus the kit's gap) so the two never overlap whatever the window size: the ULD places it by per-mille
    // of the screen, which only clears the party list on a tall screen.
    // (its own movable element; the default position is under the party list, `hudlayout::default_of`)
    // (236 wide: the cast pill ends at 234, see CAST_X in `update`)
    let er = commands.spawn((Node { position_type: PositionType::Absolute, width: px(236), height: px(36), ..default() }, ChildOf(root), Elem::new("g-enemy"), UiTransform::default())).id();
    hud.enemy_root = Some(er);

    // --- action bar: slots are added when the seat's actions are known
    let bar = commands.spawn((Node { position_type: PositionType::Absolute, ..default() }, ChildOf(root), Elem::new("g-bar"), UiTransform::default())).id();
    hud.bar = Some(bar);
}

/// Multiply (percent per channel) of the white fill of the small enmity bar: the core of the first row's bar in
/// `ref/ui_hud/partylist_game_combat.png` reads about (255, 224, 230).
const ENMITY_TINT: [i16; 3] = [100, 88, 90];

/// Space between the big and the small MP digits, in small-digit advances (box to box, bearings apart): the ink gap on
/// `ref/ui_hud/partylist_game_combat.png` is 5.8 px for a 10 px advance (0.58); our glyphs' bearings add about 0.4, so the box gap
/// is 0.30 (measured on `captures/theme12/after_mp.png`) [relevé sur capture du jeu].
const MP_GAP_BOX: f32 = 0.30;

/// Share of its own alpha a greyed row keeps (enmity row of an enemy that cannot be targeted, party row of a KO member):
/// one value for both, taken from the enmity list's dimmed rows [ouvert: not read off a KO row of the game, none in `ref/`].
const DIM: f32 = 0.55;

fn visible_when_game(theme: &Theme, compact: &Compact) -> bool {
    !compact.on && theme.game.is_some() && gfx::available()
}

/// Only hand off after the game layouts have loaded. Otherwise the kit remains usable,
/// including while the web player is still reading the local game directory.
pub fn hide_replaced(
    theme: Res<Theme>, hud: Res<GameHud>, hidden: Res<super::HudHidden>, refs: Option<ResMut<super::hud::HudRefs>>,
    compact: Res<Compact>, mut panels: Query<(&HudPanel, &mut Visibility)>, mut commands: Commands,
) {
    let game = visible_when_game(&theme, &compact) && hud.root.is_some();
    if let Some(mut refs) = refs {
        if refs.game_panels != game {
            refs.game_panels = game;
            if game {
                for entity in [refs.party_body, refs.enmity_body, refs.actions] {
                    commands.entity(entity).despawn_children();
                }
            }
        }
    }
    // Compact layout owns Display, including the node it saves for rotation.
    for (panel, mut visibility) in &mut panels {
        match panel.id {
            "party" | "enmity" | "actions" => {
                let show = !game && !hidden.0;
                visibility.set_if_neq(if show { Visibility::Inherited } else { Visibility::Hidden });
            }
            // The kit's target system owns visibility while its panel is active.
            "target" if game || hidden.0 => { visibility.set_if_neq(Visibility::Hidden); }
            _ => {}
        }
    }
}
/// The values of every element, each frame.
#[allow(clippy::too_many_arguments)]
pub fn update(
    mut commands: Commands,
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    mut hud: ResMut<GameHud>,
    mut gfx: ResMut<GameGfx>,
    mut icons: ResMut<Icons>,
    mut memo: ResMut<Memo>,
    tr: Res<super::super::kit::Tr>,
    theme: Res<Theme>,
    qs: Qs,
    mut acts: MessageReader<Activate>,
    mut outbox: ResMut<Outbox>,
    mut t: ResMut<Targeting>,
    mut rig: ResMut<crate::game::control::Rig>,
    settings: Res<crate::ui::settings::UiSettings>,
    (compact, hidden, binds, mut ground, local): (Res<Compact>, Res<super::HudHidden>, Res<Bindings>, ResMut<super::ground::GroundPreview>, Option<Res<super::LocalPartySigns>>),
) {
    let _cost = super::super::kit::Cost::start();
    let (Some(st), true) = (st, visible_when_game(&theme, &compact) && hud.root.is_some() && !hidden.0) else {
        acts.clear();
        return;
    };
    let Some(v) = &shown.view else { return };
    let lang = tr.lang.clone();
    let Qs { mut texts, mut nodes, mut slots_img, mut uimg, party_hits, enemy_hits, act_hits, mut pointer } = qs;

    // clicks: party row / enmity row = target, action slot = use
    for a in acts.read() {
        if let Ok(p) = party_hits.get(a.0) {
            if v.players.iter().any(|member| member.slot == p.0) {
                t.select_party_member(p.0, shown.seat, &mut rig);
            }
        } else if let Ok(e) = enemy_hits.get(a.0) {
            if v.npcs.iter().any(|n| n.id == e.0 && n.targetable) {
                t.target = Some(EntityRef::Npc(e.0));
            }
        } else if let Ok(s) = act_hits.get(a.0) {
            if shown.seat.is_some() {
                ground.press(&st, &shown, s.0, t.target, &mut outbox);
            }
        }
    }

    let h = &mut *hud;
    let target = t.target;
    let order = settings.party_slots(shown.seat);
    let party: Vec<_> = order.iter().filter_map(|s| v.players.iter().find(|p| p.slot == *s)).collect();

    // ---------------------------------------------------------------- local ground cast
    if let Some(c) = &h.cast {
        let demo = std::env::var("XIVSIM_UI_DEMO_CAST").is_ok();
        let cast = ground.casting(&st, &shown);
        show(&mut nodes, Some(c.root), demo || cast.is_some());
        if let Some((aid, left, progress)) = cast {
            let name = game_name(&st, &lang, GameSheet::Action, aid);
            let title = if name.contains('#') { tr.t("ui-action-caster-lb") } else { name };
            set_text(&mut texts, c.get(&[3, 4]), &title);
            set_text(&mut texts, c.get(&[3, 7]), &format!("{left:.1}"));
            set_width(&mut nodes, c.get(&[3, 9, 11]), 160.0 * progress);
            // The CastBar widget owns its own icon component, separate from the hotbar.
            if let Some(img) = icons.action(aid) {
                for (path, &e) in &c.map {
                    if path.starts_with(&[3, 8]) {
                        if let Ok(mut icon) = slots_img.get_mut(e) {
                            if icon.image != img {
                                icon.image = img.clone();
                            }
                            show(&mut nodes, Some(e), true);
                        }
                    }
                }
            }
        } else if demo {
            set_text(&mut texts, c.get(&[3, 4]), "Sprint");
            set_text(&mut texts, c.get(&[3, 7]), "1.8");
            set_width(&mut nodes, c.get(&[3, 9, 11]), 160.0 * 0.6);
        }
    }

    // ---------------------------------------------------------------- target bar
    if let Some(tg) = &h.target {
        show(&mut nodes, Some(tg.root), target.is_some());
        if let Some(e) = target {
            let npc = find_npc(v, e);
            let seat_name = |s| party.iter().find(|p| p.slot == s)
                .map(|p| super::nameplates::player_label(&st, &shown, &tr, p))
                .unwrap_or_else(|| role_short(&st, &lang, s));
            let cast = npc.and_then(|n| cast_of(v, n));
            let name = match e {
                EntityRef::Player(s) => seat_name(s),
                EntityRef::Npc(id) => {
                    let rank = super::hostiles(&st, v).iter().position(|n| n.id == id);
                    let mut name = npc.map(|n| npc_name(&st, &lang, n)).unwrap_or_default();
                    if let Some(i) = rank {
                        name.insert(0, target::enemy_letter(i));
                    }
                    name
                }
            };
            // job icon for a seat (the node left of the name)
            let job = match e {
                EntityRef::Player(s) => seat_job(&st, s).and_then(|j| icons.job(j)),
                _ => None,
            };
            show(&mut nodes, tg.get(&[2]), job.is_some());
            if let (Some(img), Some(ent)) = (job, tg.get(&[2])) {
                if let Ok(mut i) = slots_img.get_mut(ent) {
                    if i.image != img {
                        i.image = img;
                    }
                }
            }
            let seat = party.iter().find(|p| EntityRef::Player(p.slot) == e);
            let hp = npc.and_then(|n| n.hp.as_ref());
            let percent = hp.map(|h| h.pct).or_else(|| seat.map(|p| if p.alive { 100.0 } else { 0.0 }));
            let room = target::name_room(percent.is_some(), cast.is_some());
            set_text(&mut texts, tg.get(&[16]), &gfx.ellipsize("axis_14", &name, room));
            let max = hp.and_then(|h| h.max_hp).or_else(|| seat.and_then(|p| st.pack.party_roles.get(p.slot.key())?.hp.map(u64::from)));
            let other = npc.and_then(|n| n.aggro).and_then(|s| {
                let i = party.iter().position(|p| p.slot == s)?;
                let label = format!("{} {}", target::seat_number(i), seat_name(s));
                Some((gfx.ellipsize("axis_14", &label, 150.0), party[i].alive))
            });
            target::refresh(tg, &mut nodes, &mut texts, &mut uimg, npc.is_some(), percent, max, other, &lang);
            // Cast duration is shown separately in the simulator's timeline.
            show(&mut nodes, tg.get(&[10]), cast.is_some());
            if let Some((aid, done, total)) = cast {
                let action = memo.game(&st, &lang, GameSheet::Action, aid);
                set_text(&mut texts, tg.get(&[10, 12]), &gfx.ellipsize("axis_14", &action, 196.0));
                set_width(&mut nodes, tg.get(&[10, 13]), 188.0 * (done / total).clamp(0.0, 1.0) as f32);
            }
        }
    }

    // ---------------------------------------------------------------- party list: one member per seat
    if let Some(p) = &h.party {
        // title line (the game's text is in the Addon sheet, not collected: the label is the locales')
        set_text(&mut texts, p.get(&[2, 6]), &tr.t("ui-hud-party-title"));
        let list = &party;
        let sig = std::array::from_fn(|i| list.get(i).map(|p| p.slot));
        let mut own_row = false;
        for k in 0..8usize {
            let m = 10 + k as u32;
            let pl = list.get(k);
            show(&mut nodes, p.get(&[2, 9, m]), pl.is_some());
            let Some(pl) = pl else { continue };
            let me = shown.seat == Some(pl.slot);
            // enmity bar + rank "A": only on the member holding the aggro of the NPC the local player targets
            let holder = matches!(target, Some(EntityRef::Npc(_)))
                && target.and_then(|t| find_npc(v, t)).is_some_and(|n| n.targetable && n.aggro == Some(pl.slot));
            show(&mut nodes, p.get(&[2, 9, m, 7]), holder);
            show(&mut nodes, p.get(&[2, 9, m, 2]), holder);
            set_text(&mut texts, p.get(&[2, 9, m, 2]), if holder { "A" } else { "" });
            // a KO member is shown greyed (the game's component 1007: no MP gauge, the row dimmed), no "KO" text
            let dead = !pl.alive;
            show(&mut nodes, p.get(&[2, 9, m, 13]), !dead);
            let row_path = [2u32, 9, m];
            let built = p.get(&[2, 9, m, 12, 4, 11]).is_some_and(|e| uimg.get(e).is_ok());
            if built && h.party_dim[k] != dead {
                h.party_dim[k] = dead;
                let f = if dead { DIM } else { 1.0 / DIM };
                for (key, e) in p.map.iter().filter(|(key, _)| key.starts_with(&row_path)) {
                    let _ = key;
                    // the job icon is a plain image (no ULD part): dimmed through its colour
                    if let Ok(mut i) = slots_img.get_mut(*e) {
                        i.color = if dead { Color::srgba(1.0, 1.0, 1.0, DIM) } else { Color::WHITE };
                    }
                    if let Ok(mut u) = uimg.get_mut(*e) {
                        u.alpha *= f;
                        u.drawn = None;
                    }
                    if let Ok(mut t) = texts.get_mut(*e) {
                        let c = t.tint.to_srgba();
                        t.tint = Color::srgba(c.red, c.green, c.blue, c.alpha * f);
                    }
                }
            }
            let sign = super::nameplates::party_sign(pl.slot, local.as_deref());
            let img = sign.and_then(|s| icons.ui_icon(s.icon));
            let slot = h.party_signs[k];
            show(&mut nodes, slot, img.is_some());
            let fallback = if let (Some(image), Some(mut node)) = (img, slot.and_then(|e| slots_img.get_mut(e).ok())) {
                if node.image != image {
                    node.image = image;
                }
                None
            } else {
                sign
            };
            let who = h.party_labels[pl.slot.index()].fitted(&st, &shown, &tr, pl, &mut gfx, fallback);
            set_text(&mut texts, p.get(&[2, 9, m, 14, 17]), who);
            // place number in its box: glyphs E08F + n (E090 = boxed 1 ... E098 = boxed 9) of the same font
            let boxed = target::seat_number(k);
            set_text(&mut texts, p.get(&[2, 9, m, 14, 15, 16]), boxed.encode_utf8(&mut [0; 4]));
            if me {
                // the widget's marker (node 2/7: the white L in a blue square of `PartyList_Buff`) sits at the top left of the
                // own seat's icon: the node's (0, 30) plus the 40 px pitch of the member components
                edit(&mut nodes, p.get(&[2, 7]), |n| {
                    n.top = px(30.0 + 40.0 * k as f32);
                    n.display = Display::Flex;
                });
                own_row = true;
            }
            // the sim has no player HP / MP: the gauges are full while the seat lives, empty on the KO mark
            // (the values under them are the pack's maxima, see below)
            let f = if pl.alive { 1.0 } else { 0.0 };
            // job icon node (the 32 x 32 image with no atlas part)
            if let Some(e) = p.get(&[2, 9, m, 11]) {
                let job = seat_job(&st, pl.slot).and_then(|j| icons.job(j));
                show(&mut nodes, Some(e), job.is_some());
                if let (Some(img), Ok(mut i)) = (job, slots_img.get_mut(e)) {
                    if i.image != img {
                        i.image = img;
                    }
                }
            }
            // HP fill = node 11 of the gauge (part 2); node 8 (part 8, yellow) is the shield overlay, node 5 the heal
            // overlay: both stay hidden, nothing simulates them. The fill parts are drawn as the file holds them (no tint).
            for part in [p.get(&[2, 9, m, 12, 4, 11]), p.get(&[2, 9, m, 13, 6])] {
                set_width(&mut nodes, part, 96.0 * f);
            }
            // HP / MP values under the gauges (nodes 2 of the HP gauge component 1004 and 2 / 3 of the MP gauge 1005: right
            // aligned, MiedingerMid 12 with the ULD's edge colour; the MP's last two digits are the small node 3, size 10).
            // The sim has no HP model: current = maximum, the values are the pack's (party.toml `hp` / `mp`); a seat
            // without them shows nothing.
            let role = st.pack.party_roles.get(pl.slot.key());
            // a KO seat has 0 HP (the gauge above is empty too)
            let hp = role.and_then(|r| r.hp).map(|x| if pl.alive { x.to_string() } else { "0".to_string() }).unwrap_or_default();
            let (mp_big, mp_small) = match role.and_then(|r| r.mp) {
                Some(m) => (format!("{}", m / 100), format!("{:02}", m % 100)),
                None => (String::new(), String::new()),
            };
            set_text(&mut texts, p.get(&[2, 9, m, 12, 2]), &hp);
            set_text(&mut texts, p.get(&[2, 9, m, 13, 2]), &mp_big);
            set_text(&mut texts, p.get(&[2, 9, m, 13, 3]), &mp_small);
            // the two halves touch (`ref/ui_hud/partylist_game_combat.png`, "100" + small "00": the ink gap is MP_GAP_INK small
            // digit advances); the file's boxes leave 22 units between their right edges, the game's code closes it: the big
            // part's box now ends where the small part's text starts, less the gap
            if !mp_small.is_empty() {
                let w3 = gfx.drawn_width("miedingermid_10", &mp_small).unwrap_or(0.0);
                let adv = w3 / mp_small.chars().count().max(1) as f32;
                // node 3 (5, width 88) is right aligned: its text starts at 93 - w3. Node 2's box is cut to its own text
                // (so its alignment inside the 88 wide box no longer matters) and ends at that start less the gap
                let w2 = gfx.drawn_width("miedingermid_12", &mp_big).unwrap_or(0.0).ceil();
                edit(&mut nodes, p.get(&[2, 9, m, 13, 2]), |n| {
                    n.width = px(w2);
                    n.left = px(93.0 - w3 - MP_GAP_BOX * adv - w2);
                });
            }

        }
        if !own_row {
            show(&mut nodes, p.get(&[2, 7]), false);
        }
        // AddonPartyList (141589a90) sums the offset of the first row, the
        // row pitch times (count - 1) and 8 units under the last row. Read
        // the pitch from the ULD, without walking every leaf each frame.
        let bg = p.get(&[2, 20]);
        show(&mut nodes, bg, !list.is_empty());
        if h.party_sig != sig && p.get(&[2, 9, 10]).is_some_and(|e| nodes.get(e).is_ok()) {
            let pxv = |v: Val| if let Val::Px(x) = v { x } else { 0.0 };
            let geo = |e: Option<Entity>| e.and_then(|e| nodes.get(e).ok()).map(|n| (pxv(n.top), pxv(n.height)));
            if let (Some((top, _)), Some((group, _)), Some((first, height)), Some((next, _))) =
                (geo(bg), geo(p.get(&[2, 9])), geo(p.get(&[2, 9, 10])), geo(p.get(&[2, 9, 11])))
            {
                let bottom = group + first + height + (next - first) * list.len().saturating_sub(1) as f32;
                edit(&mut nodes, bg, |n| n.height = px((bottom - top + 8.0).max(0.0)));
            }
            for (k, (&old, &new)) in h.party_sig.iter().zip(&sig).enumerate() {
                let Some(row) = p.get(&[2, 9, 10 + k as u32]).filter(|_| old != new) else { continue };
                // A pointer release belongs to the member shown when the press began.
                if pointer.pressed == Some(row) {
                    pointer.pressed = None;
                }
                if let Some(slot) = new {
                    commands.entity(row).insert((Hit, Interact::default(), PartyHit(slot), UiBlock));
                } else {
                    commands.entity(row).remove::<(Hit, Interact, PartyHit, UiBlock)>();
                }
            }
            h.party_sig = sig;
        }
    }

    // ---------------------------------------------------------------- enmity list
    if let (Some(er), Some(skin)) = (h.enemy_root, theme.game) {
        let list = super::enmity_rows(&st, &lang, v, &mut memo, target);
        let want: Vec<(xivsim_sim_core::NpcId, bool)> = list.iter().map(|n| (n.id, n.targeted)).collect();
        let ids_same = h.enemies.len() == want.len() && h.enemies.iter().zip(&want).all(|((a, _), (b, _))| a == b);
        if !ids_same {
            commands.entity(er).despawn_children();
            h.enemies.clear();
            h.enemy_dim.clear();
            for (i, (id, _)) in want.iter().enumerate() {
                let mut o = Opts::default();
                // as in the game (captures `ref/ui_hud/game_4k/enemylist_*`): a round mark at the left, the lettered name, a small
                // gauge under it; the cartouche (16: the highlighted frame) only on the target's row, none on the others
                o.hide = vec![path(&[2]), path(&[15]), path(&[14]), path(&[16, 17]), path(&[16]), path(&[3, 5]), path(&[3, 7]), path(&[3, 8])];
                if let Some(s) = gfx::spawn_uld(&mut commands, &mut gfx, skin.enemy_list, Root::Component(1001), er, &o) {
                    commands.entity(s.root).insert((Node { position_type: PositionType::Absolute, left: px(0), top: px(i as f32 * 36.0), width: px(224), height: px(36), ..default() }, Hit, Interact::default(), EnemyHit(*id), UiBlock));
                    h.enemies.push((*id, s));
                }
            }
        }
        // Rows as the file lays them out (enemylist.uld, component 1001, 224 x 36) and as the game shows them (captures
        // `ref/ui_hud/game_4k/enemylist_*`, relevé sur capture du jeu): the round mark at the left (12), the boxed letter
        // and the name at (22, 2) 192 x 20, the small gauge under the name (9: 20,16 60 x 16), no percentage. An incantation
        // adds the cast gauge right of the HP gauge and the action's name over it (see CAST_X below). The target's row has
        // the highlighted frame (16), the others none.
        // Entities that cannot be targeted (chakrams, Liquid Rage) are dimmed and take the other mark (R34).
        // Row height: the root node of component 1001 in the file (36). The pitch is that height with no gap: in the captures
        // the gauges of two rows are 46.3 px apart for a 77 px full gauge (the file's 60), i.e. 36.1 units [relevé sur capture
        // du jeu, enemylist_p1_dolls.png]; the file lays one row only, the list's spacing is the game's code.
        let row_h = gfx
            .uld(skin.enemy_list)
            .and_then(|u| u.components.iter().find(|c| c.id == 1001).and_then(|c| c.nodes.first().map(|n| n.h as f32)))
            .unwrap_or(36.0);
        let (row_h, gap) = (row_h, 0.0f32);
        // A cast, as the file lays it (component 1001): the action's text [3/4] at (95, 6) 110 x 20, right aligned, over the
        // chip [3/5] (88, 6, 124 x 20, nine-grid 8 / 8), both 4 units under the name's box [3/6] (22, 2, 192 x 20); the cast
        // gauge [3/7, 3/8] at y 16, on the line of the small HP gauge [9] (20, 16). The rows are drawn in the file's order:
        // name, then chip, then text (the game then reads the action over the end of a long name; here the name is cut, R37).
        // Captures (`ref/ui_hud/game_4k/enemylist_p2_chakrams.png`, `_p2_rage.png`, `_p3_stasis.png`, `_p3_inception.png`;
        // 1.283 px per unit from the 77 px HP gauge = 60 units): the vertical offsets are the file's (action line 4.4 units
        // under the name's, the dark pill's lower edge on the gauge's top); the cast gauge is moved and stretched by the
        // game's code: its left end 105 px (81.8 units) right of the HP gauge's, 169 px (131.7 units) long, i.e. x 101, width
        // 131; the action's text ends 2 units before the gauge's end, the pill 2 units after it, its left end 7 units
        // before the text (file: 7); texts longer than about 122 units are cut with an ellipsis ("Cristal du juge...")
        // [relevé sur capture du jeu].
        // the small HP gauge of a row: parts 5 (fill) and 6 (track) of the file's part list 2, 60 x 16
        const GAUGE_W: f32 = 60.0;
        const GAUGE_H: f32 = 16.0;
        const CAST_X: f32 = 101.0;
        const CAST_W: f32 = 131.0;
        const TEXT_RIGHT: f32 = CAST_X + CAST_W - 2.0;
        // the action's text is cut with an ellipsis at the gauge's width (from its start to where the text ends)
        const TEXT_MAX: f32 = TEXT_RIGHT - CAST_X;
        // the name's box starts at x 22 in the file (node [3/6])
        const NAME_X: f32 = 22.0;
        const CHIP_PAD_L: f32 = 7.0;
        const CHIP_PAD_R: f32 = 4.0;
        let mut y = 0.0;
        for ((id, s), n) in h.enemies.iter().zip(list.iter()) {
            debug_assert!(*id == n.id);
            edit(&mut nodes, Some(s.root), |r| {
                r.top = px(y);
                r.height = px(row_h);
            });
            y += row_h + gap;
            // dimmed (not targetable): every image and text of the row at part of its own alpha, the mark in its other colour
            let dim = !n.targetable;
            let rank = n.rank;
            // (only once the row's entities exist: they are spawned through commands, a frame later than the row)
            let built = s.get(&[12, 13]).is_some_and(|e| uimg.get(e).is_ok());
            if built && h.enemy_dim.get(id).copied().unwrap_or(false) != dim {
                h.enemy_dim.insert(*id, dim);
                let k = if dim { DIM } else { 1.0 / DIM };
                for e in s.map.values() {
                    if let Ok(mut u) = uimg.get_mut(*e) {
                        u.alpha *= k;
                        u.drawn = None;
                    }
                    if let Ok(mut t) = texts.get_mut(*e) {
                        let c = t.tint.to_srgba();
                        t.tint = Color::srgba(c.red, c.green, c.blue, c.alpha * k);
                    }
                }
                if let Some(Ok(mut u)) = s.get(&[12, 13]).map(|e| uimg.get_mut(e)) {
                    u.part = if dim { 1 } else { 0 };
                    u.drawn = None;
                }
            }
            let cast = n.cast.as_ref().map(|(_, d, t)| (*d, *t));
            let label = n.cast.as_ref().map(|(name, _, _)| gfx.ellipsize("axis_12", name, TEXT_MAX)).unwrap_or_default();
            let has_label = !label.is_empty();
            // the chip: as wide as its text plus its margins, the text right aligned in its box
            let text_w = if has_label { gfx.drawn_width("axis_12", &label).unwrap_or(0.0).ceil() } else { 0.0 };
            let text_x = TEXT_RIGHT - text_w;
            let chip_x = text_x - CHIP_PAD_L;
            let chip_w = (text_w + CHIP_PAD_L + CHIP_PAD_R).max(24.0);
            // R37 (deliberate departure from the game, which draws the action over the end of the name): while a cast is shown
            // the name's box ends one space (axis_12) before the action's text, so the name is cut with an ellipsis there and
            // the two never overlap; without a cast it has the file's whole 192 wide box.
            let name_room = if has_label { (text_x - gfx.drawn_width("axis_12", " ").unwrap_or(0.0) - NAME_X).clamp(0.0, 192.0) } else { 192.0 };
            // boxed letter A, B, C... (private glyphs U+E071.. of the font, as the boxed numbers of the party list), then the name
            let letter = target::enemy_letter(rank);
            let name = format!("{letter}{}", gfx.ellipsize("axis_12", &n.name, name_room - 16.0));
            set_text(&mut texts, s.get(&[3, 6]), &name);
            edit(&mut nodes, s.get(&[3, 6]), |nn| nn.width = px(name_room));
            set_text(&mut texts, s.get(&[3, 4]), &label);
            // the action's text keeps its dark edge two physical pixels wide: in the captures it stays legible where it
            // crosses the entity's name (the pill is translucent) [relevé sur capture du jeu]
            if let Some(Ok(mut t)) = s.get(&[3, 4]).map(|e| texts.get_mut(e)) {
                if t.edge_px != 2 {
                    t.edge_px = 2;
                }
            }
            show(&mut nodes, s.get(&[3, 5]), has_label);
            edit(&mut nodes, s.get(&[3, 5]), |c| {
                c.left = px(chip_x);
                c.width = px(chip_w);
            });
            edit(&mut nodes, s.get(&[3, 4]), |t| {
                t.left = px(text_x);
                t.width = px(text_w.max(1.0));
            });
            // cast gauge (only while casting), on the HP gauge's line
            show(&mut nodes, s.get(&[3, 7]), cast.is_some());
            show(&mut nodes, s.get(&[3, 8]), cast.is_some());
            // [3/8] (part 11, drawn first) is the dark track, [3/7] (part 10, white, alpha 204, drawn over it) the fill that
            // grows with the cast: the captures show a grey fill from the left over a dark track (`enemylist_p2_chakrams.png`)
            edit(&mut nodes, s.get(&[3, 8]), |g| {
                g.left = px(CAST_X);
                g.width = px(CAST_W);
            });
            edit(&mut nodes, s.get(&[3, 7]), |g| g.left = px(CAST_X));
            if let Some((done, total)) = cast {
                set_width(&mut nodes, s.get(&[3, 7]), CAST_W * (done / total.max(0.01)).clamp(0.0, 1.0) as f32);
            }
            // the small HP gauge is on every row in the captures, the untargetable chakrams' too (grey, full): an entity
            // without an HP figure shows it full
            show(&mut nodes, s.get(&[9]), true);
            // capture aid (debug, like XIVSIM_UI_DEMO_CAST): XIVSIM_UI_DEMO_HP=<percent> forces every row's HP share
            let demo_hp = std::env::var("XIVSIM_UI_DEMO_HP").ok().and_then(|s| s.parse::<f64>().ok());
            let pct = demo_hp.or(n.hp_pct).unwrap_or(100.0);
            // The fill [9/10] and the track [9/11] are two parts of the same 60 x 16 size, both at (0, 0) of the gauge: the
            // fill is the track's left share, cut (not squeezed: its left end keeps the art's own shape) at a whole number
            // of physical pixels, at least one while there is HP, so its origin and height are the track's at any scale
            // The fill's art is colored from x 4 to x 56 only [measured in enemylist.uld's atlas, alpha by column]: the share
            // of HP is the share of that body, cut from the body's left edge (0 % = nothing, 100 % = its right edge),
            // not of the 60 wide part, whose first transparent columns made a low share invisible.
            let frac = (pct / 100.0).clamp(0.0, 1.0) as f32;
            let (left, span) = gfx.colored_span(skin.enemy_list, 2, 5).unwrap_or((0.0, GAUGE_W));
            let (fill_w, crop) = gfx::gauge_cut(left, span, GAUGE_W, frac, gfx.sc);
            for part in [10u32, 11] {
                edit(&mut nodes, s.get(&[9, part]), |g| {
                    g.left = px(0);
                    g.top = px(0);
                    g.height = px(GAUGE_H);
                });
            }
            set_width(&mut nodes, s.get(&[9, 10]), fill_w);
            if let Some(Ok(mut u)) = s.get(&[9, 10]).map(|e| uimg.get_mut(e)) {
                if (u.crop_x - crop).abs() > 1e-5 {
                    u.crop_x = crop;
                }
            }
            show(&mut nodes, s.get(&[16]), target == Some(EntityRef::Npc(n.id)));
        }
        // the list's box holds its rows (the rows are absolute children): HUD layout and the nameplates' mask see its real size
        edit(&mut nodes, Some(er), |r| r.height = px(y.max(row_h)));
        h.enemy_sig = want;
    }

    // ---------------------------------------------------------------- action bar
    if let (Some(bar), Some(skin)) = (h.bar, theme.game) {
        let seat = shown.seat;
        let list: Vec<_> = super::hotbar(&st, seat).collect();
        let me = seat.and_then(|s| v.players.iter().find(|p| p.slot == s));
        let want = Some((seat, list.iter().map(|a| (a.id, icons.action(a.id).is_some())).collect(), lang.clone()));
        if h.slot_sig != want {
            h.slot_sig = want;
            commands.entity(bar).despawn_children();
            h.slots.clear();
            let n = list.len();
            commands.entity(bar).insert(placed(7, 500.0, 880.0, (34.0 + 45.0 * n as f32 + 30.0).max(1.0), 72.0));
            for (i, a) in list.iter().enumerate() {
                let mut o = Opts::default();
                // states the addon shows by animation: halo, glow, pressed flash, charge and queue marks
                let base = [3u32, 2];
                let mut hide: Vec<Vec<u32>> = vec![vec![3, 2, 6, 11], vec![3, 2, 6, 7], vec![3, 2, 6, 12], vec![3, 2, 6, 19], vec![3, 2, 2], vec![3, 2, 4], vec![3, 2, 6, 8], vec![3, 2, 6, 10]];
                // the frame's own recast overlays start empty and are driven below
                hide.push(vec![3, 2, 6, 16, 17]);
                hide.push(vec![3, 2, 6, 14]);
                o.hide = hide;
                let lb = lb_label(&tr, a.effect).or_else(|| {
                    // Older HUD archives can lack the PLD and DRK icons.
                    (a.effect == xivsim_sim_core::ActionEffectKind::Invulnerability && icons.action(a.id).is_none())
                        .then(|| tr.t(&format!("ui-action-short-{}", a.key.replace('_', "-"))))
                });
                if lb.is_some() {
                    o.show.extend([vec![2], vec![3, 2, 20]]);
                }
                let _ = base;
                if let Some(s) = gfx::spawn_uld(&mut commands, &mut gfx, skin.action_bar, Root::Component(1005), bar, &o) {
                    commands.entity(s.root).insert(Node { position_type: PositionType::Absolute, left: px(34.0 + 45.0 * i as f32 - 12.0), top: px(0), width: px(72), height: px(72), ..default() });
                    // Bound the permanent LB hit area to the tile so its disabled state
                    // does not claim the overlapping margin of the neighbouring action.
                    let icon = s.get(&[3, 2, 20]);
                    let hit = if lb.is_some() { icon.unwrap_or(s.root) } else { s.root };
                    commands.entity(hit).insert((Hit, Interact::default(), ActSlot(a.id), UiBlock));
                    commands.entity(hit).insert(super::super::kit::widgets::Tooltip(game_name(&st, &lang, GameSheet::Action, a.id)));
                    let disabled = super::limit_break_blocked(a, v, me);
                    if disabled {
                        commands.entity(hit).insert(Disabled);
                    }
                    let lb_label = if let (Some(label), Some(icon)) = (lb, icon) {
                        // The icon node exists even when the action has no game icon.
                        let (fill, ink) = lb_colors(disabled);
                        let label_box = commands.spawn((
                            Node {
                                position_type: PositionType::Absolute,
                                width: percent(100),
                                height: percent(100),
                                border_radius: BorderRadius::all(px(4)),
                                align_items: AlignItems::Center,
                                justify_content: JustifyContent::Center,
                                ..default()
                            },
                            fill,
                            ChildOf(icon),
                        )).id();
                        let text = commands.spawn((
                            text::text(label, Style::H2, ink.0),
                            Node { padding: UiRect::horizontal(px(3)), ..default() },
                            BackgroundColor(Color::srgba(0.06, 0.06, 0.08, 0.9)),
                            ChildOf(label_box),
                        )).id();
                        Some((label_box, text))
                    } else {
                        None
                    };
                    h.slots.push(GSlot { aid: a.id, key: a.key.clone(), total: a.recast, hit, lb_label, spawned: s, shown: -1, disabled });
                }
            }
        }
        // icons (when they arrive) and recast frames
        let alive = me.is_some_and(|p| p.alive);
        for (i, s) in h.slots.iter_mut().enumerate() {
            let blocked = list.iter().find(|a| a.id == s.aid).is_some_and(|a| super::limit_break_blocked(a, v, me));
            if blocked != s.disabled {
                s.disabled = blocked;
                if blocked {
                    commands.entity(s.hit).try_insert(Disabled);
                } else {
                    commands.entity(s.hit).try_remove::<Disabled>();
                }
                if let Some((tile, label)) = s.lb_label {
                    let (fill, ink) = lb_colors(blocked);
                    commands.entity(tile).try_insert(fill);
                    commands.entity(label).try_insert(ink);
                }
            }
            // The ULD text node is available only after the slot's spawn commands run.
            if let Some(key) = Act::slot(i) {
                set_text(&mut texts, s.spawned.get(&[2]), &binds.text(key, &tr));
            }
            if let (Some(img), Some(e)) = (icons.action(s.aid), s.spawned.get(&[3, 2, 20])) {
                if let Ok(mut i) = slots_img.get_mut(e) {
                    if i.image != img {
                        i.image = img;
                    }
                    let tint = if blocked { Color::srgb(0.55, 0.55, 0.55) } else { Color::WHITE };
                    if i.color != tint {
                        i.color = tint;
                    }
                }
            }
            let left = me.filter(|_| !blocked).and_then(|p| p.recasts.get(&s.key)).map(|t| (*t as f64 - v.run_tick as f64) / 60.0).filter(|l| *l > 0.0);
            let frac = match left {
                _ if blocked => 0.0,
                _ if !alive => 1.0,
                Some(l) => (l / s.total.max(0.1)).clamp(0.0, 1.0),
                None => 0.0,
            };
            // the game's recast frames: 81 parts of the sheet, a growing dark wedge (index = share of the recast left)
            let idx = (frac * 80.0).ceil() as i32;
            if idx != s.shown && nodes.get_mut(s.spawned.root).is_ok() {
                s.shown = idx;
                let (a, b) = (s.spawned.get(&[3, 2, 6, 16, 17]), s.spawned.get(&[3, 2, 6, 14, 15]));
                for (ent, list) in [(a, 4u32), (b, 1u32)] {
                    if let Some(ent) = ent {
                        if let Ok(mut u) = uimg.get_mut(ent) {
                            u.list = list;
                            u.part = idx.max(0) as u32;
                            u.drawn = None;
                        }
                    }
                }
                show(&mut nodes, s.spawned.get(&[3, 2, 6, 16, 17]), idx > 0);
                show(&mut nodes, s.spawned.get(&[3, 2, 6, 14]), idx > 0);
            }
            let txt = left.map(|l| format!("{}", l.ceil() as i64)).unwrap_or_default();
            set_text(&mut texts, s.spawned.get(&[3, 2, 6, 9]), &txt);
            show(&mut nodes, s.spawned.get(&[3, 2, 6, 9]), !txt.is_empty());
        }
    }

    // ---------------------------------------------------------------- status strips
    if let Some(e) = h.target.as_ref().and_then(|t| t.get(&[23])) {
        let statuses = match target {
            Some(EntityRef::Player(s)) => party.iter().find(|p| p.slot == s).map(|p| p.statuses.as_slice()),
            Some(EntityRef::Npc(id)) => v.npcs.iter().find(|n| n.id == id).map(|n| n.statuses.as_slice()),
            None => None,
        };
        h.strips.entry(e).or_default().sync(&mut commands, &mut texts, &mut icons, &st, &lang, e, status::Layout::Target, statuses.unwrap_or_default(), v.run_tick);
    }
    for (k, &strip) in h.party_strips.iter().enumerate() {
        let Some(e) = strip else { continue };
        let statuses = party.get(k).map_or(&[][..], |p| p.statuses.as_slice());
        h.strips.entry(e).or_default().sync(&mut commands, &mut texts, &mut icons, &st, &lang, e, status::Layout::Member, statuses, v.run_tick);
    }
}

pub struct GameHudPlugin;

impl Plugin for GameHudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GameHud>();
    }
}

/// Forget the built HUD when the fight ends (its entities go with the fight's).
pub fn reset(world: &mut World) {
    crate::game::reset_resource::<GameHud>(world);
}
