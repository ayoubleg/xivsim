//! OBSB object-set visibility by weather and game time.

use std::sync::Arc;

use crate::bytes::{f32_at, u16_at, u32_at};
use crate::{FormatError, Result};

const DAY_SECONDS: f32 = 86_400.0;
const WEATHER_SIZE: usize = 16;
const TRACK_SIZE: usize = 12;
const KEY_OFFSET_SIZE: usize = 4;
const VISIBILITY_TRACK: u32 = 29;

/// An OBSB weather directory. Track and key data are checked when queried.
#[derive(Clone, Debug)]
pub struct ObsbFile {
    weather_data: Arc<[u8]>,
    weather_table_size: usize,
}

impl ObsbFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.get(..4) != Some(b"OBSB") || bytes.get(12..16) != Some(b"ENVS") {
            return Err(FormatError::invalid("OBSB", "expected OBSB with an ENVS section"));
        }
        let (weather_data, weather_table_size) = weather_directory(bytes)
            .ok_or_else(|| FormatError::invalid("OBSB", "weather directory is truncated or out of bounds"))?;
        Ok(Self { weather_data: Arc::from(weather_data), weather_table_size })
    }

    /// State of track 29 at the given game time in seconds.
    ///
    /// Finite times wrap over a 24-hour day. The last key also applies before
    /// the first key. A missing or malformed weather track has no known state.
    pub fn enabled_at(&self, weather: u32, time: f32) -> Option<bool> {
        if !time.is_finite() {
            return None;
        }
        let time = time.rem_euclid(DAY_SECONDS);
        let entries = &self.weather_data;
        let (index, entry) = entries[..self.weather_table_size]
            .chunks_exact(WEATHER_SIZE)
            .enumerate()
            .find(|(_, entry)| u32_at(entry, 8) == Some(weather))?;
        let directory = entries.get(index * WEATHER_SIZE..)?.get(u32_at(entry, 0)? as usize..)?;
        let directory_size = (u32_at(entry, 4)? as usize).checked_mul(TRACK_SIZE)?;
        let (index, track) = directory
            .get(..directory_size)?
            .chunks_exact(TRACK_SIZE)
            .enumerate()
            .find(|(_, track)| u32_at(track, 8) == Some(VISIBILITY_TRACK))?;
        let keys = directory.get(index * TRACK_SIZE..)?.get(u32_at(track, 0)? as usize..)?;
        let table_size = (u32_at(track, 4)? as usize).checked_mul(KEY_OFFSET_SIZE)?;

        let mut state = None;
        let mut last = None;
        let mut previous_time = 0.0;
        for offset in keys.get(..table_size)?.chunks_exact(KEY_OFFSET_SIZE) {
            let offset = u32_at(offset, 0)? as usize;
            if offset < table_size {
                return None;
            }
            let key = keys.get(offset..)?;
            let key_time = f32_at(key, 0)?;
            if !(previous_time..=DAY_SECONDS).contains(&key_time) {
                return None;
            }
            previous_time = key_time;
            let enabled = u16_at(key, 6)? != 0;
            last = Some(enabled);
            if key_time <= time {
                state = Some(enabled);
            }
        }
        state.or(last)
    }
}

fn weather_directory(bytes: &[u8]) -> Option<(&[u8], usize)> {
    let data = bytes.get(20..)?;
    let entries = data.get(u32_at(data, 4)? as usize..)?;
    let table_size = (u32_at(data, 8)? as usize).checked_mul(WEATHER_SIZE)?;
    (table_size <= entries.len()).then_some((entries, table_size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_word(bytes: &mut [u8], offset: usize, word: u32) {
        bytes[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }

    fn fixture() -> [u8; 128] {
        let mut bytes = [0; 128];
        bytes[..4].copy_from_slice(b"OBSB");
        bytes[12..16].copy_from_slice(b"ENVS");
        for (start, words) in [
            (24, &[16, 2][..]),
            (36, &[32, 1, 1]),
            (52, &[52, 1, 2]),
            (68, &[12, 2, 29, 8, 16]),
            (88, &[21_600.0_f32.to_bits(), 0, 64_800.0_f32.to_bits(), 1 << 16]),
            (104, &[12, 1, 29, 4, 0, 0]),
        ] {
            for (index, &word) in words.iter().enumerate() {
                write_word(&mut bytes, start + index * 4, word);
            }
        }
        bytes
    }

    #[test]
    fn visibility_uses_the_weather_and_latest_clock_key() {
        let obsb = ObsbFile::parse(&fixture()).unwrap();
        assert_eq!(obsb.enabled_at(1, 0.0), Some(true));
        assert_eq!(obsb.enabled_at(1, 21_600.0), Some(false));
        assert_eq!(obsb.enabled_at(1, 64_799.0), Some(false));
        assert_eq!(obsb.enabled_at(1, 64_800.0), Some(true));
        assert_eq!(obsb.enabled_at(1, DAY_SECONDS + 21_600.0), Some(false));
        assert_eq!(obsb.enabled_at(1, -21_600.0), Some(true));
        assert_eq!(obsb.enabled_at(2, 0.0), Some(false));
        assert_eq!(obsb.enabled_at(3, 0.0), None);
        assert_eq!(obsb.enabled_at(1, f32::NAN), None);
    }

    #[test]
    fn invalid_container_or_weather_table_is_rejected() {
        let mut bytes = fixture();
        assert!(ObsbFile::parse(&bytes[..60]).is_err());
        write_word(&mut bytes, 28, u32::MAX);
        assert!(ObsbFile::parse(&bytes).is_err());
        bytes[..4].fill(0);
        assert!(ObsbFile::parse(&bytes).is_err());
    }

    #[test]
    fn malformed_track_does_not_affect_other_weather() {
        let mut bytes = fixture();
        assert_eq!(ObsbFile::parse(&bytes[..100]).unwrap().enabled_at(1, 12_000.0), None);
        for (offset, bad_value) in [(40, u32::MAX), (72, u32::MAX), (80, 0), (96, f32::NAN.to_bits())] {
            let mut malformed = bytes;
            write_word(&mut malformed, offset, bad_value);
            let obsb = ObsbFile::parse(&malformed).unwrap();
            assert_eq!(obsb.enabled_at(1, 0.0), None, "malformed field at {offset}");
            assert_eq!(obsb.enabled_at(2, 0.0), Some(false));
        }
        write_word(&mut bytes, 76, 28);
        assert_eq!(ObsbFile::parse(&bytes).unwrap().enabled_at(1, 0.0), None);
    }
}
