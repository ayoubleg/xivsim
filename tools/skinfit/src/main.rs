use std::path::PathBuf;
use xivsim_skinfit::{run, Options};

const HELP: &str = "skinfit: fit a 3D character onto the skeleton of a game race

usage: skinfit [--input <model.glb|gltf|vrm|pmx>] --race <c0801> --skeleton <player export .gltf/.glb of that race> --out <folder>
               [--name <OutputName>] [--overrides corrections.json] [--no-render]
               [--job <BRD|MCH|...>] [--weapon <object.pmx|glb>] [--weapon-set <n>] [--anim-folder <bt_2bw_emp>]
               [--fit-to-race] [--allow-sharing] [--weapon-length <n>] [--weapon-scale <f>] [--weapon-rot <x,y,z degrees>] [--weapon-offset <x,y,z>] [--weapon-grip <0..1>]

The three choices of a skin: the race (the skeleton), the class (--job: animation set and weapon attach type), a weapon
(--weapon, optional). Without --input the output is the weapon alone on the race's skeleton.

--allow-sharing writes SharingAllowed = true in the blob (default false: the skin stays local, never sent in multiplayer).
Use it ONLY after checking that the model's licence allows redistribution (and modification, as a conversion is one).

Writes <out>/<Name>.glb, <Name>_blob.json, cache/skinfit/<Name>/*.png, index-snippet.toml, report.json and review/*.png.
See tools/skinfit/README.md for the iteration loop (report.json -> corrections.json -> run again).";

const DEMO_HELP: &str = "usage: skinfit demo --out <file.glb|file.vrm|file.pmx>
Writes a procedural box-man (no third-party content) in that format, to be used as --input of a normal run.";

fn main() {
    if std::env::args().nth(1).as_deref() == Some("demo") {
        let a: Vec<String> = std::env::args().skip(2).collect();
        match a.as_slice() {
            [flag, out] if flag == "--out" => match xivsim_skinfit::demo::write(&PathBuf::from(out)) {
                Ok(()) => println!("wrote {out}"),
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            },
            _ => {
                eprintln!("{DEMO_HELP}");
                std::process::exit(2);
            }
        }
        return;
    }
    let mut args = std::env::args().skip(1);
    let (mut input, mut race, mut skel, mut out, mut name, mut ov) = (None, None, None, None, None, None);
    let mut no_render = false;
    let (mut job, mut weapon, mut weapon_set, mut anim_folder) = (None, None::<PathBuf>, None, None);
    let mut wo = xivsim_skinfit::weapon::WeaponOpts::new(PathBuf::new());
    let mut fit_to_race = false;
    let mut allow_sharing = false;
    while let Some(a) = args.next() {
        let mut val = |what: &str| args.next().ok_or_else(|| format!("{what} needs a value"));
        let num = |what: &str, s: String| s.trim().parse::<f64>().map_err(|_| format!("{what}: {s:?} is not a number"));
        let triple = |what: &str, s: String| -> Result<[f64; 3], String> {
            let v: Vec<f64> = s.split(',').map(|x| x.trim().parse::<f64>().map_err(|_| format!("{what}: {s:?} is not x,y,z"))).collect::<Result<_, _>>()?;
            <[f64; 3]>::try_from(v).map_err(|_| format!("{what}: expected three numbers x,y,z"))
        };
        let r: Result<(), String> = (|| {
            match a.as_str() {
                "--fit-to-race" => fit_to_race = true,
                "--allow-sharing" => allow_sharing = true,
                "--job" => job = Some(val("--job")?),
                "--weapon" => weapon = Some(PathBuf::from(val("--weapon")?)),
                "--weapon-set" => weapon_set = Some(val("--weapon-set")?.parse::<u32>().map_err(|_| "--weapon-set: expected a number".to_string())?),
                "--anim-folder" => anim_folder = Some(val("--anim-folder")?),
                "--weapon-length" => wo.length = Some(num("--weapon-length", val("--weapon-length")?)?),
                "--weapon-scale" => wo.scale = num("--weapon-scale", val("--weapon-scale")?)?,
                "--weapon-grip" => wo.grip = Some(num("--weapon-grip", val("--weapon-grip")?)?),
                "--weapon-rot" => wo.rot_deg = triple("--weapon-rot", val("--weapon-rot")?)?,
                "--weapon-offset" => wo.offset = triple("--weapon-offset", val("--weapon-offset")?)?,
                "--input" => input = Some(PathBuf::from(val("--input")?)),
                "--race" => race = Some(val("--race")?),
                "--skeleton" => skel = Some(PathBuf::from(val("--skeleton")?)),
                "--out" => out = Some(PathBuf::from(val("--out")?)),
                "--name" => name = Some(val("--name")?),
                "--overrides" => ov = Some(PathBuf::from(val("--overrides")?)),
                "--no-render" => no_render = true,
                "-h" | "--help" => {
                    println!("{HELP}");
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument {other:?}")),
            }
            Ok(())
        })();
        if let Err(e) = r {
            eprintln!("error: {e}\n\n{HELP}");
            std::process::exit(2);
        }
    }
    let (Some(race), Some(skeleton), Some(out)) = (race, skel, out) else {
        eprintln!("error: --race, --skeleton and --out are required (and --input and / or --weapon)\n\n{HELP}");
        std::process::exit(2);
    };
    let weapon = weapon.map(|path| xivsim_skinfit::weapon::WeaponOpts { path, ..wo });
    match run(&Options { input, race, skeleton, out, name, overrides: ov, no_render, job, weapon, weapon_set, anim_folder, fit_to_race, allow_sharing }) {
        Ok(s) => {
            let r = &s.report;
            println!("matched {} source bones, {} unmatched, {} unweighted vertices, {} warnings", r["matched"].as_array().map_or(0, Vec::len), r["unmatched_source"].as_array().map_or(0, Vec::len), r["unweighted_vertices"], r["warnings"].as_array().map_or(0, Vec::len));
            println!("height {} (game head at {})", r["result"]["height"], r["result"]["game_head_height"]);
            for f in &s.files {
                println!("  {f}");
            }
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}
