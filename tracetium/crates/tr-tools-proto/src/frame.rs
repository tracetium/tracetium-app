use crate::{crc::crc32, Error};

pub const VERSION: u8 = 1;
pub const MAX_PAYLOAD: usize = 512;
pub const MAX_FRAME: usize = MAX_PAYLOAD + 12;
/// Receive-idle gap after which transports must discard incomplete framing state.
pub const IDLE_RESET_MS: u32 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Request = 1,
    Response = 2,
    Error = 4,
}

impl TryFrom<u8> for Kind {
    type Error = Error;
    fn try_from(value: u8) -> Result<Self, Error> {
        match value {
            1 => Ok(Self::Request),
            2 => Ok(Self::Response),
            4 => Ok(Self::Error),
            _ => Err(Error::Kind),
        }
    }
}

/// CRC-valid envelope. An unknown version is exposed only so dispatch can
/// answer unsupported-version; never interpret its payload as a v1 message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame<'a> {
    pub version: u8,
    pub kind: Kind,
    pub request_id: u16,
    pub payload: &'a [u8],
}

impl Frame<'_> {
    pub fn encode_into(&self, out: &mut [u8]) -> Result<usize, Error> {
        let n = self.payload.len();
        if n > MAX_PAYLOAD {
            return Err(Error::Length);
        }
        let out = out.get_mut(..n + 12).ok_or(Error::ShortBuffer)?;
        out[..4].copy_from_slice(&[0x54, 0x42, self.version, self.kind as u8]);
        out[4..6].copy_from_slice(&self.request_id.to_le_bytes());
        out[6..8].copy_from_slice(&(n as u16).to_le_bytes());
        out[8..8 + n].copy_from_slice(self.payload);
        let crc = crc32(&out[2..8 + n]);
        out[8 + n..].copy_from_slice(&crc.to_le_bytes());
        Ok(out.len())
    }
}

pub fn decode(bytes: &[u8]) -> Result<Frame<'_>, Error> {
    if bytes.len() < 8 {
        return Err(Error::Truncated);
    }
    if bytes[..2] != [0x54, 0x42] {
        return Err(Error::Header);
    }
    let kind = Kind::try_from(bytes[3])?;
    let n = usize::from(u16::from_le_bytes([bytes[6], bytes[7]]));
    if n > MAX_PAYLOAD {
        return Err(Error::Length);
    }
    if bytes.len() < n + 12 {
        return Err(Error::Truncated);
    }
    if bytes.len() != n + 12 {
        return Err(Error::Trailing);
    }
    let mut checksum = [0; 4];
    checksum.copy_from_slice(&bytes[8 + n..]);
    if crc32(&bytes[2..8 + n]) != u32::from_le_bytes(checksum) {
        return Err(Error::Crc);
    }
    Ok(Frame {
        version: bytes[2],
        kind,
        request_id: u16::from_le_bytes([bytes[4], bytes[5]]),
        payload: &bytes[8..8 + n],
    })
}

/// Fixed storage, no allocation. Callback frames borrow storage only for the
/// callback duration. Valid outer frames consume payload magic atomically.
pub struct Decoder {
    bytes: [u8; MAX_FRAME],
    len: usize,
}

impl Default for Decoder {
    fn default() -> Self {
        Self {
            bytes: [0; MAX_FRAME],
            len: 0,
        }
    }
}

impl Decoder {
    /// Discard incomplete state after a receive-idle gap, including before post-gap input.
    /// The caller supplies monotonic milliseconds since the last received byte,
    /// saturating at u32::MAX. This does not reset handshake or bus-operation state.
    pub fn reset_after_idle(&mut self, elapsed_ms: u32) {
        if elapsed_ms >= IDLE_RESET_MS {
            self.reset();
        }
    }

    fn discard(&mut self, n: usize) {
        self.bytes.copy_within(n..self.len, 0);
        self.len -= n;
    }

    pub fn feed(&mut self, input: &[u8], mut receive: impl FnMut(Frame<'_>)) {
        for &byte in input {
            // The previous iteration always consumes a complete candidate.
            self.bytes[self.len] = byte;
            self.len += 1;
            loop {
                if self.len == 0 {
                    break;
                }
                if self.bytes[0] != 0x54 {
                    self.discard(1);
                    continue;
                }
                if self.len < 2 {
                    break;
                }
                if self.bytes[1] != 0x42 {
                    self.discard(1);
                    continue;
                }
                if self.len < 8 {
                    break;
                }
                let n = usize::from(u16::from_le_bytes([self.bytes[6], self.bytes[7]]));
                if n > MAX_PAYLOAD || Kind::try_from(self.bytes[3]).is_err() {
                    self.discard(1);
                    continue;
                }
                if self.len < n + 12 {
                    break;
                }
                if let Ok(frame) = decode(&self.bytes[..n + 12]) {
                    receive(frame);
                    self.discard(n + 12);
                } else {
                    self.discard(1);
                }
            }
        }
    }

    /// Call on transport disconnect; incomplete candidates never cross sessions.
    pub fn reset(&mut self) {
        self.len = 0;
    }
}
