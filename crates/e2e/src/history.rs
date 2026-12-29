//! Messages that wait on the server for those who come later. They are sealed
//! with a key that only members pass on, and signed by whoever wrote them.
use crate::{media::Key, Cert, Payload};
use anyhow::{anyhow, ensure, Result};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload as Sealed},
    XChaCha20Poly1305,
};
use openmls::prelude::SignatureScheme;
use openmls_traits::{crypto::OpenMlsCrypto, signatures::Signer};
use serde::{Deserialize, Serialize};

const LABEL: &[u8] = b"Wyrmchime-E2E-History-v1\0";
/// A new key after this many milliseconds.
pub const TURN: u64 = 7 * 24 * 3600 * 1000;
#[derive(Serialize, Deserialize, Clone)]
pub struct HistoryKey {
    pub id: String,
    pub key: String,
    pub made: u64,
}
#[derive(Serialize, Deserialize)]
struct Body {
    room: u8,
    at: u64,
    what: Payload,
}
fn about(room: u8, id: &[u8]) -> Vec<u8> {
    [LABEL, &[room], id].concat()
}
fn parts(k: &HistoryKey) -> Result<(Vec<u8>, Key)> {
    let id = hex::decode(&k.id)?;
    ensure!(id.len() == 8, "key");
    Ok((
        id,
        crate::media::key(&zeroize::Zeroizing::new(hex::decode(&k.key)?))?,
    ))
}
pub fn seal(
    k: &HistoryKey,
    room: u8,
    at: u64,
    what: &Payload,
    cert: &[u8],
    signer: &impl Signer,
    nonce: [u8; 24],
) -> Result<Vec<u8>> {
    let (id, key) = parts(k)?;
    let body = serde_json::to_vec(&Body {
        room,
        at,
        what: what.clone(),
    })?;
    let sign = signer
        .sign(&[LABEL, &body].concat())
        .map_err(|_| anyhow!("sign"))?;
    // Length of the certificate, certificate, signature, text.
    ensure!(sign.len() == 64, "sign");
    let page = [&(cert.len() as u16).to_be_bytes()[..], cert, &sign, &body].concat();
    let sealed = XChaCha20Poly1305::new(key.as_slice().into())
        .encrypt(
            &nonce.into(),
            Sealed {
                msg: &page,
                aad: &about(room, &id),
            },
        )
        .map_err(|_| anyhow!("seal"))?;
    Ok([&id[..], &nonce, &sealed].concat())
}
/// Writer, time and content, or none if the key is missing.
pub fn open(
    keys: &[HistoryKey],
    room: u8,
    data: &[u8],
    crypto: &impl OpenMlsCrypto,
) -> Result<Option<(Cert, u64, Payload)>> {
    ensure!(data.len() > 48, "short");
    let id = hex::encode(&data[..8]);
    let Some(k) = keys.iter().find(|k| k.id == id) else {
        return Ok(None);
    };
    let (id, key) = parts(k)?;
    let nonce: [u8; 24] = data[8..32].try_into()?;
    let page = XChaCha20Poly1305::new(key.as_slice().into())
        .decrypt(
            &nonce.into(),
            Sealed {
                msg: &data[32..],
                aad: &about(room, &id),
            },
        )
        .map_err(|_| anyhow!("open"))?;
    ensure!(page.len() > 2, "short");
    let (len, rest) = page.split_at(2);
    let len = u16::from_be_bytes([len[0], len[1]]) as usize;
    ensure!(len > 64 && rest.len() > len + 64, "short");
    let (cert, rest) = rest.split_at(len);
    let (sign, body) = rest.split_at(64);
    let claim: Cert = serde_json::from_slice(&cert[64..])?;
    let session = hex::decode(&claim.session)?;
    let cert = Cert::read(crypto, cert, &session)?;
    crypto
        .verify_signature(
            SignatureScheme::ED25519,
            &[LABEL, body].concat(),
            &session,
            sign,
        )
        .map_err(|_| anyhow!("sign"))?;
    let body: Body = serde_json::from_slice(body)?;
    ensure!(body.room == room, "room");
    Ok(Some((cert, body.at, body.what)))
}
