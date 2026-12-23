use tr_tools_proto::{
    crc::{crc32, crc8},
    frame::{self, Decoder, Frame, Kind, MAX_FRAME},
    message::{self, Message, Status},
    Error,
};

// Literal full frames: independently generated with Python zlib.crc32.
const GOLDEN: &[&[u8]] = &[
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x02, 0x00, 0x01, 0x01, 0x46, 0x9c, 0x21, 0x4e,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x07, 0x00, 0x10, 0x00, 0x00, 0x64, 0x00, 0x08, 0x77,
        0xe7, 0x45, 0xec, 0x43,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x08, 0x00, 0x11, 0x00, 0x08, 0x01, 0x64, 0x00, 0x01,
        0x00, 0xcc, 0xba, 0x3d, 0xaf,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x09, 0x00, 0x12, 0x00, 0x08, 0x00, 0x64, 0x00, 0x01,
        0x00, 0xab, 0x6c, 0x16, 0x24, 0x32,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x0c, 0x00, 0x13, 0x00, 0x08, 0x00, 0x64, 0x00, 0x01,
        0x00, 0x01, 0x00, 0x01, 0xab, 0x20, 0x2a, 0xd8, 0xfb,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x04, 0x00, 0x20, 0x00, 0x64, 0x00, 0xe0, 0x84, 0xc7,
        0xd0,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x09, 0x00, 0x21, 0x00, 0x64, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x01, 0xa6, 0x3d, 0xfd, 0x32,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x08, 0x00, 0x22, 0x00, 0x64, 0x00, 0x01, 0x00, 0x01,
        0x00, 0xf2, 0x0f, 0xd1, 0xea,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x11, 0x00, 0x23, 0x00, 0x64, 0x00, 0x01, 0x01, 0x01,
        0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x01, 0x00, 0xab, 0xe0, 0x36, 0x41, 0xe6,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x08, 0x00, 0x30, 0x01, 0x00, 0x08, 0x00, 0x01, 0x00,
        0xab, 0xee, 0x72, 0x4c, 0x30,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x01, 0x00, 0x31, 0x30, 0xec, 0xea, 0x0e,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x01, 0x00, 0x32, 0x8a, 0xbd, 0xe3, 0x97,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x01, 0x00, 0x33, 0x1c, 0x8d, 0xe4, 0xe0,
    ],
    &[
        0x54, 0x42, 0x01, 0x01, 0x34, 0x12, 0x06, 0x00, 0x34, 0x01, 0x00, 0x00, 0x00, 0x00, 0xf9,
        0x78, 0x34, 0xa6,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x27, 0x00, 0x01, 0x00, 0x01, 0x00, 0x02, 0x01, 0x01,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xf9, 0x7f, 0x23, 0x67,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x05, 0x00, 0x10, 0x00, 0x02, 0x08, 0x77, 0x45, 0x1b,
        0x5b, 0xd4,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x05, 0x00, 0x11, 0x00, 0x01, 0x00, 0xab, 0x5b, 0x98,
        0xc1, 0xac,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x04, 0x00, 0x12, 0x00, 0x01, 0x00, 0xed, 0x17, 0xe2,
        0xab,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x05, 0x00, 0x13, 0x00, 0x01, 0x00, 0xab, 0x3b, 0xcb,
        0x01, 0xd6,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x03, 0x00, 0x20, 0x00, 0x01, 0xe7, 0x29, 0x8f, 0xa9,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x0f, 0x00, 0x21, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
        0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0xb2, 0xd2, 0xe6, 0x59,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x05, 0x00, 0x22, 0x00, 0x01, 0x00, 0xab, 0x0d, 0x5a,
        0x40, 0x4a,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x04, 0x00, 0x23, 0x00, 0x01, 0x00, 0x29, 0x88, 0x75,
        0xe3,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x30, 0x00, 0xff, 0xb1, 0x93, 0xce,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x31, 0x00, 0xbe, 0x80, 0x88, 0xd7,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x32, 0x00, 0x7d, 0xd3, 0xa5, 0xfc,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x0d, 0x00, 0x33, 0x00, 0x01, 0x01, 0x40, 0x00, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xa1, 0xfa, 0x57, 0x33,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x1f, 0x00, 0x34, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
        0x01, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x00, 0x00, 0x01, 0x02, 0x00, 0x01, 0x00, 0x00, 0x01,
        0x00, 0xab, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x51, 0x9d, 0x2f, 0x36,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x20, 0x01, 0x38, 0x93, 0x56, 0xf3,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x20, 0x02, 0x82, 0xc2, 0x5f, 0x6a,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x20, 0x03, 0x14, 0xf2, 0x58, 0x1d,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x20, 0x04, 0xb7, 0x67, 0x3c, 0x83,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x20, 0x05, 0x21, 0x57, 0x3b, 0xf4,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x20, 0x06, 0x9b, 0x06, 0x32, 0x6d,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x20, 0x07, 0x0d, 0x36, 0x35, 0x1a,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x20, 0x08, 0x9c, 0x2b, 0x8a, 0x8a,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x20, 0x09, 0x0a, 0x1b, 0x8d, 0xfd,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x06, 0x00, 0x21, 0x0c, 0x01, 0x00, 0x00, 0x00, 0x04,
        0x2e, 0xe1, 0x2c,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x20, 0x0b, 0x26, 0x7a, 0x83, 0x13,
    ],
    &[
        0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x06, 0x00, 0x34, 0x0c, 0x01, 0x00, 0x00, 0x00, 0x2c,
        0xbd, 0xfa, 0x7f,
    ],
    &[
        0x54, 0x42, 0x01, 0x04, 0x34, 0x12, 0x03, 0x00, 0xff, 0x02, 0x7e, 0x42, 0x5c, 0xb9, 0x1b,
    ],
    &[
        0x54, 0x42, 0x01, 0x04, 0x34, 0x12, 0x03, 0x00, 0xff, 0x01, 0x11, 0x48, 0x73, 0x99, 0xed,
    ],
    &[
        0x54, 0x42, 0x01, 0x04, 0x34, 0x12, 0x04, 0x00, 0xff, 0x0a, 0x00, 0x01, 0x83, 0x73, 0x66,
        0x9f,
    ],
];

fn envelope(kind: Kind, payload: &[u8]) -> Frame<'_> {
    Frame {
        version: 1,
        kind,
        request_id: 0x1234,
        payload,
    }
}
fn msg(kind: Kind, payload: &[u8]) -> Message<'_> {
    Message::decode(envelope(kind, payload)).unwrap()
}

#[test]
fn published_crc_vectors() {
    assert_eq!(crc32(b"123456789"), 0xcbf43926);
    assert_eq!(crc8(b"123456789"), 0xa1);
    assert_eq!(crc32(b""), 0);
    assert_eq!(crc8(b""), 0);
}

#[test]
fn every_opcode_and_status_has_an_independent_literal_frame() {
    for raw in GOLDEN {
        let f = frame::decode(raw).unwrap();
        assert_eq!(f.request_id, 0x1234);
        let m = Message::decode(f).unwrap();
        let mut out = [0; MAX_FRAME];
        let n = m.encode_into(&mut out).unwrap();
        assert_eq!(&out[..n], *raw);
        for size in 0..n {
            assert_eq!(m.encode_into(&mut out[..size]), Err(Error::ShortBuffer));
        }
        for end in 0..raw.len() {
            assert!(frame::decode(&raw[..end]).is_err());
        }
        let mut extra = raw.to_vec();
        extra.push(0);
        assert_eq!(frame::decode(&extra), Err(Error::Trailing));
        for bit in 0..raw.len() * 8 {
            let mut broken = raw.to_vec();
            broken[bit / 8] ^= 1 << (bit % 8);
            assert!(frame::decode(&broken).is_err());
        }
    }
}

#[test]
fn every_split_and_bytewise_stream_with_concatenation() {
    for raw in GOLDEN {
        for split in 0..=raw.len() {
            let mut decoder = Decoder::default();
            let mut received = Vec::new();
            decoder.feed(&raw[..split], |f| received.push(f.payload.to_vec()));
            decoder.feed(&raw[split..], |f| received.push(f.payload.to_vec()));
            assert_eq!(received, vec![frame::decode(raw).unwrap().payload]);
        }
    }
    let stream: Vec<u8> = GOLDEN.iter().flat_map(|x| x.iter().copied()).collect();
    for chunk in 1..=MAX_FRAME {
        let mut decoder = Decoder::default();
        let mut received = Vec::new();
        for part in stream.chunks(chunk) {
            decoder.feed(part, |f| received.push(f.payload.to_vec()));
        }
        assert_eq!(received.len(), GOLDEN.len());
    }
}

#[test]
fn noise_bad_crc_oversize_and_payload_magic_recover() {
    let good = GOLDEN[0];
    let mut bad = good.to_vec();
    *bad.last_mut().unwrap() ^= 1;
    let mut stream = vec![0, 0x54, 0x54, 0, 0x54, 0x42, 1, 1, 0, 0, 0xff, 0xff];
    stream.extend(bad);
    stream.extend(good);
    let mut decoder = Decoder::default();
    let mut count = 0;
    decoder.feed(&stream, |_| count += 1);
    assert_eq!(count, 1);
    // A valid nested-looking frame inside payload is consumed atomically.
    let mut payload = vec![0x12, 0, 8, 0, 1, 0, good.len() as u8, 0];
    payload.extend(good);
    let mut out = [0; MAX_FRAME];
    let n = message::encode_into(Kind::Request, 2, &payload, &mut out).unwrap();
    decoder.feed(&out[..n], |f| {
        assert_eq!(f.request_id, 2);
        count += 1;
    });
    assert_eq!(count, 2);
    // Recovery when a complete corrupt outer candidate contains a valid frame.
    let mut corrupt = vec![0x54, 0x42, 1, 1, 0, 0, good.len() as u8, 0];
    corrupt.extend(good);
    corrupt.extend([0; 4]);
    decoder.feed(&corrupt, |_| count += 1);
    assert_eq!(count, 3);
    decoder.feed(&good[..5], |_| panic!("partial"));
    decoder.reset();
    decoder.feed(good, |_| count += 1);
    assert_eq!(count, 4);
}

#[test]
fn all_scalar_count_enum_and_trailing_constraints() {
    for raw in GOLDEN {
        let f = frame::decode(raw).unwrap();
        let mut extra = f.payload.to_vec();
        extra.push(0);
        assert!(Message::decode(envelope(f.kind, &extra)).is_err());
        for end in 0..f.payload.len() {
            assert!(Message::decode(envelope(f.kind, &f.payload[..end])).is_err());
        }
    }
    for p in [
        vec![1, 2],
        vec![0x20, 0, 0, 0],
        vec![0x20, 0, 0x61, 0xea],
        vec![0x11, 0, 7, 0, 1, 0, 1, 0],
        vec![0x11, 0, 0x78, 0, 1, 0, 1, 0],
        vec![0x11, 0, 8, 2, 1, 0, 1, 0],
        vec![0x11, 0, 8, 0, 1, 0, 0, 0],
        vec![0x11, 0, 8, 0, 1, 0, 1, 1],
        vec![0x13, 0, 8, 0, 1, 0, 1, 0, 1, 0, 0, 5],
        vec![0x21, 0, 1, 0, 0, 0, 0, 0, 33],
        vec![0x22, 0, 1, 0, 0, 0, 1, 0],
        vec![0x22, 0, 1, 0, 1, 2, 1, 0],
        vec![0x30, 1, 0, 8, 2, 1, 0, 5],
        vec![0x34, 17, 0, 0, 0, 0],
        vec![0x10, 0, 0, 1, 0, 10, 8],
    ] {
        assert!(
            Message::decode(envelope(Kind::Request, &p)).is_err(),
            "{p:?}"
        );
    }
    for p in [
        vec![0x20, 0, 2],
        vec![0x20, 13],
        vec![0x10, 0, 2, 8, 8],
        vec![0x10, 0, 2, 9, 8],
        vec![0x11, 5, 0, 0, 0],
        vec![0x11, 5, 4, 255, 255],
        vec![0x33, 0, 0, 1, 64, 0, 0, 0, 0, 0, 0, 0, 0],
        vec![0x21, 0, 0, 0, 0, 0, 33],
    ] {
        assert!(
            Message::decode(envelope(Kind::Response, &p)).is_err(),
            "{p:?}"
        );
    }
    assert_eq!(Kind::try_from(3), Err(Error::Kind));
    assert_eq!(
        Message::decode(envelope(Kind::Request, &[0x7e])),
        Err(Error::Opcode)
    );
    let mut out = [0x55; MAX_FRAME];
    assert!(message::encode_into(Kind::Request, 0, &[1, 2], &mut out).is_err());
    assert!(out.iter().all(|&b| b == 0x55));
}

#[test]
fn generic_error_and_version_rules_never_execute_bad_payload() {
    let mut out = [0; MAX_FRAME];
    for (version, payload, error, expected) in [
        (1, &[0x7e][..], Error::Opcode, &[255, 2, 0x7e][..]),
        (1, &[0x11][..], Error::Truncated, &[255, 1, 0x11][..]),
        (1, &[][..], Error::Truncated, &[255, 1, 0][..]),
        (2, &[0xde, 0xad][..], Error::Version, &[255, 10, 0, 1][..]),
    ] {
        let f = Frame {
            version,
            ..envelope(Kind::Request, payload)
        };
        assert!(Message::decode(f).is_err());
        let n = message::rejection(f, error, &mut out).unwrap();
        let reply = frame::decode(&out[..n]).unwrap();
        assert_eq!(reply.payload, expected);
        assert_eq!(reply.version, 1);
        assert_eq!(reply.request_id, 0x1234);
        assert!(Message::decode(reply).is_ok());
    }
}

#[test]
fn capacity_boundaries_lists_and_reply_correlation() {
    for size in [1usize, 256] {
        let mut p = vec![0x12, 0, 8, 0, 1, 0];
        p.extend((size as u16).to_le_bytes());
        p.extend(vec![0x54; size]);
        let q = msg(Kind::Request, &p);
        assert!(q.validate_bus(1, 1).is_ok());
        assert!(q.validate_bus(0, 1).is_err());
        let a = [0x12, 0, size as u8, (size >> 8) as u8];
        assert!(q.validate_reply(msg(Kind::Response, &a)).is_ok());
        assert!(q
            .validate_reply(msg(Kind::Response, &[0x12, 0, 2, 0]))
            .is_err());
        assert!(q
            .validate_reply(msg(Kind::Response, &[0x12, 5, 1, 0, 0]))
            .is_ok());
    }
    let q = msg(Kind::Request, &[0x11, 0, 8, 0, 1, 0, 1, 0]);
    let a = msg(Kind::Response, &[0x11, 0, 1, 0, 5]);
    assert!(q.validate_reply(a).is_ok());
    assert!(q
        .validate_reply(msg(Kind::Response, &[0x12, 0, 1, 0]))
        .is_err());
    assert!(q
        .validate_reply(
            Message::decode(Frame {
                request_id: 0,
                ..a.frame()
            })
            .unwrap()
        )
        .is_err());
    for (op, width, max) in [(0x21, 8, 32), (0x34, 24, 16)] {
        let mut p = vec![op, 0, 0, 0, 0, 0, max];
        for _ in 0..max {
            if op == 0x21 {
                p.extend([1; 8]);
            } else {
                p.extend([
                    1, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ]);
            }
        }
        let m = msg(Kind::Response, &p);
        assert_eq!(m.records().unwrap().count(), max as usize);
        assert!(m.records().unwrap().all(|r| r.len() == width));
        let mut out = [0; MAX_FRAME];
        assert!(m.encode_into(&mut out).unwrap() <= MAX_FRAME);
    }
    let mut out = [0; MAX_FRAME];
    let p = [0; 512];
    let n = envelope(Kind::Request, &p).encode_into(&mut out).unwrap();
    assert_eq!(n, MAX_FRAME);
    assert!(envelope(Kind::Request, &[0; 513])
        .encode_into(&mut out)
        .is_err());
}

#[test]
fn seeded_arbitrary_streams_and_payloads_are_bounded_and_deterministic() {
    let mut seed = 0x8baf_93e1u32;
    let mut bytes = vec![0; 120_000];
    for b in &mut bytes {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        *b = seed as u8;
    }
    bytes.extend(GOLDEN[0]);
    let mut d = Decoder::default();
    let mut first = Vec::new();
    d.feed(&bytes, |f| first.push(f.payload.to_vec()));
    let mut d = Decoder::default();
    let mut second = Vec::new();
    for chunk in bytes.chunks(13) {
        d.feed(chunk, |f| second.push(f.payload.to_vec()));
    }
    assert_eq!(first, second);
    assert_eq!(first.last().unwrap(), &[1, 1]);
    for chunk in bytes.chunks(512) {
        for kind in [Kind::Request, Kind::Response, Kind::Error] {
            let a = Message::decode(envelope(kind, chunk));
            let b = Message::decode(envelope(kind, chunk));
            assert_eq!(a, b);
        }
    }
}

// A host-only specification model, not production firmware. It consumes only
// validated messages; tests distinguish representation from bus/session policy.
#[derive(Default)]
struct DeviceModel {
    ready: bool,
    active: bool,
    configured: bool,
    pointer: usize,
    image: [u8; 4],
    generation: u32,
    bus_actions: usize,
}
impl DeviceModel {
    fn dispatch(&mut self, f: Frame<'_>) -> Result<Status, Error> {
        let m = Message::decode(f)?;
        if f.kind != Kind::Request {
            return Err(Error::Kind);
        }
        if m.opcode() == 1 {
            self.ready = true;
            self.active = false;
            self.configured = false;
            self.generation = self.generation.wrapping_add(1);
            return Ok(Status::Ok);
        }
        if !self.ready {
            return Ok(Status::NotReady);
        }
        m.validate_bus(1, 1)?;
        match m.opcode() {
            0x30 => {
                if self.active {
                    return Ok(Status::Busy);
                }
                self.configured = true;
                self.pointer = 0;
                self.generation = self.generation.wrapping_add(1);
            }
            0x31 => {
                if !self.configured {
                    return Ok(Status::NotReady);
                }
                self.active = true;
                self.pointer = 0;
                self.generation = self.generation.wrapping_add(1);
            }
            0x32 => self.active = false,
            0x10..=0x23 => {
                if self.active {
                    return Ok(Status::Busy);
                }
                self.bus_actions += 1;
            }
            _ => (),
        }
        Ok(Status::Ok)
    }
    fn cursor_valid(&self, token: u32) -> bool {
        token == self.generation
    }
    fn pointer_write(&mut self, bytes: &[u8], read_only: bool) -> Status {
        if bytes.is_empty() {
            return Status::InvalidRequest;
        }
        if bytes[0] as usize >= self.image.len() || (read_only && bytes.len() > 1) {
            return Status::Nack;
        }
        self.pointer = bytes[0] as usize;
        for &b in &bytes[1..] {
            self.image[self.pointer] = b;
            self.pointer = (self.pointer + 1) % self.image.len();
        }
        Status::Ok
    }
    fn memory_write(
        &mut self,
        rom: &[u8; 8],
        expected_rom: &[u8; 8],
        offset: usize,
        bytes: &[u8],
    ) -> Status {
        if rom != expected_rom {
            return Status::Nack;
        }
        if offset
            .checked_add(bytes.len())
            .is_none_or(|end| end > self.image.len())
        {
            return Status::Unsupported;
        }
        self.image[offset..offset + bytes.len()].copy_from_slice(bytes);
        Status::Ok
    }
}

#[test]
fn handshake_invalid_requests_busy_bus_and_cursor_invalidation_model() {
    let mut device = DeviceModel::default();
    let read = envelope(Kind::Request, &[0x11, 0, 8, 0, 1, 0, 1, 0]);
    assert_eq!(device.dispatch(read), Ok(Status::NotReady));
    assert_eq!(device.bus_actions, 0);
    assert!(device.dispatch(envelope(Kind::Request, &[0x11])).is_err());
    assert!(device.dispatch(Frame { version: 2, ..read }).is_err());
    assert_eq!(device.bus_actions, 0);
    assert_eq!(
        device.dispatch(envelope(Kind::Request, &[1, 1])),
        Ok(Status::Ok)
    );
    assert_eq!(device.dispatch(read), Ok(Status::Ok));
    assert_eq!(device.bus_actions, 1);
    assert_eq!(
        device.dispatch(envelope(Kind::Request, &[0x31])),
        Ok(Status::NotReady)
    );
    let token = device.generation;
    assert_eq!(
        device.dispatch(envelope(Kind::Request, &[0x30, 1, 0, 8, 0, 1, 0, 5])),
        Ok(Status::Ok)
    );
    assert!(!device.cursor_valid(token));
    let token = device.generation;
    assert_eq!(
        device.dispatch(envelope(Kind::Request, &[0x31])),
        Ok(Status::Ok)
    );
    assert!(!device.cursor_valid(token));
    assert_eq!(device.dispatch(read), Ok(Status::Busy));
    assert_eq!(device.bus_actions, 1);
    for _ in 0..2 {
        assert_eq!(
            device.dispatch(envelope(Kind::Request, &[0x32])),
            Ok(Status::Ok)
        );
    }
    assert_eq!(device.dispatch(read), Ok(Status::Ok));
    let token = device.generation;
    device.dispatch(envelope(Kind::Request, &[1, 1])).unwrap();
    assert!(!device.cursor_valid(token));
    assert!(!device.configured);
    // Mandatory repeated START rejected before dispatch if false.
    assert!(device
        .dispatch(envelope(
            Kind::Request,
            &[0x13, 0, 8, 0, 1, 0, 1, 0, 1, 0, 0, 7]
        ))
        .is_err());
}

#[test]
fn emulator_pointer_read_only_rom_selection_and_physical_crc_model() {
    let mut d = DeviceModel::default();
    assert_eq!(d.pointer_write(&[3, 10, 11], false), Status::Ok);
    assert_eq!(d.image, [11, 0, 0, 10]);
    assert_eq!(d.pointer, 1);
    let before = d.image;
    assert_eq!(d.pointer_write(&[4, 99], false), Status::Nack);
    assert_eq!(d.image, before);
    assert_eq!(d.pointer_write(&[0, 99], true), Status::Nack);
    assert_eq!(d.image, before);
    assert_eq!(d.pointer_write(&[2], true), Status::Ok);
    assert_eq!(d.pointer, 2);
    let mut rom = [0x28, 1, 2, 3, 4, 5, 6, 0];
    rom[7] = crc8(&rom[..7]);
    assert_eq!(crc8(&rom), 0);
    let mut bad_rom = rom;
    bad_rom[7] ^= 1;
    assert_ne!(crc8(&bad_rom), 0);
    // Physical SEARCH must return crc-error, not a partial successful list.
    let search_status = if crc8(&bad_rom) == 0 {
        Status::Ok
    } else {
        Status::CrcError
    };
    assert_eq!(search_status, Status::CrcError);
    assert_eq!(d.memory_write(&bad_rom, &rom, 0, &[7]), Status::Nack);
    assert_eq!(d.memory_write(&rom, &rom, 3, &[7, 8]), Status::Unsupported);
    assert_eq!(d.image, before);
    assert_eq!(d.memory_write(&rom, &rom, 1, &[7, 8]), Status::Ok);
    assert_eq!(rom[0], 0x28);
}

#[test]
fn event_ring_overflow_timestamp_wrap_and_stale_cursor_model() {
    use std::collections::VecDeque;
    let mut ring = VecDeque::new();
    let mut dropped = 0u32;
    let mut sequence = u32::MAX;
    let epoch = u32::MAX - 5;
    for tick in 0u32..65 {
        if ring.len() == 64 {
            ring.pop_front();
            dropped = dropped.wrapping_add(1);
        }
        ring.push_back((tick + 1, sequence, epoch.wrapping_add(tick)));
        sequence = sequence.wrapping_add(1);
    }
    assert_eq!(ring.len(), 64);
    assert_eq!(dropped, 1);
    assert_eq!(ring.front().unwrap().1, 0);
    assert_eq!(ring.back().unwrap().2, 58);
    let old_token = 1;
    assert!(!ring.iter().any(|e| e.0 == old_token));
    let oldest = ring.front().unwrap().0;
    let payload = [0x34, Status::StaleCursor as u8, oldest as u8, 0, 0, 0];
    let response = msg(Kind::Response, &payload);
    assert_eq!(response.status(), Some(Status::StaleCursor));
    assert!(response.records().is_err());
    let p = frame::decode(GOLDEN[27]).unwrap().payload; // successful one-record POLL
    assert_eq!(p[0], 0x34);
    for (index, value) in [(15, 3), (16, 0x15), (18, 9), (21, 0), (30, 1)] {
        let mut invalid = p.to_vec();
        invalid[index] = value;
        assert!(
            Message::decode(envelope(Kind::Response, &invalid)).is_err(),
            "index {index}"
        );
    }
}

#[test]
fn forbidden_status_golden_frames_remain_negative_vectors() {
    for raw in [
        &[
            0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x20, 0x0a, 0xb0, 0x4a, 0x84, 0x64,
        ][..],
        &[
            0x54, 0x42, 0x01, 0x02, 0x34, 0x12, 0x02, 0x00, 0x20, 0x0c, 0x85, 0xef, 0xe7, 0x8d,
        ][..],
    ] {
        assert_eq!(
            Message::decode(frame::decode(raw).unwrap()),
            Err(Error::Field)
        );
    }
}

#[test]
fn unsupported_version_errors_have_one_canonical_layout() {
    assert!(Message::decode(envelope(Kind::Error, &[255, 10, 0, 1])).is_ok());
    for raw in 1..=255 {
        assert_eq!(
            Message::decode(envelope(Kind::Error, &[255, 10, raw, 1])),
            Err(Error::Field)
        );
    }
    for p in [&[255, 10, 0][..], &[255, 10, 0, 2], &[255, 10, 0, 1, 0]] {
        assert!(Message::decode(envelope(Kind::Error, p)).is_err());
    }
}

#[test]
fn response_status_matrix_preserves_only_permitted_envelopes() {
    for op in message::OPCODES {
        for status in 1..=12 {
            let mut p = vec![op, status];
            if (0x10..=0x13).contains(&op) {
                p.extend([0, 255, 255]);
            } else if status == 12 && (op == 0x21 || op == 0x34) {
                p.extend([0x78, 0x56, 0x34, 0x12]);
            }
            let allowed = status != 10
                && (status != 12 || op == 0x21 || op == 0x34)
                && (status != 2 || op != 1);
            assert_eq!(
                Message::decode(envelope(Kind::Response, &p)).is_ok(),
                allowed,
                "{p:?}"
            );
        }
    }
    // I2C non-success envelopes still require a canonical phase/index pair.
    for op in 0x10..=0x13 {
        for phase in 0..=4 {
            for index in [0u16, 255, 256, 65535] {
                let [lo, hi] = index.to_le_bytes();
                let allowed = match phase {
                    0 | 2 => index == 65535,
                    1 | 3 => index <= 255 || index == 65535,
                    _ => false,
                };
                assert_eq!(
                    Message::decode(envelope(Kind::Response, &[op, 5, phase, lo, hi])).is_ok(),
                    allowed
                );
            }
        }
    }
    let hello = msg(Kind::Request, &[1, 1]);
    assert!(Message::decode(envelope(Kind::Response, &[1, 2])).is_err());
    assert_eq!(
        hello.validate_reply(msg(Kind::Error, &[255, 2, 1])),
        Err(Error::Field)
    );
    assert!(hello.validate_reply(msg(Kind::Error, &[255, 1, 1])).is_ok());
    assert!(hello.validate_reply(msg(Kind::Response, &[1, 1])).is_ok());
    assert!(hello
        .validate_reply(msg(Kind::Error, &[255, 1, 0x20]))
        .is_err());
    let other_id = Message::decode(Frame {
        request_id: 7,
        ..envelope(Kind::Error, &[255, 1, 1])
    })
    .unwrap();
    assert!(hello.validate_reply(other_id).is_err());
    for op in [0x21, 0x34] {
        assert!(Message::decode(envelope(Kind::Response, &[op, 12, 0, 0, 0, 0])).is_ok());
        assert!(Message::decode(envelope(Kind::Response, &[op, 12])).is_err());
    }
    for status in 0..=12 {
        let p = [0x33, 0, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0, status];
        assert!(Message::decode(envelope(Kind::Response, &p)).is_ok());
        let mut event = frame::decode(GOLDEN[27]).unwrap().payload.to_vec();
        event[17] = status;
        assert!(Message::decode(envelope(Kind::Response, &event)).is_ok());
    }
}

#[test]
fn future_versions_keep_the_frozen_envelope_and_echo_rejection_id() {
    for version in [2, 255] {
        let mut raw = [0; MAX_FRAME];
        let n = Frame {
            version,
            request_id: 7,
            ..envelope(Kind::Request, &[0xde, 0xad])
        }
        .encode_into(&mut raw)
        .unwrap();
        let mut decoder = Decoder::default();
        let mut count = 0;
        decoder.feed(&raw[..n], |f| {
            count += 1;
            assert_eq!(Message::decode(f), Err(Error::Version));
            let mut out = [0; MAX_FRAME];
            let n = message::rejection(f, Error::Version, &mut out).unwrap();
            let reply = frame::decode(&out[..n]).unwrap();
            assert_eq!(
                (reply.version, reply.request_id, reply.payload),
                (1, 7, &[255, 10, 0, 1][..])
            );
        });
        assert_eq!(count, 1);
        for (kind, len, error) in [(3, 0u16, Error::Kind), (1, 513, Error::Length)] {
            let [lo, hi] = len.to_le_bytes();
            let mut invalid = vec![0x54, 0x42, version, kind, 7, 0, lo, hi];
            invalid.extend(vec![0; usize::from(len)]);
            invalid.extend(crc32(&invalid[2..]).to_le_bytes());
            assert_eq!(frame::decode(&invalid), Err(error));
            decoder.feed(&invalid, |_| panic!("invalid future envelope delivered"));
            decoder.feed(GOLDEN[0], |_| count += 1);
        }
        assert_eq!(count, 3);
    }
}

#[test]
fn scan_bounds_are_inclusive_ordered_and_correlated() {
    for (start, end, valid) in [
        (8, 0x77, true),
        (8, 8, true),
        (0x77, 0x77, true),
        (7, 8, false),
        (8, 0x78, false),
        (9, 8, false),
    ] {
        let p = [0x10, 0, 0, 1, 0, start, end];
        let request = Message::decode(envelope(Kind::Request, &p));
        assert_eq!(request.is_ok(), valid);
        if let Ok(request) = request {
            assert!(request
                .validate_reply(msg(Kind::Response, &[0x10, 0, 1, start]))
                .is_ok());
            assert!(request
                .validate_reply(msg(Kind::Response, &[0x10, 0, 0]))
                .is_ok());
            if start == end {
                let outside = if start == 8 { 9 } else { 8 };
                assert!(request
                    .validate_reply(msg(Kind::Response, &[0x10, 0, 1, outside]))
                    .is_err());
            }
        }
    }
    for p in [&[0x10, 0, 2, 8, 8][..], &[0x10, 0, 2, 0x77, 8]] {
        assert!(Message::decode(envelope(Kind::Response, p)).is_err());
    }
}

#[test]
fn idle_reset_recovers_hidden_hello_at_threshold_and_after_saturation() {
    assert_eq!(frame::IDLE_RESET_MS, 1000);
    for idle in [1000, 1001, u32::MAX] {
        let mut decoder = Decoder::default();
        decoder.feed(&[0x54, 0x42, 1, 1, 0, 0, 0, 2], |_| panic!("partial noise"));
        decoder.feed(GOLDEN[0], |_| panic!("HELLO buried in noise"));
        decoder.reset_after_idle(999);
        decoder.reset_after_idle(idle);
        decoder.reset_after_idle(idle);
        let mut ids = Vec::new();
        decoder.feed(GOLDEN[0], |f| ids.push(f.request_id));
        assert_eq!(ids, [0x1234]);
        decoder.feed(&GOLDEN[0][..5], |_| panic!("partial HELLO"));
        decoder.reset();
        decoder.reset();
        decoder.feed(GOLDEN[0], |f| ids.push(f.request_id));
        assert_eq!(ids, [0x1234, 0x1234]);
    }
    for idle in [0, 999] {
        for split in 1..GOLDEN[0].len() {
            let mut decoder = Decoder::default();
            let mut count = 0;
            decoder.feed(&GOLDEN[0][..split], |_| panic!("partial HELLO"));
            decoder.reset_after_idle(idle);
            decoder.feed(&GOLDEN[0][split..], |_| count += 1);
            assert_eq!(count, 1);
        }
    }
}

#[test]
fn mandatory_silence_prevents_late_write_delivery_after_noise() {
    let mut write = [0; MAX_FRAME];
    let n = message::encode_into(
        Kind::Request,
        7,
        &[0x12, 0, 8, 0, 100, 0, 1, 0, 0xab],
        &mut write,
    )
    .unwrap();
    let mut buried = vec![0x54, 0x42, 1, 1, 0, 0, 0xff, 1]; // claims 511 payload bytes
    buried.extend(&write[..n]);
    for recover in [false, true] {
        let mut decoder = Decoder::default();
        let mut ids = Vec::new();
        decoder.feed(&buried, |f| ids.push(f.request_id));
        assert!(ids.is_empty());
        if recover {
            // Host detects failure, stays silent 1100 ms, then sends a fresh HELLO.
            decoder.reset_after_idle(1100);
            decoder.feed(GOLDEN[0], |f| ids.push(f.request_id));
            assert_eq!(ids, [0x1234]);
        } else {
            // Counterexample: traffic below the idle threshold keeps noise alive.
            decoder.reset_after_idle(999);
            decoder.feed(GOLDEN[0], |f| ids.push(f.request_id));
            let mut fill = vec![0; 523 - buried.len() - GOLDEN[0].len()];
            let mut candidate = buried.clone();
            candidate.extend(GOLDEN[0]);
            candidate.extend(&fill);
            // Make the outer CRC certainly invalid without touching nested frames.
            let crc = crc32(&candidate[2..519]) ^ 1;
            let end = fill.len();
            fill[end - 4..].copy_from_slice(&crc.to_le_bytes());
            decoder.reset_after_idle(999);
            decoder.feed(&fill, |f| ids.push(f.request_id));
            assert_eq!(ids, [7, 0x1234]);
        }
    }
}
