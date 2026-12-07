//! Vault crypto: Argon2id turns the master password into a 32-byte key,
//! XChaCha20-Poly1305 encrypts each secret field. Blob layout: nonce(24) || ciphertext+tag.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, Generate, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

pub type Key = Zeroizing<[u8; 32]>;

/// Known plaintext encrypted at setup; decrypting it on unlock proves the password is right.
pub const VERIFIER: &[u8] = b"rotion-vault-v1";

/// Key-derivation settings, stored next to the salt so they can be raised later
/// without locking out existing vaults.
pub struct Kdf {
    pub salt: [u8; 16],
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl Kdf {
    pub fn fresh() -> Self {
        Kdf { salt: <[u8; 16]>::generate(), m_kib: 64 * 1024, t: 3, p: 1 }
    }
}

pub fn derive(password: &str, kdf: &Kdf) -> Result<Key, String> {
    let params = Params::new(kdf.m_kib, kdf.t, kdf.p, Some(32)).map_err(|e| e.to_string())?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), &kdf.salt, key.as_mut())
        .map_err(|e| e.to_string())?;
    Ok(key)
}

fn cipher(key: &Key) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new_from_slice(&key[..]).expect("key is 32 bytes")
}

pub fn encrypt(key: &Key, plain: &[u8]) -> Vec<u8> {
    let nonce = XNonce::generate();
    let ct = cipher(key).encrypt(&nonce, plain).expect("encryption of in-memory data cannot fail");
    [nonce.as_slice(), &ct].concat()
}

pub fn decrypt(key: &Key, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    if blob.len() < 24 {
        return Err("corrupt vault data".into());
    }
    let nonce = XNonce::try_from(&blob[..24]).map_err(|_| "corrupt vault data")?;
    cipher(key)
        .decrypt(&nonce, &blob[24..])
        .map(Zeroizing::new)
        .map_err(|_| "wrong password or corrupt vault data".into())
}

pub fn encrypt_str(key: &Key, s: &str) -> Vec<u8> {
    encrypt(key, s.as_bytes())
}

pub fn decrypt_str(key: &Key, blob: &[u8]) -> Result<String, String> {
    let bytes = decrypt(key, blob)?;
    String::from_utf8(bytes.to_vec()).map_err(|_| "corrupt vault data".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast_kdf() -> Kdf {
        Kdf { m_kib: 64, t: 1, ..Kdf::fresh() }
    }

    #[test]
    fn roundtrip() {
        let kdf = fast_kdf();
        let key = derive("hunter2", &kdf).unwrap();
        let blob = encrypt_str(&key, "s3cret");
        assert_eq!(decrypt_str(&key, &blob).unwrap(), "s3cret");
        // same password + salt => same key
        assert_eq!(*derive("hunter2", &kdf).unwrap(), *key);
    }

    #[test]
    fn wrong_password_rejected() {
        let kdf = fast_kdf();
        let blob = encrypt(&derive("right", &kdf).unwrap(), VERIFIER);
        assert!(decrypt(&derive("wrong", &kdf).unwrap(), &blob).is_err());
    }

    #[test]
    fn tamper_rejected() {
        let key = derive("pw", &fast_kdf()).unwrap();
        let mut blob = encrypt_str(&key, "data");
        *blob.last_mut().unwrap() ^= 1;
        assert!(decrypt(&key, &blob).is_err());
        assert!(decrypt(&key, &blob[..10]).is_err());
    }

    #[test]
    fn nonces_differ() {
        let key = derive("pw", &fast_kdf()).unwrap();
        assert_ne!(encrypt_str(&key, "same"), encrypt_str(&key, "same"));
    }
}
