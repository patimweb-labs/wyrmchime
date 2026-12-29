//! Who a member is. The long-lived device key vouches for a signature key
//! that lives as long as the connection.
use anyhow::{anyhow, ensure, Result};
use openmls::prelude::SignatureScheme;
use openmls_traits::crypto::OpenMlsCrypto;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};

const LABEL: &[u8] = b"Wyrmchime-E2E-Device-v1\0";
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Cert {
    /// The device, in hex.
    pub key: String,
    pub uid: i64,
    pub name: String,
    /// False for a browser, whose code comes from the server.
    pub app: bool,
    /// Milliseconds since 1970. The newer one wins after a reconnect.
    pub made: u64,
    pub session: String,
}
impl Cert {
    /// What the device key has to sign.
    pub fn body(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
    pub fn to_sign(body: &[u8]) -> Vec<u8> {
        [LABEL, body].concat()
    }
    pub fn pack(body: &[u8], signature: &[u8]) -> Vec<u8> {
        [signature, body].concat()
    }
    /// Checks the device's signature, and that it is for this session key.
    pub fn read(crypto: &impl OpenMlsCrypto, data: &[u8], session: &[u8]) -> Result<Self> {
        ensure!((65..=1024).contains(&data.len()), "cert");
        let (sig, body) = data.split_at(64);
        let c: Cert = serde_json::from_slice(body)?;
        let key = c.device()?;
        crypto
            .verify_signature(SignatureScheme::ED25519, &Self::to_sign(body), &key, sig)
            .map_err(|_| anyhow!("cert"))?;
        ensure!(hex::decode(&c.session)? == session, "cert");
        ensure!(
            c.uid > 0 && !c.name.is_empty() && c.name.len() <= 40,
            "cert"
        );
        Ok(c)
    }
    pub fn device(&self) -> Result<Vec<u8>> {
        let k = hex::decode(&self.key)?;
        ensure!(k.len() == 32 && hex::encode(&k) == self.key, "cert");
        Ok(k)
    }
}
/// Sixty digits that are the same on both devices, to compare by voice or in
/// person. Each half is made like Signal's numeric fingerprints.
pub fn safety_number(a: &str, b: &str) -> String {
    let half = |key: &str| {
        let key = hex::decode(key).unwrap_or_default();
        let mut h = [&[0, 0], &key[..], &key[..]].concat();
        for _ in 0..5200 {
            h = Sha512::new()
                .chain_update(&h)
                .chain_update(&key)
                .finalize()
                .to_vec();
        }
        h[..30]
            .chunks(5)
            .map(|c| {
                let n = c.iter().fold(0u64, |n, b| n << 8 | *b as u64) % 100_000;
                format!("{n:05}")
            })
            .collect::<Vec<_>>()
    };
    let (x, y) = if a <= b { (a, b) } else { (b, a) };
    [half(x), half(y)].concat().join(" ")
}
#[test]
fn both_sides_see_the_same_number() {
    let (a, b, c) = ("11".repeat(32), "22".repeat(32), "33".repeat(32));
    let n = safety_number(&a, &b);
    assert_eq!(n, safety_number(&b, &a));
    assert_ne!(n, safety_number(&a, &c));
    assert_eq!(n.split(' ').count(), 12);
}
