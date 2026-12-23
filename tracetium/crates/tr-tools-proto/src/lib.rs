//! Allocation-free bridge protocol. See `docs/protocol.md` for the wire contract.
#![no_std]
#![forbid(unsafe_code)]

pub mod crc;
pub mod frame;
pub mod message;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    ShortBuffer,
    Truncated,
    Header,
    Length,
    Crc,
    Version,
    Kind,
    Opcode,
    Field,
    Trailing,
}
