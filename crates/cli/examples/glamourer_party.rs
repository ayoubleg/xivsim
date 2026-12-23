use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use xivsim_extract::sqpack::{ReadError, SqPack};
use xivsim_extract::Game;
use xivsim_xivformats::appearance::Appearance;
use xivsim_xivformats::excel::Language;
use xivsim_xivformats::glamourer::Design;
use xivsim_xivformats::items::ItemSheet;
use xivsim_xivformats::replay_looks::{job_info, JobKind, Role};
use xivsim_xivformats::source::GameSource;
use xivsim_xivformats::FormatError;

#[derive(Parser)]
#[command(about = "Convert 8 or 9 Glamourer designs to numbered or party-seat xivsim skins")]
struct Args {
    /// UTF-8 input file with one Glamourer design per non-empty line.
    #[arg(long)]
    input: PathBuf,

    /// Local FFXIV installation used to resolve equipment models.
    #[arg(long)]
    game_dir: PathBuf,

    /// New output directory. Its parent must already exist.
    #[arg(long)]
    out: PathBuf,

    /// Eight comma-separated, one-based design indices for MT, OT, H1, H2, M1, M2, R1, R2.
    #[arg(long)]
    seats: Option<String>,

    /// Eight comma-separated job abbreviations in the same seat order.
    #[arg(long)]
    jobs: Option<String>,

    /// Fight abbreviation used in seat skin names, e.g. DSR.
    #[arg(long)]
    fight: Option<String>,

    /// Equip the party's weapons even when a design hides them in the preview.
    #[arg(long, requires = "seats")]
    show_weapons: bool,
}

struct GameArchives(SqPack);

impl GameSource for GameArchives {
    fn read(&self, path: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        self.0.read(path).map_err(|error| match error {
            ReadError::NotFound => FormatError::NotFound(path.into()),
            error => FormatError::Io {
                path: path.into(),
                message: error.to_string(),
            },
        })
    }

    fn exists(&self, path: &str) -> bool {
        self.0.exists(path)
    }
}

struct SkinTarget {
    design_index: usize,
    file_stem: String,
    name: String,
    job: Option<&'static str>,
}

fn skin_targets(args: &Args, count: usize) -> Result<Vec<SkinTarget>, String> {
    if !matches!(count, 8 | 9) {
        return Err(format!("Expected 8 or 9 designs, found {count}."));
    }
    match (
        args.seats.as_deref(),
        args.jobs.as_deref(),
        args.fight.as_deref(),
    ) {
        (None, None, None) => Ok((0..count)
            .map(|design_index| {
                let name = format!("skin-{:02}", design_index + 1);
                SkinTarget {
                    design_index,
                    file_stem: name.clone(),
                    name,
                    job: None,
                }
            })
            .collect()),
        (Some(seats), Some(jobs), Some(fight)) => seat_targets(seats, jobs, fight, count),
        _ => Err("Specify --seats, --jobs and --fight together.".into()),
    }
}

fn seat_targets(
    seats: &str,
    jobs: &str,
    fight: &str,
    count: usize,
) -> Result<Vec<SkinTarget>, String> {
    let seats: Vec<_> = seats.split(',').map(str::trim).collect();
    let jobs: Vec<_> = jobs.split(',').map(str::trim).collect();
    if seats.len() != Role::ALL.len() || jobs.len() != Role::ALL.len() {
        return Err("Expected eight comma-separated entries in both --seats and --jobs.".into());
    }
    let fight = fight.trim();
    if !(2..=16).contains(&fight.len())
        || !fight.starts_with(|c: char| c.is_ascii_alphabetic())
        || !fight.bytes().all(|byte| byte.is_ascii_alphanumeric())
    {
        return Err(
            "--fight must be a 2 to 16 character alphanumeric abbreviation starting with a letter."
                .into(),
        );
    }
    let fight = fight.to_ascii_uppercase();
    let mut used = HashSet::new();
    Role::ALL
        .into_iter()
        .zip(seats)
        .zip(jobs)
        .map(|((role, index), job)| {
            let role_name = role.id().to_ascii_uppercase();
            let bad_index = || {
                format!("--seats entry for {role_name} must be a design index from 1 to {count}.")
            };
            if !(1..=2).contains(&index.len()) || !index.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(bad_index());
            }
            let index = index.parse::<usize>().map_err(|_| bad_index())?;
            if !(1..=count).contains(&index) {
                return Err(bad_index());
            }
            if !used.insert(index) {
                return Err(format!(
                    "--seats entry for {role_name} reuses a design index."
                ));
            }
            let job = (1..=u8::MAX)
                .map(job_info)
                .find_map(|(code, kind)| {
                    (kind != JobKind::Other && code.eq_ignore_ascii_case(job)).then_some(code)
                })
                .ok_or_else(|| {
                    format!("--jobs entry for {role_name} is not a recognized job abbreviation.")
                })?;
            Ok(SkinTarget {
                design_index: index - 1,
                file_stem: role.id().into(),
                name: format!("{fight} {role_name} {job}"),
                job: Some(job),
            })
        })
        .collect()
}

// Glamourer warning text can contain arbitrary input keys and equipment details.
// Report only fixed labels, including for warning variants added to the API later.
fn warning_category(warning: &str) -> &'static str {
    match warning {
        "Parameters: known to the plugin, not used by the viewer" => {
            "unsupported appearance parameters"
        }
        "Materials: known to the plugin, not used by the viewer" => "unsupported material edits",
        "Mods: known to the plugin, not used by the viewer" => "unsupported mod references",
        "Links: known to the plugin, not used by the viewer" => "unsupported linked designs",
        _ if warning.ends_with(": unknown field, ignored") => "unrecognized design fields ignored",
        _ if warning.starts_with("FileVersion") || warning.starts_with("text version ") => {
            "design version"
        }
        _ if warning.ends_with(" is not in the item table, left out") => {
            "equipment missing from the item table"
        }
        _ if warning.ends_with(" does not go to this slot, left out") => {
            "equipment in an incompatible slot"
        }
        _ if warning.ends_with(" has no model for this slot, left out") => {
            "equipment without a model for the slot"
        }
        _ if warning.starts_with("Customize") => "customization fallback",
        _ if warning.starts_with("Equipment") => "equipment fallback",
        _ if warning.starts_with("the compressed stream ends") => {
            "incomplete compressed design text"
        }
        _ => "other design conversion warning",
    }
}

fn write_skins(dir: &Path, skins: &[(String, Appearance)]) -> io::Result<()> {
    fs::create_dir(dir)?;
    let mut created = Vec::new();
    let result = (|| {
        for (file_stem, skin) in skins {
            let path = dir.join(format!("{file_stem}.json"));
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            created.push(path);
            file.write_all(skin.to_text().as_bytes())?;
        }
        Ok(())
    })();

    if result.is_err() {
        for path in created {
            let _ = fs::remove_file(path);
        }
        if fs::remove_dir(dir).is_err() {
            eprintln!("Could not remove the incomplete output directory.");
        }
    }
    result
}

fn convert(args: Args) -> Result<(), String> {
    let input = fs::read_to_string(&args.input)
        .map_err(|_| "Could not read the UTF-8 design input.".to_string())?;
    let lines: Vec<_> = input
        .trim_start_matches('\u{feff}')
        .lines()
        .enumerate()
        .map(|(index, line)| (index + 1, line.trim()))
        .filter(|(_, line)| !line.is_empty())
        .collect();
    let targets = skin_targets(&args, lines.len())?;
    let designs = targets
        .into_iter()
        .map(|target| {
            let (line_number, line) = lines[target.design_index];
            Design::parse_text(line)
                .map(|design| (target, line_number, design))
                .map_err(|_| format!("Line {line_number} is not a valid Glamourer design."))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let game = Game::open_plain(Some(&args.game_dir))
        .map_err(|_| "Could not open the local installation from --game-dir.".to_string())?;
    let items = ItemSheet::load(&GameArchives(game.sqpack), Language::English)
        .map_err(|_| "Could not load the item table from --game-dir.".to_string())?;
    let mut skins = Vec::with_capacity(designs.len());
    for (target, line_number, design) in designs {
        let (mut skin, warnings) = Appearance::from_design(&design, &items, Some(&target.name));
        if args.show_weapons && skin.main_hand.is_some() {
            skin.extras.weapon_visible = Some(true);
        }
        if let Some(job) = target.job {
            skin.unknown.insert("job".into(), job.into());
        }
        let mut categories = BTreeMap::new();
        for warning in warnings {
            *categories.entry(warning_category(&warning)).or_insert(0) += 1;
        }
        for (category, count) in categories {
            eprintln!("Line {line_number}: {category} ({count}).");
        }
        skins.push((target.file_stem, skin));
    }

    write_skins(&args.out, &skins).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => {
            "The output directory or an output file already exists.".into()
        }
        _ => "Could not write skins to the new output directory.".to_string(),
    })?;
    println!("Wrote {} skins.", skins.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEATS: &str = "01,02,07,05,06,03,04,09";
    const JOBS: &str = "WAR,PLD,AST,SGE,VPR,PCT,MCH,BLM";

    #[test]
    fn maps_design_indices_to_seat_file_names_and_metadata() {
        let targets = seat_targets(SEATS, JOBS, "dsr", 9).unwrap();
        let indices: Vec<_> = targets.iter().map(|target| target.design_index).collect();
        assert_eq!(indices, [0, 1, 6, 4, 5, 2, 3, 8]);
        assert_eq!(targets[0].file_stem, "mt");
        assert_eq!(targets[0].name, "DSR MT WAR");
        assert_eq!(targets[5].job, Some("PCT"));
        assert_eq!(targets[7].file_stem, "r2");
        assert_eq!(targets[7].name, "DSR R2 BLM");
    }

    #[test]
    fn rejects_invalid_seat_configuration() {
        for seats in [
            "1,2",
            "1,2,3,4,5,6,7,01",
            "0,2,3,4,5,6,7,8",
            "1,2,3,4,5,6,7,+8",
        ] {
            assert!(seat_targets(seats, JOBS, "DSR", 9).is_err());
        }
        assert!(seat_targets(SEATS, JOBS, "DSR", 8).is_err());
        assert!(seat_targets(SEATS, "WAR,PLD,AST,SGE,VPR,PCT,MCH,XXX", "DSR", 9).is_err());
        assert!(seat_targets(SEATS, JOBS, "../DSR", 9).is_err());
    }

    #[test]
    fn warning_diagnostics_use_fixed_categories() {
        assert_eq!(
            warning_category("Materials: known to the plugin, not used by the viewer"),
            "unsupported material edits"
        );
        assert_eq!(
            warning_category("Customize.private-field: unknown field, ignored"),
            "unrecognized design fields ignored"
        );
        assert_eq!(
            warning_category("Head: item 1 (private-name) has no model for this slot, left out"),
            "equipment without a model for the slot"
        );
        assert_eq!(
            warning_category("private-field"),
            "other design conversion warning"
        );
    }
}

fn main() -> ExitCode {
    match convert(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
