//! Party signs (Attack 1, Bind 1...) shared by the session. Each client sends the signs it places, the host keeps the one
//! board everybody sees, with the rules of the game: a sign is on one player at most, and the last one placed wins.
//!
//! Capability word like `skin/1`: a program that does not announce [`CAPABILITY`] never receives a sign message, and a client
//! never sends one to a host that did not announce it (its signs then stay on its own screen, as before).

use crate::msg::ClientId;

/// The word a program that shares signs adds to its version text.
pub const CAPABILITY: &str = "signs/1";
/// Highest sign index of the game's marking controller.
pub const MAX_SIGN: u8 = 17;

/// Sign of each seat (`Slot` order), 0 = none.
pub type Signs = [u8; 8];

pub fn with_capability(app_version: &str) -> String {
    if has_capability(app_version) {
        app_version.to_string()
    } else {
        format!("{app_version} {CAPABILITY}").trim().to_string()
    }
}

pub fn has_capability(app_version: &str) -> bool {
    app_version.split_whitespace().any(|w| w.strip_prefix("signs/").is_some_and(|n| n.parse::<u16>().is_ok_and(|n| n >= 1)))
}

/// Known signs only, each on one seat.
pub fn valid(signs: &Signs) -> bool {
    signs.iter().enumerate().all(|(i, &s)| s <= MAX_SIGN && (s == 0 || !signs[..i].contains(&s)))
}

/// The host's board, with who placed each sign.
#[derive(Default)]
pub struct Board {
    signs: Signs,
    owner: [ClientId; 8],
    /// what each client last asked for
    asked: Vec<(ClientId, Signs)>,
}

impl Board {
    pub fn signs(&self) -> Signs {
        self.signs
    }

    /// Applies what changed since the client's previous request. Returns whether the board changed.
    pub fn place(&mut self, from: ClientId, next: Signs) -> bool {
        let before = self.signs;
        let i = self.asked.iter().position(|(c, _)| *c == from).unwrap_or_else(|| {
            self.asked.push((from, [0; 8]));
            self.asked.len() - 1
        });
        let prev = std::mem::replace(&mut self.asked[i].1, next);
        // Removals first, so a sign that moves to another seat is not taken off after it was placed there.
        for seat in 0..8 {
            if prev[seat] != 0 && prev[seat] != next[seat] && self.signs[seat] == prev[seat] && self.owner[seat] == from {
                // another player asked for the same sign on the same seat: it stays, in their name
                match self.asked.iter().find(|(c, s)| *c != from && s[seat] == prev[seat]) {
                    Some((other, _)) => self.owner[seat] = *other,
                    None => self.signs[seat] = 0,
                }
            }
        }
        for seat in 0..8 {
            let sign = next[seat];
            if sign != 0 && sign != prev[seat] && sign != self.signs[seat] {
                for s in &mut self.signs {
                    if *s == sign {
                        *s = 0;
                    }
                }
                self.signs[seat] = sign;
                self.owner[seat] = from;
            }
        }
        self.signs != before
    }

    /// The client left: its signs go with it.
    pub fn leave(&mut self, client: ClientId) -> bool {
        let changed = self.place(client, [0; 8]);
        self.asked.retain(|(c, _)| *c != client);
        changed
    }

    /// New attempt or rewind: nobody has asked for anything yet.
    pub fn clear(&mut self) -> bool {
        let changed = self.signs != [0; 8];
        *self = Board::default();
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_is_unique_and_the_last_one_placed_wins() {
        let mut b = Board::default();
        assert!(b.place(1, [1, 2, 0, 0, 0, 0, 0, 0]));
        // the same plan on another client changes nothing
        assert!(!b.place(2, [1, 2, 0, 0, 0, 0, 0, 0]));
        assert!(b.place(2, [1, 0, 2, 0, 0, 0, 0, 0]));
        assert_eq!(b.signs(), [1, 0, 2, 0, 0, 0, 0, 0]);
        // client 1 no longer owns Attack 2: taking its own request back leaves the newer one
        assert!(!b.place(1, [1, 0, 0, 0, 0, 0, 0, 0]));
        assert_eq!(b.signs()[2], 2);
    }

    #[test]
    fn swapping_two_signs_keeps_both() {
        let mut b = Board::default();
        b.place(1, [1, 2, 0, 0, 0, 0, 0, 0]);
        b.place(1, [2, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(b.signs(), [2, 1, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn leaving_and_restarting_clear_the_signs() {
        let mut b = Board::default();
        b.place(1, [1, 0, 0, 0, 0, 0, 0, 0]);
        b.place(2, [1, 6, 0, 0, 0, 0, 0, 0]);
        assert!(b.leave(2));
        assert_eq!(b.signs(), [1, 0, 0, 0, 0, 0, 0, 0]);
        // two players asked for the same sign: it goes with the last of them
        b.place(3, [1, 0, 0, 0, 0, 0, 0, 0]);
        assert!(!b.leave(1));
        assert!(b.leave(3));
        assert_eq!(b.signs(), [0; 8]);
        b.place(1, [0, 0, 9, 0, 0, 0, 0, 0]);
        assert!(b.clear() && !b.clear());
    }

    #[test]
    fn only_known_signs_and_no_duplicate_are_valid() {
        assert!(valid(&[1, 2, 17, 0, 0, 0, 0, 0]));
        assert!(!valid(&[18, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!valid(&[3, 0, 3, 0, 0, 0, 0, 0]));
        assert_eq!(with_capability("0.1.29 skin/1"), "0.1.29 skin/1 signs/1");
        assert!(has_capability("0.1.29 signs/2 skin/1") && !has_capability("0.1.29 skin/1"));
    }
}
