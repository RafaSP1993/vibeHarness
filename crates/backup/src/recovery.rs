//! The key as text: 32 bytes and 2 of checksum, in Crockford base 32.

use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::KEY;

const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CHECK: usize = 2;
/// 34 bytes in groups of 5 bits.
const LENGTH: usize = 55;
const GROUP: usize = 5;

pub fn write(key: &[u8; KEY]) -> Zeroizing<String> {
    let mut bytes = Zeroizing::new([0; KEY + CHECK]);
    bytes[..KEY].copy_from_slice(key);
    bytes[KEY..].copy_from_slice(&checksum(key));
    // With its final size, no copy is left in memory when it grows.
    let mut text = Zeroizing::new(String::with_capacity(LENGTH + LENGTH / GROUP));
    for place in 0..LENGTH {
        if place > 0 && place % GROUP == 0 {
            text.push('-');
        }
        let value = (0..5).fold(0, |value, bit| value << 1 | get(&*bytes, place * 5 + bit));
        text.push(char::from(LETTERS[usize::from(value)]));
    }
    text
}

pub fn read(text: &str) -> Option<Zeroizing<[u8; KEY]>> {
    let mut bytes = Zeroizing::new([0; KEY + CHECK]);
    let mut length = 0;
    for letter in text.chars().filter(|c| !c.is_whitespace() && *c != '-') {
        let value = value(letter)?;
        for bit in 0..5 {
            let place = length * 5 + bit;
            let on = value >> (4 - bit) & 1;
            match bytes.get_mut(place / 8) {
                Some(byte) => *byte |= on << (7 - place % 8),
                None if on == 0 => {}
                None => return None,
            }
        }
        length += 1;
    }
    let mut key = Zeroizing::new([0; KEY]);
    key.copy_from_slice(&bytes[..KEY]);
    (length == LENGTH && bytes[KEY..] == checksum(&key)).then_some(key)
}

/// One bit, or 0 after the end.
fn get(bytes: &[u8], place: usize) -> u8 {
    bytes
        .get(place / 8)
        .map_or(0, |byte| byte >> (7 - place % 8) & 1)
}

fn value(letter: char) -> Option<u8> {
    let letter = match letter.to_ascii_uppercase() {
        'O' => '0',
        'I' | 'L' => '1',
        other => other,
    };
    let place = LETTERS.iter().position(|one| char::from(*one) == letter)?;
    u8::try_from(place).ok()
}

fn checksum(key: &[u8; KEY]) -> [u8; CHECK] {
    let hash = Sha256::digest(key);
    [hash[0], hash[1]]
}
