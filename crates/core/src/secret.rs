use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    hkdf::{HKDF_SHA256, Salt},
    rand::{SecureRandom, SystemRandom},
};

use crate::machine;

const DOMAIN: &[u8] = b"kiri accounts v1";

/// AES-256-GCM with a key derived from the material it is made from.
pub struct Secret {
    key: LessSafeKey,
    random: SystemRandom,
}

impl Secret {
    pub fn new(material: &[u8]) -> Self {
        let derived = Salt::new(HKDF_SHA256, DOMAIN).extract(material);
        let key = derived
            .expand(&[DOMAIN], &AES_256_GCM)
            .expect("HKDF yields an AES-256 key");
        Self {
            key: LessSafeKey::new(UnboundKey::from(key)),
            random: SystemRandom::new(),
        }
    }

    /// Opens only on the machine that sealed; without a readable machine id every machine opens.
    pub fn for_this_machine() -> Self {
        let id = machine::id().unwrap_or_else(|| {
            tracing::warn!("no machine id found, saved accounts open on any machine");
            Vec::new()
        });
        Self::new(&id)
    }

    /// A fresh random nonce, then the ciphertext with its tag. `bound_to` must be given again to open.
    pub fn seal(&self, plain: &[u8], bound_to: &[u8]) -> Vec<u8> {
        let mut nonce = [0; NONCE_LEN];
        self.random
            .fill(&mut nonce)
            .expect("the system random source works");
        let mut sealed = plain.to_vec();
        self.key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(bound_to),
                &mut sealed,
            )
            .expect("a body fits AES-GCM");
        [nonce.as_slice(), &sealed].concat()
    }

    pub fn open(&self, sealed: &[u8], bound_to: &[u8]) -> Option<Vec<u8>> {
        let (nonce, body) = sealed.split_at_checked(NONCE_LEN)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
        let mut body = body.to_vec();
        let plain_length = self
            .key
            .open_in_place(nonce, Aad::from(bound_to), &mut body)
            .ok()?
            .len();
        body.truncate(plain_length);
        Some(body)
    }
}
