//! The host moved the session to another fight (`HostCtl::ChangeFight`): what every window shows meanwhile.
//!
//! * the session waits for everybody to load the new fight: one panel over the (empty) arena says so;
//! * this window does not have the new fight's pack, or has another version of it (`game::PackWait`): one panel says
//!   which, and that the window stays in the session; the only action is leaving it.
//!
//! The panel is a kit modal on its own focus layer; its texts are keys of the interface (en / fr).

use bevy::prelude::*;
use xivsim_sim_core::TextArg;

use crate::game::{PackWait, Shown};
use crate::shell::{Goto, Next};
use crate::ui::kit::text::para;
use crate::ui::kit::{Activate, Focus, Kit, Style};

/// Focus layer of the panel (above the pause menu's).
const LAYER: u8 = 11;

#[derive(Component)]
pub struct ChangingRoot;

#[derive(Component)]
pub struct LeaveBtn;

/// What the panel was last built for.
#[derive(Clone, PartialEq, Eq)]
pub enum Built {
    Nothing,
    Loading(String),
    Wait { pack: String, host: String, yours: Option<String>, lang: String },
}

pub fn update(
    shown: Res<Shown>,
    wait: Res<PackWait>,
    mut kit: Kit,
    roots: Query<Entity, With<ChangingRoot>>,
    leave: Query<(), With<LeaveBtn>>,
    mut acts: MessageReader<Activate>,
    mut goto: ResMut<Goto>,
    mut focus: ResMut<Focus>,
    mut built: Local<Option<Built>>,
) {
    for a in acts.read() {
        if leave.get(a.0).is_ok() {
            goto.0 = Some(Next::Home(None));
        }
    }
    let lang = kit.tr.lang.clone();
    let want = match (&wait.0, shown.loading) {
        (Some(w), _) => Built::Wait { pack: w.host.id.clone(), host: w.host.version.clone(), yours: w.yours.as_ref().map(|y| y.version.clone()), lang },
        (None, true) => Built::Loading(lang),
        (None, false) => Built::Nothing,
    };
    if built.as_ref() == Some(&want) {
        return;
    }
    for r in &roots {
        kit.commands.entity(r).despawn();
    }
    *built = Some(want.clone());
    let th = kit.theme.clone();
    match want {
        Built::Nothing => {}
        Built::Loading(_) => {
            let (root, body) = kit.modal("ui-change-loading-title", LAYER);
            kit.commands.entity(root).insert(ChangingRoot);
            let t = kit.tr.t("ui-change-loading-text");
            kit.commands.spawn((para(t, Style::Body, th.ink_2), Node { max_width: px(420), ..default() }, ChildOf(body)));
        }
        Built::Wait { pack, host, yours, .. } => {
            let (root, body) = kit.modal("ui-change-nopack-title", LAYER);
            kit.commands.entity(root).insert(ChangingRoot);
            let text = match &yours {
                Some(y) => kit.tr.ta("ui-change-version", vec![("pack", TextArg::Raw(pack)), ("host", TextArg::Raw(host)), ("yours", TextArg::Raw(y.clone()))]),
                None => kit.tr.ta("ui-change-missing", vec![("pack", TextArg::Raw(pack)), ("host", TextArg::Raw(host))]),
            };
            kit.commands.spawn((para(text, Style::Body, th.ink_2), Node { max_width: px(420), ..default() }, ChildOf(body)));
            let note = kit.tr.t("ui-change-stay");
            kit.commands.spawn((para(note, Style::Small, th.ink_3), Node { max_width: px(420), ..default() }, ChildOf(body)));
            let b = kit.button_ex(body, Some("ui-change-leave"), None, false, LAYER);
            kit.commands.entity(b).insert(LeaveBtn);
            focus.request = Some(b);
        }
    }
}
