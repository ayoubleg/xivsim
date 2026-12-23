//! Public release notices. No session credentials, downloads or installs.
use std::sync::{Arc, OnceLock};

use bevy::prelude::*;

use super::{modal::WindowState, Packs};
use crate::ui::kit::{input::Disabled, text::I18n, widgets::ControlLabel, Activate, ToastMsg, Tr};
use crate::ui::settings::{Dirty, UiSettings};

// Build-time configuration, independent of the editable multiplayer relay.
// Never take a URL (especially the link opened by the OS) from a server response.
#[cfg(not(target_arch = "wasm32"))]
const SITE: &str = match option_env!("XIVSIM_UPDATE_SITE") {
    Some(url) => url,
    None => "",
};
const TIMEOUT_SECS: f64 = 10.0;
const MAX_REPLY: usize = 256 * 1024;

pub(super) fn download_url() -> String {
    #[cfg(target_arch = "wasm32")]
    { "/download.html".into() }
    #[cfg(not(target_arch = "wasm32"))]
    if SITE.is_empty() {
        "https://github.com/ayoubleg/xivsim/releases".into()
    } else {
        format!("{SITE}/download.html")
    }
}

#[derive(Component)]
pub(super) struct CheckNow;
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    Download,
    Later,
    Ignore,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Notice {
    pub versions: Vec<(&'static str, String)>,
}

type Answer = Result<Option<Notice>, ()>;
type Inbox = Arc<OnceLock<Answer>>;

struct Pending {
    reply: Inbox,
    expires: f64,
    manual: bool,
}

#[derive(Default)]
pub(super) struct Checks {
    started: bool,
    pending: Option<Pending>,
}

impl Checks {
    fn should_start(&mut self, automatic: bool, manual: bool) -> bool {
        let first = !std::mem::replace(&mut self.started, true);
        self.pending.is_none() && (manual || (first && automatic))
    }

    fn finish(&mut self, now: f64, automatic: bool) -> Option<(bool, Answer)> {
        let request = self.pending.as_ref()?;
        let answer = request.reply.get().cloned().or_else(|| (now >= request.expires).then_some(Err(())))?;
        let manual = request.manual;
        self.pending = None;
        // Switching off while the startup request is in flight also silences its result.
        (manual || automatic).then_some((manual, answer))
    }
}

// Never interpolate arbitrary pack metadata in a URL. Ignore unrelated or development packs.
fn query<'a>(sim: &str, packs: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let mut path = format!("/api/check-update?version={sim}");
    let mut seen = [false; 5];
    for (id, version) in packs {
        let Some(i) = ["dsr", "tea", "dsr-audio", "tea-audio", "chara"].iter().position(|&name| name == id) else { continue };
        let mut parts = version.split('.');
        let mut numeric =
            || parts.next().is_some_and(|s| (1..=9).contains(&s.len()) && (s == "0" || !s.starts_with('0')) && s.bytes().all(|c| c.is_ascii_digit()));
        if !seen[i] && numeric() && numeric() && numeric() && parts.next().is_none() {
            path.push_str(&format!("&{id}={version}"));
            seen[i] = true;
        }
    }
    path
}

fn decode(status: u16, body: &[u8]) -> Answer {
    #[derive(serde::Deserialize)]
    struct Reply {
        update: bool,
        #[serde(default)]
        changes: Vec<Release>,
    }
    #[derive(serde::Deserialize)]
    struct Release {
        notes: Vec<Change>,
    }
    #[derive(serde::Deserialize)]
    struct Change {
        id: String,
        version: String,
    }
    if status != 200 || body.len() > MAX_REPLY {
        return Err(());
    }
    let reply: Reply = serde_json::from_slice(body).map_err(|_| ())?;
    if !reply.update {
        return Ok(None);
    }
    // The API returns changed components only, newest release first.
    // Keep one version per component, never the changelog text or remote URLs.
    let mut versions = Vec::new();
    for change in reply.changes.into_iter().flat_map(|release| release.notes) {
        let name = match change.id.as_str() {
            "simulator" => "xivsim",
            "dsr" => "DSR",
            "tea" => "TEA",
            "dsr-audio" => "DSR Audio",
            "tea-audio" => "TEA Audio",
            "chara" => "ui-update-characters",
            _ => continue,
        };
        let version = change.version;
        let number = version.strip_suffix(|c: char| c.is_ascii_lowercase()).unwrap_or(&version);
        let mut parts = number.split('.');
        if (0..3).all(|_| parts.next().is_some_and(|p| (1..=9).contains(&p.len()) && p.bytes().all(|c| c.is_ascii_digit())))
            && parts.next().is_none() && !versions.iter().any(|&(n, _)| n == name)
        {
            versions.push((name, version));
        }
    }
    Ok(Some(Notice { versions }))
}

#[cfg(not(target_arch = "wasm32"))]
fn request(path: String, reply: Inbox) {
    if SITE.is_empty() {
        let _ = reply.set(Err(()));
        return;
    }
    let inbox = reply.clone();
    let task = std::thread::Builder::new().name("xivsim-update".into()).spawn(move || {
        let headers = [("Accept-Encoding".into(), "identity".into()), ("Cache-Control".into(), "no-cache".into())];
        let result = xivsim_session::ws::http_exchange_limited(SITE, "GET", &path, &headers, &[], MAX_REPLY)
            .map_err(|_| ())
            .and_then(|r| decode(r.status, &r.body));
        let _ = inbox.set(result);
    });
    if task.is_err() {
        let _ = reply.set(Err(()));
    }
}

#[cfg(target_arch = "wasm32")]
fn request(path: String, reply: Inbox) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::{spawn_local, JsFuture};

    async fn get(url: &str) -> Answer {
        let window = web_sys::window().ok_or(())?;
        let init = web_sys::RequestInit::new();
        init.set_credentials(web_sys::RequestCredentials::Omit);
        init.set_cache(web_sys::RequestCache::NoStore);
        init.set_signal(Some(&web_sys::AbortSignal::timeout_with_u32((TIMEOUT_SECS * 1000.) as u32)));
        let response = JsFuture::from(window.fetch_with_str_and_init(url, &init)).await.map_err(|_| ())?;
        let response: web_sys::Response = response.dyn_into().map_err(|_| ())?;
        let text = JsFuture::from(response.text().map_err(|_| ())?).await.map_err(|_| ())?.as_string().ok_or(())?;
        decode(response.status(), text.as_bytes())
    }
    spawn_local(async move {
        let _ = reply.set(get(&path).await);
    });
}

fn open_download() -> bool {
    #[cfg(target_arch = "wasm32")]
    { web_sys::window().is_some_and(|window| window.location().set_href(&download_url()).is_ok()) }
    #[cfg(not(target_arch = "wasm32"))]
    { crate::ui::open_external(&download_url()) }
}

pub(super) fn install(app: &mut App) {
    app.add_systems(Update, poll.after(super::receive).after(super::react).after(super::mp_react).run_if(super::board_on));
}

/// Return true only if the simulator can exit. A failed launch leaves the
/// dialog open so that the user can retry or choose a different action.
fn choose(choice: Choice, settings: &mut UiSettings, dirty: &mut Dirty, now: f64, open: impl FnOnce() -> bool) -> Result<bool, ()> {
    match choice {
        Choice::Download => open().then_some(true).ok_or(()),
        Choice::Later => Ok(false),
        Choice::Ignore => {
            settings.auto_check_updates = false;
            dirty.mark(now);
            Ok(false)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn poll(
    mut commands: Commands,
    mut checks: Local<Checks>,
    mut window: ResMut<WindowState>,
    packs: Res<Packs>,
    mut settings: ResMut<UiSettings>,
    time: Res<Time<Real>>,
    tr: Res<Tr>,
    mut acts: MessageReader<Activate>,
    mut toast: MessageWriter<ToastMsg>,
    buttons: Query<(Entity, &ControlLabel, Has<Disabled>), With<CheckNow>>,
    choices: Query<&Choice>,
    mut dirty: ResMut<Dirty>,
    mut exit: MessageWriter<AppExit>,
    mut labels: Query<&mut I18n>,
) {
    if !packs.loaded() {
        return;
    }
    let mut manual = false;
    for a in acts.read() {
        manual |= buttons.contains(a.0);
        if let Ok(&choice) = choices.get(a.0) {
            if window.open != Some(super::modal::Open::Update) {
                continue;
            }
            match choose(choice, &mut settings, &mut dirty, time.elapsed_secs_f64(), open_download) {
                Ok(quit) => {
                    window.open = None;
                    if quit && !cfg!(target_arch = "wasm32") {
                        exit.write(AppExit::Success);
                    }
                }
                Err(()) => { toast.write(ToastMsg(format!("{} {}", tr.t("ui-update-open-error"), download_url()))); }
            }
        }
    }
    let now = time.elapsed_secs_f64();
    let auto = settings.auto_check_updates;
    if checks.should_start(auto, manual) {
        let installed = packs.list.iter().flat_map(|(_, pack, _)| {
            let fight = (pack.id(), pack.manifest.pack.version.as_str());
            std::iter::once(fight).chain(pack.audio.iter().map(|audio| (audio.id.as_str(), audio.version.as_str())))
        });
        let path = query(xivsim_pack::SIM_VERSION, installed);
        let reply = Inbox::default();
        request(path, reply.clone());
        checks.pending = Some(Pending { reply, expires: now + TIMEOUT_SECS, manual });
    }
    if let Some((manual, answer)) = checks.finish(now, auto) {
        if let Ok(Some(notice)) = answer {
            window.update_ready = Some(notice);
        } else if manual {
            toast.write(ToastMsg(tr.t(if answer.is_ok() { "ui-update-current" } else { "ui-update-error" })));
        }
    }
    for (button, label, disabled) in &buttons {
        let busy = checks.pending.is_some();
        if busy != disabled {
            if busy {
                commands.entity(button).insert(Disabled);
            } else {
                commands.entity(button).remove::<Disabled>();
            }
            if let Ok(mut label) = labels.get_mut(label.0) {
                label.key = if busy { "ui-update-checking" } else { "ui-update-check" }.into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_query_only_includes_official_versions_once() {
        let packs = [("dsr", "0.1.12"), ("tea", "0.1.10&foo=42"), ("test", "1.2.3"), ("tea", "0.1.11"), ("dsr", "0.0.1"), ("dsr-audio", "0.1.2")];
        assert_eq!(query("0.1.13", packs.into_iter()), "/api/check-update?version=0.1.13&dsr=0.1.12&tea=0.1.11&dsr-audio=0.1.2");
        assert!(download_url().ends_with("/download.html") || download_url().ends_with("/xivsim/releases"));
    }

    #[test]
    fn update_only_lists_the_newest_version_of_each_changed_component() {
        let body = r#"{"update":true,"url":"http://example.invalid/","message":"wrong",
            "changes":[{"version":"0.1.21","notes":[
                {"id":"simulator","version":"0.1.21","text":"Chargement accéléré."},
                {"id":"other","version":"0.1.21","text":"unexpected"},
                {"id":"simulator","version":"0.1.20"},
                {"id":"tea","version":"invalid"},
                {"id":"dsr","version":"0.1.17","text":"  Guide   tank. "}
            ]}]}"#;
        let notice = decode(200, body.as_bytes()).unwrap().unwrap();
        assert_eq!(notice.versions, [("xivsim", "0.1.21".into()), ("DSR", "0.1.17".into())]);
        assert!(!download_url().contains("example.invalid"));
        assert_eq!(decode(200, br#"{"update":true,"changes":[]}"#), Ok(Some(Notice::default())));
        assert_eq!(decode(200, br#"{"update":false}"#), Ok(None));
        assert_eq!(decode(200, br#"{"update":"yes"}"#), Err(()));
        assert_eq!(decode(200, b"<html>Login</html>"), Err(()));
        assert_eq!(decode(503, br#"{"update":true}"#), Err(()));
        assert!(decode(200, &vec![b' '; MAX_REPLY + 1]).is_err());
    }

    #[test]
    fn download_only_exits_after_open_and_ignore_alone_disables_startup_checks() {
        let mut settings = UiSettings::default();
        let mut dirty = Dirty::default();
        assert_eq!(choose(Choice::Download, &mut settings, &mut dirty, 1., || false), Err(()));
        assert_eq!(choose(Choice::Download, &mut settings, &mut dirty, 1., || true), Ok(true));
        assert_eq!(choose(Choice::Later, &mut settings, &mut dirty, 1., || unreachable!()), Ok(false));
        assert!(settings.auto_check_updates);
        assert!(dirty.at.is_none());
        assert_eq!(choose(Choice::Ignore, &mut settings, &mut dirty, 1., || unreachable!()), Ok(false));
        assert!(!settings.auto_check_updates);
        assert!(dirty.at.is_some());
        let mut checks = Checks::default();
        assert!(!checks.should_start(settings.auto_check_updates, false));
        assert!(checks.should_start(settings.auto_check_updates, true));
    }

    #[test]
    fn update_startup_once_manual_independent_and_no_duplicate_requests() {
        let mut state = Checks::default();
        assert!(!state.should_start(false, false));
        assert!(!state.should_start(true, false));
        assert!(state.should_start(false, true));
        state.pending = Some(Pending { reply: Inbox::default(), expires: 10., manual: true });
        assert!(!state.should_start(false, true));
        assert_eq!(state.finish(9., false), None);
        assert_eq!(state.finish(10., false), Some((true, Err(()))));
        assert!(state.should_start(false, true));
        let reply = Inbox::default();
        reply.set(Ok(Some(Notice::default()))).unwrap();
        state.pending = Some(Pending { reply, expires: 20., manual: true });
        assert_eq!(state.finish(11., false), Some((true, Ok(Some(Notice::default())))));
        assert_eq!(state.finish(12., true), None);
    }

    #[test]
    fn update_startup_result_can_be_silenced_and_does_not_repeat_when_returning_home() {
        for enabled in [true, false] {
            let mut state = Checks::default();
            assert!(state.should_start(true, false));
            let reply = Inbox::default();
            reply.set(Ok(Some(Notice::default()))).unwrap();
            state.pending = Some(Pending { reply, expires: 10., manual: false });
            assert_eq!(state.finish(1., enabled), enabled.then_some((false, Ok(Some(Notice::default())))));
            assert!(!state.should_start(true, false));
        }
    }
}
