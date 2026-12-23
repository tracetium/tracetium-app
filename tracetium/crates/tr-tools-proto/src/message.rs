//! Validated borrowed payloads. Field layouts are specified in `docs/protocol.md`.
use crate::{
    frame::{Frame, Kind, VERSION},
    Error,
};

pub const OPCODES: [u8; 14] = [
    1, 0x10, 0x11, 0x12, 0x13, 0x20, 0x21, 0x22, 0x23, 0x30, 0x31, 0x32, 0x33, 0x34,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    Ok = 0,
    InvalidRequest,
    Unsupported,
    Busy,
    Timeout,
    Nack,
    BusFault,
    CapacityExceeded,
    ArbitrationLost,
    NotReady,
    UnsupportedVersion,
    CrcError,
    StaleCursor,
}

impl TryFrom<u8> for Status {
    type Error = Error;
    fn try_from(value: u8) -> Result<Self, Error> {
        use Status::*;
        [
            Ok,
            InvalidRequest,
            Unsupported,
            Busy,
            Timeout,
            Nack,
            BusFault,
            CapacityExceeded,
            ArbitrationLost,
            NotReady,
            UnsupportedVersion,
            CrcError,
            StaleCursor,
        ]
        .get(usize::from(value))
        .copied()
        .ok_or(Error::Field)
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let b = self.bytes.get(..n).ok_or(Error::Truncated)?;
        self.bytes = &self.bytes[n..];
        Ok(b)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, Error> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, Error> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn range(&mut self, min: u8, max: u8) -> Result<u8, Error> {
        let v = self.u8()?;
        if (min..=max).contains(&v) {
            Ok(v)
        } else {
            Err(Error::Field)
        }
    }
    fn count(&mut self) -> Result<usize, Error> {
        let n = self.u16()?;
        if (1..=256).contains(&n) {
            Ok(usize::from(n))
        } else {
            Err(Error::Field)
        }
    }
    fn data(&mut self) -> Result<&'a [u8], Error> {
        let n = self.count()?;
        self.take(n)
    }
    fn timeout(&mut self) -> Result<(), Error> {
        if (1..=60000).contains(&self.u16()?) {
            Ok(())
        } else {
            Err(Error::Field)
        }
    }
    fn i2c(&mut self) -> Result<(), Error> {
        self.u8()?;
        self.range(8, 0x77)?;
        self.range(0, 1)?;
        self.timeout()
    }
    fn select(&mut self) -> Result<(), Error> {
        // Every selected operation performs reset first; false is noncanonical.
        self.range(1, 1)?;
        if self.range(0, 1)? == 1 {
            self.take(8)?;
        }
        Ok(())
    }
    fn finish(self) -> Result<(), Error> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(Error::Trailing)
        }
    }
}

/// Construction validates all structural fields. Execution/session checks
/// (bus count, cursor ownership, configuration) are separate firmware duties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message<'a> {
    frame: Frame<'a>,
}

impl<'a> Message<'a> {
    pub fn decode(frame: Frame<'a>) -> Result<Self, Error> {
        if frame.version != VERSION {
            return Err(Error::Version);
        }
        if frame.payload.len() > 512 {
            return Err(Error::Length);
        }
        let mut r = Reader {
            bytes: frame.payload,
        };
        let op = r.u8()?;
        if frame.kind == Kind::Error {
            if op != 0xff {
                return Err(Error::Opcode);
            }
            let status = Status::try_from(r.u8()?)?;
            let raw_opcode = r.u8()?;
            match status {
                Status::UnsupportedVersion => {
                    if raw_opcode != 0 {
                        return Err(Error::Field);
                    }
                    r.range(1, 1)?;
                }
                Status::InvalidRequest | Status::Unsupported => (),
                _ => return Err(Error::Field),
            }
        } else {
            if !OPCODES.contains(&op) {
                return Err(Error::Opcode);
            }
            if frame.kind == Kind::Request {
                request(op, &mut r)?;
            } else {
                let status = Status::try_from(r.u8()?)?;
                if status == Status::UnsupportedVersion
                    || (status == Status::StaleCursor && op != 0x21 && op != 0x34)
                    || (status == Status::Unsupported && op == 1)
                {
                    return Err(Error::Field);
                }
                if status == Status::Ok {
                    success(op, &mut r)?;
                } else if (0x10..=0x13).contains(&op) {
                    let phase = r.range(0, 3)?;
                    let index = r.u16()?;
                    if (phase == 0 || phase == 2) && index != 0xffff {
                        return Err(Error::Field);
                    }
                    if (phase == 1 || phase == 3) && index != 0xffff && index > 255 {
                        return Err(Error::Field);
                    }
                } else if status == Status::StaleCursor && (op == 0x21 || op == 0x34) {
                    r.u32()?; // oldest token; 0 means restart/empty
                }
            }
        }
        r.finish()?;
        Ok(Self { frame })
    }
    pub fn frame(self) -> Frame<'a> {
        self.frame
    }
    pub fn opcode(self) -> u8 {
        self.frame.payload[0]
    }
    pub fn status(self) -> Option<Status> {
        if self.frame.kind == Kind::Request {
            None
        } else {
            Status::try_from(self.frame.payload[1]).ok()
        }
    }
    pub fn encode_into(self, out: &mut [u8]) -> Result<usize, Error> {
        self.frame.encode_into(out)
    }

    /// Session-aware validation against HELLO bus counts. No bus operation
    /// is permitted before this check and the firmware's state/cursor checks.
    pub fn validate_bus(self, i2c_buses: u8, ow_buses: u8) -> Result<(), Error> {
        if self.frame.kind != Kind::Request {
            return Err(Error::Kind);
        }
        let p = self.frame.payload;
        let (bus, count) = match self.opcode() {
            0x10..=0x13 => (p[1], i2c_buses),
            0x20..=0x23 => (p[1], ow_buses),
            0x30 => (p[2], if p[1] == 1 { i2c_buses } else { ow_buses }),
            _ => return Ok(()),
        };
        if bus < count {
            Ok(())
        } else {
            Err(Error::Field)
        }
    }

    /// Validate the reply correlation and successful transfer sizes against
    /// the original request. A status error is never a successful transfer.
    pub fn validate_reply(self, reply: Message<'_>) -> Result<(), Error> {
        if self.frame.kind != Kind::Request || reply.frame.kind == Kind::Request {
            return Err(Error::Kind);
        }
        if self.frame.request_id != reply.frame.request_id {
            return Err(Error::Field);
        }
        if reply.frame.kind == Kind::Error {
            if reply.frame.payload[2] != self.opcode() {
                return Err(Error::Opcode);
            }
            if self.opcode() == 1 && reply.status() == Some(Status::Unsupported) {
                return Err(Error::Field);
            }
            return Ok(());
        }
        if self.opcode() != reply.opcode() {
            return Err(Error::Opcode);
        }
        if reply.status() != Some(Status::Ok) {
            return Ok(());
        }
        let mut q = Reader {
            bytes: &self.frame.payload[1..],
        };
        let mut a = Reader {
            bytes: &reply.frame.payload[2..],
        };
        match self.opcode() {
            0x10 => {
                q.u8()?;
                q.range(0, 1)?;
                q.timeout()?;
                let start = q.u8()?;
                let end = q.u8()?;
                a.u8()?;
                if a.bytes.iter().any(|&v| v < start || v > end) {
                    return Err(Error::Field);
                }
            }
            0x11..=0x13 => {
                q.i2c()?;
                let write_or_read = q.count()?;
                let expected = if self.opcode() == 0x13 {
                    q.count()?
                } else {
                    write_or_read
                };
                if a.count()? != expected {
                    return Err(Error::Length);
                }
            }
            0x22 | 0x23 => {
                q.u8()?;
                q.timeout()?;
                q.select()?;
                if q.count()? != a.count()? {
                    return Err(Error::Length);
                }
            }
            0x21 => {
                q.u8()?;
                q.timeout()?;
                q.u32()?;
                let max = q.u8()?;
                a.u32()?;
                if a.u8()? > max {
                    return Err(Error::Length);
                }
            }
            0x34 => {
                let max = q.u8()?;
                a.u32()?;
                if a.u8()? > max {
                    return Err(Error::Length);
                }
            }
            _ => (),
        }
        Ok(())
    }

    /// Checked fixed-width views of successful ROM or event lists.
    pub fn records(self) -> Result<core::slice::ChunksExact<'a, u8>, Error> {
        if self.frame.kind != Kind::Response || self.status() != Some(Status::Ok) {
            return Err(Error::Kind);
        }
        match self.opcode() {
            0x21 => Ok(self.frame.payload[7..].chunks_exact(8)),
            0x34 => Ok(self.frame.payload[7..].chunks_exact(24)),
            _ => Err(Error::Opcode),
        }
    }
}

fn request(op: u8, r: &mut Reader<'_>) -> Result<(), Error> {
    match op {
        1 => {
            r.range(1, 1)?;
        }
        0x10 => {
            r.u8()?;
            r.range(0, 1)?;
            r.timeout()?;
            let start = r.range(8, 0x77)?;
            if r.range(8, 0x77)? < start {
                return Err(Error::Field);
            }
        }
        0x11 => {
            r.i2c()?;
            r.count()?;
        }
        0x12 => {
            r.i2c()?;
            r.data()?;
        }
        0x13 => {
            r.i2c()?;
            let n = r.count()?;
            r.count()?;
            r.range(1, 1)?;
            r.take(n)?;
        }
        0x20 => {
            r.u8()?;
            r.timeout()?;
        }
        0x21 => {
            r.u8()?;
            r.timeout()?;
            r.u32()?;
            r.range(1, 32)?;
        }
        0x22 | 0x23 => {
            r.u8()?;
            r.timeout()?;
            r.select()?;
            if op == 0x22 {
                r.count()?;
            } else {
                r.data()?;
            }
        }
        0x30 => {
            let mode = r.range(1, 2)?;
            r.u8()?;
            if mode == 1 {
                r.range(8, 0x77)?;
            } else {
                r.take(8)?;
            }
            r.range(0, 1)?;
            r.data()?;
        }
        0x31..=0x33 => (),
        0x34 => {
            r.range(1, 16)?;
            r.u32()?;
        }
        _ => return Err(Error::Opcode),
    }
    Ok(())
}

fn success(op: u8, r: &mut Reader<'_>) -> Result<(), Error> {
    match op {
        1 => {
            r.range(1, 1)?;
            if r.u16()? != 512 {
                return Err(Error::Field);
            }
            r.u8()?;
            r.u8()?;
            r.take(32)?;
        }
        0x10 => {
            let n = usize::from(r.range(0, 112)?);
            let list = r.take(n)?;
            if list.iter().any(|&a| !(8..=0x77).contains(&a))
                || list.windows(2).any(|w| w[0] >= w[1])
            {
                return Err(Error::Field);
            }
        }
        0x11 | 0x13 | 0x22 => {
            r.data()?;
        }
        0x12 | 0x23 => {
            r.count()?;
        }
        0x20 => {
            r.range(0, 1)?;
        }
        0x21 => {
            r.u32()?;
            let n = usize::from(r.range(0, 32)?);
            r.take(n * 8)?;
        }
        0x30..=0x32 => (),
        0x33 => {
            let mode = r.range(0, 2)?;
            let active = r.range(0, 1)?;
            if mode == 0 && active == 1 {
                return Err(Error::Field);
            }
            if r.u16()? != 64 || r.u16()? > 64 {
                return Err(Error::Field);
            }
            r.u32()?;
            Status::try_from(r.u8()?)?;
        }
        0x34 => {
            r.u32()?;
            let n = usize::from(r.range(0, 16)?);
            for _ in 0..n {
                r.u32()?;
                r.u32()?;
                let mode = r.range(1, 2)?;
                let operation = r.u8()?;
                if !(if mode == 1 { 1..=4 } else { 0x10..=0x15 }).contains(&operation) {
                    return Err(Error::Field);
                }
                Status::try_from(r.u8()?)?;
                let sample_len = usize::from(r.range(0, 8)?);
                r.u16()?;
                let transferred = usize::from(r.u16()?);
                if sample_len > transferred || r.take(8)?[sample_len..].iter().any(|&v| v != 0) {
                    return Err(Error::Field);
                }
            }
        }
        _ => return Err(Error::Opcode),
    }
    Ok(())
}

/// Encode a validated v1 payload. Invalid input leaves the output untouched.
pub fn encode_into(
    kind: Kind,
    request_id: u16,
    payload: &[u8],
    out: &mut [u8],
) -> Result<usize, Error> {
    Message::decode(Frame {
        version: VERSION,
        kind,
        request_id,
        payload,
    })?
    .encode_into(out)
}

/// Form a generic error for a CRC-valid request. Unknown versions must not
/// have their payload interpreted. The caller supplies validation's error.
pub fn rejection(frame: Frame<'_>, error: Error, out: &mut [u8]) -> Result<usize, Error> {
    if frame.kind != Kind::Request {
        return Err(Error::Kind);
    }
    if frame.version != VERSION {
        return encode_into(Kind::Error, frame.request_id, &[0xff, 10, 0, 1], out);
    }
    let status = if error == Error::Opcode { 2 } else { 1 };
    encode_into(
        Kind::Error,
        frame.request_id,
        &[0xff, status, frame.payload.first().copied().unwrap_or(0)],
        out,
    )
}
