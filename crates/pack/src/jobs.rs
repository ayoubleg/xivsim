//! ClassJob rows used for action assignment and HUD icons. A seat and a job
//! are independent. In particular a caster can take one of the melee positions.
use std::collections::BTreeMap;
use xivsim_sim_core::{defs::JobKits, OptionValue, RunDefs, Slot};

use crate::Pack;

const TANKS: &[(u8, &str)] = &[(19, "PLD"), (21, "WAR"), (32, "DRK"), (37, "GNB")];
const HEALERS: &[(u8, &str)] = &[(24, "WHM"), (28, "SCH"), (33, "AST"), (40, "SGE")];
const DPS: &[(u8, &str)] = &[
    (20, "MNK"),
    (22, "DRG"),
    (23, "BRD"),
    (25, "BLM"),
    (27, "SMN"),
    (30, "NIN"),
    (31, "MCH"),
    (34, "SAM"),
    (35, "RDM"),
    (36, "BLU"),
    (38, "DNC"),
    (39, "RPR"),
    (41, "VPR"),
    (42, "PCT"),
];

pub fn id(job: &str) -> Option<u8> {
    TANKS
        .iter()
        .chain(HEALERS)
        .chain(DPS)
        .find(|(_, abbr)| abbr.eq_ignore_ascii_case(job))
        .map(|(id, _)| *id)
}

fn compatible(slot: Slot) -> &'static [(u8, &'static str)] {
    match slot {
        Slot::T1 | Slot::T2 => TANKS,
        Slot::H1 | Slot::H2 => HEALERS,
        _ => DPS,
    }
}

impl Pack {
    fn keys_for(&self, role: &str, job: &str) -> Vec<String> {
        let mut keys = self.manifest.actions.get(role).cloned().unwrap_or_default();
        for action in &self.manifest.action {
            if action.jobs.iter().any(|j| j.eq_ignore_ascii_case(job))
                && !keys.contains(&action.key)
            {
                keys.push(action.key.clone());
            }
        }
        keys
    }

    fn default_job(&self, slot: Slot) -> Option<&str> {
        self.party_roles.get(slot.key())?.job.as_deref()
    }

    pub(crate) fn role_actions(&self) -> BTreeMap<String, Vec<String>> {
        let mut roles = self.manifest.actions.clone();
        for slot in Slot::ALL {
            if let Some(job) = self.default_job(slot) {
                let keys = self.keys_for(slot.key(), job);
                if !keys.is_empty() {
                    roles.insert(slot.key().to_owned(), keys);
                }
            }
        }
        roles
    }

    pub(crate) fn job_kits(&self) -> JobKits {
        let mut kits = JobKits::default();
        let variable = self.manifest.action.iter().any(|a| !a.jobs.is_empty());
        for slot in Slot::ALL {
            let Some(job) = self.default_job(slot).and_then(id) else {
                continue;
            };
            let mut variants = BTreeMap::new();
            for &(row, abbr) in compatible(slot) {
                // A fixed kit in an older pack has no job selection.
                if (variable && matches!(slot, Slot::H1 | Slot::H2))
                    || self
                        .manifest
                        .action
                        .iter()
                        .any(|a| a.jobs.iter().any(|j| j.eq_ignore_ascii_case(abbr)))
                {
                    variants.insert(row, self.keys_for(slot.key(), abbr));
                }
            }
            if !variants.is_empty() {
                kits.defaults.insert(slot, job);
                kits.actions.insert(slot, variants);
            }
        }
        kits
    }

    /// The lobby edits just two seats. A practice link from the Mitsheet can
    /// carry all eight, so a second caster also gets the correct actions.
    pub fn party_option(
        &self,
        tanks: Option<&[String; 2]>,
        jobs: Option<&[String; 8]>,
    ) -> Result<Option<OptionValue>, String> {
        if tanks.is_none() && jobs.is_none() {
            return Ok(None);
        }
        if let (Some(tanks), Some(jobs)) = (tanks, jobs) {
            if jobs[..2] != tanks[..] {
                return Err("conflicting tank jobs".into());
            }
        }
        let mut rows = [0; 8];
        let mut changed = false;
        for slot in Slot::ALL {
            let i = slot.index();
            let default = self.default_job(slot);
            let name = jobs
                .map(|p| &p[i])
                .or_else(|| tanks.and_then(|p| p.get(i)))
                .map(String::as_str)
                .or(default);
            rows[i] = name
                .and_then(id)
                .ok_or_else(|| format!("unknown job {name:?} for {}", slot.key()))?;
            changed |= Some(rows[i]) != default.and_then(id);
        }
        Self::validate_jobs(&self.job_kits(), &rows)?;
        Ok(changed.then_some(OptionValue::Jobs(rows)))
    }

    fn validate_jobs(kits: &JobKits, rows: &[u8; 8]) -> Result<(), String> {
        for slot in Slot::ALL {
            let i = slot.index();
            if rows[..i].contains(&rows[i])
                || !kits
                    .actions
                    .get(&slot)
                    .is_some_and(|v| v.contains_key(&rows[i]))
            {
                return Err(format!(
                    "duplicate or unsupported job {} for {}",
                    rows[i],
                    slot.key()
                ));
            }
        }
        Ok(())
    }

    /// Resolve identically on the host and all clients, including late joins.
    pub fn apply_jobs(
        &self,
        defs: &mut RunDefs,
        requested: Option<&OptionValue>,
    ) -> Result<(), String> {
        match requested {
            None => {
                defs.role_actions = self.role_actions();
                defs.jobs = self.job_kits();
            }
            Some(OptionValue::Jobs(rows)) => {
                Self::validate_jobs(&defs.jobs, rows)?;
                for slot in Slot::ALL {
                    let row = rows[slot.index()];
                    defs.jobs.defaults.insert(slot, row);
                    defs.role_actions
                        .insert(slot.key().into(), defs.jobs.actions[&slot][&row].clone());
                }
            }
            _ => return Err("invalid party jobs".into()),
        }
        Ok(())
    }
}
