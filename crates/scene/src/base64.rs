// SPDX-License-Identifier: GPL-3.0-or-later
//! Bytes as text, for files and for pictures that go to an AI.

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let whole = (0..3).fold(0, |all, i| all << 8 | u32::from(three.get(i).copied().unwrap_or(0)));
        for i in 0..4 {
            let letter = LETTERS[(whole >> (18 - 6 * i) & 63) as usize] as char;
            text.push(if i > three.len() { '=' } else { letter });
        }
    }
    text
}

/// None when it is no such text.
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let (fours, []) = text.as_bytes().as_chunks::<4>() else {
        return None;
    };
    let mut bytes = Vec::with_capacity(fours.len() * 3);
    for (i, four) in fours.iter().enumerate() {
        let filled = four.iter().rev().take_while(|b| **b == b'=').count();
        if filled > 2 || filled > 0 && i + 1 < fours.len() {
            return None;
        }
        let mut whole = 0;
        for byte in &four[..4 - filled] {
            let value = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            whole = whole << 6 | u32::from(value);
        }
        whole <<= 6 * filled;
        bytes.extend_from_slice(&whole.to_be_bytes()[1..4 - filled]);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_come_back() {
        assert_eq!(base64(b"Orra"), "T3JyYQ==");
        for long in 0..70_u8 {
            let bytes: Vec<u8> = (0..long).map(|i| i.wrapping_mul(97).wrapping_add(long)).collect();
            assert_eq!(from_base64(&base64(&bytes)), Some(bytes));
        }
        for bad in ["abc", "a===", "ab==abcd", "ab\n=", "a=bc"] {
            assert_eq!(from_base64(bad), None, "{bad:?}");
        }
    }
}
