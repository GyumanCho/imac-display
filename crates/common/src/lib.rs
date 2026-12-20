//! Shared code for the iMac extended-display sender (MacBook) and receiver (iMac).
//!
//! * [`proto`]  – wire messages and their binary encoding
//! * [`wire`]   – length-prefixed framing over any `Read`/`Write` (TCP)
//! * [`models`] – iMac 2012–2015 model table and stream planning

pub mod models;
pub mod proto;
pub mod wire;

/// Default TCP port the receiver listens on.
pub const DEFAULT_PORT: u16 = 47800;
/// Protocol version; bumped on any incompatible change.
pub const PROTOCOL_VERSION: u16 = 1;
