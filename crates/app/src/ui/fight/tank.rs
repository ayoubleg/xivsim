//! Short-lived, per-seat calls from the active strategy. No local combat
//! timer and no input generation. A seek or a seat change needs no replay.

use bevy::prelude::*;
use xivsim_sim_core::{
    view::WorldView, ActionDef, ActionEffectKind, RunState, Slot, TankCue, TankOrder, TICK_HZ,
};

use super::{
    hotbar,
    hud::HudRefs,
    hudlayout::{Elem, LayoutUi},
    npc_name, role_short, set_text, HudHidden,
};
use crate::game::{control::Rig, Shown, Static};
use crate::ui::{
    keys::{Act, Bindings},
    kit::{gfx::StreamingText, Kit, Look, Style, Theme, Tr},
};

pub(super) struct Widget {
    root: Entity,
    role: Entity,
    title: Entity,
    detail: Entity,
    key: Entity,
    clock: Entity,
}

pub(super) fn build(kit: &mut Kit) -> Widget {
    let t = kit.theme.clone();
    let root = kit.plate(
        None,
        Look::Hud,
        9.0,
        Node {
            position_type: PositionType::Absolute,
            width: px(356),
            max_width: percent(96),
            align_items: AlignItems::Center,
            column_gap: px(10),
            padding: UiRect::axes(px(12), px(7)),
            ..default()
        },
    );
    kit.commands
        .entity(root)
        .insert((Elem::new("tank"), GlobalZIndex(110), Visibility::Hidden));
    let badge = kit.node(
        root,
        Node {
            width: px(36),
            height: px(36),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border_radius: BorderRadius::all(px(5)),
            ..default()
        },
    );
    kit.commands.entity(badge).insert(BackgroundColor(t.tank));
    let role = kit.text(badge, "", Style::Button, t.role_ink);
    let body = kit.node(
        root,
        Node {
            flex_grow: 1.0,
            flex_basis: px(0),
            min_width: px(0),
            flex_direction: FlexDirection::Column,
            overflow: Overflow::clip_x(),
            ..default()
        },
    );
    // The FFXIV heading font is designed for large English titles. Use its
    // regular interface face here so translated action names stay readable.
    let style = if t.game.is_some() {
        Style::Button
    } else {
        Style::H2
    };
    let title = kit.text(body, "", style, t.ink);
    let detail = kit.text(body, "", Style::Small, t.ink_2);
    let state = kit.node(
        root,
        Node {
            align_items: AlignItems::End,
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            ..default()
        },
    );
    let clock = kit.text(state, "", Style::Num, t.time);
    kit.commands.entity(clock).insert(StreamingText::default());
    let key = kit.text(state, "", Style::Small, t.ink_2);
    Widget {
        root,
        role,
        title,
        detail,
        key,
        clock,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Wait(u64),
    Now,
    Done,
    Cooldown(u64),
}

fn matches_action(order: &TankOrder, effect: ActionEffectKind) -> bool {
    match order {
        TankOrder::Aggro(_) | TankOrder::Provoke(_) | TankOrder::SwapIn(_) => {
            effect == ActionEffectKind::Provoke
        }
        TankOrder::Shirk(_) => effect == ActionEffectKind::Shirk,
        TankOrder::Invuln(_) => effect == ActionEffectKind::Invulnerability,
        TankOrder::LimitBreak(_) => matches!(effect, ActionEffectKind::TankLimitBreak { .. }),
        TankOrder::SwapOut(_) | TankOrder::Tether(_) => false,
    }
}

/// Re-read aggro and cooldowns from the same frame as the cue. Taking
/// over a bot must not ask the player to use an action that already fired.
fn state(v: &WorldView, cue: &TankCue, action: Option<&ActionDef>) -> Option<State> {
    let me = v.players.iter().find(|p| p.slot == cue.slot && p.alive)?;
    if v.run_state != RunState::Running || v.run_tick >= cue.until {
        return None;
    }
    let ready = action
        .and_then(|a| me.recasts.get(&a.key))
        .copied()
        .unwrap_or(0);
    // A Shirk or Provoke spent in the previous phase can still be on cooldown.
    // Only the opening of this phase can satisfy an explicit enmity call.
    let used_here = ready > v.run_tick
        && action.is_some_and(|a| {
            let recast = (a.recast * f64::from(TICK_HZ)).round() as u64;
            ready >= v.run_tick.saturating_sub(v.phase_tick) + recast
        });
    let done = match &cue.order {
        TankOrder::Aggro(id)
        | TankOrder::SwapIn(id)
        | TankOrder::SwapOut(id)
        | TankOrder::Provoke(id) => {
            let npc = v
                .npcs
                .iter()
                .find(|n| n.id == *id && n.visible && n.targetable)?;
            match cue.order {
                TankOrder::SwapOut(_) => npc.aggro.is_some_and(|s| s != cue.slot),
                TankOrder::Provoke(_) => npc.aggro == Some(cue.slot) && used_here,
                _ => npc.aggro == Some(cue.slot),
            }
        }
        TankOrder::Invuln(_) => action.is_some_and(|a| {
            me.statuses
                .iter()
                .any(|s| s.name == a.key && s.rem(cue.until) > 0.0)
        }),
        // The shared charge is consumed even if the other tank covered it.
        TankOrder::LimitBreak(_) => ready > v.run_tick,
        TankOrder::Shirk(_) => used_here,
        TankOrder::Tether(_) => false,
    };
    Some(if done {
        State::Done
    } else if ready > cue.at.max(v.run_tick) {
        State::Cooldown(ready - v.run_tick)
    } else if cue.at > v.run_tick {
        State::Wait(cue.at - v.run_tick)
    } else {
        State::Now
    })
}

fn tenths(ticks: u64) -> String {
    let n = (ticks * 10).div_ceil(u64::from(TICK_HZ));
    format!("{}.{:01} s", n / 10, n % 10)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn update(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    rig: Res<Rig>,
    tr: Res<Tr>,
    theme: Res<Theme>,
    refs: Option<Res<HudRefs>>,
    layout: Res<LayoutUi>,
    hidden: Res<HudHidden>,
    binds: Res<Bindings>,
    mut vis: Query<&mut Visibility>,
    mut texts: Query<&mut Text>,
    mut colors: Query<&mut TextColor>,
) {
    let (Some(st), Some(refs)) = (st, refs) else {
        return;
    };
    let w = &refs.tank;
    let Ok(mut visibility) = vis.get_mut(w.root) else {
        return;
    };
    let slot = shown.seat.or(rig.follow);
    let current = shown.view.as_ref().and_then(|v| {
        let cue = v.tank_cues.iter().find(|c| Some(c.slot) == slot)?;
        let action = hotbar(&st, slot)
            .enumerate()
            .find(|(_, a)| matches_action(&cue.order, a.effect));
        let state = state(v, cue, action.map(|(_, a)| a))?;
        Some((v, cue, action, state))
    });
    let show = !hidden.0 && (layout.edit || current.is_some());
    visibility.set_if_neq(if show {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    if !show {
        return;
    }
    let Some((v, cue, action, state)) = current else {
        set_text(&mut texts, w.role, &role_short(&st, &tr.lang, Slot::T1));
        set_text(&mut texts, w.title, &tr.t("ui-tank-widget"));
        set_text(&mut texts, w.detail, &tr.t("ui-tank-preview"));
        set_text(&mut texts, w.clock, "");
        set_text(&mut texts, w.key, "");
        return;
    };
    let done = state == State::Done;
    let (label, detail) = match &cue.order {
        TankOrder::Aggro(id)
        | TankOrder::Provoke(id)
        | TankOrder::SwapIn(id)
        | TankOrder::SwapOut(id) => {
            let name = v
                .npcs
                .iter()
                .find(|n| n.id == *id)
                .map(|n| npc_name(&st, &tr.lang, n))
                .unwrap_or_default();
            let label = match (&cue.order, done) {
                (TankOrder::SwapIn(_) | TankOrder::SwapOut(_), true) => "ui-tank-swapped",
                (_, true) => "ui-tank-held",
                (TankOrder::SwapIn(_), _) => "ui-tank-in",
                (TankOrder::SwapOut(_), _) => "ui-tank-out",
                (TankOrder::Provoke(_), _) => "ui-tank-provoke",
                _ => "ui-tank-take",
            };
            (label, name)
        }
        TankOrder::Shirk(other) => ("ui-tank-shirk", role_short(&st, &tr.lang, *other)),
        TankOrder::Invuln(hit) => ("ui-tank-invuln", st.loc.render(&tr.lang, hit)),
        TankOrder::LimitBreak(hit) => ("ui-action-short-tank-lb", st.loc.render(&tr.lang, hit)),
        TankOrder::Tether(tether) => ("ui-tank-tether", st.loc.render(&tr.lang, tether)),
    };
    let mut title = tr.t(label);
    if let Some((_, a)) = action.filter(|(_, a)| {
        matches!(
            a.effect,
            ActionEffectKind::Invulnerability | ActionEffectKind::TankLimitBreak { .. }
        )
    }) {
        title.push_str(" · ");
        title.push_str(&super::game_name(
            &st,
            &tr.lang,
            xivsim_sim_core::GameSheet::Action,
            a.id,
        ));
    }
    let (clock, color) = match state {
        State::Wait(ticks) => (tenths(ticks), theme.time),
        State::Now => (tr.t("ui-tank-now"), theme.accent_text),
        State::Done => (tr.t("ui-tank-ok"), theme.ok),
        State::Cooldown(ticks) => (
            format!("CD {} s", ticks.div_ceil(u64::from(TICK_HZ))),
            theme.fail,
        ),
    };
    let key = action
        .filter(|_| !done && shown.seat.is_some())
        .and_then(|(i, _)| Act::slot(i))
        .map(|k| binds.text(k, &tr))
        .filter(|s| !s.is_empty())
        .map(|s| format!("[{s}]"))
        .unwrap_or_default();
    set_text(&mut texts, w.role, &role_short(&st, &tr.lang, cue.slot));
    set_text(&mut texts, w.title, &title);
    set_text(&mut texts, w.detail, &detail);
    set_text(&mut texts, w.key, &key);
    set_text(&mut texts, w.clock, &clock);
    if let Ok(mut c) = colors.get_mut(w.clock) {
        c.set_if_neq(TextColor(color));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_sim_core::{RunConfig, RunMode, Status, Text as Message, World};

    fn setup() -> (WorldView, TankCue, ActionDef) {
        let world = World::new(
            RunConfig::new(RunMode::FullPull, "lpdu"),
            &Default::default(),
        );
        let mut v = WorldView::of(&world);
        v.run_tick = 60_000;
        v.phase_tick = 120;
        let cue = TankCue {
            slot: Slot::T1,
            order: TankOrder::Invuln(Message::key("hit")),
            at: v.run_tick + 60,
            until: v.run_tick + 120,
        };
        let action = ActionDef {
            key: "holmgang".into(),
            id: 43,
            status: 409,
            duration: 10.0,
            recast: 240.0,
            effect: ActionEffectKind::Invulnerability,
        };
        (v, cue, action)
    }

    #[test]
    fn countdown_is_in_simulation_ticks_and_hides_on_death_expiry_or_end() {
        let (mut v, c, a) = setup();
        let state_of = |v: &WorldView| state(v, &c, Some(&a));
        assert_eq!(tenths(1), "0.1 s");
        assert_eq!(tenths(60), "1.0 s");
        assert_eq!(state_of(&v), Some(State::Wait(60)));
        v.players[0].recasts.insert(a.key.clone(), c.at);
        assert_eq!(state_of(&v), Some(State::Wait(60)));
        v.run_tick = c.at;
        assert_eq!(state_of(&v), Some(State::Now));
        v.players[0].alive = false;
        assert_eq!(state_of(&v), None);
        v.players[0].alive = true;
        v.run_state = RunState::Ended { clean: true };
        assert_eq!(state_of(&v), None);
        v.run_state = RunState::Running;
        v.run_tick = c.until;
        assert_eq!(state_of(&v), None);
    }

    #[test]
    fn early_invulnerability_that_expires_before_the_hit_is_not_confirmed() {
        let (mut v, c, a) = setup();
        v.players[0]
            .recasts
            .insert(a.key.clone(), v.run_tick + 10_000);
        v.players[0].statuses.push(Status {
            sid: a.status,
            name: a.key.clone(),
            variant: 0,
            stacks: 0,
            duration: a.duration,
            applied_tick: 0,
            applied_run_tick: v.run_tick - 540,
            param: None,
            source: None,
            order: 0,
        });
        assert_eq!(state(&v, &c, Some(&a)), Some(State::Cooldown(10_000)));
        v.players[0].statuses[0].applied_run_tick = v.run_tick;
        assert_eq!(state(&v, &c, Some(&a)), Some(State::Done));
    }

    #[test]
    fn a_recast_from_the_previous_phase_is_not_a_completed_shirk() {
        let (mut v, mut c, mut a) = setup();
        c.order = TankOrder::Shirk(Slot::T2);
        a.effect = ActionEffectKind::Shirk;
        a.recast = 120.0;
        v.players[0]
            .recasts
            .insert(a.key.clone(), v.run_tick + 5_000);
        assert_eq!(state(&v, &c, Some(&a)), Some(State::Cooldown(5_000)));
        v.players[0]
            .recasts
            .insert(a.key.clone(), v.run_tick + 7_200);
        assert_eq!(state(&v, &c, Some(&a)), Some(State::Done));
    }
}
