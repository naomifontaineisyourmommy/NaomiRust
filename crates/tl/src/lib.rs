//! Telegram API types generated from `schema/api.tl` (and the MTProto service
//! layer from `schema/mtproto.tl`), plus the (de)serialization runtime.
//!
//! * [`Serializable`] writes boxed values (constructor id + fields) into a `Vec<u8>`.
//! * [`Deserializable`] reads from a [`Reader`] over a [`Bytes`] buffer; `bytes` fields
//!   are zero-copy slices of that buffer.
//! * [`RemoteCall`] is implemented by every RPC method and names its return type.

pub use bytes::Bytes;

mod runtime;
pub use runtime::*;

include!(concat!(env!("OUT_DIR"), "/api.rs"));

/// TL layer of `schema/api.tl`; sent in `invokeWithLayer`.
pub const LAYER: i32 = include!(concat!(env!("OUT_DIR"), "/layer.rs"));

/// A TL object stored with its `layer` (the cache's blobs): this layer's or an
/// older one, read with this layer's schema when every byte of it is
/// understood. A constructor keeps its id only while its layout stays readable
/// (a later layer that adds `flags.N?true` fields keeps the id; any other change
/// gives a new one). Changed constructors are kept in `schema/older.tl`, and those that
/// only got new optional fields are read by their old ids too; any other unknown id, or
/// bytes left over, reject the blob. Blobs
/// of a newer layer (an older build reading a newer cache) are never read.
pub fn from_stored<T: Deserializable>(layer: i32, bytes: &[u8]) -> Option<T> {
    if layer > LAYER {
        return None;
    }
    let bytes = Bytes::copy_from_slice(bytes);
    let mut reader = Reader::new(&bytes);
    let value = T::deserialize(&mut reader).ok()?;
    (reader.remaining() == 0).then_some(value)
}

/// MTProto service types (`schema/mtproto.tl`). Definitions with the polymorphic
/// `Object` type (`rpc_result`, `msg_container`, `gzip_packed`) are handled by hand
/// in the transport layer.
pub mod mtproto {
    include!(concat!(env!("OUT_DIR"), "/mtproto.rs"));
}

#[cfg(test)]
mod tests;
