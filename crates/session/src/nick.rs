//! Nicknames (04 §3.1). Rules chosen without source (04 §10.1): trimmed, 2 to 20 Unicode scalar values, letters,
//! digits, space, `-`, `_`, `.`; never only spaces. Duplicates get ` (2)`, ` (3)`... from the host.

use crate::msg::RejectReason;

pub const NICK_MIN: usize = 2;
pub const NICK_MAX: usize = 20;

/// Validates and normalizes (trims) a nickname. Done by the client before sending and again by the host.
pub fn validate_nickname(raw: &str) -> Result<String, RejectReason> {
    let n = raw.trim();
    if n.is_empty() {
        return Err(RejectReason::NicknameMissing);
    }
    let len = n.chars().count();
    if !(NICK_MIN..=NICK_MAX).contains(&len) {
        return Err(RejectReason::NicknameInvalid);
    }
    if !n.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.')) {
        return Err(RejectReason::NicknameInvalid);
    }
    Ok(n.to_string())
}

/// `base`, else `base (2)`, `base (3)`... : the first one not in `taken`.
pub fn dedupe_nickname<'a>(base: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    let free = |cand: &str| !taken.clone().any(|t| t == cand);
    if free(base) {
        return base.to_string();
    }
    (2u32..)
        .map(|i| format!("{base} ({i})"))
        .find(|c| free(c))
        .expect("an unbounded suffix range always has a free name")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        assert_eq!(validate_nickname("  Waju  "), Ok("Waju".into()));
        assert_eq!(validate_nickname(""), Err(RejectReason::NicknameMissing));
        assert_eq!(validate_nickname("    "), Err(RejectReason::NicknameMissing));
        assert_eq!(validate_nickname("a"), Err(RejectReason::NicknameInvalid));
        assert_eq!(validate_nickname("ab"), Ok("ab".into()));
        assert_eq!(validate_nickname(&"x".repeat(20)), Ok("x".repeat(20)));
        assert_eq!(validate_nickname(&"x".repeat(21)), Err(RejectReason::NicknameInvalid));
        assert_eq!(validate_nickname("bad<name>"), Err(RejectReason::NicknameInvalid));
        assert_eq!(validate_nickname("Élise_K.-2 b"), Ok("Élise_K.-2 b".into()));
        assert_eq!(validate_nickname("ユウキ"), Ok("ユウキ".into()));
    }

    #[test]
    fn suffixes() {
        let taken = ["Waju", "Waju (2)"];
        assert_eq!(dedupe_nickname("Waju", taken.iter().copied()), "Waju (3)");
        assert_eq!(dedupe_nickname("Other", taken.iter().copied()), "Other");
    }
}
