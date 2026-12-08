//! Plain debug overlay, TEMPORARY (the final interface is still being designed): phase / mechanic / time, time
//! control state, the run's choices, the fail list, the party list with statuses, the verdict. Every text comes from
//! an i18n key (`crates/app/locales`, pack texts) through [`Static::tr`].

use bevy::prelude::*;
use xivsim_pack::i18n::{LocaleSet, Localizer};
use xivsim_sim_core::{Pilot, RunMode, RunState, Slot, Text as Text_, TextArg};

use super::solo::Stage;
use super::{Boot, Shown, Static};

/// The plain debug text (this overlay) is shown: off by default once the interface is there (F1 or the pause menu's
/// settings page switch it). Without the interface (`--no-ui`) the old behaviour stays: shown unless `--hide-overlay`.
#[derive(Resource, Default)]
pub struct DebugOverlay(pub bool);

#[derive(Component)]
pub struct OverlayText;

#[derive(Component)]
pub struct VerdictText;

/// Lower box of the overlay (fails, party, keys), anchored bottom left.
#[derive(Component)]
pub struct OverlayLower;

/// Marker line between the upper and lower boxes in [`lines`].
const SPLIT: &str = "\u{0}";

pub fn setup(mut commands: Commands) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(8.0),
            top: Val::Px(8.0),
            max_width: Val::Px(560.0),
            padding: UiRect::all(Val::Px(6.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
        Text::new(""),
        super::fonts::font(super::fonts::Face::Text, 14.0),
        TextColor(Color::srgb(0.92, 0.92, 0.9)),
        OverlayText,
    ));
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(8.0),
            bottom: Val::Px(8.0),
            max_width: Val::Px(560.0),
            padding: UiRect::all(Val::Px(6.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
        Text::new(""),
        super::fonts::font(super::fonts::Face::Text, 14.0),
        TextColor(Color::srgb(0.92, 0.92, 0.9)),
        OverlayLower,
        Visibility::Hidden,
    ));
    commands.spawn((
        Node { position_type: PositionType::Absolute, top: Val::Px(8.0), right: Val::Px(8.0), padding: UiRect::all(Val::Px(8.0)), ..default() },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.0)),
        Text::new(""),
        super::fonts::font_weighted(super::fonts::Face::Display, 24.0, 600),
        TextColor(Color::srgb(1.0, 1.0, 1.0)),
        VerdictText,
    ));
}

fn num(v: f64, d: u8) -> TextArg {
    TextArg::Num { value: v, decimals: d }
}

/// The text key and arguments that say why the run cannot start: the clear "newer sim" / "pack to update" messages when the
/// pack's version gate refused it (`xivsim_pack::gate`), else the generic error with the detail. Pure.
pub fn failure_text(e: &str) -> (&'static str, Vec<(&'static str, TextArg)>) {
    if let Some(v) = xivsim_pack::gate::needs_newer_sim(e) {
        return if v.is_empty() {
            ("ui-game-pack-needs-newer-any", vec![])
        } else {
            ("ui-game-pack-needs-newer", vec![("version", TextArg::Raw(v.to_string()))])
        };
    }
    if let Some(f) = xivsim_pack::gate::pack_outdated(e) {
        return ("ui-game-pack-outdated", vec![("format", TextArg::Raw(f.to_string()))]);
    }
    ("ui-game-error", vec![("detail", TextArg::Raw(e.to_string()))])
}

/// The overlay's lines (pure: unit-tested without a window).
pub fn lines(st: &Static, shown: &Shown, keys_line: &str) -> Vec<String> {
    let mut out = vec![st.tr("ui-game-title", vec![])];
    // a pack made for a newer sim plays in a degraded way (P022): said, not an error
    if let Some(ver) = st.pack.mount_warnings.iter().find_map(|d| xivsim_pack::gate::degraded_for(&d.to_string()).map(str::to_string)) {
        out.push(st.tr("ui-game-pack-degraded", vec![("version", TextArg::Raw(ver))]));
    }
    let Some(v) = &shown.view else {
        if let Some(Stage::Failed(e)) = &shown.stage {
            let (key, args) = failure_text(e);
            out.push(st.tr(key, args));
        } else {
            out.push(st.tr("ui-game-waiting", vec![]));
        }
        return out;
    };
    // phase and mechanic of the run (labels from the pack)
    let phase = st.defs.phases.get(v.phase as usize);
    let phase_label = phase.and_then(|p| st.pack.phase(&p.id)).map(|p| st.tr(&p.label, vec![])).unwrap_or_default();
    let mech = match shown.config.as_ref().map(|c| &c.mode) {
        Some(RunMode::Mechanic { phase, mechanic }) => st
            .pack
            .phase(phase)
            .and_then(|p| p.mechanics.iter().find(|m| &m.key == mechanic))
            .map(|m| st.tr(&m.label, vec![])),
        Some(RunMode::Phase { phase, start }) => st
            .pack
            .phase(phase)
            .and_then(|p| p.starts.iter().find(|s| &s.key == start))
            .map(|s| st.tr(&s.label, vec![])),
        _ => None,
    };
    out.push(match mech {
        Some(m) => st.tr("ui-game-phase", vec![("phase", TextArg::Raw(phase_label)), ("mechanic", TextArg::Raw(m))]),
        None => st.tr("ui-game-phase-only", vec![("phase", TextArg::Raw(phase_label))]),
    });
    let t = v.phase_tick as f64 / 60.0;
    out.push(st.tr(
        "ui-game-time",
        vec![("t", num(t, 2)), ("pull", num(v.pull_offset + t, 2)), ("tick", TextArg::Int(shown.tick.floor() as i64))],
    ));
    if let Some(ts) = &shown.time {
        let mut s = st.tr("ui-game-speed", vec![("num", TextArg::Int(ts.speed_num as i64)), ("den", TextArg::Int(ts.speed_den as i64))]);
        if ts.paused {
            s = format!("{s} - {}", st.tr("ui-game-paused", vec![]));
        }
        if ts.seeking {
            s = format!("{s} - {}", st.tr("ui-game-seeking", vec![]));
        }
        out.push(s);
    }
    out.push(match shown.seat {
        Some(s) => st.tr("ui-game-seat", vec![("role", TextArg::Role(s))]),
        None => st.tr("ui-game-spectating", vec![]),
    });
    if let Some(c) = &shown.config {
        out.push(st.tr("ui-game-seed", vec![("seed", TextArg::Raw(c.seed.to_string()))]));
    }
    // choices of the run (resolved values, labels of their options); hidden draws (`_key`) stay in the log only
    out.push(st.tr("ui-game-choices", vec![]));
    for (k, val) in v.choices.iter().filter(|(k, _)| !k.starts_with('_')) {
        let line = match st.loc.option_label(&st.pack, &st.lang, k, *val as usize) {
            Some(l) => st.tr("ui-game-choice", vec![("key", TextArg::Raw(k.clone())), ("value", TextArg::Int(*val as i64)), ("label", TextArg::Raw(l))]),
            None => st.tr("ui-game-choice-raw", vec![("key", TextArg::Raw(k.clone())), ("value", TextArg::Int(*val as i64))]),
        };
        out.push(format!("  {line}"));
    }
    // casts with a cast bar (the name / cast bar tags above the entities are debug aids now: the information stays
    // here, off the 3D view, until the interface draws the game's cast bars)
    let casts: Vec<String> = v
        .npcs
        .iter()
        .filter(|n| n.visible)
        .filter_map(|n| {
            let c = n.cast.as_ref().filter(|c| c.bar && c.cast_s > 0.0)?;
            let done = ((v.phase_tick.saturating_sub(c.start_tick)) as f64 / 60.0).min(c.cast_s);
            let action = st.loc.game_name(&st.lang, xivsim_sim_core::GameRef { sheet: xivsim_sim_core::GameSheet::Action, id: c.aid });
            Some(st.tr(
                "ui-game-cast-line",
                vec![
                    ("npc", TextArg::Raw(super::scene::npc_name(st, n))),
                    ("action", TextArg::Raw(action)),
                    ("done", num(done, 1)),
                    ("total", num(c.cast_s, 1)),
                ],
            ))
        })
        .collect();
    if !casts.is_empty() {
        out.push(st.tr("ui-game-casts", vec![]));
        out.extend(casts.into_iter().map(|l| format!("  {l}")));
    }
    // second box (bottom left): fails, party, keys
    out.push(SPLIT.to_string());
    // fails
    let listed: Vec<_> = v.fails.iter().filter(|f| f.listed).collect();
    out.push(st.tr("ui-game-fails", vec![("count", TextArg::Int(v.fail_count as i64))]));
    if listed.is_empty() {
        out.push(format!("  {}", st.tr("ui-game-no-fails", vec![])));
    }
    for f in listed.iter().rev().take(8).rev() {
        out.push(format!("  [{:.2}] {}", f.phase_tick as f64 / 60.0, st.text(&f.text)));
    }
    // party list
    out.push(st.tr("ui-game-party", vec![]));
    for s in Slot::ALL {
        let Some(p) = v.players.iter().find(|p| p.slot == s) else { continue };
        let mut role = st.role_short(s);
        if shown.seat == Some(s) {
            role = format!("{role} {}", st.tr("ui-game-you", vec![]));
        } else if p.pilot == Pilot::Bot {
            role = format!("{role} {}", st.tr("ui-game-bot", vec![]));
        }
        let state = st.tr(if p.alive { "ui-game-alive" } else { "ui-game-dead" }, vec![]);
        let statuses = super::scene::status_texts(st, v, &p.statuses).join(", ");
        out.push(format!(
            "  {}",
            st.tr("ui-game-member", vec![("role", TextArg::Raw(role)), ("state", TextArg::Raw(state)), ("statuses", TextArg::Raw(statuses))])
        ));
    }
    out.push(keys_line.to_string());
    out
}

/// Verdict text once the run ended (same numbers as `xivsim-cli run`: fail count, end text of the `EndSummary`).
pub fn verdict(st: &Static, shown: &Shown) -> Option<String> {
    let v = shown.view.as_ref()?;
    let text = shown.end_text.clone().unwrap_or_default();
    match v.run_state {
        RunState::Running => None,
        RunState::ScriptError => Some(st.tr("ui-game-verdict-error", vec![])),
        RunState::Ended { clean } => Some(if clean && v.fail_count == 0 {
            st.tr("ui-game-verdict-clean", vec![("text", TextArg::Raw(text))])
        } else {
            st.tr("ui-game-verdict-fails", vec![("count", TextArg::Int(v.fail_count as i64)), ("text", TextArg::Raw(text))])
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `ui-game-*` key written in the game module exists in crates/app/locales/en.ftl, and the file parses.
    #[test]
    fn every_ui_key_has_an_english_message() {
        let mut set = LocaleSet::default();
        set.add("en", "app:locales/en.ftl", super::super::UI_FTL_EN);
        let loc = Localizer::from_parts(&set, Default::default()).expect("en.ftl parses");
        let sources = [
            include_str!("mod.rs"),
            include_str!("overlay.rs"),
            include_str!("scene.rs"),
            include_str!("control.rs"),
        ];
        let mut n = 0;
        for src in sources {
            for (i, _) in src.match_indices("\"ui-game-") {
                let key: String = src[i + 1..].chars().take_while(|c| *c != '"').collect();
                if key.ends_with('-') || key.contains(':') || key.contains('{') {
                    continue;
                }
                n += 1;
                assert!(loc.has_key("en", &key), "{key} missing from crates/app/locales/en.ftl");
            }
        }
        assert!(n > 20, "only {n} keys found");
    }

    /// Without a pack the overlay still shows the engine texts.
    #[test]
    fn loading_text_renders() {
        let mut set = LocaleSet::default();
        set.add("en", "app:locales/en.ftl", super::super::UI_FTL_EN);
        let loc = Localizer::from_parts(&set, Default::default()).unwrap();
        assert_eq!(loc.render("en", &Text_::key("ui-game-loading")), "Loading the pack...");
        let e = loc.render("en", &Text_::with("ui-game-error", vec![("detail", TextArg::Raw("x".into()))]));
        assert_eq!(e, "Cannot start: x");
    }

    /// A pack the version gate refused shows one clear translated sentence in every language, never the list of errors.
    #[test]
    fn version_gate_messages_are_translated() {
        let mut set = LocaleSet::default();
        set.add("en", "app:locales/en.ftl", super::super::UI_FTL_EN);
        set.add("fr", "app:locales/fr.ftl", crate::ui::kit::text::UI_FTL_FR);
        set.add("de", "app:locales/de.ftl", crate::ui::kit::text::UI_FTL_DE);
        set.add("ja", "app:locales/ja.ftl", crate::ui::kit::text::UI_FTL_JA);
        let loc = Localizer::from_parts(&set, Default::default()).unwrap();
        let newer = "error P020 tea:pack.toml:9:1 this pack needs sim version 9.0.0 or later (this sim is 0.1.4) [needs-sim=9.0.0]";
        let outdated = "error P021 tea:pack.toml:1:1 this pack must be updated [pack-outdated-below-format=3]";
        for lang in ["en", "fr", "de", "ja"] {
            let (k, a) = failure_text(newer);
            let s = loc.render(lang, &Text_::with(k, a));
            assert!(s.contains("9.0.0") && !s.contains("P020"), "{lang}: {s}");
            let (k, a) = failure_text(outdated);
            let s = loc.render(lang, &Text_::with(k, a));
            assert!(s.contains('3') && !s.contains("P021"), "{lang}: {s}");
        }
        assert_eq!(failure_text("error C001 x").0, "ui-game-error");
        assert_eq!(failure_text("[needs-sim=]").0, "ui-game-pack-needs-newer-any");
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update(
    st: Option<Res<Static>>,
    boot: Res<Boot>,
    shown: Res<Shown>,
    opts: Res<super::Opts>,
    keys: Res<ButtonInput<KeyCode>>,
    mut q: Query<(&mut Text, &mut Visibility), (With<OverlayText>, Without<VerdictText>, Without<OverlayLower>)>,
    mut lq: Query<(&mut Text, &mut Visibility), (With<OverlayLower>, Without<VerdictText>, Without<OverlayText>)>,
    mut vq: Query<(&mut Text, &mut BackgroundColor), (With<VerdictText>, Without<OverlayText>, Without<OverlayLower>)>,
    mut ui_only: Local<Option<Localizer>>,
    mut hidden: Local<Option<bool>>,
    debug: Option<ResMut<DebugOverlay>>,
    (tr, binds): (Res<crate::ui::kit::text::Tr>, Res<crate::ui::keys::Bindings>),
) {
    // F1: the overlay on / off (clean view of the 3D scene; the verdict stays). With the interface it starts off,
    // and the loading / error text of a pack that is not mounted yet is always shown.
    let hide = match debug {
        Some(mut d) => {
            if keys.just_pressed(KeyCode::F1) {
                d.0 = !d.0;
            }
            !d.0 && st.is_some()
        }
        None => {
            let hide = hidden.get_or_insert(opts.0.hide_overlay);
            if keys.just_pressed(KeyCode::F1) {
                *hide = !*hide;
            }
            *hide
        }
    };
    let Ok((mut text, mut tv)) = q.single_mut() else { return };
    let want = if hide { Visibility::Hidden } else { Visibility::Inherited };
    if *tv != want {
        *tv = want;
    }
    // hidden overlay: its texts are not built (they are redone on the frame it is shown again); the verdict stays
    if hide && st.is_some() {
        if let Ok((_, mut lv)) = lq.single_mut() {
            if *lv != Visibility::Hidden {
                *lv = Visibility::Hidden;
            }
        }
        update_verdict(st, &shown, &mut vq);
        return;
    }
    let mut lower = String::new();
    let s = match &st {
        Some(st) => {
            let all = lines(st, &shown, &tr.ta("ui-game-keys", crate::ui::keys::help_args(&binds, &tr)));
            let cut = all.iter().position(|l| l == SPLIT).unwrap_or(all.len());
            lower = all.get(cut + 1..).map(|l| l.join("\n")).unwrap_or_default();
            all[..cut].join("\n")
        }
        // before the pack is mounted: the engine texts alone
        None => {
            let loc = ui_only.get_or_insert_with(|| {
                let mut set = LocaleSet::default();
                set.add("en", "app:locales/en.ftl", super::UI_FTL_EN);
                set.add("fr", "app:locales/fr.ftl", crate::ui::kit::text::UI_FTL_FR);
                set.add("de", "app:locales/de.ftl", crate::ui::kit::text::UI_FTL_DE);
                set.add("ja", "app:locales/ja.ftl", crate::ui::kit::text::UI_FTL_JA);
                Localizer::from_parts(&set, Default::default()).expect("crates/app/locales/*.ftl parse (unit test)")
            });
            match &boot.error {
                Some(e) => {
                    let (key, args) = failure_text(e);
                    loc.render(&tr.lang, &Text_::with(key, args))
                }
                None => loc.render(&tr.lang, &Text_::key("ui-game-loading")),
            }
        }
    };
    if text.0 != s {
        text.0 = s;
    }
    if let Ok((mut lt, mut lv)) = lq.single_mut() {
        let want = if lower.is_empty() || hide { Visibility::Hidden } else { Visibility::Inherited };
        if *lv != want {
            *lv = want;
        }
        if lt.0 != lower {
            lt.0 = lower;
        }
    }
    update_verdict(st, &shown, &mut vq);
}

/// The verdict line (end of the run), kept up even with the overlay hidden.
#[allow(clippy::type_complexity)]
fn update_verdict(st: Option<Res<Static>>, shown: &Shown, vq: &mut Query<(&mut Text, &mut BackgroundColor), (With<VerdictText>, Without<OverlayText>, Without<OverlayLower>)>) {
    let (Some(st), Ok((mut vt, mut bg))) = (st, vq.single_mut()) else { return };
    let v = verdict(&st, &shown).unwrap_or_default();
    if vt.0 != v {
        bg.0 = if v.is_empty() { Color::srgba(0.0, 0.0, 0.0, 0.0) } else { Color::srgba(0.0, 0.0, 0.0, 0.7) };
        vt.0 = v;
    }
}
