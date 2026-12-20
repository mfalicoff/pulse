//! The server key and the encryption of each user's secrets (`docs/pulse/architecture.md`, "Multi-user", "Secrets per
//! user"). The scheme is a human decision; change it only through that doc.
//!
//! - **Server key:** 32 random bytes, base64, from `PULSE_SECRET_KEY` or the file `PULSE_SECRET_KEY_FILE` names
//!   ([`ServerKey::from_base64`]).
//! - **Cipher:** XChaCha20-Poly1305 with a random 24-byte nonce per encryption. The user id and the secret's kind are
//!   the associated data, so a ciphertext decrypts only for the user and the kind it was written for.
//! - **Stored format:** `v1:<key id>:<base64 of nonce then ciphertext>`. The key id names the server key that wrote it
//!   (the first 4 bytes of the key's SHA-256, in hex), so a later rotation can tell old rows from new ones.
//!
//! Nothing here logs, and no error carries a key, a secret or a stored value.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use sha2::{Digest, Sha256};

use crate::scope::UserScope;

/// The stored format's version.
const VERSION: &str = "v1";
/// Bytes in the server key.
const KEY_LEN: usize = 32;
/// Bytes in an XChaCha20 nonce.
const NONCE_LEN: usize = 24;
/// Bytes in a Poly1305 tag.
const TAG_LEN: usize = 16;

/// The server key (`PULSE_SECRET_KEY`). Its `Debug` shows only its key id.
#[derive(Clone, PartialEq, Eq)]
pub struct ServerKey {
    bytes: [u8; KEY_LEN],
    id: String,
}

/// Why a server key file was refused. Never carries the file's contents.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum KeyError {
    #[error("not 32 bytes encoded as base64")]
    Malformed,
}

impl ServerKey {
    /// The key from its variable or the contents of its file: 32 bytes as standard base64 (`openssl rand -base64 32`), surrounding
    /// whitespace ignored.
    pub fn from_base64(text: &str) -> Result<Self, KeyError> {
        let decoded = STANDARD.decode(text.trim()).map_err(|_| KeyError::Malformed)?;
        let bytes: [u8; KEY_LEN] = decoded.try_into().map_err(|_| KeyError::Malformed)?;
        Ok(Self::from_bytes(bytes))
    }

    /// The key from its raw bytes. For tests.
    pub fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        let id = Sha256::digest(bytes)[..4].iter().map(|b| format!("{b:02x}")).collect();
        ServerKey { bytes, id }
    }

    /// The key id written into every stored secret: 8 lower-case hex characters.
    pub fn id(&self) -> &str {
        &self.id
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(&self.bytes.into())
    }
}

impl fmt::Debug for ServerKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerKey").field("id", &self.id).finish_non_exhaustive()
    }
}

/// The kinds of secret a user can store. Each is bound into its ciphertext.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SecretKind {
    /// The Garmin Personal API key.
    Garmin,
    /// The intervals.icu API key.
    IntervalsIcu,
}

impl SecretKind {
    pub const ALL: [SecretKind; 2] = [SecretKind::Garmin, SecretKind::IntervalsIcu];

    /// The name stored in `user_secrets.kind` and bound into the ciphertext.
    pub fn as_str(self) -> &'static str {
        match self {
            SecretKind::Garmin => "garmin",
            SecretKind::IntervalsIcu => "intervals_icu",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

/// A secret in plain text, as the user entered it. Its `Debug` hides the value; read it with [`Secret::expose`] only
/// where it is sent to the service it belongs to.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Secret(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    /// The last 4 characters, the only part ever shown again.
    pub fn last4(&self) -> String {
        let chars: Vec<char> = self.0.chars().collect();
        chars[chars.len().saturating_sub(4)..].iter().collect()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// Why a stored secret could not be read. None of them carries the stored value.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum OpenError {
    #[error("the stored secret is not in a known format")]
    Format,
    #[error("the stored secret was written with another server key")]
    OtherKey,
    #[error("the stored secret does not decrypt for this user and kind")]
    Inauthentic,
}

/// Encrypts `secret` for `user`'s secret of `kind`, in the stored format.
pub fn seal(key: &ServerKey, user: &UserScope, kind: SecretKind, secret: &Secret) -> String {
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce).expect("the operating system's random number generator is available");
    let aad = associated_data(user, kind);
    let ciphertext = key
        .cipher()
        .encrypt(&XNonce::from(nonce), Payload { msg: secret.expose().as_bytes(), aad: &aad })
        .expect("a secret fits in one XChaCha20-Poly1305 message");
    let mut sealed = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    sealed.extend_from_slice(&nonce);
    sealed.extend_from_slice(&ciphertext);
    format!("{VERSION}:{}:{}", key.id(), STANDARD.encode(sealed))
}

/// Decrypts a value [`seal`] wrote for `user`'s secret of `kind`.
pub fn open(key: &ServerKey, user: &UserScope, kind: SecretKind, stored: &str) -> Result<Secret, OpenError> {
    let mut parts = stored.splitn(3, ':');
    let (Some(version), Some(key_id), Some(body)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(OpenError::Format);
    };
    if version != VERSION {
        return Err(OpenError::Format);
    }
    if key_id != key.id() {
        return Err(OpenError::OtherKey);
    }
    let sealed = STANDARD.decode(body).map_err(|_| OpenError::Format)?;
    if sealed.len() < NONCE_LEN + TAG_LEN {
        return Err(OpenError::Format);
    }
    let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
    let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| OpenError::Format)?;
    let aad = associated_data(user, kind);
    let plain = key
        .cipher()
        .decrypt(&XNonce::from(nonce), Payload { msg: ciphertext, aad: &aad })
        .map_err(|_| OpenError::Inauthentic)?;
    String::from_utf8(plain).map(Secret).map_err(|_| OpenError::Inauthentic)
}

/// The associated data: the format's version, the user id and the kind, each length-prefixed so no two pairs of id and
/// kind give the same bytes.
fn associated_data(user: &UserScope, kind: SecretKind) -> Vec<u8> {
    let mut aad = Vec::new();
    for part in [VERSION, "user_secret", user.user_id(), kind.as_str()] {
        aad.extend_from_slice(&u32::try_from(part.len()).unwrap_or(u32::MAX).to_be_bytes());
        aad.extend_from_slice(part.as_bytes());
    }
    aad
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> ServerKey {
        ServerKey::from_bytes([byte; KEY_LEN])
    }

    fn alice() -> UserScope {
        UserScope::system("user-a")
    }

    fn bob() -> UserScope {
        UserScope::system("user-b")
    }

    fn secret() -> Secret {
        Secret::new("invented-api-key-0123456789abcdef")
    }

    #[test]
    fn a_sealed_secret_opens_for_its_user_and_kind() {
        let sealed = seal(&key(1), &alice(), SecretKind::Garmin, &secret());
        assert_eq!(open(&key(1), &alice(), SecretKind::Garmin, &sealed), Ok(secret()));
    }

    #[test]
    fn the_stored_format_is_versioned_and_names_the_key() {
        let k = key(1);
        let sealed = seal(&k, &alice(), SecretKind::Garmin, &secret());
        let parts: Vec<&str> = sealed.splitn(3, ':').collect();
        assert_eq!(parts[0], "v1");
        assert_eq!(parts[1], k.id());
        assert_eq!(k.id().len(), 8);
        let body = STANDARD.decode(parts[2]).unwrap();
        assert_eq!(body.len(), NONCE_LEN + secret().expose().len() + TAG_LEN);
        assert!(!sealed.contains(secret().expose()));
    }

    #[test]
    fn every_encryption_uses_a_new_nonce() {
        let a = seal(&key(1), &alice(), SecretKind::Garmin, &secret());
        let b = seal(&key(1), &alice(), SecretKind::Garmin, &secret());
        assert_ne!(a, b);
        let nonce = |s: &str| STANDARD.decode(s.splitn(3, ':').nth(2).unwrap()).unwrap()[..NONCE_LEN].to_vec();
        assert_ne!(nonce(&a), nonce(&b));
    }

    #[test]
    fn a_ciphertext_moved_to_another_user_or_kind_does_not_open() {
        let sealed = seal(&key(1), &alice(), SecretKind::Garmin, &secret());
        assert_eq!(open(&key(1), &bob(), SecretKind::Garmin, &sealed), Err(OpenError::Inauthentic));
        assert_eq!(open(&key(1), &alice(), SecretKind::IntervalsIcu, &sealed), Err(OpenError::Inauthentic));
    }

    #[test]
    fn another_key_or_a_changed_byte_does_not_open() {
        let sealed = seal(&key(1), &alice(), SecretKind::Garmin, &secret());
        assert_eq!(open(&key(2), &alice(), SecretKind::Garmin, &sealed), Err(OpenError::OtherKey));

        // The same key id with other bytes would still fail the tag.
        let forged = sealed.replacen(key(1).id(), key(2).id(), 1);
        assert_eq!(open(&key(2), &alice(), SecretKind::Garmin, &forged), Err(OpenError::Inauthentic));

        let (head, body) = sealed.rsplit_once(':').unwrap();
        let mut bytes = STANDARD.decode(body).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        let tampered = format!("{head}:{}", STANDARD.encode(bytes));
        assert_eq!(open(&key(1), &alice(), SecretKind::Garmin, &tampered), Err(OpenError::Inauthentic));
    }

    #[test]
    fn malformed_stored_values_are_refused() {
        let k = key(1);
        for stored in [
            String::new(),
            "v1".to_owned(),
            format!("v2:{}:AAAA", k.id()),
            format!("v1:{}:not base64!", k.id()),
            format!("v1:{}:{}", k.id(), STANDARD.encode([0u8; NONCE_LEN + TAG_LEN - 1])),
        ] {
            assert_eq!(open(&k, &alice(), SecretKind::Garmin, &stored), Err(OpenError::Format), "{stored}");
        }
    }

    #[test]
    fn the_key_file_holds_32_bytes_as_base64() {
        let text = format!("{}\n", STANDARD.encode([7u8; 32]));
        assert_eq!(ServerKey::from_base64(&text), Ok(key(7)));
        for bad in ["", "not base64", &STANDARD.encode([7u8; 31]), &STANDARD.encode([7u8; 33])] {
            assert_eq!(ServerKey::from_base64(bad), Err(KeyError::Malformed), "{bad:?}");
        }
    }

    #[test]
    fn debug_never_shows_the_key_or_the_secret() {
        let k = key(0xAB);
        let shown = format!("{k:?} {:?}", secret());
        assert!(shown.contains(k.id()));
        assert!(!shown.contains("171") && !shown.to_lowercase().contains("abab"), "{shown}");
        assert!(!shown.contains("invented"), "{shown}");
    }

    #[test]
    fn last4_counts_characters() {
        assert_eq!(Secret::new("abcdef1234").last4(), "1234");
        assert_eq!(Secret::new("ab").last4(), "ab");
        assert_eq!(Secret::new("xxéñüß").last4(), "éñüß");
    }

    #[test]
    fn kinds_round_trip_by_name() {
        for kind in SecretKind::ALL {
            assert_eq!(SecretKind::from_name(kind.as_str()), Some(kind));
        }
        assert_eq!(SecretKind::from_name("strava"), None);
    }
}
