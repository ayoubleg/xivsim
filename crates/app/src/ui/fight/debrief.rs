//! End of a run: the debrief card (who, what, why from the fail list), with "retry" (`HostCtl::Retry`, same tokens) and
//! "retry from 5 s before" the first fail (`HostCtl::SeekTo`, the host's rewind). Shown while the view says the run
//! ended; gone as soon as a retry or a seek brings it back to running.

use bevy::prelude::*;
use xivsim_session::HostCtl;
use xivsim_sim_core::{RunState, TextArg};

use super::super::kit::plate::{role_look, Look};
use super::super::kit::text::Style;
use super::super::kit::widgets::cut;
use super::super::kit::{Activate, Focus, Kit};
use super::super::settings::{progress_key, Dirty, UiSettings};
use super::{num, role_short};
use crate::game::{Outbox, Shown, Static};

#[derive(Component)]
pub struct DebriefRoot;

#[derive(Component, Clone, Copy)]
pub enum DebriefBtn {
    Retry,
    /// host tick to seek to
    Before(u64),
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    mut kit: Kit,
    roots: Query<Entity, With<DebriefRoot>>,
    btns: Query<&DebriefBtn>,
    mut acts: MessageReader<Activate>,
    mut outbox: ResMut<Outbox>,
    mut focus: ResMut<Focus>,
    keys: Res<ButtonInput<KeyCode>>,
    mut sig: Local<Option<(u32, u32, String)>>,
    (mut set, mut dirty, real, mut was_ended): (ResMut<UiSettings>, ResMut<Dirty>, Res<Time<Real>>, Local<bool>),
) {
    let _cost = super::super::kit::Cost::start();
    // local progress of the home board: one attempt each time the run reaches its end
    let now_ended = shown.ended();
    if now_ended && !*was_ended {
        if let (Some(st), Some(v), Some(cfg)) = (st.as_ref(), shown.view.as_ref(), shown.config.as_ref()) {
            if let Some(key) = progress_key(&st.req.pack, &cfg.mode) {
                let p = set.progress.entry(key).or_default();
                p.tries += 1;
                if matches!(v.run_state, RunState::Ended { clean: true }) && v.fail_count == 0 {
                    p.clean += 1;
                }
                dirty.mark(real.elapsed_secs_f64());
            }
        }
    }
    *was_ended = now_ended;
    for a in acts.read() {
        if let Ok(b) = btns.get(a.0) {
            match *b {
                DebriefBtn::Retry => super::choices::retry(&mut outbox, st.as_deref(), &shown),
                DebriefBtn::Before(tick) => outbox.ctl.push(HostCtl::SeekTo { tick }),
            }
        }
    }
    let Some(st) = st else { return };
    let ended = shown.ended();
    let lang = kit.tr.lang.clone();
    let want = shown.view.as_ref().filter(|_| ended).map(|v| (shown.seek_epoch, v.fail_count, lang.clone()));
    if *sig == want {
        return;
    }
    *sig = want.clone();
    for r in &roots {
        kit.commands.entity(r).despawn();
    }
    let (Some(_), Some(v)) = (want, &shown.view) else { return };
    let _ = keys;
    let th = kit.theme.clone();
    let root = kit
        .commands
        .spawn((
            Node { position_type: PositionType::Absolute, left: px(0), right: px(0), top: px(96), justify_content: JustifyContent::Center, ..default() },
            GlobalZIndex(400),
            DebriefRoot,
        ))
        .id();
    let (panel, body) = kit.panel(Some(root), Some("ui-debrief-title"), Look::Panel, Node { width: px(560), ..default() });
    let _ = panel;
    let clean = matches!(v.run_state, RunState::Ended { clean: true }) && v.fail_count == 0;
    let band = kit.plate(Some(body), if clean { Look::OkBand } else { Look::FailBand }, cut::BUTTON, Node { padding: UiRect::axes(px(14), px(6)), column_gap: px(12), align_items: AlignItems::Center, ..default() });
    let head = if matches!(v.run_state, RunState::ScriptError) {
        kit.tr.t("ui-debrief-error")
    } else if clean {
        kit.tr.t("ui-debrief-clean")
    } else {
        kit.tr.ta("ui-debrief-fails", vec![("count", TextArg::Int(v.fail_count as i64))])
    };
    kit.text(band, th.typo.case(head), Style::H2, if clean { th.on_accent } else { th.ink });
    if let Some(t) = &shown.end_text {
        kit.text(body, t.clone(), Style::Small, th.ink_2);
    }
    // the fails: when, who, what (the fail text says why)
    let listed: Vec<_> = v.fails.iter().filter(|f| f.listed).collect();
    for f in listed.iter().take(8) {
        let row = kit.node(body, Node { column_gap: px(8), align_items: AlignItems::Center, padding: UiRect::axes(px(4), px(2)), ..default() });
        kit.text(row, kit.tr.ta("ui-debrief-at", vec![("t", num(f.phase_tick as f64 / 60.0, 1))]), Style::Num, th.time);
        if let Some(who) = f.death_of {
            kit.chip(row, &role_short(&st, &lang, who), role_look(who));
        }
        let txt = st.loc.render(&lang, &f.text);
        let tx = kit.commands.spawn((super::super::kit::text::para(txt, Style::Body, th.ink), Node { flex_shrink: 1.0, ..default() }, ChildOf(row))).id();
        let _ = tx;
    }
    // a guest of a session cannot move the host's time: no retry buttons for it (the host's retry restarts everyone)
    if shown.net.is_some() && !shown.is_host {
        kit.text(body, kit.tr.t("ui-debrief-host-retries"), Style::Small, th.ink_3);
        return;
    }
    let buttons = kit.node(body, Node { column_gap: px(10), justify_content: JustifyContent::FlexEnd, margin: UiRect::top(px(8)), ..default() });
    // 5 s before the first counted fail, in host ticks (the view's phase tick and the host tick advance together)
    if let Some(first) = v.fails.iter().find(|f| f.counted || f.listed) {
        let host_now = shown.tick.floor() as i64;
        let back = (v.phase_tick as i64 - first.phase_tick as i64) + 300;
        let tick = (host_now - back).max(0) as u64;
        let b = kit.button(buttons, "ui-debrief-retry-before", false);
        kit.commands.entity(b).insert(DebriefBtn::Before(tick));
    }
    let b = kit.button(buttons, "ui-debrief-retry", true);
    kit.commands.entity(b).insert(DebriefBtn::Retry);
    focus.request = Some(b);
}
