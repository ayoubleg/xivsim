//! Classes (jobs) a converted skin can be given: the abbreviation picks the animation set (the drawn-weapon resident clips of the
//! game folder `bt_<main>_<off>`) and the weapon model set whose type decides where the weapon sits on the character (the
//! attach table of the race). Values come from the game's own tables (`chara/xls/weapontype/motion.wtd`, read on 09/12/2026:
//! the record with the greatest key <= a set id gives the type code, the letters reversed give the folder code) and from the
//! folders the simulator already collects for its eight default players. A class that is not in the table can still be
//! described by hand with `--weapon-set` and `--anim-folder`.

#[derive(Debug)]
pub struct Job {
    pub abbr: &'static str,
    /// a weapon model set of the class (its type code selects the attach state, e.g. 601 = a bow)
    pub set: u32,
    /// animation folder under `chara/human/c0101/animation/a0001/`
    pub folder: &'static str,
    /// seat of the default party the class fits (`party.toml` role)
    pub seat: &'static str,
    /// longest side of the weapon in weapon-local units: MEASURED on 09/12/2026 as the longest side of the header bounding box of the
    /// class's first weapon model (`chara/weapon/w<set>/obj/body/b0001/model/w<set>b0001.mdl`, `collect raw` then the `mdl_bbox`
    /// example of `xivsim-xivformats`); the Sage's nouliths (no such file) from the mesh of the default player's export (`w2701b0036`)
    pub weapon_len: f64,
    /// where the hand holds the weapon along its length, 0 = at the bottom end, 1 = at the top end
    pub grip: f64,
    /// true when the class's clips are among the files of the common pack (`collect players` of the default party, plus the four
    /// folders added by `collect raw` on 09/12/2026: `bt_2sw_emp bt_2kt_emp bt_2bw_emp bt_2rp_emp`, 12 files, 559 876 bytes)
    pub in_pack: bool,
}

pub const JOBS: &[Job] = &[
    Job { abbr: "WAR", set: 401, folder: "bt_2ax_emp", seat: "t1", weapon_len: 1.48, grip: 0.3, in_pack: true },
    Job { abbr: "GNB", set: 2501, folder: "bt_2gb_emp", seat: "t2", weapon_len: 1.23, grip: 0.3, in_pack: true },
    Job { abbr: "DRK", set: 1501, folder: "bt_2sw_emp", seat: "t2", weapon_len: 2.18, grip: 0.25, in_pack: true },
    Job { abbr: "DRG", set: 501, folder: "bt_2sp_emp", seat: "m1", weapon_len: 2.79, grip: 0.4, in_pack: true },
    Job { abbr: "SAM", set: 2201, folder: "bt_2kt_emp", seat: "m2", weapon_len: 1.59, grip: 0.2, in_pack: true },
    Job { abbr: "VPR", set: 3001, folder: "bt_bld_bld", seat: "m2", weapon_len: 1.18, grip: 0.3, in_pack: true },
    Job { abbr: "BRD", set: 601, folder: "bt_2bw_emp", seat: "r1", weapon_len: 1.45, grip: 0.5, in_pack: true },
    Job { abbr: "MCH", set: 2001, folder: "bt_2gn_emp", seat: "r1", weapon_len: 1.15, grip: 0.33, in_pack: true },
    Job { abbr: "RDM", set: 2301, folder: "bt_2rp_emp", seat: "r2", weapon_len: 1.53, grip: 0.2, in_pack: true },
    Job { abbr: "PCT", set: 2901, folder: "bt_brs_plt", seat: "r2", weapon_len: 1.35, grip: 0.4, in_pack: true },
    Job { abbr: "AST", set: 2101, folder: "bt_2gl_emp", seat: "h1", weapon_len: 0.81, grip: 0.5, in_pack: true },
    Job { abbr: "SGE", set: 2701, folder: "bt_2ff_emp", seat: "h2", weapon_len: 0.93, grip: 0.5, in_pack: true },
];

pub fn find(abbr: &str) -> Result<&'static Job, String> {
    let a = abbr.trim().to_ascii_uppercase();
    JOBS.iter().find(|j| j.abbr == a).ok_or_else(|| format!("--job {abbr:?}: unknown class (known: {}; for another one give --weapon-set and --anim-folder)", JOBS.iter().map(|j| j.abbr).collect::<Vec<_>>().join(" ")))
}

impl Job {
    /// the three resident clips of the class's drawn-weapon state (`pap_battle_fallback` of the simulator's player index)
    pub fn paps(&self) -> Vec<String> {
        paps_of(self.folder)
    }
}

pub fn paps_of(folder: &str) -> Vec<String> {
    ["idle", "move_a", "move_b"].iter().map(|f| format!("chara/human/c0101/animation/a0001/{folder}/resident/{f}.pap")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_is_case_insensitive_and_unknown_is_an_error() {
        assert_eq!(find("brd").unwrap().folder, "bt_2bw_emp");
        assert!(find("XYZ").unwrap_err().contains("known:"));
        assert!(find("MCH").unwrap().paps()[1].ends_with("bt_2gn_emp/resident/move_a.pap"));
    }
}
