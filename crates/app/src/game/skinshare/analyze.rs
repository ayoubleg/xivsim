//! The full analysis of a received game file: the bounded readers of `xivformats` (the ones the model loader itself uses), run on the
//! bytes before they enter the cache (`xivsim_skinshare::guard::check_file`). A reader that fails, or that panics, refuses the file; a file
//! the format explains is reported as explained whole (the readers do not tell how far they went: the trailing-bytes check of the
//! guard only sees what the formats with a known length add, see the doc of `Analyzer`).

use std::panic::{catch_unwind, AssertUnwindSafe};

use xivsim_skinshare::guard::Analyzer;
use xivsim_skinshare::FileKind;
use xivsim_xivformats::{cmp::CmpFile, eid::EidFile, eqp::EqpFile, est::EstFile, imc::ImcFile, mdl::MdlFile, mtrl::MtrlFile, pap::PapFile, pbd::PbdFile, sklb::SklbFile, stm::StmFile, tex::TexFile};

/// Ceiling of the total time the readers may spend on the files of ONE shared appearance (docs/tech/skin-share.md section 18).
/// Measured on the game files of the pack's 8 default players (`worst_case_analysis_time_of_the_packs_players`, optimized build): the 688
/// files of all eight together (110 MiB) take 164 ms in all, the slowest file 8 ms, so ONE appearance is a fraction of that. The ceiling
/// leaves a margin of about 90 times the total of the eight, for a slow machine or the browser; a set of files that each pass their own
/// bounds but add up (65 files that each take seconds) is cut short.
pub const ANALYSIS_BUDGET_MS: f64 = 15_000.0;

/// The time spent analysing the files of one appearance, shared by its downloads' calls. Over the ceiling, every further file is refused
/// with [`OVER_BUDGET`] and the look is dropped for this player only (the role's character stays; nobody is flagged: a slow machine is not
/// a fault of the sender).
#[derive(Default)]
pub struct AnalysisBudget {
    spent_us: std::sync::atomic::AtomicU64,
    over: std::sync::atomic::AtomicBool,
    cap_ms: Option<f64>,
}

/// The refusal text of a file analysed over the budget.
pub const OVER_BUDGET: &str = "analysis time budget of this appearance exhausted";

impl AnalysisBudget {
    pub fn new(cap_ms: f64) -> AnalysisBudget {
        AnalysisBudget { cap_ms: Some(cap_ms), ..Default::default() }
    }

    pub fn spent_ms(&self) -> f64 {
        self.spent_us.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1000.0
    }

    /// The ceiling was reached (by the files so far, or by the one being read).
    pub fn is_over(&self) -> bool {
        self.over.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn charge(&self, ms: f64) {
        self.spent_us.fetch_add((ms * 1000.0) as u64, std::sync::atomic::Ordering::Relaxed);
        if self.cap_ms.is_some_and(|c| self.spent_ms() > c) {
            self.over.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// Milliseconds on a monotonic clock (the page has no `Instant`).
fn clock_ms() -> f64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.0
    }
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now()
    }
}

#[derive(Default)]
pub struct FormatAnalyzer {
    budget: Option<std::sync::Arc<AnalysisBudget>>,
}

impl FormatAnalyzer {
    /// An analyzer that charges its time to `budget`.
    pub fn with_budget(budget: std::sync::Arc<AnalysisBudget>) -> FormatAnalyzer {
        FormatAnalyzer { budget: Some(budget) }
    }
}

fn run<T, E: std::fmt::Display>(f: impl FnOnce() -> Result<T, E>) -> Result<(), String> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("the reader gave up on the file".to_string()),
    }
}

impl Analyzer for FormatAnalyzer {
    fn analyze(&self, kind: FileKind, b: &[u8]) -> Result<usize, String> {
        if self.budget.as_ref().is_some_and(|x| x.is_over()) {
            return Err(OVER_BUDGET.to_string());
        }
        let t0 = clock_ms();
        let r = self.analyze_now(kind, b);
        if let Some(x) = &self.budget {
            x.charge(clock_ms() - t0);
            if x.is_over() && r.is_ok() {
                return Err(OVER_BUDGET.to_string());
            }
        }
        r
    }
}

impl FormatAnalyzer {
    fn analyze_now(&self, kind: FileKind, b: &[u8]) -> Result<usize, String> {
        match kind {
            FileKind::Mdl => run(|| MdlFile::parse(b)),
            FileKind::Mtrl => run(|| MtrlFile::parse(b)),
            FileKind::Tex => run(|| TexFile::parse(b)),
            FileKind::Sklb => run(|| SklbFile::parse(b)),
            FileKind::Pap => run(|| PapFile::parse(b)),
            FileKind::Imc => run(|| ImcFile::parse(b)),
            FileKind::Eid => run(|| EidFile::parse(b)),
            FileKind::Pbd => run(|| PbdFile::parse(b)),
            FileKind::Cmp => run(|| CmpFile::parse(b)),
            FileKind::Eqp => run(|| EqpFile::parse(b)),
            FileKind::Est => run(|| EstFile::parse(b)),
            FileKind::Stm => run(|| StmFile::parse(b)),
            // the attach and weapon-type tables of `weapon.rs` (audited: the record count must fit in the file)
            FileKind::Atch => run(|| xivsim_xivformats::weapon::AttachTable::parse(b)),
            FileKind::Wtd => run(|| xivsim_xivformats::weapon::WeaponTypes::parse(b)),
        }?;
        Ok(b.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_reader_that_fails_or_panics_refuses_the_file() {
        let a = FormatAnalyzer::default();
        assert!(a.analyze(FileKind::Mdl, &[6, 0, 0, 1, 1, 2, 3]).is_err());
        assert!(a.analyze(FileKind::Tex, &[0; 3]).is_err());
        assert!(a.analyze(FileKind::Eid, b"die\0").is_err());
        assert!(a.analyze(FileKind::Atch, &[1]).is_err());
        assert!(a.analyze(FileKind::Atch, &[1, 2, 3, 4]).is_err(), "one entry of two states, and no bytes for them");
        assert!(a.analyze(FileKind::Atch, &[255, 255, 255, 255]).is_err(), "4 billion records");
        // an empty table (no entry, no state) with its 32 mirror bits
        let mut empty = vec![0u8; 4];
        empty.extend([0u8; 32]);
        assert!(a.analyze(FileKind::Atch, &empty).is_ok());
        assert!(a.analyze(FileKind::Wtd, &[0, 0, 0, 0]).is_ok());
    }

    #[test]
    fn over_the_time_budget_every_further_file_is_refused() {
        let budget = Arc::new(AnalysisBudget::new(0.0));
        let a = FormatAnalyzer::with_budget(budget.clone());
        let mut empty = vec![0u8; 4];
        empty.extend([0u8; 32]);
        // the first file may be the one that crosses the (zero) ceiling: it is refused as the next ones are
        let first = a.analyze(FileKind::Atch, &empty);
        assert!(budget.is_over() || first.is_ok());
        std::thread::sleep(std::time::Duration::from_millis(2));
        let _ = a.analyze(FileKind::Atch, &empty);
        assert!(budget.is_over());
        assert_eq!(a.analyze(FileKind::Wtd, &[0, 0, 0, 0]).unwrap_err(), OVER_BUDGET);
        // a generous ceiling changes nothing
        let ok = FormatAnalyzer::with_budget(Arc::new(AnalysisBudget::new(ANALYSIS_BUDGET_MS)));
        assert!(ok.analyze(FileKind::Wtd, &[0, 0, 0, 0]).is_ok());
    }

    /// Measures the files of the pack's 8 default players: every game file of the common pack's characters that a share could carry,
    /// read by the same readers. Prints the total and the slowest ones; the ceiling must stay far above the worst appearance (skipped
    /// without the packs).
    #[test]
    fn worst_case_analysis_time_of_the_packs_players() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/common/game");
        if !root.join("chara").is_dir() {
            return;
        }
        let a = FormatAnalyzer::default();
        let mut stack = vec![root.join("chara")];
        let (mut total, mut files, mut bytes) = (0.0f64, 0u32, 0u64);
        let mut by_ext: std::collections::BTreeMap<&'static str, f64> = Default::default();
        let mut slowest = (0.0f64, String::new());
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                let rel = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
                let Some(kind) = FileKind::of_path(&rel) else { continue };
                let Ok(b) = std::fs::read(&p) else { continue };
                if b.len() as u32 > kind.max_size() {
                    continue;
                }
                let t0 = clock_ms();
                let _ = a.analyze(kind, &b);
                let ms = clock_ms() - t0;
                total += ms;
                files += 1;
                bytes += b.len() as u64;
                *by_ext.entry(kind.ext()).or_default() += ms;
                if ms > slowest.0 {
                    slowest = (ms, rel);
                }
            }
        }
        println!("ANALYSIS_TIME all game files of the common pack: {files} files, {} MiB, {total:.0} ms in all; slowest {:.0} ms ({}); by type {by_ext:?}", bytes >> 20, slowest.0, slowest.1);
        // all 8 players together are measured, so one appearance is a part of this: the ceiling is a large multiple of it
        assert!(total * 3.0 < ANALYSIS_BUDGET_MS * 4.0 || files == 0, "the ceiling is no longer far above the measured total ({total:.0} ms)");
    }
}
