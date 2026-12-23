//! Timeline strip (bottom, collapsible; docs/tech/ui.md "Bande de timeline"): the whole phase as a band built from the
//! pack (mechanics as blocks, start points as diamonds, learned casts as ticks), fail marks where the fails happened,
//! the cursor at sim time. Click a block / a fail mark or drag along the band = host seek; pause and speed 1/4 .. 4.
//! Only the session's host may move time: for another client the strip follows but its controls are disabled (the
//! permission check is `Shown::is_host`, set from the lobby).

use bevy::prelude::*;
use xivsim_session::HostCtl;
use xivsim_sim_core::RunMode;

use super::choices::{target_of, ChoiceUi, OpensChoices};
use super::super::kit::gfx::GameGfx;
use super::super::kit::input::{rect_of, Disabled, Draggable, Focusable, Hit, Interact, Steps, UiBlock};
use super::super::kit::plate::Look;
use super::super::kit::text::Style;
use super::super::kit::widgets::{cut, ControlLabel, Selected, Tooltip};
use super::super::kit::{Activate, DragMsg, DragPhase, Kit, StepMsg};
use super::super::settings::{Dirty, UiSettings};
use super::Memo;
use crate::game::{Outbox, Shown, Static};

const SPEEDS: [(u16, u16); 5] = [(1, 4), (1, 2), (1, 1), (2, 1), (4, 1)];

/// Height of the band (px), and of the row of phase blocks a full pull adds on top of it.
const BAND_H: f32 = 104.0;
const PHASE_ROW: f32 = 16.0;

/// The strip's root node. The same seek band is used in both layouts.
#[derive(Component)]
pub struct StripRoot;

#[derive(Resource)]
pub struct StripRefs {
    root: Entity,
    desktop: Entity,
    mobile: MobileControls,
    band_wrap: Entity,
    band: Entity,
    marks: Entity,
    casts: Entity,
    fails: Entity,
    cursor: Entity,
    clock: Entity,
    transport: Transport,
    speeds: Vec<Entity>,
    collapse: Entity,
    host_note: Entity,
}

struct MobileControls {
    row: Entity,
    transport: Transport,
    speed: Entity,
    clock: Entity,
    expand: Entity,
}

struct Transport {
    back: Entity,
    play: Entity,
    ahead: Entity,
}

impl Transport {
    fn buttons(&self) -> [Entity; 3] {
        [self.back, self.play, self.ahead]
    }
}

// Equal flexible sides keep the playback button on the centre of the ruler,
// independently of the clock width, the speed selection and the guest label.
fn side(justify_content: JustifyContent) -> Node {
    Node {
        flex_basis: px(0), flex_grow: 1.0, min_width: px(0), column_gap: px(6),
        align_items: AlignItems::Center, justify_content, ..default()
    }
}

fn transport(kit: &mut Kit, row: Entity, compact: bool) -> Transport {
    let group = kit.node(row, Node {
        column_gap: px(if compact { 4 } else { 8 }), align_items: AlignItems::Center, flex_shrink: 0.0, ..default()
    });
    let mut button = |symbol: &str, tip: &str, action: StripBtn| {
        let b = kit.icon_button_styled(group, symbol, tip, 0, Style::NumBig);
        let (w, h) = match (compact, action) {
            (true, StripBtn::Play) => (54, 48),
            (true, _) => (46, 44),
            (false, StripBtn::Play) => (76, 48),
            (false, _) => (60, 42),
        };
        kit.commands.entity(b).insert((action, Node {
            width: px(w), height: px(h), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default()
        }));
        b
    };
    Transport {
        back: button("\u{23EA}", "ui-ka-seek-back", StripBtn::StepSeconds(-5)),
        play: button("\u{23EF}", "ui-strip-play", StripBtn::Play),
        ahead: button("\u{23E9}", "ui-ka-seek-fwd", StripBtn::StepSeconds(5)),
    }
}

/// Keep the transport within one thumb row. On phones the ruler opens above
/// this row, so expanding it never moves the button that closes it.
fn mobile_controls(kit: &mut Kit, root: Entity) -> MobileControls {
    let row = kit.node(root, Node {
        display: Display::None, column_gap: px(4), align_items: AlignItems::Center,
        justify_content: JustifyContent::Center, ..default()
    });
    let touch = |width: i32| Node {
        height: px(44), width: percent(100), max_width: px(width), column_gap: px(4),
        align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default()
    };
    let left = kit.node(row, side(JustifyContent::FlexStart));
    let speed = kit.icon_button(left, "×1", "ui-strip-speed", 0);
    kit.commands.entity(speed).insert((StripBtn::CycleSpeed, touch(72)));
    let transport = transport(kit, row, true);
    let right = kit.node(row, side(JustifyContent::FlexEnd));
    let expand = kit.icon_button(right, "\u{25b4}", "ui-strip-collapse", 0);
    kit.commands.entity(expand).insert((StripBtn::MobileBand, touch(96)));
    let clock = kit.text(expand, "", Style::Num, kit.theme.time);
    MobileControls { row, transport, speed, clock, expand }
}

fn next_speed(current: (u16, u16)) -> (u16, u16) {
    SPEEDS.iter().position(|v| *v == current)
        .map_or((1, 1), |i| SPEEDS[(i + 1) % SPEEDS.len()])
}

#[derive(Component, Clone, Copy)]
pub enum StripBtn {
    Play,
    Speed(usize),
    StepSeconds(i8),
    CycleSpeed,
    MobileBand,
    Collapse,
    /// seek to this time (s) of this phase (block start, phase start, fail mark)
    Seek(usize, f64),
}

#[derive(Default)]
pub struct StripState {
    layout: Option<LayoutKey>,
    span: (Vec<Seg>, f64),
    history: History,
    preview: Option<f64>,
    last_host: Option<bool>,
    mobile_open: bool,
}

/// Only structural changes invalidate the ruler, buttons, focus targets and text.
/// The owning entity also changes when starting another fight on the same phase.
struct LayoutKey {
    owner: Entity,
    phase: Option<u8>,
    lang: String,
    theme: &'static str,
    host: bool,
    measured: bool,
    fixed: Vec<bool>,
}

#[derive(Default)]
struct History {
    casts: Vec<Entity>,
    run: Option<(Option<u32>, u32)>,
    failures: usize,
}

impl History {
    fn sync_casts(
        &mut self,
        commands: &mut Commands,
        nodes: &mut Query<&mut Node>,
        parent: Entity,
        color: Color,
        ticks: impl Iterator<Item = (Val, Val)>,
    ) {
        let mut count = 0;
        for (left, width) in ticks {
            if let Some(&e) = self.casts.get(count) {
                if let Ok(mut n) = nodes.get_mut(e) {
                    if (n.left, n.width) != (left, width) {
                        (n.left, n.width) = (left, width);
                    }
                }
            } else {
                let tick = Node { position_type: PositionType::Absolute, left, width, bottom: px(12), height: px(4), ..default() };
                self.casts.push(commands.spawn((tick, BackgroundColor(color), ChildOf(parent))).id());
            }
            count += 1;
        }
        for e in self.casts.drain(count..) {
            commands.entity(e).despawn();
        }
    }

    /// A replay seek can replace failures with different ones even when the count stays the same.
    fn new_failures(&mut self, run: (Option<u32>, u32), count: usize) -> (bool, usize) {
        let reset = self.run != Some(run) || count < self.failures;
        let start = if reset { 0 } else { self.failures };
        self.run = Some(run);
        self.failures = count;
        (reset, start)
    }
}

/// The band (drag / click = seek).
#[derive(Component)]
pub struct Band;

pub fn build(mut kit: Kit, st: Option<Res<Static>>, refs: Option<Res<StripRefs>>, s: Res<UiSettings>) {
    if refs.is_some() || st.is_none() {
        return;
    }
    let th = kit.theme.clone();
    let root = kit.plate(
        None,
        Look::Hud,
        10.0,
        Node { position_type: PositionType::Absolute, left: px(12), right: px(12), bottom: px(36), flex_direction: FlexDirection::Column, padding: UiRect::axes(px(10), px(6)), row_gap: px(6), ..default() },
    );
    kit.commands.entity(root).insert((UiBlock, GlobalZIndex(120), StripRoot, super::hudlayout::Elem::fixed("frise")));
    // controls
    let ctl = kit.node(root, Node { column_gap: px(6), align_items: AlignItems::Center, ..default() });
    let left = kit.node(ctl, side(JustifyContent::FlexStart));
    let mut speeds = Vec::new();
    for (i, (n, d)) in SPEEDS.iter().enumerate() {
        let label = if *d == 1 { format!("\u{00D7}{n}") } else { format!("\u{00D7}{n}/{d}") };
        let b = kit.button_ex(left, None, Some(&label), false, 0);
        kit.commands.entity(b).insert((StripBtn::Speed(i), Node { padding: UiRect::axes(px(8), px(3)), align_items: AlignItems::Center, ..default() }));
        speeds.push(b);
    }
    let transport = transport(&mut kit, ctl, false);
    let right = kit.node(ctl, side(JustifyContent::FlexEnd));
    let host_note = kit.label(right, "ui-strip-host-only", false, Style::Small, th.ink_3);
    kit.commands.entity(host_note).insert(Node { display: Display::None, ..default() });
    let clock = kit.text(right, "", Style::NumBig, th.time);
    kit.commands.entity(clock).insert(Node { margin: UiRect::axes(px(8), px(0)), ..default() });
    let collapse = kit.icon_button(right, "\u{25BE}", "ui-strip-collapse", 0);
    kit.commands.entity(collapse).insert(StripBtn::Collapse);
    let mobile = mobile_controls(&mut kit, root);
    // band
    let band_wrap = kit.node(root, Node { flex_direction: FlexDirection::Column, display: if s.strip_collapsed { Display::None } else { Display::Flex }, ..default() });
    let band = kit
        .commands
        .spawn((
            Node { height: px(BAND_H), border: UiRect::all(px(1)), ..default() },
            BackgroundColor(th.bar_track),
            BorderColor::all(th.edge),
            Hit,
            Draggable,
            Focusable::default(),
            Steps,
            Interact::default(),
            Band,
            ChildOf(band_wrap),
        ))
        .id();
    let tip = kit.tr.t("ui-strip-band-tip");
    kit.commands.entity(band).insert(Tooltip(tip));
    let lane = || Node { position_type: PositionType::Absolute, left: px(0), right: px(0), top: px(0), bottom: px(0), ..default() };
    let marks = kit.node(band, lane());
    let casts = kit.node(band, lane());
    let fails = kit.node(band, lane());
    let cursor = kit
        .commands
        .spawn((
            Node { position_type: PositionType::Absolute, top: px(-4), bottom: px(-4), width: px(3), left: percent(0), ..default() },
            BackgroundColor(th.time),
            BoxShadow::new(th.shadow, px(2.0 * th.geo.shadow_scale), px(0), px(0), px(0)),
            GlobalZIndex(125),
            ChildOf(band),
        ))
        .id();
    kit.commands.insert_resource(StripRefs { root, desktop: ctl, mobile, band_wrap, band, marks, casts, fails, cursor, clock, transport, speeds, collapse, host_note });
}

/// `text` cut with an ellipsis so that it is at most `room` px wide in the font the theme draws (unchanged for the kit's
/// own fonts, whose boxes clip).
fn fit(gfx: &mut GameGfx, th: &super::super::kit::Theme, style: Style, text: &str, room: f32) -> String {
    let Some(w) = gfx.measure(th, style, text) else { return text.to_string() };
    if w <= room {
        return text.to_string();
    }
    let dots = if gfx.draws(th, style, '\u{2026}') { "\u{2026}" } else { "." };
    let mut cut: Vec<char> = text.chars().collect();
    while !cut.is_empty() {
        cut.pop();
        let s: String = cut.iter().collect::<String>().trim_end().to_string() + dots;
        if gfx.measure(th, style, &s).is_some_and(|w| w <= room) {
            return s;
        }
    }
    String::new()
}

fn phase_len(st: &Static, phase: usize) -> f64 {
    st.defs.phases.get(phase).map(|p| p.last_entry_t() + 0.5).unwrap_or(1.0).max(1.0)
}

/// One phase on the band: its number, where it starts on the band (s) and how long it lasts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seg {
    phase: usize,
    off: f64,
    len: f64,
}

/// A full pull uses one fixed axis for the whole fight. A single phase uses its own axis.
fn active_phase(st: &Static, shown: &Shown, cur: u8) -> Option<u8> {
    let full = matches!(shown.config.as_ref().map(|c| &c.mode), Some(RunMode::FullPull)) && st.defs.phases.len() > 1;
    (!full).then_some(cur)
}

fn axis(st: &Static, phase: Option<u8>) -> (Vec<Seg>, f64) {
    let phases = phase.map_or(0..st.defs.phases.len(), |p| p as usize..p as usize + 1);
    let mut off = 0.0;
    let segs = phases
        .map(|phase| {
            let s = Seg { phase, off, len: phase_len(st, phase) };
            off += s.len;
            s
        })
        .collect();
    (segs, off)
}

/// The phase and the phase time of a point of the band (s from its start).
fn locate(segs: &[Seg], g: f64) -> (usize, f64) {
    let g = g.max(0.0);
    let s = segs.iter().rev().find(|s| g >= s.off).or(segs.first()).copied().unwrap_or(Seg { phase: 0, off: 0.0, len: 1.0 });
    (s.phase, (g - s.off).min(s.len))
}

/// Host tick of a time of a phase. The view's phase tick and the host tick advance together, and a phase lasts its
/// timeline's length, so a time of another phase is reached by adding the lengths in between. A phase change costs a
/// tick or two against that: when the jump crosses one it keeps clear of the ends of the phase it lands in.
fn host_tick_at(shown: &Shown, segs: &[Seg], phase: usize, t: f64) -> Option<u64> {
    let v = shown.view.as_ref()?;
    let here = segs.iter().find(|s| s.phase == v.phase as usize)?;
    let dest = segs.iter().find(|s| s.phase == phase)?;
    let t = if dest.phase != here.phase { t.clamp(0.05, (dest.len - 0.05).max(0.05)) } else { t.clamp(0.0, dest.len) };
    let d = (dest.off + t) - (here.off + v.phase_tick as f64 / 60.0);
    Some((shown.tick + d * 60.0).max(0.0) as u64)
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    mut kit: Kit,
    refs: Option<Res<StripRefs>>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    mut memo: ResMut<Memo>,
    (mut acts, mut drags, mut steps): (MessageReader<Activate>, MessageReader<DragMsg>, MessageReader<StepMsg>),
    (btns, choice_ui, mut gfx, compact, labels): (
        Query<&StripBtn>, Res<ChoiceUi>, ResMut<GameGfx>, Res<super::super::kit::touch::Compact>, Query<&ControlLabel>,
    ),
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut sel: Query<&mut Selected>,
    bands: Query<(&ComputedNode, &UiGlobalTransform), With<Band>>,
    mut outbox: ResMut<Outbox>,
    time: Res<Time<Real>>,
    mut state: Local<StripState>,
) {
    let StripState { layout, span, history, preview, last_host, mobile_open } = &mut *state;
    let _cost = super::super::kit::Cost::start();
    let (Some(st), Some(r)) = (st, refs) else { return };
    let Some(v) = &shown.view else { return };
    if layout.as_ref().is_none_or(|key| key.owner != r.marks) {
        *last_host = None;
        *mobile_open = false;
        *preview = None;
        *history = History::default();
    }
    let host = shown.moves_time();
    let phase = active_phase(&st, &shown, v.phase);
    let full = phase.is_none();
    if layout.as_ref().is_none_or(|key| key.owner != r.marks || key.phase != phase) {
        *span = axis(&st, phase);
    }
    let segs = &span.0;
    let total = span.1;
    let now = v.phase_tick as f64 / 60.0;
    // where the cursor is on the band
    let here_g = segs.iter().find(|s| s.phase == v.phase as usize).map_or(0.0, |s| s.off) + now;
    let seek = |outbox: &mut Outbox, phase: usize, t: f64| {
        if let Some(tick) = host_tick_at(&shown, segs, phase, t) {
            outbox.ctl.push(HostCtl::SeekTo { tick });
        }
    };
    let seek_g = |outbox: &mut Outbox, g: f64| {
        let (phase, t) = locate(segs, g.clamp(0.0, total));
        seek(outbox, phase, t);
    };
    // choice tiles show what the next attempt will use: the summary changes with the settings
    let activated: Vec<Entity> = acts.read().map(|a| a.0).collect();
    for m in steps.read() {
        if m.entity == r.band && host {
            seek_g(&mut outbox, here_g + m.dir as f64 * if m.big { 15.0 } else { 5.0 });
        }
    }
    // buttons
    for a in activated.iter().map(|e| Activate(*e)) {
        let Ok(b) = btns.get(a.0) else { continue };
        match *b {
            StripBtn::Collapse => {
                s.strip_collapsed = !s.strip_collapsed;
                dirty.mark(time.elapsed_secs_f64());
            }
            StripBtn::MobileBand => *mobile_open = !*mobile_open,
            _ if !host => {}
            StripBtn::Play => {
                let paused = shown.time.as_ref().is_some_and(|t| t.paused);
                outbox.ctl.push(if paused { HostCtl::Resume } else { HostCtl::Pause });
            }
            StripBtn::Speed(i) => outbox.ctl.push(HostCtl::SetSpeed { num: SPEEDS[i].0, den: SPEEDS[i].1 }),
            StripBtn::StepSeconds(seconds) => seek_g(&mut outbox, here_g + f64::from(seconds)),
            StripBtn::CycleSpeed => {
                if let Some(ts) = &shown.time {
                    let (num, den) = next_speed((ts.speed_num, ts.speed_den));
                    outbox.ctl.push(HostCtl::SetSpeed { num, den });
                }
            }
            StripBtn::Seek(phase, t) => seek(&mut outbox, phase, t - 1.0),
        }
    }
    // band: drag previews the cursor, the release seeks (a click is a drag without motion)
    if host {
        if let Ok((cn, tf)) = bands.single() {
            let (min, size) = rect_of(cn, tf);
            for d in drags.read().filter(|d| d.entity == r.band) {
                let k = ((d.pos.x - min.x) / size.x.max(1.0)).clamp(0.0, 1.0) as f64;
                match d.phase {
                    DragPhase::Start | DragPhase::Move => *preview = Some(k * total),
                    DragPhase::End => {
                        if let Some(g) = preview.take() {
                            seek_g(&mut outbox, g);
                        }
                    }
                }
            }
        }
    } else {
        drags.clear();
    }
    // permission: disabled controls for a non-host (only when it changes)
    if *last_host != Some(host) {
        *last_host = Some(host);
        for e in r.speeds.iter().copied().chain(r.transport.buttons()).chain(r.mobile.transport.buttons()).chain([r.mobile.speed]) {
            if host {
                kit.commands.entity(e).remove::<Disabled>();
            } else {
                kit.commands.entity(e).insert(Disabled);
            }
        }
    }
    if let Ok(mut n) = nodes.get_mut(r.host_note) {
        let d = if host { Display::None } else { Display::Flex };
        if n.display != d {
            n.display = d;
        }
    }
    let show_band = if compact.on { *mobile_open } else { !s.strip_collapsed };
    for (entity, visible) in [(r.desktop, !compact.on), (r.mobile.row, compact.on), (r.band_wrap, show_band)] {
        if let Ok(mut n) = nodes.get_mut(entity) {
            let d = if visible { Display::Flex } else { Display::None };
            if n.display != d { n.display = d; }
        }
    }
    if let Ok(mut n) = nodes.get_mut(r.root) {
        let (edge, pad, dir) = if compact.on {
            (px(0), UiRect::axes(px(5), px(4)), FlexDirection::ColumnReverse)
        } else {
            (px(12), UiRect::axes(px(10), px(6)), FlexDirection::Column)
        };
        if (n.left, n.right, n.padding, n.flex_direction) != (edge, edge, pad, dir) {
            (n.left, n.right, n.padding, n.flex_direction) = (edge, edge, pad, dir);
        }
    }
    // speed selection
    if let Some(ts) = &shown.time {
        for (i, e) in r.speeds.iter().enumerate() {
            if let Ok(mut q) = sel.get_mut(*e) {
                let on = SPEEDS[i] == (ts.speed_num, ts.speed_den);
                if q.0 != on {
                    q.0 = on;
                }
            }
        }
        for e in [r.transport.play, r.mobile.transport.play] {
            if let Ok(mut q) = sel.get_mut(e) {
                if q.0 != ts.paused { q.0 = ts.paused; }
            }
        }
        if compact.on {
            let (n, d) = (ts.speed_num, ts.speed_den);
            let speed = if d == 1 { format!("×{n}") } else { format!("×{n}/{d}") };
            if let Ok(label) = labels.get(r.mobile.speed) {
                super::set_text(&mut texts, label.0, &speed);
            }
        }
    }
    if compact.on {
        let seconds = now.max(0.0) as u64;
        super::set_text(&mut texts, r.mobile.clock, &format!("{:02}:{:02}", seconds / 60, seconds % 60));
        if let Ok(label) = labels.get(r.mobile.expand) {
            super::set_text(&mut texts, label.0, if show_band { "\u{25be}" } else { "\u{25b4}" });
        }
    }
    super::set_text(&mut texts, r.clock, &memo.num(&kit.tr, "ui-hud-time", "t", now, 1));
    // cursor
    let at = preview.unwrap_or(here_g);
    if let Ok(mut n) = nodes.get_mut(r.cursor) {
        let want = percent((at / total * 100.0).clamp(0.0, 100.0) as f32);
        if n.left != want {
            n.left = want;
        }
    }
    // the labels are measured with the font the theme draws (FDT): rebuilt when its files are loaded
    // (the figures' font too: the tokens' die glyph is tested against it, and an unloaded font answers "drawn")
    let measured = gfx.measure(&kit.theme, Style::Tiny, "A").is_some() && gfx.measure(&kit.theme, Style::Num, "A").is_some();
    let fixed = || st.defs.choices.iter().map(|c| choice_ui.fixed(&shown, c));
    let same_axis = layout.as_ref().is_some_and(|key| {
        key.owner == r.marks && key.phase == phase && key.theme == kit.theme.id && key.lang == kit.tr.lang
    });

    // A cast can be learned midway through a frame. Updating its small tick must not take the entire
    // interactive strip out of the UI for a layout pass. Reuse earlier ticks even for out-of-order casts.
    if !same_axis {
        kit.commands.entity(r.casts).despawn_children();
        *history = History::default();
    }
    let pct = |g: f64| percent((g / total * 100.0).clamp(0.0, 100.0) as f32);
    if !same_axis || s.is_changed() {
        let ticks = segs.iter().flat_map(|sg| {
            let key = st.defs.phases.get(sg.phase).map(|p| format!("{}/{}/{}", st.pack.id(), p.id, st.req.strat));
            key.and_then(|k| s.learned.get(&k)).into_iter().flatten().map(move |c| {
                (pct(sg.off + c.t), percent((c.cast_s / total * 100.0).max(0.2) as f32))
            })
        });
        let color = kit.theme.cast_lane_on;
        history.sync_casts(&mut kit.commands, &mut nodes, r.casts, color, ticks);
    }
    let (reset, first) = history.new_failures((shown.run_id, shown.seek_epoch), v.fails.len());
    if reset {
        kit.commands.entity(r.fails).despawn_children();
    }
    let dy = if full { PHASE_ROW } else { 0.0 };
    for f in v.fails[first..].iter().filter(|f| f.listed) {
        let Some(sg) = segs.iter().find(|g| g.phase == f.phase as usize) else { continue };
        let t = f.phase_tick as f64 / 60.0;
        let m = kit.plate(Some(r.fails), Look::FailBand, cut::CHIP, Node { position_type: PositionType::Absolute, left: pct(sg.off + t), top: px(2.0 + dy), width: px(10), height: px(14), margin: UiRect::left(px(-5)), ..default() });
        let txt = st.loc.render(&kit.tr.lang, &f.text);
        kit.commands.entity(m).insert((Hit, Interact::default(), StripBtn::Seek(sg.phase, t - 4.0), Tooltip(txt)));
    }
    if same_axis && layout.as_ref().is_some_and(|key| key.host == host && key.measured == measured && fixed().eq(key.fixed.iter().copied())) {
        return;
    }
    *layout = Some(LayoutKey { owner: r.marks, phase, theme: kit.theme.id, lang: kit.tr.lang.clone(), host, measured, fixed: fixed().collect() });
    let th = kit.theme.clone();
    let lang = kit.tr.lang.clone();
    kit.commands.entity(r.marks).despawn_children();
    // a full pull: a row of phase blocks above the rest, which moves down
    if let Ok(mut n) = nodes.get_mut(r.band) {
        n.height = px(BAND_H + dy);
    }
    // height the wrapped tokens of the folded blocks need beyond the band's own
    let mut extra = 0.0f32;
    for sg in segs {
        if full {
            let label = st.pack.phase(&st.defs.phases[sg.phase].id).map(|p| memo.pack(&st, &lang, &p.label)).unwrap_or_default();
            let b = kit.plate(Some(r.marks), Look::Chip, 5.0, Node { position_type: PositionType::Absolute, left: pct(sg.off), width: percent((sg.len / total * 100.0) as f32), top: px(0), height: px(PHASE_ROW - 2.0), padding: UiRect::axes(px(6), px(0)), align_items: AlignItems::Center, overflow: Overflow::clip(), ..default() });
            kit.text(b, label.clone(), Style::Tiny, th.head_ink);
            kit.commands.entity(b).insert((Hit, Focusable::default(), Interact::default(), Selected(false), StripBtn::Seek(sg.phase, 1.0), Tooltip(label), super::super::kit::widgets::LookSet { normal: Look::Chip, hover: Look::BlockHover, down: Look::BlockCurrent, on: Look::BlockCurrent }));
            if !host {
                kit.commands.entity(b).insert(Disabled);
            }
        }
        // ruler: a tick every 10 s of the phase and a label every 20 s (every 60 s when the band is too crowded)
        let label_every = if 20.0 / total * 1200.0 >= 30.0 { 20 } else { 60 };
        let mut t = 0.0;
        while t <= sg.len {
            kit.commands.spawn((Node { position_type: PositionType::Absolute, left: pct(sg.off + t), top: px(dy), width: px(1), height: px(6), ..default() }, BackgroundColor(th.ruler_line), ChildOf(r.marks)));
            if (t as i64) % label_every == 0 {
                let l = kit.text(r.marks, format!("{}", t as i64), Style::Tiny, th.ink_3);
                kit.commands.entity(l).insert(Node { position_type: PositionType::Absolute, left: pct(sg.off + t), top: px(5.0 + dy), margin: UiRect::left(px(2)), ..default() });
            }
            t += 10.0;
        }
    }
    for sg in segs {
    let (off, len) = (sg.off, sg.len);
    if let Some(p) = st.defs.phases.get(sg.phase) {
        // mechanics: blocks. Windows that overlap in time would be drawn on top of each other: each block stops where the
        // next one starts, and the blocks too narrow to read their name are folded into one "+N" block (tooltip: the
        // names), with their tokens in its token row.
        let mut ms: Vec<(f64, f64, &xivsim_sim_core::MechanicDef)> = p
            .mechanics
            .iter()
            .filter_map(|m| p.starts.get(m.start).map(|sp| (sp.t, m.end.unwrap_or(len).min(len), m)))
            .collect();
        ms.sort_by(|a, b| a.0.total_cmp(&b.0));
        // (first start, end, mechanics)
        let mut groups: Vec<(f64, f64, Vec<&xivsim_sim_core::MechanicDef>)> = Vec::new();
        // a folded group stays open for the narrow blocks that follow; a readable block starts its own and closes it
        let mut open = false;
        // the block's own padding (5 px each side, plus the plate's room): the room the text has is the width less this
        let block_pad = 10.0 + Look::Block.pad(&th) as f64;
        for (i, (t0, end, m)) in ms.iter().enumerate() {
            let eff = ms.get(i + 1).map_or(*end, |n| end.min(n.0.max(*t0)));
            // about 1200 px of band at the design width; the name must fit as the theme draws it (FDT metrics for the
            // game theme; 46 px for the kit's font)
            let need = gfx.measure(&th, Style::Tiny, &memo.pack(&st, &lang, &m.label)).map_or(46.0, |w| w as f64 + block_pad);
            let readable = (eff - t0) / total * 1200.0 >= need;
            match groups.last_mut() {
                Some(g) if !readable && open => {
                    g.1 = g.1.max(eff);
                    g.2.push(m);
                }
                _ => {
                    groups.push((*t0, eff, vec![m]));
                    open = !readable;
                }
            }
        }
        for (g_i, (t0, g_end, list)) in groups.iter().enumerate() {
            let next_t = groups.get(g_i + 1).map_or(len, |n| n.0);
            let end = g_end.min(next_t).max(*t0);
            let w = ((end - t0) / total * 100.0).max(0.5) as f32;
            let label = if list.len() == 1 {
                memo.pack(&st, &lang, &list[0].label)
            } else {
                list.iter().map(|m| memo.pack(&st, &lang, &m.label)).collect::<Vec<_>>().join(", ")
            };
            let shown_label = if list.len() == 1 { label.clone() } else { format!("+{}", list.len()) };
            let shown_label = fit(&mut gfx, &th, Style::Tiny, &shown_label, ((end - t0) / total * 1200.0 - block_pad) as f32);
            let b = kit.plate(Some(r.marks), Look::Block, 6.0, Node { position_type: PositionType::Absolute, left: pct(off + *t0), width: percent(w), top: px(18.0 + dy), height: px(20), padding: UiRect::axes(px(5), px(0)), align_items: AlignItems::Center, overflow: Overflow::clip(), ..default() });
            kit.text(b, shown_label, Style::Tiny, th.ink);
            kit.commands.entity(b).insert((Hit, Focusable::default(), Interact::default(), Selected(false), StripBtn::Seek(sg.phase, t0 + 1.0), Tooltip(label), super::super::kit::widgets::LookSet { normal: Look::Block, hover: Look::BlockHover, down: Look::BlockCurrent, on: Look::BlockCurrent }));
            if !host {
                kit.commands.entity(b).insert(Disabled);
            }
            // the choices of the mechanics of the block, under it: one summary tile ("n fixed / m"); a click on it
            // opens the choices window (`choices`), where every choice is read and set
            if list.len() > 1 {
                // a folded block (narrow mechanics): one small token per mechanic, only with its own choices, wrapped
                // in the block's width (the band grows by the lines they need)
                let tiles: Vec<(&xivsim_sim_core::MechanicDef, super::choices::Target)> = list.iter().filter_map(|m| target_of(&st.defs.choices, &[*m]).map(|t| (*m, t))).collect();
                if !tiles.is_empty() {
                    let room = ((end - t0) / total * 1200.0) as f32;
                    let row = kit.node(r.marks, Node { position_type: PositionType::Absolute, left: pct(off + *t0), width: percent(w), top: px(41.0 + dy), flex_wrap: FlexWrap::Wrap, align_content: AlignContent::FlexStart, column_gap: px(2), row_gap: px(2), ..default() });
                    let (mut x, mut lines) = (0.0f32, 1usize);
                    for (m, target) in tiles {
                        let (fixed, n) = choice_ui.summary(&shown, &st.defs.choices, &target.keys);
                        let look = if fixed == n { Look::TokenFixed } else { Look::TokenDie };
                        let die = if fixed == n || !gfx.draws(&th, Style::Num, '\u{2684}') { "" } else { "\u{2684} " };
                        let txt = format!("{die}{fixed}/{n}");
                        let tw = gfx.measure(&th, Style::Num, &txt).unwrap_or(30.0) + 20.0 + Look::TokenFixed.pad(&th);
                        if x > 0.0 && x + tw > room {
                            x = 0.0;
                            lines += 1;
                        }
                        x += tw + 2.0;
                        let tk = kit.token(row, look, &txt, 0);
                        let names = target.keys.iter().filter_map(|k| st.defs.choices.iter().find(|c| &c.key == k)).map(|d| memo.pack(&st, &lang, &d.label)).collect::<Vec<_>>().join(", ");
                        let tip = kit.tr.ta("ui-choice-sum-tip", vec![("names", xivsim_sim_core::TextArg::Raw(format!("{} ({names})", memo.pack(&st, &lang, &m.label))))]);
                        kit.commands.entity(tk).insert((OpensChoices(target), Tooltip(tip)));
                        kit.commands.entity(tk).entry::<Node>().and_modify(|mut n| n.flex_shrink = 0.0);
                    }
                    extra = extra.max((lines - 1) as f32 * 26.0);
                }
            } else if let Some(target) = target_of(&st.defs.choices, list) {
                let row = kit.node(r.marks, Node { position_type: PositionType::Absolute, left: pct(off + *t0), width: percent(w), top: px(41.0 + dy), height: px(24), overflow: Overflow::clip(), ..default() });
                let (fixed, n) = choice_ui.summary(&shown, &st.defs.choices, &target.keys);
                // about 1200 px of band at the design width: the full phrase when it fits, else "n/m"
                let room = (end - t0) / total * 1200.0;
                let full_txt = kit.tr.ta("ui-choice-sum", vec![("n", xivsim_sim_core::TextArg::Int(fixed as i64)), ("m", xivsim_sim_core::TextArg::Int(n as i64))]);
                let look = if fixed == n { Look::TokenFixed } else { Look::TokenDie };
                // the die marks the choices still open; the game font has no such glyph: the token goes without it there
                let die = if fixed == n || !gfx.draws(&th, Style::Num, '\u{2684}') { "" } else { "\u{2684} " };
                let full_txt = format!("{die}{full_txt}");
                // the phrase when the token's text (FDT metrics for the game theme) fits the room, else "n/m"
                let fits = match gfx.measure(&th, Style::Num, &full_txt) {
                    Some(w) => (w + 20.0 + Look::TokenFixed.pad(&th)) as f64 <= room,
                    None => room >= 92.0,
                };
                let txt = if fits { full_txt } else { format!("{die}{fixed}/{n}") };
                let tk = kit.token(row, look, &txt, 0);
                let names = target.keys.iter().filter_map(|k| st.defs.choices.iter().find(|c| &c.key == k)).map(|d| memo.pack(&st, &lang, &d.label)).collect::<Vec<_>>().join(", ");
                let tip = kit.tr.ta("ui-choice-sum-tip", vec![("names", xivsim_sim_core::TextArg::Raw(names))]);
                kit.commands.entity(tk).insert((OpensChoices(target), Tooltip(tip)));
                kit.commands.entity(tk).entry::<Node>().and_modify(|mut n| n.flex_shrink = 0.0);
            }
        }
        // start points: diamonds under the blocks
        for sp in &p.starts {
            let d = kit.text(r.marks, "\u{25C6}", Style::Small, th.accent);
            kit.commands.entity(d).insert(Node { position_type: PositionType::Absolute, left: pct(off + sp.t), bottom: px(0), margin: UiRect::left(px(-4)), ..default() });
        }
    }
    }
    if extra > 0.0 {
        if let Ok(mut n) = nodes.get_mut(r.band) {
            n.height = px(BAND_H + dy + extra);
        }
    }
    let _ = r.root;
    let _ = r.collapse;
}

/// What [`start_at`] has seen: the attempt it seeked in last (None = not yet), the attempt on now and since when.
#[derive(Default)]
pub struct StartAt {
    done: Option<Option<u32>>,
    run: Option<u32>,
    since: f64,
}

/// `--at <phase>:<start key>` of a full pull: once the run is there, one seek to that start point.
///
/// The same seek at every later attempt (Retry, R22): the host rebuilds a full pull from its beginning, the user's
/// starting point is where they chose to practise. It waits for the new run's first ticks (the clock near zero), so it
/// never reads the view of the attempt that just ended.
pub fn start_at(opts: Res<crate::game::Opts>, st: Option<Res<Static>>, shown: Res<Shown>, mut outbox: ResMut<Outbox>, time: Res<Time<Real>>, mut seen: Local<StartAt>) {
    let now = time.elapsed_secs_f64();
    if seen.run != shown.run_id {
        seen.run = shown.run_id;
        seen.since = now;
    }
    if seen.done == Some(shown.run_id) {
        return;
    }
    let (Some(st), Some(v)) = (st, &shown.view) else { return };
    // The host applies RunRequest::begin on start and retry, including with
    // no HUD. A second seek here used to re-enter the selected phase.
    if st.req.begin.is_some() {
        return;
    }
    if shown.config.is_none() {
        return;
    }
    if seen.done.is_some() {
        // a later attempt: its first ticks only (the view may still be the last attempt's for a frame or two)
        if now - seen.since > 4.0 {
            seen.done = Some(shown.run_id);
            return;
        }
        if shown.tick > 120.0 {
            return;
        }
    }
    seen.done = Some(shown.run_id);
    let Some((phase, key)) = &opts.0.at else { return };
    let (segs, _) = axis(&st, active_phase(&st, &shown, v.phase));
    let t = st.defs.phases.get(*phase).and_then(|p| p.starts.iter().find(|s| &s.key == key)).map(|s| s.t);
    match (t, host_tick_at(&shown, &segs, *phase, t.unwrap_or(0.0))) {
        (Some(_), Some(tick)) => {
            info!("XIVSIM_AT phase {} start {key}: seek to host tick {tick}", phase + 1);
            outbox.ctl.push(HostCtl::SeekTo { tick });
        }
        _ => warn!("XIVSIM_AT phase {} start {key}: not in this run (a single phase?), ignored", phase + 1),
    }
}

/// Keeps the strip and the action bar clear of the hint bar, which grows when its keys wrap onto several lines: the
/// strip sits `theme.gap` above it, the action bar above the strip.
pub fn clearance(
    bar: Query<&ComputedNode, With<super::super::kit::widgets::HintBar>>,
    refs: Option<Res<StripRefs>>,
    hud: Option<Res<super::hud::HudRefs>>,
    theme: Res<super::super::kit::Theme>,
    compact: Res<super::super::kit::touch::Compact>,
    mut nodes: Query<(&mut Node, &ComputedNode), Without<super::super::kit::widgets::HintBar>>,
) {
    let (Ok(bar), Some(refs), Some(hud)) = (bar.single(), refs, hud) else { return };
    let strip_bottom = if compact.on { 0.0 } else { (bar.size().y * bar.inverse_scale_factor() + theme.gap).round() };
    let mut strip_h = 0.0;
    if let Ok((mut n, c)) = nodes.get_mut(refs.root) {
        strip_h = c.size().y * c.inverse_scale_factor();
        if n.bottom != px(strip_bottom) {
            n.bottom = px(strip_bottom);
        }
    }
    let mut actions_bottom = (strip_bottom + strip_h + theme.gap).round();
    // compact portrait: the bar sits above the touch stick (bottom left) and jump button instead of between them
    if compact.on && compact.portrait {
        actions_bottom = actions_bottom.max((super::touch::control_bottom(true) + theme.stick_radius * 2.0 + theme.gap).round());
    }
    if let Ok((mut n, _)) = nodes.get_mut(hud.actions) {
        if n.bottom != px(actions_bottom) {
            n.bottom = px(actions_bottom);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_speed_reaches_every_desktop_rate_and_wraps() {
        let mut current = (1, 1);
        for expected in [(2, 1), (4, 1), (1, 4), (1, 2), (1, 1)] {
            current = next_speed(current);
            assert_eq!(current, expected);
        }
        assert_eq!(next_speed((3, 5)), (1, 1));
    }

    fn segs() -> Vec<Seg> {
        vec![Seg { phase: 0, off: 0.0, len: 100.0 }, Seg { phase: 1, off: 100.0, len: 200.0 }, Seg { phase: 2, off: 300.0, len: 50.0 }]
    }

    #[test]
    fn learning_an_earlier_cast_reuses_the_existing_tick_and_preserves_the_ruler() {
        let mut app = App::new();
        let band = app.world_mut().spawn_empty().id();
        let ruler = app.world_mut().spawn((Node::default(), ChildOf(band))).id();
        let lane = app.world_mut().spawn((Node::default(), ChildOf(band))).id();
        app.add_systems(Update, move |mut commands: Commands, mut nodes: Query<&mut Node>, mut history: Local<History>, mut step: Local<usize>| {
            let ticks: &[f32] = match *step {
                0 => &[40.0],
                1 => &[20.0, 40.0],
                _ => &[],
            };
            history.sync_casts(&mut commands, &mut nodes, lane, Color::WHITE, ticks.iter().map(|&x| (percent(x), percent(2))));
            *step += 1;
        });
        app.update();
        let first = app.world().get::<Children>(lane).unwrap()[0];
        assert_eq!(app.world().get::<Node>(first).unwrap().left, percent(40));
        app.update();
        let ticks = app.world().get::<Children>(lane).unwrap();
        assert_eq!(ticks.len(), 2);
        assert_eq!(ticks[0], first);
        assert_eq!(app.world().get::<Node>(first).unwrap().left, percent(20));
        assert_eq!(app.world().get::<Node>(ticks[1]).unwrap().left, percent(40));
        app.update();
        assert!(app.world().get::<Children>(lane).is_none());
        assert_eq!(app.world().get::<Children>(band).unwrap()[0], ruler);
    }

    #[test]
    fn a_seek_or_retry_replaces_failures_even_at_the_same_count() {
        let mut h = History::default();
        assert_eq!(h.new_failures((Some(4), 0), 2), (true, 0));
        assert_eq!(h.new_failures((Some(4), 0), 3), (false, 2));
        assert_eq!(h.new_failures((Some(4), 1), 3), (true, 0));
        assert_eq!(h.new_failures((Some(5), 1), 3), (true, 0));
        assert_eq!(h.new_failures((Some(5), 1), 1), (true, 0));
    }

    #[test]
    fn a_point_of_the_band_is_a_phase_and_a_time() {
        let s = segs();
        assert_eq!(locate(&s, 0.0), (0, 0.0));
        assert_eq!(locate(&s, 99.0), (0, 99.0));
        assert_eq!(locate(&s, 100.0), (1, 0.0));
        assert_eq!(locate(&s, 340.0), (2, 40.0));
        // past the end: the end of the last phase
        assert_eq!(locate(&s, 900.0), (2, 50.0));
        assert_eq!(locate(&s, -5.0), (0, 0.0));
    }
}
