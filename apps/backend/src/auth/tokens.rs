//! Random tokens and invite codes, and the hash they are stored as.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// The letters of an invite code: upper case and digits, without the ones people confuse (0 O 1 I L U).
const INVITE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTVWXYZ23456789";
/// Characters in an invite code, without its dashes: about 78 bits.
const INVITE_LEN: usize = 16;

/// A new access or refresh token: 32 random bytes, base64url without padding.
pub fn new_token() -> String {
    URL_SAFE_NO_PAD.encode(random_bytes::<32>())
}

/// A new invite code, in groups of four for reading aloud: `ABCD-EFGH-JKMN-PQRS`.
pub fn new_invite_code() -> String {
    let mut chars = Vec::with_capacity(INVITE_LEN);
    while chars.len() < INVITE_LEN {
        for b in random_bytes::<32>() {
            // 240 is the largest multiple of 30 under 256: rejecting the rest keeps every letter equally likely.
            if b < 240 && chars.len() < INVITE_LEN {
                chars.push(INVITE_ALPHABET[usize::from(b) % INVITE_ALPHABET.len()] as char);
            }
        }
    }
    chars.chunks(4).map(|group| group.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// An invite code as typed (any case, with or without dashes and spaces) in the form it is hashed in.
pub fn normalize_invite_code(code: &str) -> String {
    code.chars().filter(|c| !matches!(c, '-' | ' ')).map(|c| c.to_ascii_uppercase()).collect()
}

/// The stored form of a token or a normalised invite code: its SHA-256, in lower-case hex.
pub fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the operating system's random number generator is available");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_long_random_and_url_safe() {
        let (a, b) = (new_token(), new_token());
        assert_ne!(a, b);
        assert_eq!(a.len(), 43);
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'), "{a}");
    }

    #[test]
    fn invite_codes_are_grouped_and_typed_back_in_any_form() {
        let code = new_invite_code();
        assert_eq!(code.len(), 19);
        assert_eq!(code.matches('-').count(), 3);
        let plain = normalize_invite_code(&code);
        assert!(plain.bytes().all(|c| INVITE_ALPHABET.contains(&c)), "{code}");
        assert_eq!(normalize_invite_code(&code.to_lowercase().replace('-', " ")), plain);
        assert_ne!(new_invite_code(), code);
    }

    #[test]
    fn hashes_are_sha256_hex() {
        assert_eq!(hash("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
