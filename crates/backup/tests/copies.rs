//! The encrypted copies, from outside.

use backup::{BackupError, Key, open, seal};

const MIB: usize = 1024 * 1024;
const HEADER: usize = 60;
const TAG: usize = 16;

/// Bytes that do not repeat between chunks.
fn content(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

fn sealed(key: &Key, content: &[u8]) -> Vec<u8> {
    let mut to = Vec::new();
    seal(key, &mut &content[..], &mut to).unwrap();
    to
}

fn opened(key: &Key, sealed: &[u8]) -> Result<Vec<u8>, BackupError> {
    let mut to = Vec::new();
    open(key, &mut &sealed[..], &mut to).map(|()| to)
}

#[track_caller]
fn assert_damaged(key: &Key, file: &[u8]) {
    let answer = opened(key, file).map(|content| content.len());
    assert!(matches!(answer, Err(BackupError::Damaged)), "{answer:?}");
}

#[test]
fn seals_and_opens() {
    let key = Key::new().unwrap();
    for size in [0, 1, MIB - 1, MIB, MIB + 1, 3 * MIB] {
        let original = content(size);
        let file = sealed(&key, &original);
        let chunks = size.div_ceil(MIB).max(1);
        assert_eq!(file.len(), HEADER + size + chunks * TAG, "{size}");
        assert!(opened(&key, &file).unwrap() == original, "{size}");
    }
}

#[test]
fn the_same_content_seals_differently() {
    let key = Key::new().unwrap();
    let (one, other) = (sealed(&key, b"the same"), sealed(&key, b"the same"));
    assert_ne!(one[HEADER..], other[HEADER..]);
}

#[test]
fn finds_any_changed_byte() {
    let key = Key::new().unwrap();
    let file = sealed(&key, b"some text");
    for place in 0..file.len() {
        let mut changed = file.clone();
        changed[place] ^= 1;
        assert!(opened(&key, &changed).is_err(), "byte {place}");
    }
}

#[test]
fn finds_a_file_cut_between_chunks() {
    let key = Key::new().unwrap();
    let file = sealed(&key, &content(2 * MIB + 5));
    for chunks in 0..3 {
        assert_damaged(&key, &file[..HEADER + chunks * (MIB + TAG)]);
    }
    assert_damaged(&key, &file[..file.len() - 1]);
    assert_damaged(&key, &file[..HEADER - 1]);
    assert_damaged(&key, &[]);
}

#[test]
fn finds_chunks_that_changed_places() {
    let key = Key::new().unwrap();
    let file = sealed(&key, &content(3 * MIB));
    let chunk = |i: usize| &file[HEADER + i * (MIB + TAG)..HEADER + (i + 1) * (MIB + TAG)];
    let mixed = [&file[..HEADER], chunk(1), chunk(0), chunk(2)].concat();
    assert_damaged(&key, &mixed);
}

#[test]
fn finds_content_added_at_the_end() {
    let key = Key::new().unwrap();
    let mut file = sealed(&key, &content(MIB));
    let last = file[HEADER..].to_vec();
    for added in [&[0][..], &last] {
        let length = file.len();
        file.extend_from_slice(added);
        assert_damaged(&key, &file);
        file.truncate(length);
    }
}

#[test]
fn a_chunk_of_another_file_is_not_accepted() {
    let key = Key::new().unwrap();
    let (one, other) = (sealed(&key, b"one"), sealed(&key, b"two"));
    assert_damaged(&key, &[&one[..HEADER], &other[HEADER..]].concat());
}

#[test]
fn tells_a_wrong_key_from_a_damaged_file() {
    let file = sealed(&Key::new().unwrap(), b"some text");
    let answer = opened(&Key::new().unwrap(), &file);
    assert!(matches!(answer, Err(BackupError::WrongKey)), "{answer:?}");
    assert_damaged(
        &Key::new().unwrap(),
        b"this is not a copy, but a long enough text in some file",
    );
}

#[test]
fn refuses_a_newer_format() {
    let mut file = sealed(&Key::new().unwrap(), b"some text");
    file[11] = 2;
    let answer = opened(&Key::new().unwrap(), &file);
    assert!(
        matches!(answer, Err(BackupError::NewerFormat)),
        "{answer:?}"
    );
}

/// If this fails, the copies that users already have cannot be opened.
#[test]
fn opens_a_file_kept_from_version_1() {
    let key = Key::from_recovery(include_str!("files/version-1.key")).unwrap();
    let file = include_bytes!("files/version-1.vhb");
    assert_eq!(opened(&key, file).unwrap(), b"kept from version 1");
}

#[test]
fn the_recovery_key_goes_and_comes_back() {
    let key = Key::new().unwrap();
    let file = sealed(&key, b"some text");
    let recovery = key.to_recovery();
    assert_eq!(recovery.replace('-', "").len(), 55);
    assert!(recovery.split('-').all(|group| group.len() == 5));
    let typed = recovery.to_lowercase().replace('-', " \n");
    for text in [recovery.as_str(), &typed] {
        let again = Key::from_recovery(text).unwrap();
        assert_eq!(opened(&again, &file).unwrap(), b"some text");
    }
}

#[test]
fn letters_that_look_like_numbers_are_understood() {
    let recovery = Key::new().unwrap().to_recovery();
    let typed = recovery.replace('0', "O").replace('1', "l");
    let again = Key::from_recovery(&typed).unwrap().to_recovery();
    assert_eq!(*again, *recovery);
}

#[test]
fn finds_one_wrong_character_in_the_recovery_key() {
    let key = Key::from_recovery(include_str!("files/version-1.key")).unwrap();
    let recovery = key.to_recovery().replace('-', "");
    for place in 0..recovery.len() {
        let mut typed: Vec<char> = recovery.chars().collect();
        typed[place] = if typed[place] == 'Z' { 'Y' } else { 'Z' };
        let typed: String = typed.into_iter().collect();
        assert!(Key::from_recovery(&typed).is_err(), "character {place}");
    }
    for wrong in ["", "ABC", "ñ", &recovery[1..], &format!("{recovery}0")] {
        let answer = Key::from_recovery(wrong).map(drop);
        assert!(matches!(answer, Err(BackupError::BadRecovery)), "{wrong}");
    }
}

#[test]
fn the_key_is_never_printed() {
    let key = Key::new().unwrap();
    assert_eq!(format!("{key:?}"), "Key(..)");
}

#[test]
fn knows_its_own_copies() {
    let key = Key::new().unwrap();
    let file = sealed(&key, b"some text");
    let is_of = |key: &Key, file: &[u8]| backup::is_of(key, &mut &file[..]).unwrap();
    assert!(is_of(&key, &file));
    assert!(!is_of(&Key::new().unwrap(), &file));
    assert!(!is_of(&key, &file[..HEADER - 1]));
    assert!(!is_of(&key, &[b'x'; 100]));
}
