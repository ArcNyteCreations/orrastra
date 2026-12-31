// SPDX-License-Identifier: GPL-3.0-or-later
//! What everything in a scene goes by. An id never changes; a name is only a label. What came from the old app goes by its old
//! name, which no new id can look like.

use crate::Name;

const DIGITS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
const MARK: char = '~';

/// Whether it was drawn by chance, and so says nothing to a person.
pub fn is_id(name: &str) -> bool {
    name.starts_with(MARK)
}

/// An id of its own for each 128 bits of chance.
pub fn new_id(chance: u128) -> Name {
    let digits = (0..26).rev().map(|i| DIGITS[(chance >> (5 * i)) as usize & 31] as char);
    std::iter::once(MARK).chain(digits).collect::<String>().into()
}

/// Ids for all that one command makes. The first was drawn before the command ran and is one of its inputs, so doing it again
/// gives the same.
pub struct Ids(u128);

impl Ids {
    /// None when this is no new id.
    pub fn from(first: &str) -> Option<Ids> {
        let digits = first.strip_prefix(MARK).filter(|d| d.len() == 26)?;
        let add = |all: u128, d: u8| Some(all << 5 | DIGITS.iter().position(|x| *x == d)? as u128);
        digits.bytes().try_fold(0, add).map(Ids)
    }
}

impl Iterator for Ids {
    type Item = Name;

    fn next(&mut self) -> Option<Name> {
        let id = new_id(self.0);
        self.0 = self.0.wrapping_add(1);
        Some(id)
    }
}

#[test]
fn ids_go_on_from_the_first() {
    for chance in [0, 7, u128::MAX - 1, 0x1234_5678_9abc_def0 << 60] {
        let all: Vec<_> = Ids::from(&new_id(chance)).unwrap().take(2).collect();
        assert_eq!(all, [new_id(chance), new_id(chance + 1)]);
        assert_eq!(all[0].len(), 27);
    }
    assert!(Ids::from("field_box1").is_none() && Ids::from("~short").is_none());
}
