//! One-shot, actor-root VFX from the TMLB of an NPC's death animation.

use xivsim_xivformats::pap::PapFile;
use xivsim_xivformats::tmb::{TmbData, TmbFile};

pub(super) struct Cue {
    pub path: String,
    pub frame: i16,
    pub position: [f32; 3],
    pub scale: [f64; 3],
}

pub(super) struct Clip {
    length: u16,
    pub cues: Vec<Cue>,
}

impl Clip {
    pub fn from_pap(bytes: &[u8]) -> Result<Self, String> {
        let pap = PapFile::parse_header(bytes).map_err(|e| e.to_string())?;
        let index = pap
            .animations
            .iter()
            .position(|a| a.name == "cbbm_ded")
            .ok_or("missing cbbm_ded animation")?;
        let mut tail = pap.timelines.as_slice();
        for i in 0..=index {
            let size = tail
                .get(4..8)
                .map(|s| u32::from_le_bytes(s.try_into().unwrap()) as usize)
                .filter(|&n| n >= 12 && n <= tail.len())
                .ok_or("invalid PAP timeline size")?;
            if !tail.starts_with(b"TMLB") {
                return Err("invalid PAP timeline header".into());
            }
            if i == index {
                return Self::from_tmb(TmbFile::parse(&tail[..size]).map_err(|e| e.to_string())?);
            }
            tail = &tail[size..];
        }
        Err("missing cbbm_ded timeline".into())
    }

    fn from_tmb(tmb: TmbFile) -> Result<Self, String> {
        let mut cues = Vec::new();
        for item in tmb.items {
            let TmbData::Vfx(effect) = item.data else {
                continue;
            };
            if effect.path.is_empty() {
                continue;
            }
            if (effect.bind_origin1, effect.bind_type1, effect.bind_id1) != (1, 0, -1)
                || effect.rotation != [0.0; 3]
                || effect.rgba != [1.0; 4]
                || effect.visibility != 0
                || !effect.position.into_iter().all(f32::is_finite)
                || !effect.scale.into_iter().all(f32::is_finite)
            {
                return Err(format!(
                    "unsupported death clip placement for {}",
                    effect.path
                ));
            }
            let path = super::norm(&effect.path);
            cues.push(Cue {
                path,
                frame: item.time,
                position: effect.position,
                scale: effect.scale.map(f64::from),
            });
        }
        Ok(Self {
            length: tmb.length,
            cues,
        })
    }

    /// Returns the cue's current age in seconds and the host cutoff for an endless effect.
    pub fn playing(&self, cue: &Cue, death_tick: u64, now: f64) -> Option<(f64, f64)> {
        let ticks_per_frame = 60.0 / super::FPS;
        let start = death_tick as f64 + f64::from(cue.frame) * ticks_per_frame;
        let end = death_tick as f64 + f64::from(self.length) * ticks_per_frame;
        (start <= now).then_some(((now - start) / 60.0, end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timeline(cues: &[(i16, &str)]) -> Vec<u8> {
        let mut bytes = vec![0; 26];
        bytes[..4].copy_from_slice(b"TMLB");
        bytes[8..12].copy_from_slice(&(cues.len() as u32 + 1).to_le_bytes());
        bytes[12..16].copy_from_slice(b"TMDH");
        bytes[16..20].copy_from_slice(&14u32.to_le_bytes());
        bytes[24..26].copy_from_slice(&135u16.to_le_bytes());
        let entries = bytes.len();
        bytes.resize(entries + cues.len() * 68, 0);
        for (i, &(time, path)) in cues.iter().enumerate() {
            let p = entries + i * 68;
            let offset = (bytes.len() - p - 8) as u32;
            bytes[p..p + 4].copy_from_slice(b"C012");
            bytes[p + 4..p + 8].copy_from_slice(&68u32.to_le_bytes());
            bytes[p + 10..p + 12].copy_from_slice(&time.to_le_bytes());
            bytes[p + 20..p + 24].copy_from_slice(&offset.to_le_bytes());
            bytes[p + 24] = 1;
            bytes[p + 26..p + 28].copy_from_slice(&(-1i16).to_le_bytes());
            bytes.extend_from_slice(path.as_bytes());
            bytes.push(0);
        }
        let size = bytes.len() as u32;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());
        bytes
    }

    #[test]
    fn selects_only_the_death_timeline_and_places_its_cues_on_the_death_clock() {
        let mut pap = vec![0; 26 + 3 * 40];
        pap[..4].copy_from_slice(b"pap ");
        pap[8..10].copy_from_slice(&3i16.to_le_bytes());
        pap[14..18].copy_from_slice(&26u32.to_le_bytes());
        let end = pap.len() as u32;
        pap[18..22].copy_from_slice(&end.to_le_bytes());
        pap[22..26].copy_from_slice(&end.to_le_bytes());
        for (i, name) in ["cbbm_id0", "cbbm_ded", "cbbm_dedpose"].iter().enumerate() {
            let p = 26 + i * 40;
            pap[p..p + name.len()].copy_from_slice(name.as_bytes());
        }
        pap.extend(timeline(&[(0, "vfx/idle.avfx")]));
        pap.extend(timeline(&[(0, "vfx/first.avfx"), (8, "vfx/second.avfx")]));
        pap.extend(timeline(&[(0, "vfx/pose.avfx")]));

        let clip = Clip::from_pap(&pap).unwrap();
        let paths: Vec<_> = clip.cues.iter().map(|cue| cue.path.as_str()).collect();
        assert_eq!(paths, ["vfx/first.avfx", "vfx/second.avfx"]);
        assert_eq!(clip.playing(&clip.cues[0], 600, 600.0), Some((0.0, 870.0)));
        assert_eq!(clip.playing(&clip.cues[1], 600, 615.5), None);
        assert_eq!(clip.playing(&clip.cues[1], 600, 616.0), Some((0.0, 870.0)));
        assert_eq!(clip.playing(&clip.cues[1], 600, 646.0), Some((0.5, 870.0)));
        assert_eq!(clip.playing(&clip.cues[1], 600, 886.0), Some((4.5, 870.0)));
    }
}
