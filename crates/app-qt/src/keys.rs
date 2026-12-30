// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys as the list of tools names them ("Ctrl+Shift+Z", "Num 1"), and as Qt does.

use orrastra_core::Command;

const HELD: [(&str, i32); 3] = [("Ctrl+", 0x0400_0000), ("Alt+", 0x0800_0000), ("Shift+", 0x0200_0000)];
const PAD: i32 = 0x2000_0000;

/// Whether this key, with what is held, is one of the command's.
pub fn fits(command: &Command, key: i32, held: i32) -> bool {
    command.keys.iter().any(|named| {
        let (mut rest, mut needs) = (*named, 0);
        for (name, bit) in HELD {
            if let Some(more) = rest.strip_prefix(name) {
                (rest, needs) = (more, needs | bit);
            }
        }
        let all = HELD.iter().fold(0, |all, (_, bit)| all | bit);
        let (named, pad) = match rest.strip_prefix("Num ") {
            Some(key) => (key, true),
            None => (rest, false),
        };
        needs == held & all && pad == (held & PAD != 0) && code(named, pad).contains(&key)
    })
}

/// Qt's numbers for a key. The number pad has two for each: with Num Lock and without.
fn code(name: &str, pad: bool) -> Vec<i32> {
    let one = match name {
        "Delete" => 0x0100_0007,
        "Home" => 0x0100_0010,
        "Return" => 0x0100_0004,
        "F2" => 0x0100_0031,
        "F3" => 0x0100_0032,
        "F4" => 0x0100_0033,
        _ => name.bytes().next().map_or(0, i32::from),
    };
    let without = match name {
        "." => 0x0100_0007,
        "1" => 0x0100_0011,
        "3" => 0x0100_0017,
        "5" => 0x0100_000b,
        "7" => 0x0100_0010,
        _ => 0,
    };
    if pad && without > 0 {
        vec![one, without]
    } else {
        vec![one]
    }
}

/// As a person reads it: the first one.
pub fn shown(command: &Command) -> String {
    let key = command.keys.first().copied().unwrap_or_default();
    key.replace("Return", "Enter")
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_key_of_the_list_can_be_pressed() {
        for named in orrastra_core::commands().iter().flat_map(|c| c.keys) {
            let last = named.rsplit('+').next().unwrap();
            let (key, pad) = last.strip_prefix("Num ").map_or((last, false), |k| (k, true));
            let code = super::code(key, pad);
            assert!(code[0] >= 0x0100_0000 || key.len() == 1, "{named} is not known here");
        }
    }
}
