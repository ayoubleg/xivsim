//! "Browse..." buttons: a folder or file chosen in the system's own dialog instead of a path typed by hand (native only: the
//! browser has no path to give, and the screens that ask for one do not exist there; docs/tech/ui.md "Parcourir").
//!
//! A [`Browse`] button names the text field it fills, what it picks (a folder, or a file with an extension filter) and the
//! keys of the dialog's title and filter name. A click opens the dialog on a thread of its own (the system's dialog is
//! blocking; the render and the session never wait for it), through a [`Provider`]: [`SystemDialog`] in the game (`rfd`:
//! Win32 / Cocoa dialogs, the XDG desktop portal on Linux, no GTK), a fake one in the tests. One dialog at a time. The
//! answer is taken back by a system of the frame loop: a chosen path replaces the field's text (through the field's own
//! filter and length limit), a cancel changes nothing. The field stays editable by hand.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;

use super::kit::field::TextField;
use super::kit::input::Activate;
use super::kit::text::Tr;
use super::kit::Kit;

/// What a button picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    /// a file: the extensions of the filter (without the dot; empty = any file) and the key of the filter's name
    File { filter_key: &'static str, ext: &'static [&'static str] },
}

/// A "Browse..." button: fills `field`.
#[derive(Component, Clone, Copy, Debug)]
pub struct Browse {
    pub field: Entity,
    pub kind: Kind,
    /// Fluent key of the dialog's title
    pub title_key: &'static str,
}

/// What the dialog is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub kind: Kind,
    pub title: String,
    pub filter_name: String,
    /// the folder the dialog opens on
    pub start: Option<PathBuf>,
}

/// Whoever shows the dialog; blocks until the player answers (None: cancelled).
pub trait Provider: Send + Sync + 'static {
    fn pick(&self, req: &Request) -> Option<PathBuf>;
}

/// The system's dialog.
pub struct SystemDialog;

impl Provider for SystemDialog {
    fn pick(&self, req: &Request) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new().set_title(req.title.as_str());
        if let Some(s) = &req.start {
            d = d.set_directory(s);
        }
        match req.kind {
            Kind::Folder => d.pick_folder(),
            Kind::File { ext, .. } => {
                if !ext.is_empty() {
                    d = d.add_filter(req.filter_name.as_str(), ext);
                }
                d.pick_file()
            }
        }
    }
}

struct Pending {
    field: Entity,
    // a Mutex only to make the resource `Sync` (the receiver is read by one system)
    rx: Mutex<Receiver<Option<PathBuf>>>,
}

/// The dialog in progress, if any, and who shows it.
#[derive(Resource)]
pub struct Picker {
    provider: Arc<dyn Provider>,
    pending: Option<Pending>,
}

impl Default for Picker {
    fn default() -> Self {
        Self::with(Arc::new(SystemDialog))
    }
}

impl Picker {
    pub fn with(provider: Arc<dyn Provider>) -> Self {
        Self { provider, pending: None }
    }

    /// A dialog is open.
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// Opens the dialog for `field` on a thread; false (nothing done) when one is already open.
    pub fn start(&mut self, field: Entity, req: Request) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let (tx, rx) = channel();
        let provider = self.provider.clone();
        let spawned = std::thread::Builder::new().name("xivsim-file-dialog".into()).spawn(move || {
            let _ = tx.send(provider.pick(&req));
        });
        if spawned.is_err() {
            return false;
        }
        self.pending = Some(Pending { field, rx: Mutex::new(rx) });
        true
    }

    /// The answer, once: `(field, Some(path))` for a choice, `(field, None)` for a cancel (or a dialog that died).
    pub fn poll(&mut self) -> Option<(Entity, Option<PathBuf>)> {
        let p = self.pending.as_ref()?;
        let answer = match p.rx.lock().map_or(Err(TryRecvError::Disconnected), |r| r.try_recv()) {
            Ok(a) => a,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => None,
        };
        let field = p.field;
        self.pending = None;
        Some((field, answer))
    }
}

/// The folder a dialog opens on for a field's text: the folder itself, the folder holding the typed file, or the nearest
/// existing parent; None when nothing typed exists (the system picks).
pub fn start_dir(typed: &str) -> Option<PathBuf> {
    let t = typed.trim().trim_matches('"').trim();
    if t.is_empty() {
        return None;
    }
    let mut p = Path::new(t);
    if p.is_dir() {
        return Some(p.to_path_buf());
    }
    while let Some(parent) = p.parent() {
        if !parent.as_os_str().is_empty() && parent.is_dir() {
            return Some(parent.to_path_buf());
        }
        p = parent;
    }
    None
}

/// True when `path` fits a filter (no extension in the filter: any file; the comparison ignores the case).
pub fn matches_ext(path: &Path, ext: &[&str]) -> bool {
    ext.is_empty() || path.extension().and_then(|e| e.to_str()).is_some_and(|e| ext.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// The request a click makes.
pub fn request_for(b: &Browse, typed: &str, title: String, filter_name: String) -> Request {
    Request { kind: b.kind, title, filter_name, start: start_dir(typed) }
}

/// Puts a chosen path into the field: false (the field is left as it was) when the path does not fit the field's length
/// limit or filter, or does not fit the kind's extension filter.
pub fn fill(field: &mut TextField, kind: Kind, path: &Path) -> bool {
    if let Kind::File { ext, .. } = kind {
        if !matches_ext(path, ext) {
            return false;
        }
    }
    let s = path.to_string_lossy().to_string();
    if s.chars().count() > field.max || !s.chars().all(field.accept) {
        return false;
    }
    field.value = s;
    true
}

impl Kit<'_, '_> {
    /// A "Browse..." button for `field`, on focus layer `layer`.
    pub fn browse_button(&mut self, parent: Entity, field: Entity, kind: Kind, title_key: &'static str, layer: u8) -> Entity {
        let b = self.button_ex(parent, Some("ui-pick-browse"), None, false, layer);
        self.commands.entity(b).insert(Browse { field, kind, title_key });
        b
    }
}

/// A click on a button opens the dialog.
fn open(mut acts: MessageReader<Activate>, buttons: Query<&Browse>, fields: Query<&TextField>, tr: Res<Tr>, mut picker: ResMut<Picker>) {
    for a in acts.read() {
        let Ok(b) = buttons.get(a.0) else { continue };
        let Ok(f) = fields.get(b.field) else { continue };
        let filter = match b.kind {
            Kind::File { filter_key, .. } => tr.t(filter_key),
            Kind::Folder => String::new(),
        };
        picker.start(b.field, request_for(b, &f.value, tr.t(b.title_key), filter));
    }
}

/// The answer of the dialog goes into the field.
fn answer(mut picker: ResMut<Picker>, buttons: Query<&Browse>, mut fields: Query<&mut TextField>) {
    if !picker.busy() {
        return;
    }
    let Some((field, path)) = picker.poll() else { return };
    let Some(path) = path else { return };
    let Ok(mut f) = fields.get_mut(field) else { return };
    // the kind of the field's button (a field has one)
    let kind = buttons.iter().find(|b| b.field == field).map(|b| b.kind).unwrap_or(Kind::Folder);
    fill(&mut f, kind, &path);
}

pub struct PickerPlugin;

impl Plugin for PickerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Picker>().add_systems(Update, (open, answer).chain());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A dialog that answers at once, and remembers what it was asked.
    struct Fake {
        answer: Option<PathBuf>,
        seen: Mutex<Vec<Request>>,
    }

    impl Provider for Fake {
        fn pick(&self, req: &Request) -> Option<PathBuf> {
            self.seen.lock().unwrap().push(req.clone());
            self.answer.clone()
        }
    }

    fn fake(answer: Option<&str>) -> Arc<Fake> {
        Arc::new(Fake { answer: answer.map(PathBuf::from), seen: Mutex::new(Vec::new()) })
    }

    fn wait(p: &mut Picker) -> (Entity, Option<PathBuf>) {
        let t = Instant::now();
        loop {
            if let Some(a) = p.poll() {
                return a;
            }
            assert!(t.elapsed() < Duration::from_secs(5), "the fake dialog did not answer");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn field(max: usize) -> TextField {
        TextField { value: String::new(), select_all: false, max, hint: String::new(), accept: |c| !c.is_control(), upper: false, text: Entity::PLACEHOLDER, paste: |t| t.to_string() }
    }

    const CHARA: Kind = Kind::File { filter_key: "k", ext: &["chara"] };

    #[test]
    fn the_filter_ignores_case_and_empty_means_any() {
        assert!(matches_ext(Path::new("a/Me.CHARA"), &["chara"]));
        assert!(matches_ext(Path::new("a/x.json"), &["json", "txt"]));
        assert!(!matches_ext(Path::new("a/x.png"), &["json", "txt"]));
        assert!(!matches_ext(Path::new("a/noext"), &["json"]));
        assert!(matches_ext(Path::new("a/noext"), &[]));
    }

    #[test]
    fn the_dialog_opens_on_the_typed_folder_or_the_nearest_existing_parent() {
        let dir = std::env::temp_dir().join(format!("xivsim-pick-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.chara");
        std::fs::write(&file, b"x").unwrap();
        let (d, f) = (dir.to_string_lossy().to_string(), file.to_string_lossy().to_string());
        assert_eq!(start_dir(&d), Some(dir.clone()));
        assert_eq!(start_dir(&format!("  \"{d}\"  ")), Some(dir.clone()));
        assert_eq!(start_dir(&f), Some(dir.clone()));
        assert_eq!(start_dir(&dir.join("gone").join("deeper.dat").to_string_lossy()), Some(dir.clone()));
        assert_eq!(start_dir(""), None);
        assert_eq!(start_dir("   "), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_chosen_path_fills_the_field() {
        let mut f = field(260);
        assert!(fill(&mut f, Kind::Folder, Path::new("C:/Games/FFXIV")));
        assert_eq!(f.value, Path::new("C:/Games/FFXIV").to_string_lossy());
        // a file of the wrong kind, a path that is too long, a character the field refuses: the field is kept
        assert!(!fill(&mut f, CHARA, Path::new("C:/x/y.json")));
        assert!(fill(&mut f, CHARA, Path::new("C:/x/y.chara")));
        let kept = f.value.clone();
        assert!(!fill(&mut field(4), Kind::Folder, Path::new("C:/long/path")));
        let mut strict = field(260);
        strict.accept = |c| c.is_ascii();
        assert!(!fill(&mut strict, Kind::Folder, Path::new("C:/jeu/\u{30b2}\u{30fc}\u{30e0}")));
        assert!(strict.value.is_empty());
        assert_eq!(f.value, kept);
    }

    #[test]
    fn the_request_carries_the_title_the_filter_and_the_start_folder() {
        let b = Browse { field: Entity::PLACEHOLDER, kind: CHARA, title_key: "t" };
        let r = request_for(&b, "", "Choose".into(), "Characters".into());
        assert_eq!(r, Request { kind: CHARA, title: "Choose".into(), filter_name: "Characters".into(), start: None });
    }

    #[test]
    fn a_choice_comes_back_once_for_its_field() {
        let prov = fake(Some("D:/g"));
        let mut p = Picker::with(prov.clone());
        let e = Entity::from_raw_u32(7).unwrap();
        assert!(p.poll().is_none());
        assert!(p.start(e, Request { kind: Kind::Folder, title: "T".into(), filter_name: String::new(), start: None }));
        assert!(p.busy());
        assert_eq!(wait(&mut p), (e, Some(PathBuf::from("D:/g"))));
        assert!(!p.busy());
        assert!(p.poll().is_none());
        assert_eq!(prov.seen.lock().unwrap()[0].title, "T");
    }

    /// The frame system puts a choice into the field of the button, and a cancel leaves the field as typed.
    #[test]
    fn the_system_fills_the_field_and_a_cancel_keeps_it() {
        for (answer, expected) in [(Some("D:/chosen"), Path::new("D:/chosen").to_string_lossy().to_string()), (None, "typed".to_string())] {
            let mut app = App::new();
            app.insert_resource(Picker::with(fake(answer))).add_systems(Update, super::answer);
            let mut f = field(260);
            f.value = "typed".into();
            let e = app.world_mut().spawn(f).id();
            app.world_mut().spawn(Browse { field: e, kind: Kind::Folder, title_key: "t" });
            let req = Request { kind: Kind::Folder, title: String::new(), filter_name: String::new(), start: None };
            assert!(app.world_mut().resource_mut::<Picker>().start(e, req));
            let t = Instant::now();
            while app.world().resource::<Picker>().busy() {
                app.update();
                assert!(t.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(app.world().get::<TextField>(e).unwrap().value, expected);
        }
    }

    #[test]
    fn a_cancel_changes_nothing_and_only_one_dialog_opens_at_a_time() {
        let mut p = Picker::with(fake(None));
        let (a, b) = (Entity::from_raw_u32(1).unwrap(), Entity::from_raw_u32(2).unwrap());
        let req = Request { kind: Kind::Folder, title: String::new(), filter_name: String::new(), start: None };
        assert!(p.start(a, req.clone()));
        // the first is still open (its answer is not taken yet): a second click is ignored
        assert!(!p.start(b, req.clone()));
        assert_eq!(wait(&mut p), (a, None));
        // the field was not touched by a cancel: `answer` returns before `fill` (None path)
        assert!(p.start(b, req));
        assert_eq!(wait(&mut p).0, b);
    }
}
