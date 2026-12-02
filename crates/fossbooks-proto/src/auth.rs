use chrono::Utc;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha512};
use std::collections::HashMap;
use std::sync::Mutex;
use subtle::ConstantTimeEq;

type HmacSha512 = Hmac<Sha512>;

pub const MAX_SKEW_SECONDS: i64 = 300;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FjolsvidrHeaders {
    pub key_id: String,
    pub timestamp: i64,
    pub nonce: String,
    pub signature_hex: String,
}

pub struct FjolsvidrSigner {
    key_id: String,
    secret: [u8; 32],
}

impl FjolsvidrSigner {
    pub fn new(key_id: impl Into<String>, secret: [u8; 32]) -> Self {
        Self {
            key_id: key_id.into(),
            secret,
        }
    }

    pub fn sign(&self, method: &str, path: &str, body: &[u8], nonce: &str) -> FjolsvidrHeaders {
        let ts = Utc::now().timestamp();
        let sig = self.compute_sig(method, path, ts, nonce, body);
        FjolsvidrHeaders {
            key_id: self.key_id.clone(),
            timestamp: ts,
            nonce: nonce.to_string(),
            signature_hex: sig,
        }
    }

    pub fn verify(
        &self,
        method: &str,
        path: &str,
        body: &[u8],
        hdr: &FjolsvidrHeaders,
        nonces: &NonceWindow,
    ) -> Result<(), String> {
        if hdr.key_id != self.key_id {
            return Err("unknown key_id".into());
        }
        let now = Utc::now().timestamp();
        if (now - hdr.timestamp).abs() > MAX_SKEW_SECONDS {
            return Err("timestamp outside 5-minute window".into());
        }
        let expected = self.compute_sig(method, path, hdr.timestamp, &hdr.nonce, body);
        if !bool::from(hdr.signature_hex.as_bytes().ct_eq(expected.as_bytes())) {
            return Err("HMAC-SHA512 signature mismatch".into());
        }
        if !nonces.accept(&hdr.nonce, now) {
            return Err("nonce replay detected".into());
        }
        Ok(())
    }

    fn compute_sig(&self, method: &str, path: &str, ts: i64, nonce: &str, body: &[u8]) -> String {
        let body_hash = hex::encode(Sha512::digest(body));
        let canonical = format!("{method}\n{path}\n{ts}\n{nonce}\n{body_hash}");
        let mut mac = <HmacSha512 as Mac>::new_from_slice(&self.secret).expect("32-byte key");
        mac.update(canonical.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }
}

pub struct NonceWindow {
    seen: Mutex<HashMap<String, i64>>,
}

impl Default for NonceWindow {
    fn default() -> Self {
        Self {
            seen: Mutex::new(HashMap::new()),
        }
    }
}

impl NonceWindow {
    pub fn accept(&self, nonce: &str, now_ts: i64) -> bool {
        if nonce.is_empty() {
            return false;
        }
        let mut map = self.seen.lock().unwrap();
        map.retain(|_, exp| *exp >= now_ts);
        if map.contains_key(nonce) {
            return false;
        }
        map.insert(nonce.to_string(), now_ts + MAX_SKEW_SECONDS);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fjolsvidr_sign_verify_and_replay_block() {
        let signer = FjolsvidrSigner::new("rds-01", [7u8; 32]);
        let win = NonceWindow::default();
        let body = br#"{"ping":true}"#;
        let hdr = signer.sign("POST", "/rpc", body, "nonce-abc-123");
        assert!(signer.verify("POST", "/rpc", body, &hdr, &win).is_ok());
        assert!(signer.verify("POST", "/rpc", body, &hdr, &win).is_err());
    }
}
