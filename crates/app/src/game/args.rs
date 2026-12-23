//! Options of the playable fight. Native: command line; web: the page URL (`?phase=1&mech=protean_1&seat=r1&choice=
//! p1_tornado1=5`), same names without the leading dashes (05-cli: the flags mirror `xivsim-cli run`).

use xivsim_sim_core::Slot;

// Fitted to three clips assuming a 45° vertical FOV (docs/phase0/report.md §3).
// These are simulator defaults, not values retrieved from a player profile.
pub(super) const DEFAULT_PITCH: f32 = 20.0;
pub(super) const DEFAULT_DISTANCE: f32 = 10.4;

#[derive(Clone, Debug, PartialEq)]
pub enum Select {
    Mech(String),
    MechIndex(usize),
    Start(String),
    Phase,
    FullPull,
}

/// `--isolate`: which model stays drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Isolate {
    /// no model at all (the plate of a matte)
    Nobody,
    Seat(Slot),
}

#[derive(Clone, Debug)]
pub struct GameArgs {
    /// pack folder (native) or URL path relative to the page (web)
    pub pack: String,
    pub phase: String,
    pub select: Select,
    pub strat: Option<String>,
    pub seed: u64,
    pub choices: Vec<(String, u32)>,
    /// None = spectate (every seat on bots)
    pub seat: Option<Slot>,
    pub lang: String,
    /// real seconds before quitting (prints the summary first)
    pub exit_after: Option<f64>,
    /// quit this many real seconds after the run ended (verdict shown and logged first)
    pub exit_on_end: Option<f64>,
    /// (phase time s, file): screenshot when the shown phase time reaches t
    pub shots: Vec<(f64, String)>,
    /// (game phase number 1.., phase time s, file): `--shot p2@12.5:file.png`, the shot of a full pull in a later phase
    pub phase_shots: Vec<(u8, f64, String)>,
    /// `--at <phase number>:<start key>` (with `--full-pull`): the full pull runs from its beginning to this start
    /// point of this phase (a seek, bots on every seat) and goes on from there through the next phases
    pub at: Option<(usize, String)>,
    /// screenshot once the verdict is shown
    pub shot_end: Option<String>,
    pub width: u32,
    pub height: u32,
    /// host speed at start, num/den
    pub speed: (u16, u16),
    /// client interpolation delay, s (04 §5.2 says 0 for the local client; one tick by default here, see app-game.md)
    pub interp_delay_s: f64,
    /// `--net-delay MS`: fixed interpolation delay of a guest (None = from the measured round trip)
    pub net_delay_s: Option<f64>,
    /// initial camera bearing (compass deg, the direction the camera looks)
    pub cam_bearing: f32,
    pub cam_pitch: f32,
    pub cam_dist: f32,
    /// vertical field of view, deg
    pub fov: f32,
    /// orbit the arena centre even when seated (overview captures)
    pub cam_center: bool,
    /// start in the free-flight camera (G in game; with `--auto-run` the camera flies forward: proves the path)
    pub cam_free: bool,
    /// orbit this seat's player even when spectating (`--cam-on ot`: effect captures on one player)
    pub cam_on: Option<Slot>,
    /// `--isolate <seat|none>` (capture aid): only that player's model is drawn (no boss, no other player; `none`: no model at
    /// all, the empty plate of a matte), in the level's own lighting and post chain; the camera follows the seat and
    /// `--cam-bearing` is then relative to the player's facing (0 = behind, 180 = in front). `xivsim_board.py` cuts the
    /// character out by difference between the two renders (the exposure is measured on the scene, so the decor stays)
    pub isolate: Option<Isolate>,
    /// `--cam-head <m>`: the orbit centre is that far above the followed seat's head bone (`j_kao`, a head close-up that follows
    /// the race's height whatever hat or headdress it wears); wins over `--cam-height`
    pub cam_head: Option<f32>,
    /// orbit this ground point, game coordinates (`--cam-target 100,81`: e.g. a waymark); wins over the seat
    pub cam_target: Option<(f32, f32)>,
    /// height of the orbit centre above the floor, world units (`--cam-height 10`: a tall boss part such as Alexander
    /// Prime's wheel); wins over the seat's pivot height
    pub cam_height: Option<f32>,
    /// test input: hold "forward" (W) between these phase times (s), as if pressed (proves the input path)
    pub auto_run: Option<(f64, f64)>,
    /// Native: output path for the host's journal. Web: `?journal=1` makes the solo journal available to game_check.mjs.
    pub journal: Option<String>,
    /// draw the bots' destinations and avoid zones (debug layer)
    pub debug_nav: bool,
    /// start with the debug view on (placeholder marks, labels, bait previews; F3 toggles it)
    pub debug_draw: bool,
    /// start with the debug overlay text hidden (F1 toggles it)
    pub hide_overlay: bool,
    /// `--host --nick X [--server URL]` / `--join CODE --nick X`: a session through the relay (game/net.rs)
    pub net: Option<super::net::NetArgs>,
    /// `--nick X` without `--host` / `--join`: the name of the local player of a solo fight (labels, party list)
    pub solo_nick: Option<String>,
    /// `--session-code-file <file>` (host): the session code is written there once the relay gave it (test scripts)
    pub session_code_file: Option<String>,
    /// training settings of the first attempt (`--immortal-players` / `--immortal-bots`, R10 / R12)
    pub immortal_players: bool,
    pub immortal_bots: bool,
    /// `--option id=on|off`: pack options of the first attempt (`[[option]]` of pack.toml)
    pub options: Vec<(String, bool)>,
    /// Ordered MT, OT jobs for fights with job-specific invulnerabilities.
    pub tanks: Option<[String; 2]>,
    /// Full party from a Mitsheet practice link, in Slot::ALL order.
    pub jobs: Option<[String; 8]>,
    /// `--decor arena|full`: only the ground platform, or the whole room (`arena::Decor`, docs/tech/decor.md)
    pub decor_arena_only: bool,
}

/// Raw arguments: the command line, or the URL query turned into `--key value` pairs.
/// `--background` (or `XIVSIM_BACKGROUND=1`): the window opens without taking the focus, stays under the other windows,
/// off the taskbar and outside every monitor, so automated runs and screenshots do not disturb whoever is using the machine.
pub fn background_requested() -> bool {
    raw_args().iter().any(|a| a == "--background") || std::env::var("XIVSIM_BACKGROUND").is_ok_and(|v| v == "1")
}

/// `--bench-uncapped` (or `XIVSIM_BENCH_UNCAPPED=1`), native measurement mode (docs/tech/perf.md): the window is created hidden (no
/// window on screen, no focus taken), the event loop runs flat out even though the window is not focused (the default of
/// Bevy's `WinitSettings` is 60 Hz for an unfocused window, which is what capped `--background` runs), and nothing waits for the display.
pub fn bench_uncapped() -> bool {
    raw_args().iter().any(|a| a == "--bench-uncapped") || std::env::var("XIVSIM_BENCH_UNCAPPED").is_ok_and(|v| v == "1" || v == "hidden")
}

/// Applies [`background_requested`] to a window description (every entry point builds its window through this).
pub fn window(mut w: bevy::window::Window) -> bevy::window::Window {
    if bench_uncapped() {
        // `XIVSIM_BENCH_UNCAPPED=hidden`: no window at all (the swap chain then blocks in `present` for ~4 ms, which a window
        // does not: not representative); `1`: the window exists but sits outside every monitor (like `--background`)
        w.visible = !std::env::var("XIVSIM_BENCH_UNCAPPED").is_ok_and(|v| v == "hidden");
        w.focused = false;
        w.skip_taskbar = true;
        w.present_mode = bevy::window::PresentMode::AutoNoVsync;
    }
    if background_requested() || bench_uncapped() {
        w.focused = false;
        w.window_level = bevy::window::WindowLevel::AlwaysOnBottom;
        w.skip_taskbar = true;
        // Under the other windows is still on screen when the desktop shows: put it outside every monitor.
        #[cfg(not(target_arch = "wasm32"))]
        {
            w.position = bevy::window::WindowPosition::At(bevy::math::IVec2::new(-30000, -30000));
        }
    }
    w
}

pub fn raw_args() -> Vec<String> {
    #[cfg(target_arch = "wasm32")]
    {
        let search = web_sys::window().and_then(|w| w.location().search().ok()).unwrap_or_default();
        let mut args = vec![String::new()];
        for pair in search.trim_start_matches('?').split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            args.push(format!("--{k}"));
            if !v.is_empty() {
                if k == "pack" {
                    if let Some(pack) = super::webio::launch_pack() {
                        args.push(pack);
                        continue;
                    }
                }
                // URLSearchParams encodes spaces as '+', including in multiplayer nicknames.
                args.push(js_sys::decode_uri_component(&v.replace('+', " ")).ok().and_then(|s| s.as_string()).unwrap_or_else(|| v.to_string()));
            }
        }
        args
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::args().collect()
    }
}

/// The game mode is asked for by `--phase` or `--full-pull` (otherwise the binary is the VFX viewer).
pub fn requested() -> bool {
    let args = raw_args();
    // `--join CODE` goes straight to the session only with a nickname; without one the home board asks for it
    let nick = args.iter().position(|a| a == "--nick").and_then(|i| args.get(i + 1)).is_some_and(|v| !v.trim().is_empty() && !v.starts_with("--"));
    args.iter().any(|a| a == "--phase" || a == "--full-pull" || (a == "--join" && nick && args.iter().any(|d| d == "--direct")))
}

/// `mt`/`ot` (game names) or the role keys t1..r2.
pub fn parse_seat(s: &str) -> Option<Slot> {
    match s.to_ascii_lowercase().as_str() {
        "mt" => Some(Slot::T1),
        "ot" => Some(Slot::T2),
        k => Slot::from_key(k),
    }
}

/// Flags without a value.
const FLAGS: &[&str] = &["--full-pull", "--debug-nav", "--cam-center", "--cam-free", "--debug-draw", "--hide-overlay", "--host", "--immortal-players", "--immortal-bots"];

impl GameArgs {
    /// The options of the same window for another fight inside the live session (the host's "change fight"): the
    /// pack, phase, start point / mechanic, strat, mode and training settings of `n` (what the selectors built); the
    /// window, camera, seat, session and test options stay as they were.
    pub fn with_fight(&self, n: &GameArgs) -> GameArgs {
        let mut a = self.clone();
        a.pack = n.pack.clone();
        a.phase = n.phase.clone();
        a.select = n.select.clone();
        a.strat = n.strat.clone();
        a.at = n.at.clone();
        a.choices = n.choices.clone();
        a.options = n.options.clone();
        a.tanks = n.tanks.clone();
        a.jobs = n.jobs.clone();
        a.immortal_players = n.immortal_players;
        a.immortal_bots = n.immortal_bots;
        // what the first attempt of the old fight still waited for is not asked of the new one
        a.shots.clear();
        a.phase_shots.clear();
        a.shot_end = None;
        a
    }

    pub fn parse() -> Result<GameArgs, String> {
        GameArgs::from_list(&raw_args())
    }

    pub fn from_list(args: &[String]) -> Result<GameArgs, String> {
        let mut a = GameArgs {
            pack: if cfg!(target_arch = "wasm32") { "../packs/tea".into() } else { "packs/tea".into() },
            phase: String::new(),
            select: Select::Phase,
            strat: None,
            seed: 0,
            choices: Vec::new(),
            seat: None,
            lang: "en".into(),
            exit_after: None,
            exit_on_end: None,
            shots: Vec::new(),
            phase_shots: Vec::new(),
            at: None,
            shot_end: None,
            width: 1280,
            height: 720,
            speed: (1, 1),
            interp_delay_s: 1.0 / 60.0,
            net_delay_s: None,
            cam_bearing: 0.0,
            cam_pitch: DEFAULT_PITCH,
            cam_dist: DEFAULT_DISTANCE,
            fov: 45.0,
            cam_center: false,
            cam_free: false,
            cam_on: None,
            isolate: None,
            cam_head: None,
            cam_target: None,
            cam_height: None,
            journal: None,
            auto_run: None,
            debug_nav: false,
            debug_draw: false,
            hide_overlay: false,
            net: None,
            solo_nick: None,
            session_code_file: None,
            immortal_players: false,
            immortal_bots: false,
            options: Vec::new(),
            tanks: None,
            jobs: None,
            decor_arena_only: false,
        };
        let (mut host, mut join, mut nick, mut server) = (false, None::<String>, String::new(), super::net::default_server());
        let mut cam_view: Option<(f32, f32)> = None;
        let mut i = 1;
        while i < args.len() {
            let k = args[i].as_str();
            if FLAGS.contains(&k) {
                match k {
                    "--full-pull" => a.select = Select::FullPull,
                    "--debug-nav" => a.debug_nav = true,
                    "--cam-center" => a.cam_center = true,
                    "--cam-free" => a.cam_free = true,
                    "--debug-draw" => a.debug_draw = true,
                    "--hide-overlay" => a.hide_overlay = true,
                    "--host" => host = true,
                    "--immortal-players" => a.immortal_players = true,
                    "--immortal-bots" => a.immortal_bots = true,
                    _ => {}
                }
                i += 1;
                continue;
            }
            let v = args.get(i + 1).cloned().unwrap_or_default();
            let num = |v: &str| v.parse::<f64>().map_err(|_| format!("{k} {v:?}: not a number"));
            let camera_number = |s: &str| {
                s.parse::<f32>().ok().filter(|x| x.is_finite()).ok_or_else(|| format!("{k} {s:?}: expected a finite number"))
            };
            match k {
                "--pack" => a.pack = v,
                "--phase" => a.phase = v,
                "--mech" => a.select = Select::Mech(v),
                "--mech-index" => a.select = Select::MechIndex(v.parse().map_err(|_| format!("--mech-index {v:?}"))?),
                "--start" => a.select = Select::Start(v),
                "--strat" => a.strat = Some(v),
                "--seed" => a.seed = v.parse().map_err(|_| format!("--seed {v:?}"))?,
                "--choice" => {
                    let (ck, cv) = v.split_once('=').ok_or_else(|| format!("--choice {v:?}: expected key=value"))?;
                    let cv: u32 = cv.trim().parse().map_err(|_| format!("--choice {v:?}: value must be a number"))?;
                    a.choices.push((ck.trim().to_string(), cv));
                }
                "--seat" => {
                    a.seat = match v.as_str() {
                        "" | "none" | "spectate" => None,
                        s => Some(parse_seat(s).ok_or_else(|| format!("--seat {s:?}: expected mt|ot|h1|h2|m1|m2|r1|r2"))?),
                    }
                }
                "--lang" => a.lang = v,
                "--exit-after" => a.exit_after = Some(num(&v)?),
                "--exit-on-end" => a.exit_on_end = Some(num(&v)?),
                "--shot" => {
                    let (t, p) = v.split_once(':').ok_or_else(|| format!("--shot {v:?}: expected <phase s>:<file.png> or p<N>@<phase s>:<file.png>"))?;
                    match t.strip_prefix('p').and_then(|r| r.split_once('@')) {
                        Some((n, t)) => a.phase_shots.push((n.parse().map_err(|_| format!("--shot {v:?}: phase number"))?, num(t)?, p.to_string())),
                        None => a.shots.push((num(t)?, p.to_string())),
                    }
                }
                "--shot-end" => a.shot_end = Some(v),
                "--at" => {
                    let (n, key) = v.split_once(':').ok_or_else(|| format!("--at {v:?}: expected <phase number>:<start key>"))?;
                    let n: usize = n.parse().map_err(|_| format!("--at {v:?}: phase number"))?;
                    a.at = Some((n.checked_sub(1).ok_or_else(|| format!("--at {v:?}: phases count from 1"))?, key.to_string()));
                }
                "--size" => {
                    let (w, h) = v.split_once('x').ok_or_else(|| format!("--size {v:?}: expected WxH"))?;
                    a.width = w.parse().map_err(|_| format!("--size {v:?}"))?;
                    a.height = h.parse().map_err(|_| format!("--size {v:?}"))?;
                }
                "--speed" => {
                    a.speed = match v.split_once('/') {
                        Some((n, d)) => (n.parse().map_err(|_| format!("--speed {v:?}"))?, d.parse().map_err(|_| format!("--speed {v:?}"))?),
                        None => (v.parse().map_err(|_| format!("--speed {v:?}"))?, 1),
                    }
                }
                "--interp-delay" => a.interp_delay_s = num(&v)?.max(0.0),
                "--net-delay" => a.net_delay_s = Some(num(&v)?.max(0.0) / 1000.0),
                "--cam-bearing" => a.cam_bearing = camera_number(&v)?,
                "--cam-pitch" => a.cam_pitch = camera_number(&v)?,
                "--cam-dist" => {
                    a.cam_dist = camera_number(&v)?;
                    if a.cam_dist <= 0.0 {
                        return Err(format!("--cam-dist {v:?}: expected a positive distance"));
                    }
                }
                "--fov" => {
                    a.fov = camera_number(&v)?;
                    if a.fov <= 0.0 || a.fov >= 180.0 {
                        return Err(format!("--fov {v:?}: expected an angle strictly between 0 and 180 degrees"));
                    }
                }
                // capture camera presets (explicit --cam-pitch / --cam-bearing win): side = low, from the side; oblique = high
                // and oblique; top = from above
                "--cam-view" => {
                    cam_view = Some(match v.as_str() {
                        "side" | "low" => (8.0, 90.0),
                        "oblique" | "high" => (40.0, 35.0),
                        "top" => (89.0, 0.0),
                        s => return Err(format!("--cam-view {s:?}: expected side|oblique|top")),
                    })
                }
                "--cam-on" | "--follow" => a.cam_on = Some(parse_seat(&v).ok_or_else(|| format!("--cam-on {v:?}: expected mt|ot|h1|h2|m1|m2|r1|r2"))?),
                "--isolate" => {
                    if v == "none" {
                        a.isolate = Some(Isolate::Nobody);
                    } else {
                        let s = parse_seat(&v).ok_or_else(|| format!("--isolate {v:?}: expected none|mt|ot|h1|h2|m1|m2|r1|r2"))?;
                        a.isolate = Some(Isolate::Seat(s));
                        a.cam_on = Some(s);
                    }
                }
                "--cam-head" => a.cam_head = Some(camera_number(&v)?),
                "--cam-target" => {
                    let (x, z) = v.split_once(',').ok_or_else(|| format!("--cam-target {v:?}: expected <x>,<z>"))?;
                    a.cam_target = Some((camera_number(x)?, camera_number(z)?));
                }
                "--cam-height" => a.cam_height = Some(camera_number(&v)?),
                "--journal" => a.journal = Some(v),
                "--decor" => {
                    a.decor_arena_only = match v.as_str() {
                        "arena" | "arena-only" => true,
                        "full" | "room" | "full-room" => false,
                        s => return Err(format!("--decor {s:?}: expected arena|full")),
                    }
                }
                "--join" => join = Some(super::net::clean_code(&v)),
                "--nick" => nick = v,
                "--session-code-file" => a.session_code_file = Some(v),
                "--tanks" => {
                    let (mt, ot) = v.split_once('.').ok_or_else(|| format!("--tanks {v:?}: expected MT.OT (e.g. WAR.GNB)"))?;
                    a.tanks = Some([mt, ot].map(|s| s.trim().to_ascii_uppercase()));
                }
                "--jobs" => {
                    a.jobs = Some(v.split('.').map(|s| s.trim().to_ascii_uppercase()).collect::<Vec<_>>().try_into()
                        .map_err(|_| "--jobs expects eight jobs separated by dots".to_string())?);
                }
                "--option" => {
                    let (ok, ov) = v.split_once('=').ok_or_else(|| format!("--option {v:?}: expected id=on|off"))?;
                    a.options.push((ok.trim().to_string(), matches!(ov.trim(), "on" | "true" | "1")));
                }
                "--server" => server = v,
                "--auto-run" => {
                    let (t0, t1) = v.split_once(':').ok_or_else(|| format!("--auto-run {v:?}: expected <from s>:<to s>"))?;
                    a.auto_run = Some((num(t0)?, num(t1)?));
                }
                _ => {
                    // unknown flags are left to the other mode (and to the browser: cache busters etc.)
                    i += 1;
                    continue;
                }
            }
            i += 2;
        }
        if let Some((pitch, bearing)) = cam_view {
            if !args.iter().any(|x| x == "--cam-pitch") {
                a.cam_pitch = pitch;
            }
            if !args.iter().any(|x| x == "--cam-bearing") {
                a.cam_bearing = bearing;
            }
        }
        use super::net::{NetArgs, NetRole};
        if host && join.is_some() {
            return Err("--host and --join are exclusive".into());
        }
        if host || join.is_some() {
            if nick.trim().is_empty() {
                return Err("--nick is required with --host / --join".into());
            }
            let role = match join {
                Some(code) => NetRole::Guest { code },
                None => NetRole::Host,
            };
            a.net = Some(NetArgs { role, nick: nick.trim().to_string(), server });
        }
        if a.net.is_none() && !nick.trim().is_empty() {
            a.solo_nick = Some(super::net::display_nick(nick.trim()));
        }
        let guest = matches!(a.net, Some(NetArgs { role: NetRole::Guest { .. }, .. }));
        if a.phase.is_empty() && a.select != Select::FullPull && !guest {
            return Err("--phase is required (unless --full-pull)".into());
        }
        Ok(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(s: &str) -> Vec<String> {
        std::iter::once(String::new()).chain(s.split_whitespace().map(String::from)).collect()
    }

    #[test]
    fn a_full_pull_can_start_at_a_later_phase_and_shoot_in_it() {
        let a = GameArgs::from_list(&list("--full-pull --at 2:chakrams --shot p2@6.5:b.png --shot 3:c.png")).unwrap();
        assert_eq!(a.select, Select::FullPull);
        assert_eq!(a.at, Some((1, "chakrams".to_string())));
        assert_eq!(a.phase_shots, vec![(2, 6.5, "b.png".to_string())]);
        assert_eq!(a.shots, vec![(3.0, "c.png".to_string())]);
        assert!(GameArgs::from_list(&list("--full-pull --at chakrams")).is_err());
        assert!(GameArgs::from_list(&list("--full-pull --at 0:x")).is_err());
        assert!(GameArgs::from_list(&list("--full-pull --shot px@1:a.png")).is_err());
    }

    #[test]
    fn camera_numbers_must_produce_a_valid_projection() {
        for arg in ["--cam-dist 0", "--cam-dist -1", "--cam-target 1,NaN", "--cam-height inf", "--cam-head 1e99",
                    "--cam-bearing NaN", "--cam-pitch -inf", "--fov NaN", "--fov 0", "--fov 180"] {
            assert!(GameArgs::from_list(&list(&format!("--phase 1 {arg}"))).is_err(), "{arg}");
        }
        let a = GameArgs::from_list(&list("--phase 1 --cam-view top --cam-dist 90 --cam-pitch -15 --cam-bearing 110 --fov 55")).unwrap();
        assert_eq!((a.cam_dist, a.cam_pitch, a.cam_bearing, a.fov), (90.0, -15.0, 110.0, 55.0));
    }

    #[test]
    fn isolate_follows_the_seat_and_none_keeps_the_camera_seat() {
        let a = GameArgs::from_list(&list("--phase 1 --isolate h2 --cam-head 0.02")).unwrap();
        assert_eq!(a.isolate, Some(Isolate::Seat(Slot::H2)));
        assert_eq!(a.cam_on, Some(Slot::H2));
        assert_eq!(a.cam_head, Some(0.02));
        // the empty plate of a matte: no model, the camera seat comes from --cam-on
        let n = GameArgs::from_list(&list("--phase 1 --cam-on h2 --isolate none")).unwrap();
        assert_eq!(n.isolate, Some(Isolate::Nobody));
        assert_eq!(n.cam_on, Some(Slot::H2));
        assert!(GameArgs::from_list(&list("--phase 1 --isolate nobody")).is_err());
        assert_eq!(GameArgs::from_list(&list("--phase 1")).unwrap().isolate, None);
    }

    #[test]
    fn mirrors_the_cli_flags() {
        let a = GameArgs::from_list(&list("--pack packs/tea --phase 1 --mech protean_1 --choice p1_tornado1=5 --seat mt --seed 3 --exit-after 30 --shot 12.5:a.png --speed 2"))
            .unwrap();
        assert_eq!(a.phase, "1");
        assert_eq!(a.select, Select::Mech("protean_1".into()));
        assert_eq!(a.choices, vec![("p1_tornado1".to_string(), 5)]);
        assert_eq!(a.seat, Some(Slot::T1));
        assert_eq!(a.seed, 3);
        assert_eq!(a.exit_after, Some(30.0));
        assert_eq!(a.shots, vec![(12.5, "a.png".to_string())]);
        assert_eq!(a.speed, (2, 1));
        assert!(GameArgs::from_list(&list("--mech x")).is_err());
        assert!(!GameArgs::from_list(&list("--phase 1")).unwrap().decor_arena_only);
        assert!(GameArgs::from_list(&list("--phase 1 --decor arena")).unwrap().decor_arena_only);
        assert!(!GameArgs::from_list(&list("--phase 1 --decor full")).unwrap().decor_arena_only);
        assert!(GameArgs::from_list(&list("--phase 1 --decor mist")).is_err());
        assert_eq!(GameArgs::from_list(&list("--full-pull")).unwrap().select, Select::FullPull);
        assert_eq!(parse_seat("OT"), Some(Slot::T2));
        assert_eq!(parse_seat("r2"), Some(Slot::R2));
        assert!(GameArgs::from_list(&list("--phase 1 --seat x9")).is_err());
        // a session through the relay
        use super::super::net::{NetArgs, NetRole};
        let h = GameArgs::from_list(&list("--phase 1 --host --nick Hoster --server ws://10.0.0.2:9")).unwrap();
        assert_eq!(h.net, Some(NetArgs { role: NetRole::Host, nick: "Hoster".into(), server: "ws://10.0.0.2:9".into() }));
        let j = GameArgs::from_list(&list("--join k7m2qx --nick Waju --seat r1")).unwrap();
        assert_eq!(j.net, Some(NetArgs { role: NetRole::Guest { code: "K7M2QX".into() }, nick: "Waju".into(), server: crate::game::net::default_server() }));
        assert_eq!(j.seat, Some(Slot::R1));
        assert!(GameArgs::from_list(&list("--phase 1 --host")).is_err());
    }
}
