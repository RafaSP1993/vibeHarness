//! The file: a header, and chunks encrypted with AES-256-GCM.

use std::io::{ErrorKind, Read, Write};

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Prk, Salt};
use zeroize::Zeroizing;

use crate::{BackupError, KEY, Key, random};

const MAGIC: &[u8; 8] = b"VHBACKUP";
const VERSION: u32 = 1;
const SALT: usize = 32;
const ID: usize = 16;
const HEADER: usize = 60;
const CHUNK: usize = 1024 * 1024;
const TAG: usize = 16;

type Header = [u8; HEADER];

/// Encrypts everything from `from`.
pub fn seal(key: &Key, from: &mut impl Read, to: &mut impl Write) -> Result<(), BackupError> {
    let mut salt = [0; SALT];
    random(&mut salt)?;
    let keys = Keys::new(key, &salt)?;
    let mut header = [0; HEADER];
    header[..8].copy_from_slice(MAGIC);
    header[8..12].copy_from_slice(&VERSION.to_be_bytes());
    header[12..44].copy_from_slice(&salt);
    header[44..].copy_from_slice(&keys.id);
    to.write_all(&header)?;
    each_chunk(from, CHUNK, |number, last, chunk| {
        keys.file
            .seal_in_place_append_tag(nonce(number, last), Aad::from(&header), chunk)
            .map_err(|_| BackupError::Encryption)?;
        Ok(to.write_all(chunk)?)
    })
}

/// If this key made the copy. It only reads the header.
pub fn is_of(key: &Key, from: &mut impl Read) -> Result<bool, BackupError> {
    match read_header(from).and_then(|header| Keys::of(key, &header)) {
        Ok(_) => Ok(true),
        Err(BackupError::Io(error)) => Err(BackupError::Io(error)),
        Err(_) => Ok(false),
    }
}

/// Decrypts a copy. After an error, what was written is not complete: delete it.
pub fn open(key: &Key, from: &mut impl Read, to: &mut impl Write) -> Result<(), BackupError> {
    let header = read_header(from)?;
    let keys = Keys::of(key, &header)?;
    each_chunk(from, CHUNK + TAG, |number, last, chunk| {
        let content = keys
            .file
            .open_in_place(nonce(number, last), Aad::from(&header), chunk)
            .map_err(|_| BackupError::Damaged)?;
        Ok(to.write_all(content)?)
    })
}

fn read_header(from: &mut impl Read) -> Result<Header, BackupError> {
    let mut header: Header = [0; HEADER];
    from.read_exact(&mut header)
        .map_err(|error| match error.kind() {
            ErrorKind::UnexpectedEof => BackupError::Damaged,
            _ => BackupError::Io(error),
        })?;
    if header[..8] != *MAGIC {
        return Err(BackupError::Damaged);
    }
    if header[8..12] != VERSION.to_be_bytes() {
        return Err(BackupError::NewerFormat);
    }
    Ok(header)
}

/// What comes from the key of the user and the salt of one file.
struct Keys {
    file: LessSafeKey,
    id: [u8; ID],
}

impl Keys {
    /// The ones of a copy, if this key made it.
    fn of(key: &Key, header: &Header) -> Result<Self, BackupError> {
        let keys = Self::new(key, &header[12..44])?;
        verify_slices_are_equal(&keys.id, &header[44..]).map_err(|_| BackupError::WrongKey)?;
        Ok(keys)
    }

    fn new(key: &Key, salt: &[u8]) -> Result<Self, BackupError> {
        let base = Salt::new(HKDF_SHA256, salt).extract(&*key.0);
        let mut file = Zeroizing::new([0; KEY]);
        derive(&base, b"vibeHarness backup v1 file", &mut *file)?;
        let mut id = [0; ID];
        derive(&base, b"vibeHarness backup v1 id", &mut id)?;
        let file = UnboundKey::new(&AES_256_GCM, &*file).map_err(|_| BackupError::Encryption)?;
        Ok(Self {
            file: LessSafeKey::new(file),
            id,
        })
    }
}

struct Length(usize);

impl KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

fn derive(base: &Prk, info: &[u8], to: &mut [u8]) -> Result<(), BackupError> {
    base.expand(&[info], Length(to.len()))
        .and_then(|bytes| bytes.fill(to))
        .map_err(|_| BackupError::Encryption)
}

/// Never repeats: each file has its own key. The mark of the last chunk shows a cut file.
fn nonce(number: u64, last: bool) -> Nonce {
    let mut bytes = [0; NONCE_LEN];
    bytes[..8].copy_from_slice(&number.to_be_bytes());
    bytes[NONCE_LEN - 1] = u8::from(last);
    Nonce::assume_unique_for_key(bytes)
}

/// Reads one chunk ahead, to know which one is the last. There is always at least one.
fn each_chunk(
    from: &mut impl Read,
    size: usize,
    mut work: impl FnMut(u64, bool, &mut Vec<u8>) -> Result<(), BackupError>,
) -> Result<(), BackupError> {
    // With space for the tag, so that it does not grow.
    let mut chunk = Zeroizing::new(Vec::with_capacity(size + TAG));
    let mut next = Zeroizing::new(Vec::with_capacity(size + TAG));
    fill(from, size, &mut chunk)?;
    for number in 0.. {
        fill(from, size, &mut next)?;
        let last = next.is_empty();
        work(number, last, &mut chunk)?;
        if last {
            break;
        }
        std::mem::swap(&mut chunk, &mut next);
    }
    Ok(())
}

fn fill(from: &mut impl Read, size: usize, chunk: &mut Vec<u8>) -> Result<(), BackupError> {
    chunk.clear();
    from.take(size as u64).read_to_end(chunk)?;
    Ok(())
}
