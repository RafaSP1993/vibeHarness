use sha2::{Digest, Sha256};

/// SHA-256 of several fields. It includes their lengths, to keep neighboring fields apart.
pub fn hash_fields(fields: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for field in fields {
        hasher.update((field.len() as u64).to_be_bytes());
        hasher.update(field);
    }
    hasher.finalize().into()
}
