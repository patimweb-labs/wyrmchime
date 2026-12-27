//! H.264 from the graphics card. Nobody can try every card and driver, so
//! each one has to prove itself first: see [`super::codec`].
#[cfg_attr(target_os = "macos", path = "gpu/macos.rs")]
#[cfg_attr(windows, path = "gpu/windows.rs")]
#[cfg_attr(not(any(windows, target_os = "macos")), path = "gpu/none.rs")]
mod system;
pub use system::Coder;

/// The parts between start codes, each beginning with its type.
fn parts(data: &[u8]) -> impl Iterator<Item = u8> + '_ {
    let starts = data.windows(4).filter(|w| w[..3] == [0, 0, 1]);
    starts.map(|w| w[3] & 31)
}
/// 5 is a key frame, 7 are the parameters in front of it.
pub fn has(data: &[u8], kind: u8) -> bool {
    parts(data).any(|k| k == kind)
}
/// U and V by turns, as cards want them.
#[allow(dead_code)]
fn weave(out: &mut [u8], row: usize, w: usize, u: &[u8], v: &[u8]) {
    for ((to, u), v) in out.chunks_mut(row).zip(u.chunks(w)).zip(v.chunks(w)) {
        for ((to, u), v) in to.as_chunks_mut::<2>().0.iter_mut().zip(u).zip(v) {
            *to = [*u, *v]
        }
    }
}
#[allow(dead_code)]
fn nv12(out: &mut [u8], row: usize, w: usize, [y, u, v]: [&[u8]; 3]) {
    let (a, b) = out.split_at_mut(y.len());
    a.copy_from_slice(y);
    weave(b, row, w / 2, u, v)
}
/// From lengths in front of every part to start codes.
#[allow(dead_code)]
fn annex_b(mut raw: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(raw.len() + 16);
    while !raw.is_empty() {
        let (n, rest) = raw.split_first_chunk::<4>()?;
        let part = rest.get(..u32::from_be_bytes(*n) as usize)?;
        out.extend([0, 0, 0, 1]);
        out.extend(part);
        raw = &rest[part.len()..];
    }
    Some(out)
}
#[test]
fn pieces_are_put_together_right() {
    let raw = [&[0, 0, 0, 2, 0x67, 9][..], &[0, 0, 0, 3, 0x65, 1, 2]].concat();
    let b = annex_b(&raw).unwrap();
    assert_eq!(b, [0, 0, 0, 1, 0x67, 9, 0, 0, 0, 1, 0x65, 1, 2]);
    assert!(has(&b, 5) && has(&b, 7) && !has(&b, 1));
    assert!(annex_b(&raw[..9]).is_none());
    let mut out = [0; 12];
    nv12(&mut out, 4, 4, [&[1; 8], &[2, 3], &[4, 5]]);
    assert_eq!(out, [1, 1, 1, 1, 1, 1, 1, 1, 2, 4, 3, 5]);
}
