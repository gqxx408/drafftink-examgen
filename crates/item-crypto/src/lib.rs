//! # item-crypto
//!
//! L3 字段加密。密钥来自环境变量（不落库、不进事件），每次加密生成新 nonce；
//! AAD 绑定 school_id / stable_id / key_id，密文无法跨上下文重放。
//! 密文布局：nonce(12) || AES-256-GCM ciphertext || tag(16)。

use aes_gcm::{
    aead::{Aead, AeadCore, OsRng, Payload},
    Aes256Gcm, KeyInit, Nonce,
};
use base64::Engine;
use item_ports::{ItemError, L3Cipher};

const NONCE_LEN: usize = 12;

pub struct Aes256GcmCipher {
    cipher: Aes256Gcm,
    key_id: String,
}

impl Aes256GcmCipher {
    pub fn new(key: [u8; 32], key_id: impl Into<String>) -> Self {
        Self {
            cipher: Aes256Gcm::new(&key.into()),
            key_id: key_id.into(),
        }
    }

    /// 从 base64 密钥串构造。解析失败统一返回 InvalidArgument，不回显密钥内容。
    pub fn from_base64(key_b64: &str, key_id: impl Into<String>) -> Result<Self, ItemError> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(key_b64)
            .map_err(|_| ItemError::InvalidArgument)?;
        let key: [u8; 32] = bytes.try_into().map_err(|_| ItemError::InvalidArgument)?;
        Ok(Self::new(key, key_id))
    }
}

impl L3Cipher for Aes256GcmCipher {
    fn key_id(&self) -> &str {
        &self.key_id
    }

    fn encrypt(&self, plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>, ItemError> {
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = self
            .cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| ItemError::Internal)?;
        let mut output = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        output.extend_from_slice(nonce.as_slice());
        output.extend_from_slice(&ciphertext);
        Ok(output)
    }

    fn decrypt(&self, ciphertext: &[u8], aad: &[u8]) -> Result<Vec<u8>, ItemError> {
        if ciphertext.len() <= NONCE_LEN {
            return Err(ItemError::InvalidArgument);
        }
        let nonce = Nonce::from_slice(&ciphertext[..NONCE_LEN]);
        self.cipher
            .decrypt(
                nonce,
                Payload {
                    msg: &ciphertext[NONCE_LEN..],
                    aad,
                },
            )
            .map_err(|_| ItemError::InvalidArgument)
    }
}

pub fn aad_for(school_id: &str, stable_id: &str, key_id: &str) -> Vec<u8> {
    format!("{school_id}|{stable_id}|{key_id}").into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cipher() -> Aes256GcmCipher {
        Aes256GcmCipher::new([7u8; 32], "l3-key-2026-12")
    }

    #[test]
    fn round_trip_and_fresh_nonce() {
        let cipher = cipher();
        let aad = aad_for("school-1", "item-1", cipher.key_id());
        let a = cipher.encrypt("成绩明细".as_bytes(), &aad).unwrap();
        let b = cipher.encrypt("成绩明细".as_bytes(), &aad).unwrap();
        assert_ne!(a, b, "每次必须使用新 nonce");
        assert_eq!(cipher.decrypt(&a, &aad).unwrap(), "成绩明细".as_bytes());
    }

    #[test]
    fn wrong_aad_or_tampered_ciphertext_is_rejected() {
        let cipher = cipher();
        let aad = aad_for("school-1", "item-1", cipher.key_id());
        let sealed = cipher.encrypt(b"secret", &aad).unwrap();
        assert!(cipher
            .decrypt(&sealed, b"school-2|item-1|l3-key-2026-12")
            .is_err());

        let mut tampered = sealed.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(cipher.decrypt(&tampered, &aad).is_err());
        assert!(cipher.decrypt(&sealed[..4], &aad).is_err());
    }

    #[test]
    fn base64_key_must_be_32_bytes() {
        assert!(Aes256GcmCipher::from_base64("not-base64", "k").is_err());
        assert!(Aes256GcmCipher::from_base64("AQID", "k").is_err());
        let key = base64::engine::general_purpose::STANDARD.encode([3u8; 32]);
        assert!(Aes256GcmCipher::from_base64(&key, "k").is_ok());
    }
}
