//! Voice, pictures and files. Every sender has a key of its own per epoch,
//! taken from the MLS exporter, and counts its packets. No nonce repeats.
use anyhow::{anyhow, ensure, Result};
use chacha20poly1305::{
    aead::{
        stream::{DecryptorBE32, EncryptorBE32},
        Aead, KeyInit, Payload,
    },
    ChaCha20Poly1305,
};
use zeroize::Zeroizing;

pub type Key = Zeroizing<[u8; 32]>;
/// Epoch and counter in front, authentication behind.
pub const HEAD: usize = 7;
pub const OVERHEAD: usize = HEAD + 16;

pub fn key(bytes: &[u8]) -> Result<Key> {
    Ok(Zeroizing::new(
        bytes.try_into().map_err(|_| anyhow!("key"))?,
    ))
}
fn nonce(counter: u64) -> [u8; 12] {
    let mut n = [0; 12];
    n[4..].copy_from_slice(&counter.to_be_bytes());
    n
}
/// The packet for the wire. `about` travels in the clear but cannot be changed.
pub fn seal(key: &Key, epoch: u8, counter: u64, about: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    ensure!(counter < 1 << 48, "counter");
    let mut out = Vec::with_capacity(data.len() + OVERHEAD);
    out.push(epoch);
    out.extend(&counter.to_be_bytes()[2..]);
    let aad = [about, &out].concat();
    let sealed = ChaCha20Poly1305::new(key.as_slice().into())
        .encrypt(
            &nonce(counter).into(),
            Payload {
                msg: data,
                aad: &aad,
            },
        )
        .map_err(|_| anyhow!("seal"))?;
    out.extend(sealed);
    Ok(out)
}
/// Epoch and counter of a packet.
pub fn head(packet: &[u8]) -> Option<(u8, u64)> {
    if packet.len() < OVERHEAD {
        return None;
    }
    let mut c = [0; 8];
    c[2..].copy_from_slice(&packet[1..HEAD]);
    Some((packet[0], u64::from_be_bytes(c)))
}
pub fn open(key: &Key, about: &[u8], packet: &[u8]) -> Result<Vec<u8>> {
    let (_, counter) = head(packet).ok_or_else(|| anyhow!("short"))?;
    let aad = [about, &packet[..HEAD]].concat();
    ChaCha20Poly1305::new(key.as_slice().into())
        .decrypt(
            &nonce(counter).into(),
            Payload {
                msg: &packet[HEAD..],
                aad: &aad,
            },
        )
        .map_err(|_| anyhow!("open"))
}
/// Refuses packets that came before.
#[derive(Default, Clone)]
pub struct Window {
    top: u64,
    seen: u128,
}
impl Window {
    pub fn fresh(&mut self, counter: u64) -> bool {
        let n = counter + 1;
        if n > self.top {
            let by = n - self.top;
            self.seen = if by >= 128 { 0 } else { self.seen << by };
            self.seen |= 1;
            self.top = n;
            return true;
        }
        let back = self.top - n;
        if back >= 128 || self.seen >> back & 1 != 0 {
            return false;
        }
        self.seen |= 1 << back;
        true
    }
}

/// Files travel in pieces, so that none has to fit into memory. The last one
/// is marked: a file cut short is noticed.
pub const PIECE: usize = 64 * 1024;
pub const TAG: usize = 16;
pub fn sealed_size(size: u64) -> u64 {
    size + size.div_ceil(PIECE as u64).max(1) * TAG as u64
}
/// The key belongs to this one file, so the nonce may start at zero.
pub struct FileSealer(Option<EncryptorBE32<ChaCha20Poly1305>>);
impl FileSealer {
    pub fn new(key: &Key) -> Self {
        let c = ChaCha20Poly1305::new(key.as_slice().into());
        Self(Some(EncryptorBE32::from_aead(c, &[0; 7].into())))
    }
    pub fn piece(&mut self, data: &[u8], last: bool) -> Result<Vec<u8>> {
        ensure!(data.len() == PIECE || last && data.len() <= PIECE, "piece");
        let done = if last {
            self.0
                .take()
                .ok_or_else(|| anyhow!("over"))?
                .encrypt_last(data)
        } else {
            self.0
                .as_mut()
                .ok_or_else(|| anyhow!("over"))?
                .encrypt_next(data)
        };
        done.map_err(|_| anyhow!("seal"))
    }
}
pub struct FileOpener(Option<DecryptorBE32<ChaCha20Poly1305>>);
impl FileOpener {
    pub fn new(key: &Key) -> Self {
        let c = ChaCha20Poly1305::new(key.as_slice().into());
        Self(Some(DecryptorBE32::from_aead(c, &[0; 7].into())))
    }
    pub fn piece(&mut self, data: &[u8], last: bool) -> Result<Vec<u8>> {
        let done = if last {
            self.0
                .take()
                .ok_or_else(|| anyhow!("over"))?
                .decrypt_last(data)
        } else {
            self.0
                .as_mut()
                .ok_or_else(|| anyhow!("over"))?
                .decrypt_next(data)
        };
        done.map_err(|_| anyhow!("open"))
    }
}

#[test]
fn packets_cannot_be_changed_or_moved() {
    let k = key(&[7; 32]).unwrap();
    let p = seal(&k, 3, 9, b"room", b"voice").unwrap();
    assert_eq!(head(&p), Some((3, 9)));
    assert_eq!(open(&k, b"room", &p).unwrap(), b"voice");
    assert!(open(&k, b"hall", &p).is_err());
    assert!(open(&key(&[8; 32]).unwrap(), b"room", &p).is_err());
    for i in 0..p.len() {
        let mut bad = p.clone();
        bad[i] ^= 1;
        assert!(open(&k, b"room", &bad).is_err(), "byte {i}");
    }
}
#[test]
fn replays_are_refused() {
    let mut w = Window::default();
    assert!(w.fresh(0) && w.fresh(5) && w.fresh(3));
    assert!(!w.fresh(5) && !w.fresh(3) && !w.fresh(0));
    assert!(w.fresh(500) && !w.fresh(4) && w.fresh(499) && !w.fresh(499));
}
#[test]
fn files_are_noticed_when_cut_or_shuffled() {
    let k = key(&[1; 32]).unwrap();
    let mut s = FileSealer::new(&k);
    let (a, b) = (vec![1; PIECE], vec![2; 10]);
    let (x, y) = (s.piece(&a, false).unwrap(), s.piece(&b, true).unwrap());
    assert_eq!((x.len() + y.len()) as u64, sealed_size(PIECE as u64 + 10));
    let mut o = FileOpener::new(&k);
    assert_eq!(o.piece(&x, false).unwrap(), a);
    assert_eq!(o.piece(&y, true).unwrap(), b);
    assert!(FileOpener::new(&k).piece(&x, true).is_err());
    assert!(FileOpener::new(&k).piece(&y, true).is_err());
}
