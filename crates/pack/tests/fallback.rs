//! Resolution order of the game-folder fallback (docs/tech/game-dir-source.md). One test: the fallback is installed once per
//! process, so the "off" half runs first, in the same function.

use std::sync::{Arc, Mutex};
use xivsim_pack::fallback::{self, GameFallback};
use xivsim_pack::xpk;

struct Fake(Mutex<Vec<String>>);

impl GameFallback for Fake {
    fn read(&self, game_path: &str) -> Option<Vec<u8>> {
        self.0.lock().unwrap().push(game_path.to_string());
        (game_path == "bg/only/in/install.mdl").then(|| b"install".to_vec())
    }
    fn exists(&self, game_path: &str) -> bool {
        game_path == "bg/only/in/install.mdl"
    }
}

#[test]
fn fallback_is_last_and_off_by_default() {
    let tmp = std::env::temp_dir().join(format!("xivsim-fallback-test-{}", std::process::id()));
    let (fight, base) = (tmp.join("fight"), tmp.join("base"));
    std::fs::create_dir_all(fight.join("game/bg")).unwrap();
    std::fs::create_dir_all(base.join("game/bg")).unwrap();
    std::fs::write(fight.join("game/bg/in_fight.mdl"), b"fight").unwrap();
    std::fs::write(base.join("game/bg/in_base.mdl"), b"base").unwrap();
    // a pack text that the installation must never answer for
    std::fs::write(base.join("game/index.toml"), b"[x]").unwrap();
    let loc = fight.to_string_lossy().replace('\\', "/");
    let roots = xpk::layer_roots(&loc, Some("base"));
    assert_eq!(roots.len(), 2);
    let at = |root: &str, p: &str| format!("{root}/game/{p}");

    // off: nothing is served from outside the pack, the answers are the ones of a folder read
    assert!(!fallback::active());
    assert!(xpk::read_file(&at(&roots[1], "bg/only/in/install.mdl")).is_err());
    assert!(!xpk::file_exists(&at(&roots[1], "bg/only/in/install.mdl")));

    let fake = Arc::new(Fake(Mutex::default()));
    assert!(fallback::install(fake.clone()));
    // a layer list made after the installation: its last root falls back (the list made before is registered again)
    let roots = xpk::layer_roots(&loc, Some("base"));

    // pack files win, whichever layer holds them
    assert_eq!(xpk::read_file(&at(&roots[0], "bg/in_fight.mdl")).unwrap(), b"fight");
    assert_eq!(xpk::read_file(&at(&roots[1], "bg/in_base.mdl")).unwrap(), b"base");
    assert!(fake.0.lock().unwrap().is_empty(), "the installation was not asked for a file the pack holds");

    // the first layer does not fall back: a miss there lets the next layer answer
    let e = xpk::read_file(&at(&roots[0], "bg/only/in/install.mdl")).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::NotFound);
    assert!(!xpk::file_exists(&at(&roots[0], "bg/only/in/install.mdl")));
    assert!(fake.0.lock().unwrap().is_empty());

    // the last layer does
    assert_eq!(xpk::read_file(&at(&roots[1], "bg/only/in/install.mdl")).unwrap(), b"install");
    assert!(xpk::file_exists(&at(&roots[1], "bg/only/in/install.mdl")));
    // ... for a file the game does not have: still NotFound
    let e = xpk::read_file(&at(&roots[1], "bg/nowhere.mdl")).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::NotFound);

    // pack texts stay out of it; sounds are asked of the game like the other files (here it does not have this one)
    assert!(xpk::read_file(&at(&roots[1], "index.toml")).is_ok());
    assert!(xpk::read_file(&at(&roots[1], "missing.toml")).is_err());
    assert!(xpk::read_file(&at(&roots[1], "sound/a.scd")).is_err());
    assert!(fake.0.lock().unwrap().iter().any(|p| p == "sound/a.scd"));
    assert!(!fake.0.lock().unwrap().iter().any(|p| p.ends_with(".toml")));

    let (files, bytes, _) = fallback::stats();
    assert_eq!((files, bytes), (1, 7));
    let _ = std::fs::remove_dir_all(&tmp);
}
