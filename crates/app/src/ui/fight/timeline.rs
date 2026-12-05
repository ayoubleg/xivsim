//! Cactbot-style timeline (docs/tech/ui.md "Timeline façon cactbot"): the coming entries of the current phase with a
//! countdown and a bar that fills as each one approaches, imminent ones highlighted, past ones dropping off. Driven
//! by the sim time of the client view, so it follows pause, speed and rewind. The data and the fill rule are common to
//! every theme; the look of a row is the theme's (`kit/theme.rs`, `tl_*`): ffxiv = cactbot's "lippe" skin to the letter
//! (a row of the text line's height, a thin framed bar at its top, label and countdown over it with an amber blurred
//! glow, each value cited with its CSS selector), strike = a line of text above a thin framed bar.
//!
//! Entries: the rows of the pack's `phases/<p>/hud_timeline.toml` (`PhaseFiles::hud_timeline`): which actions come from
//! cactbot's timeline of the fight, when from the sim itself (snapshot and cast time measured on the journal of a run,
//! tools/hud_timeline/gen_hud_timeline.py), under the game's action names in the language of the interface (by id; the
//! row's own `name` only when the locale files have none). Only a pack with no such file for the phase falls back on the
//! casts LEARNED from the runs of this machine (recorded from the client view when a cast starts, kept in the local
//! settings per pack / phase / strat; the strip draws them too, so they are still recorded). The mechanic blocks of the
//! strip (the pack's `[[start]]`) are NOT entries: a block start is not a snapshot, the zero of a row must be one.
//!
//! Toggles: T shows / hides it, Shift+T switches its skin (themed / classic flat bars); both also in the settings.

use bevy::prelude::*;
use xivsim_pack::HudRow;
use xivsim_sim_core::{GameRef, GameSheet};

use super::super::kit::gameskin::DecoNode;
use super::super::kit::gfx::{self, GameText, Glow};
use super::super::kit::plate::PlateMaterial;
use super::super::kit::widgets::PanelHead;
use super::super::kit::text::Style;
use super::super::kit::widgets::BarFill;
use super::super::kit::Kit;
use super::super::settings::{Dirty, SeenCast, TimelineSkin, UiSettings};
use super::hud::HudRefs;
use super::set_text;
use crate::game::{Shown, Static};
use crate::ui::keys::{Act, Bindings};

/// Seconds ahead the widget looks; rows shown at most.
const AHEAD: f64 = 30.0;
const ROWS: usize = 6;
/// "imminent" threshold, seconds before the snapshot (strike look: gold bar and text).
const SOON: f64 = 5.0;
/// seconds an entry stays (full bar, 0.0) after its snapshot.
const DROP: f64 = 0.6;
/// longest label shown (characters) before the "…"; the row also clips what would still overflow.
const LABEL_MAX: usize = 22;

/// Fill rule. The zero of an entry is its SNAPSHOT `t + dur` (end of the cast when there is one, instant of the effect
/// otherwise). Returns `(bar, cast)`: `bar` fills linearly over the announce window and is full exactly at the snapshot;
/// `cast` is the share of the cast elapsed (0 before it starts, 1 at its end = the snapshot), drawn as a second layer.
pub fn fractions(now: f64, t: f64, dur: f64, window: f64) -> (f64, f64) {
    let to = t + dur - now;
    let bar = (1.0 - to / window).clamp(0.0, 1.0);
    let cast = if dur > 0.0 { ((now - t) / dur).clamp(0.0, 1.0) } else { 0.0 };
    (bar, cast)
}

/// The casts the widget lists at `now`, nearest snapshot first, at most `ROWS`: those whose snapshot (`t + cast_s`) is
/// inside the window, kept shortly after it. Only real casts: the mechanic blocks of the strip (`[[start]]` of the
/// pack's timeline) are not entries, a block start is not a snapshot.
fn upcoming(now: f64, seen: &[SeenCast]) -> Vec<SeenCast> {
    let mut v: Vec<SeenCast> = seen.iter().filter(|c| c.t + c.cast_s + DROP >= now && c.t + c.cast_s <= now + AHEAD).cloned().collect();
    v.sort_by(|a, b| (a.t + a.cast_s).total_cmp(&(b.t + b.cast_s)));
    v.truncate(ROWS);
    v
}

/// The pack rows the widget lists at `now`: rows are sorted by snapshot, those whose snapshot is inside the window (kept
/// shortly after it), nearest first, at most `ROWS`.
fn pack_window(now: f64, rows: &[HudRow]) -> &[HudRow] {
    let from = rows.partition_point(|r| r.t + DROP < now);
    let to = rows.partition_point(|r| r.t <= now + AHEAD);
    let w = &rows[from.min(to)..to];
    &w[..w.len().min(ROWS)]
}

/// Label of a pack row: the game names of its action ids (`aid`, then `alt`) in `lang`, joined with "/" when a choice
/// picks one of them; the row's own `name` when the locale files have none of them.
fn pack_label(st: &Static, lang: &str, r: &HudRow) -> String {
    let mut names: Vec<String> = Vec::new();
    for id in std::iter::once(r.aid).chain(r.alt.iter().copied()) {
        if let Some(n) = st.loc.game_name_opt(lang, GameRef { sheet: GameSheet::Action, id }) {
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    if names.is_empty() {
        return r.name.clone().unwrap_or_else(|| super::game_name(st, lang, GameSheet::Action, r.aid));
    }
    names.join("/")
}

fn trunc(s: &str) -> String {
    if s.chars().count() <= LABEL_MAX {
        s.to_string()
    } else {
        let mut o: String = s.chars().take(LABEL_MAX - 1).collect();
        o.truncate(o.trim_end().len());
        o.push('…');
        o
    }
}

fn key_of(st: &Static, shown: &Shown) -> Option<String> {
    let v = shown.view.as_ref()?;
    let phase = st.defs.phases.get(v.phase as usize)?;
    Some(format!("{}/{}/{}", st.pack.id(), phase.id, st.req.strat))
}

/// Records the casts that start (deduplicated on time and action), for the next attempts.
pub fn learn(st: Option<Res<Static>>, shown: Res<Shown>, mut s: ResMut<UiSettings>, mut dirty: ResMut<Dirty>, time: Res<Time<Real>>) {
    let _cost = super::super::kit::Cost::start();
    let Some(st) = st else { return };
    let Some(v) = &shown.view else { return };
    let Some(key) = key_of(&st, &shown) else { return };
    let mut new = Vec::new();
    for n in &v.npcs {
        let Some(c) = n.cast.as_ref().filter(|c| c.bar && c.cast_s > 0.0) else { continue };
        let t = c.start_tick as f64 / 60.0;
        new.push(SeenCast { t, aid: c.aid, caster: n.name_id, cast_s: c.cast_s });
    }
    if new.is_empty() {
        return;
    }
    let list = s.bypass_change_detection().learned.entry(key).or_default();
    let mut changed = false;
    for c in new {
        if !list.iter().any(|o| o.aid == c.aid && (o.t - c.t).abs() < 0.3) {
            list.push(c);
            changed = true;
        }
    }
    if changed {
        list.sort_by(|a, b| a.t.total_cmp(&b.t));
        s.set_changed();
        dirty.mark(time.elapsed_secs_f64());
    }
}

/// One row of the widget.
#[derive(Clone, PartialEq)]
struct Entry {
    t: f64,
    dur: f64,
    label: String,
    cast: bool,
}

#[derive(Component)]
pub struct TlRow;

fn rgba8(c: Color) -> [u8; 4] {
    let s = c.to_srgba();
    [(s.red * 255.0).round() as u8, (s.green * 255.0).round() as u8, (s.blue * 255.0).round() as u8, (s.alpha * 255.0).round() as u8]
}

/// The text of a lippe row: the theme's text colour over its blurred glow (`tl_text_*`, lippe.css `text` part), drawn in
/// the game font of the body style, no outline. Without the game's files (or a theme with no game skin) it is a plain
/// kit text. Returns the entity (a `GameText` box or a `Text`) for later updates.
fn lippe_text(kit: &mut Kit, parent: Entity, s: String) -> Entity {
    let th = kit.theme.clone();
    match th.game.filter(|_| gfx::available()) {
        Some(skin) => {
            let mut g = GameText::new(&skin.body.name(), s, 0, 0);
            g.glow = Some(Glow { fill: rgba8(th.tl_text), color: rgba8(th.tl_text_glow), blur: th.tl_text_blur, shadows: th.tl_text_shadows.to_vec(), bold: th.tl_bold });
            kit.commands.spawn((g, Node::default(), ChildOf(parent))).id()
        }
        None => kit.text(parent, s, Style::Body, th.tl_text),
    }
}

/// Bare panel (`Theme::tl_bare`): the panel is built by `hud.rs` like the other HUD panels (plate, game window art, title,
/// padding); this takes the window off the root and leaves the rows. The root stays the HUD element (`Elem`, position,
/// layout-mode overlay and hide toggle), only what it draws goes. Idempotent, each frame, as the game art is built a
/// frame or two after the panel.
type BareQ<'w, 's> = (Query<'w, 's, &'static mut Node>, Query<'w, 's, &'static Children>, Query<'w, 's, (), With<PanelHead>>, Query<'w, 's, (), With<DecoNode>>, Query<'w, 's, (), With<MaterialNode<PlateMaterial>>>);

fn strip_frame(commands: &mut Commands, r: &HudRefs, (nodes, kids, heads, decos, plates): &mut BareQ) {
    if plates.get(r.timeline_root).is_ok() {
        commands.entity(r.timeline_root).remove::<MaterialNode<PlateMaterial>>();
    }
    if let Ok(mut n) = nodes.get_mut(r.timeline_root) {
        if n.border != UiRect::ZERO || n.padding != UiRect::ZERO {
            n.border = UiRect::ZERO;
            n.padding = UiRect::ZERO;
        }
    }
    if let Ok(mut n) = nodes.get_mut(r.timeline_body) {
        if n.padding != UiRect::ZERO {
            n.padding = UiRect::ZERO;
        }
    }
    let Ok(children) = kids.get(r.timeline_root) else { return };
    for c in children.iter() {
        if heads.get(c).is_ok() || decos.get(c).is_ok() {
            if let Ok(mut n) = nodes.get_mut(c) {
                if n.display != Display::None {
                    n.display = Display::None;
                }
            }
        }
    }
}

/// What the widget keeps of a row between frames: the two fill layers, the label and the countdown.
#[derive(Clone, Copy)]
pub struct Live {
    pub fill: Entity,
    pub castfill: Entity,
    pub label: Entity,
    pub count: Entity,
}

#[allow(clippy::too_many_arguments)]
pub fn widget(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    mut kit: Kit,
    refs: Option<Res<super::hud::HudRefs>>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time<Real>>,
    mut vis: Query<&mut Visibility>,
    mut texts: Query<&mut Text>,
    mut gtexts: Query<&mut GameText>,
    mut fills: Query<&mut BarFill>,
    mut styled: (Query<&mut TextColor>, Query<&mut BackgroundColor>, BareQ),
    mut memo: ResMut<super::Memo>,
    mut sig: Local<Option<(Vec<(i64, String)>, TimelineSkin, String, &'static str)>>,
    (mut live, binds): (Local<Vec<Live>>, Res<Bindings>),
) {
    let _cost = super::super::kit::Cost::start();
    let (Some(st), Some(r)) = (st, refs) else { return };
    let r: &HudRefs = &r;
    if kit.theme.tl_bare {
        strip_frame(&mut kit.commands, r, &mut styled.2);
    }
    if binds.just_pressed(Act::TimelineSkin, &keys) {
        s.timeline_skin = if s.timeline_skin == TimelineSkin::Themed { TimelineSkin::Classic } else { TimelineSkin::Themed };
        dirty.mark(time.elapsed_secs_f64());
    } else if binds.just_pressed(Act::Timeline, &keys) {
        s.timeline_shown = !s.timeline_shown;
        dirty.mark(time.elapsed_secs_f64());
    }
    if let Ok(mut vv) = vis.get_mut(r.timeline_root) {
        let want = if s.timeline_shown { Visibility::Inherited } else { Visibility::Hidden };
        if *vv != want {
            *vv = want;
        }
    }
    let Some(v) = &shown.view else { return };
    let lang = kit.tr.lang.clone();
    let now = v.phase_tick as f64 / 60.0;
    // entries of this phase in the window (labels through the memo)
    let mut rows: Vec<Entry> = Vec::new();
    let hud = st.defs.phases.get(v.phase as usize).and_then(|p| st.pack.phase(&p.id)).map_or(&[][..], |p| &p.hud_timeline[..]);
    if !hud.is_empty() {
        for r in pack_window(now, hud) {
            rows.push(Entry { t: r.t - r.cast_s, dur: r.cast_s, label: pack_label(&st, &lang, r), cast: true });
        }
    } else if let Some(k) = key_of(&st, &shown) {
        if let Some(l) = s.learned.get(&k) {
            for c in upcoming(now, l) {
                rows.push(Entry { t: c.t, dur: c.cast_s, label: memo.game(&st, &lang, GameSheet::Action, c.aid), cast: true });
            }
        }
    }
    let want = Some((rows.iter().map(|e| ((e.t * 100.0) as i64, e.label.clone())).collect::<Vec<_>>(), s.timeline_skin, lang.clone(), kit.theme.id));
    if *sig != want {
        *sig = want;
        live.clear();
        kit.commands.entity(r.timeline_body).despawn_children();
        let th = kit.theme.clone();
        if rows.is_empty() {
            kit.label(r.timeline_body, "ui-tl-empty", false, Style::Small, th.ink_3);
        }
        for e in rows.iter() {
            let classic = s.timeline_skin == TimelineSkin::Classic;
            // filled at creation: text and fractions are those of this frame, not empty until the next
            let (bar, cast) = fractions(now, e.t, e.dur, AHEAD);
            let to = (e.t + e.dur - now).max(0.0);
            let txt = memo.num(&kit.tr, "ui-tl-in", "t", to, if to < 10.0 { 1 } else { 0 });
            let edge_w = if classic { 0.0 } else { th.tl_edge_w };
            let track_node = |top: bool| Node {
                height: px(th.tl_bar_h + 2.0 * edge_w),
                overflow: Overflow::clip(),
                border: UiRect::all(px(edge_w)),
                border_radius: if classic { BorderRadius::ZERO } else { BorderRadius::all(px(th.tl_radius)) },
                position_type: if top { PositionType::Absolute } else { PositionType::Relative },
                left: px(0),
                right: px(0),
                top: px(0),
                ..default()
            };
            let (row, track, label, count);
            if th.tl_lippe {
                // lippe: the row is as high as a text line (raidboss.css `.timer-bar`); the thin framed bar sits at its top
                // (lippe.css `timerbar-bg`, `timerbar-fg`: height 5px, top 0) and the text (`text-container`: top 0) is laid
                // over it from the same top, so it crosses the bar and goes on below it
                row = kit.commands.spawn((Node { height: px(th.tl_row_h), margin: UiRect::bottom(px(th.tl_gap)), flex_shrink: 0.0, ..default() }, TlRow, ChildOf(r.timeline_body))).id();
                track = kit.commands.spawn((track_node(true), BackgroundColor(if classic { th.classic_track } else { th.tl_track }), BorderColor::all(th.tl_edge), ChildOf(row))).id();
                if !classic {
                    kit.commands.entity(track).insert(BoxShadow::new(th.tl_edge, px(0), px(0), px(0), px(th.tl_glow)));
                }
                let over = kit.commands.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(0),
                        right: px(0),
                        top: px(0),
                        bottom: px(0),
                        padding: UiRect::horizontal(px(th.tl_pad)),
                        align_items: AlignItems::Start,
                        justify_content: JustifyContent::SpaceBetween,
                        ..default()
                    },
                    ChildOf(row),
                )).id();
                // the countdown keeps its width and a gap, the label (cut by `trunc`) is what gives way
                label = lippe_text(&mut kit, over, trunc(&e.label));
                count = lippe_text(&mut kit, over, txt);
                kit.commands.entity(count).entry::<Node>().and_modify(|mut n| {
                    n.flex_shrink = 0.0;
                    n.margin.left = px(8);
                });
            } else {
                // strike: a line (label left, countdown right) above a thin framed bar
                row = kit.node(r.timeline_body, Node { flex_direction: FlexDirection::Column, margin: UiRect::bottom(px(th.tl_gap)), ..default() });
                kit.commands.entity(row).insert(TlRow);
                let line = kit.node(row, Node { align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, margin: UiRect::bottom(px(2)), ..default() });
                let ink = if e.cast { th.ink } else { th.accent_text };
                label = kit.text(line, trunc(&e.label), if classic { Style::Small } else { Style::Body }, ink);
                count = kit.text(line, txt, Style::Num, th.ink);
                track = kit.commands.spawn((track_node(false), BackgroundColor(if classic { th.classic_track } else { th.tl_track }), BorderColor::all(th.tl_edge), ChildOf(row))).id();
                // the label may shrink and is clipped by the row, the countdown keeps its width and a gap before it
                kit.commands.entity(label).entry::<Node>().and_modify(|mut n| {
                    n.min_width = px(0);
                    n.flex_shrink = 1.0;
                    n.overflow = Overflow::clip();
                });
                kit.commands.entity(count).entry::<Node>().and_modify(|mut n| {
                    n.flex_shrink = 0.0;
                    n.margin.left = px(8);
                });
            }
            let layer = |kit: &mut Kit, color: Color, k: f64| {
                kit.commands.spawn((Node { position_type: PositionType::Absolute, left: px(0), top: px(0), bottom: px(0), width: percent(k as f32 * 100.0), ..default() }, BarFill(k as f32), BackgroundColor(color), ChildOf(track))).id()
            };
            let fill = layer(&mut kit, if classic { th.classic_fill } else { th.tl_fill }, bar);
            let castfill = layer(&mut kit, th.tl_cast, cast);
            live.push(Live { fill, castfill, label, count });
        }
    }
    let themed_strike = !kit.theme.tl_lippe && s.timeline_skin == TimelineSkin::Themed;
    // countdowns and fills: zero = snapshot (end of the cast)
    for (i, e) in rows.iter().enumerate() {
        let Some(lv) = live.get(i).copied() else { continue };
        let to = (e.t + e.dur - now).max(0.0);
        let txt = memo.num(&kit.tr, "ui-tl-in", "t", to, if to < 10.0 { 1 } else { 0 });
        let (bar, cast) = fractions(now, e.t, e.dur, AHEAD);
        for (ent, k) in [(lv.fill, bar), (lv.castfill, cast)] {
            if let Ok(mut f) = fills.get_mut(ent) {
                let k = k as f32;
                if (f.0 - k).abs() > 0.002 {
                    f.0 = k;
                }
            }
        }
        if let Ok(mut g) = gtexts.get_mut(lv.count) {
            g.set(&txt);
        } else {
            set_text(&mut texts, lv.count, &txt);
        }
        if themed_strike {
            // imminent: the bar turns to the "soon" colour, the texts to gold; casting ones are in plain ink
            let hot = to < SOON;
            let th = &kit.theme;
            if let Ok(mut c) = styled.1.get_mut(lv.fill) {
                let want = if hot { th.tl_fill_soon } else { th.tl_fill };
                if c.0 != want {
                    c.0 = want;
                }
            }
            let want = if hot { th.time } else if e.cast { th.ink } else { th.accent_text };
            for t in [lv.label, lv.count] {
                if let Ok(mut c) = styled.0.get_mut(t) {
                    if c.0 != want {
                        c.0 = want;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_is_the_snapshot_and_bar_is_full_there() {
        // cast of 4 s starting at t = 20: snapshot at 24
        let f = |now| fractions(now, 20.0, 4.0, 30.0);
        let (b, c) = f(0.0); // 24 s ahead of a 30 s window: bar at 1 - 24/30
        assert!((b - 0.2).abs() < 1e-9 && c == 0.0);
        let (b, c) = f(-6.0);
        assert!(b.abs() < 1e-9 && c == 0.0);
        let (b, c) = f(20.0); // cast starts: bar 1 - 4/30, cast layer empty
        assert!((b - (1.0 - 4.0 / 30.0)).abs() < 1e-9 && c == 0.0);
        let (b, c) = f(22.0); // mid-cast
        assert!((b - (1.0 - 2.0 / 30.0)).abs() < 1e-9 && (c - 0.5).abs() < 1e-9);
        assert_eq!(f(24.0), (1.0, 1.0)); // snapshot: both full
        assert_eq!(f(25.0), (1.0, 1.0)); // after: stays full
    }

    #[test]
    fn only_casts_make_rows_ordered_by_snapshot() {
        let c = |t: f64, aid: u32, cast_s: f64| SeenCast { t, aid, caster: 0, cast_s };
        // a mechanic block is not a cast: with nothing learned, nothing is listed (whatever the pack's start points)
        assert!(upcoming(60.0, &[]).is_empty());
        // 66.08 + 3 = 69.08 comes before 63 + 8 = 71; 40 + 4 = 44 is past, 120 is out of the window
        let l = [c(63.0, 1, 8.0), c(66.08, 2, 3.0), c(40.0, 3, 4.0), c(120.0, 4, 3.0)];
        let u = upcoming(60.0, &l);
        assert_eq!(u.iter().map(|c| c.aid).collect::<Vec<_>>(), vec![2, 1]);
        // the zero of the row is the snapshot, and the bar is full there
        assert_eq!(fractions(69.08, u[0].t, u[0].cast_s, AHEAD).0, 1.0);
    }

    #[test]
    fn pack_rows_are_windowed_by_snapshot_and_capped() {
        let r = |t: f64, aid: u32| HudRow { t, aid, alt: vec![], source: 0, cast_s: 0.0, name: None };
        let rows = [r(5.0, 1), r(59.8, 2), r(61.0, 3), r(62.0, 4), r(63.0, 5), r(64.0, 6), r(65.0, 7), r(66.0, 8), r(95.0, 9)];
        // 5 is past, 59.8 is kept 0.6 s after its snapshot, 95 is beyond the 30 s window; six rows at most
        let w = pack_window(60.0, &rows);
        assert_eq!(w.iter().map(|r| r.aid).collect::<Vec<_>>(), vec![2, 3, 4, 5, 6, 7]);
        assert_eq!(pack_window(60.5, &rows).first().map(|r| r.aid), Some(3));
        assert!(pack_window(100.0, &rows).is_empty() && pack_window(0.0, &[]).is_empty());
        assert_eq!(pack_window(64.0, &rows).last().map(|r| r.aid), Some(8), "95 is 31 s ahead: out");
        assert_eq!(pack_window(65.5, &rows).last().map(|r| r.aid), Some(9), "95 is 29.5 s ahead: in");
    }

    #[test]
    fn instant_entry_has_no_cast_layer() {
        assert_eq!(fractions(10.0, 25.0, 0.0, 30.0).1, 0.0);
        assert!((fractions(10.0, 25.0, 0.0, 30.0).0 - 0.5).abs() < 1e-9);
        assert_eq!(fractions(25.0, 25.0, 0.0, 30.0), (1.0, 0.0));
    }

    #[test]
    fn long_labels_are_cut_with_an_ellipsis() {
        assert_eq!(trunc("Short"), "Short");
        let t = trunc("Chaleur de l'Absolu et autres choses");
        assert!(t.ends_with('…') && t.chars().count() <= LABEL_MAX);
    }
}
