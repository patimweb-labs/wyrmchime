//! End-to-end encryption for Wyrmchime. The server orders and forwards, but
//! never holds a key. Groups follow MLS (RFC 9420) with X-Wing, a hybrid of
//! X25519 and ML-KEM-768. Nothing in here invents cryptography.
#![forbid(unsafe_code)]
pub mod media;
pub mod order;

#[cfg(feature = "engine")]
mod cert;
#[cfg(feature = "engine")]
mod engine;
#[cfg(feature = "engine")]
mod history;
#[cfg(feature = "engine")]
pub use cert::{safety_number, Cert};
#[cfg(feature = "engine")]
pub use engine::{Card, Engine, Event, FileRef, Payload, Picture, Sealer, Trust, Who, VOICE};
