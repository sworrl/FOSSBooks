use crate::error::UrdError;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use rand::RngCore;
use sha2::{Digest, Sha512};
use zeroize::{Zeroize, ZeroizeOnDrop};

pub const NONCE_LEN: usize = 24;

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct DerivedKeys {
    pub data_key: [u8; 32],
    pub audit_hmac_key: [u8; 32],
    pub backup_key: [u8; 32],
    pub rpc_signing_key: [u8; 32],
    pub session_key: [u8; 32],
}

impl DerivedKeys {
    pub fn from_master(master: &[u8; 32]) -> Result<Self, UrdError> {
        let hk = Hkdf::<Sha512>::new(Some(b"fossbooks-urdarbrunnr-v2-salt"), master);
        let mut data_key = [0u8; 32];
        let mut audit_hmac_key = [0u8; 32];
        let mut backup_key = [0u8; 32];
        let mut rpc_signing_key = [0u8; 32];
        let mut session_key = [0u8; 32];
        hk.expand(b"urd-v2-data-xchacha20", &mut data_key)
            .map_err(|_| UrdError::Crypto("hkdf expand data_key".into()))?;
        hk.expand(b"urd-v2-audit-hmac-sha512", &mut audit_hmac_key)
            .map_err(|_| UrdError::Crypto("hkdf expand audit_hmac_key".into()))?;
        hk.expand(b"urd-v2-backup-xchacha20", &mut backup_key)
            .map_err(|_| UrdError::Crypto("hkdf expand backup_key".into()))?;
        hk.expand(b"urd-v2-rpc-fjolsvidr-hmac", &mut rpc_signing_key)
            .map_err(|_| UrdError::Crypto("hkdf expand rpc_signing_key".into()))?;
        hk.expand(b"urd-v2-session-token", &mut session_key)
            .map_err(|_| UrdError::Crypto("hkdf expand session_key".into()))?;
        Ok(Self {
            data_key,
            audit_hmac_key,
            backup_key,
            rpc_signing_key,
            session_key,
        })
    }

    pub fn from_passphrase_for_test(passphrase: &str) -> Result<Self, UrdError> {
        let hash = Sha512::digest(passphrase.as_bytes());
        let mut master = [0u8; 32];
        master.copy_from_slice(&hash[..32]);
        let out = Self::from_master(&master);
        master.zeroize();
        out
    }
}

/// Seals plaintext with XChaCha20-Poly1305 and explicit AAD (key/table domain binding).
pub fn seal_xchacha20(key: &[u8; 32], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, UrdError> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = XNonce::from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(nonce, Payload { msg: plaintext, aad })
        .map_err(|_| UrdError::Crypto("xchacha20 encrypt failed".into()))?;
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn open_xchacha20(key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, UrdError> {
    if sealed.len() < NONCE_LEN + 16 {
        return Err(UrdError::Crypto("sealed blob too short".into()));
    }
    let (nonce_bytes, ct) = sealed.split_at(NONCE_LEN);
    let cipher = XChaCha20Poly1305::new(key.into());
    let nonce = XNonce::from_slice(nonce_bytes);
    cipher
        .decrypt(nonce, Payload { msg: ct, aad })
        .map_err(|_| UrdError::Crypto("xchacha20 authentication failed".into()))
}

pub fn sha512_hex(data: &[u8]) -> String {
    hex::encode(Sha512::digest(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xchacha20_aad_prevents_record_swap() {
        let keys = DerivedKeys::from_passphrase_for_test("test-master-secret").unwrap();
        assert_ne!(keys.data_key, keys.backup_key);
        let blob = seal_xchacha20(&keys.data_key, b"cust:cust-001", b"secret-balance").unwrap();
        let plain = open_xchacha20(&keys.data_key, b"cust:cust-001", &blob).unwrap();
        assert_eq!(plain, b"secret-balance");
        assert!(open_xchacha20(&keys.data_key, b"cust:cust-002", &blob).is_err());
    }
}
