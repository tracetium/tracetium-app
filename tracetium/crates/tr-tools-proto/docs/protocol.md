# Serial bridge protocol v1

This is a proposed custom bridge contract, independent of existing file formats.
All integers are unsigned little-endian. No implicit padding, optional trailing
fields or flags. Byte arrays are exact length. Booleans are 0/1 only. Each frame
is at most 524 bytes: `54 42 | version:u8 | kind:u8 | request_id:u16 |
payload_len:u16 | payload | crc:u32`. Payload limit = 512. CRC covers version
through payload, excluding magic and CRC. Kinds: request=1, response=2, error=4;
3 is reserved and rejected in v1. No unsolicited frames. IDs wrap modulo 65536;
one request outstanding; response/error echoes the ID. Never automatically replay
writes after timeout: failed operations can already have side effects.

Across all header versions the magic, header layout, CRC algorithm/coverage,
kind values 1/2/4, 512-byte payload cap and 524-byte frame cap are frozen.
Future versions must keep this envelope. New kinds or oversized headers are
invalid headers with no reply, not version-negotiation candidates.

CRC-32/ISO-HDLC: poly 0x04c11db7, reflected input/output, init/xorout 0xffffffff;
check ASCII `123456789` = 0xcbf43926. ROM CRC-8/MAXIM-DOW: poly 0x31, reflected,
init/xorout 0, check = 0xa1. Parameters/checks are from documentation only:
[CRC-32 catalogue](https://reveng.sourceforge.io/crc-catalogue/17plus.htm#crc.cat.crc-32-iso-hdlc),
[CRC-8 catalogue](https://reveng.sourceforge.io/crc-catalogue/1-15.htm#crc.cat.crc-8-maxim-dow).
These are exact integer checksums, with no numerical approximation claim.

Framing rejects bad magic/kind, excess lengths before buffering, and bad CRC.
Scan again starting one byte after an invalid candidate, retaining partial magic.
A valid outer frame is consumed atomically, including magic inside its payload.
An incomplete plausible frame waits for its stated length (no inference from
payload magic). Both host and firmware MUST call `Decoder::reset_after_idle`
on receive-idle >= `frame::IDLE_RESET_MS` (1000 ms), including before feeding
post-gap bytes, and `Decoder::reset` on disconnect. The caller tracks monotonic
elapsed time since the last received byte even on a silent link, saturating at
u32::MAX, never wrapping. `feed` alone cannot infer elapsed time.
Senders keep every in-frame gap below 1000 ms; if that deadline is missed,
abandon the frame and do not send its tail, which would be scanned as new input.
After a missing or invalid reply the host MUST send no further frame for at
least IDLE_RESET_MS + 100 ms margin = 1100 ms, measured from failure detection
and after its last transmitted byte. Never automatically replay writes.
Without this silence a noise header can bury a WRITE and deliver it late after
more traffic completes the bad candidate and triggers a CRC rescan.
Idle reset drops partial bytes only: it neither cancels an executed operation,
changes the 1..60000 ms bus timeout, nor resets HELLO state. Recovery depends on
both transports following this contract; hardware timing remains UNPROVEN.
Each input byte costs bounded work with fixed 524-byte storage; no allocation.

## Envelope and status

Request payload = `opcode:u8 | fields`; response = `opcode:u8 | status:u8 | fields`.
Status values: 0 ok, 1 invalid-request, 2 unsupported, 3 busy, 4 timeout, 5 nack,
6 bus-fault, 7 capacity-exceeded, 8 arbitration-lost, 9 not-ready,
10 unsupported-version, 11 crc-error, 12 stale-cursor. Others reject.
Nonzero responses have no success fields. I2C opcodes 0x10..0x13 instead carry
`phase:u8 | index:u16`: phase 0 address-write, 1 data-write, 2 address-read,
3 data-read; index zero-based 0..255 or 0xffff when inapplicable, always 0xffff
for address phases. Pre-execution I2C failures use phase 0/index 0xffff.
Stale-cursor on SEARCH/POLL carries `oldest_token:u32` (0 restart/empty).
Status 10 is forbidden in response-kind messages; status 12 is allowed only on
OW_SEARCH/EMU_POLL. HELLO is always supported, so status 2 is forbidden for it
in both response-kind and generic error replies. These restrictions do not
apply to EMU_STATUS.last_error or event status fields.
All other error responses have zero fields. Status errors are never partial success.

CRC-valid unknown header version: do not parse payload, return a v1 error frame
`ff 0a 00 01` (status, raw opcode=0, supported version=1), echo ID.
CRC-valid v1 unknown/unadvertised opcode: error payload `ff 02 RAW_OPCODE`.
Malformed v1 payload: error `ff 01 RAW_OPCODE` (0 for empty request).
No bus action in these cases. Bad CRC/header/noise gets no reply. Never answer
responses/errors with another error. Generic error kinds accept only these layouts.

## Messages

Notation: `b` u8 bus; `t` u16 timeout 1..60000 ms; `n` u16 count 1..256;
`data[n]` n bytes; speed `s` u8 0=100kHz, 1=400kHz; address `a` u8 0x08..0x77.
All bus IDs must be below the HELLO-advertised count. These stateful limits must
be checked by dispatch, using `validate_bus`; unsupported bus => invalid-request.
All master requests have a timeout. Firmware enforces it, not this codec.

| Opcode | Request fields | Success response fields |
|---|---|---|
| 01 HELLO | requested_version:u8=1 | version:u8=1, max_payload:u16=512, i2c_buses:u8, ow_buses:u8, supported[32] |
| 10 I2C_SCAN | b,s,t,start:u8 (0x08..0x77),end:u8 (0x08..0x77) | count:u8 (0..112), addresses[count] |
| 11 I2C_READ | b,a,s,t,n | n,data[n] |
| 12 I2C_WRITE | b,a,s,t,n,data[n] | n |
| 13 I2C_WRITE_READ | b,a,s,t,write_n:u16,read_n:u16,repeated_start:u8=1,data[write_n] | n,data[n] |
| 20 OW_RESET | b,t | presence:u8 bool |
| 21 OW_SEARCH | b,t,cursor:u32,max_roms:u8 (1..32) | next_cursor:u32,count:u8 (0..32),roms[count*8] |
| 22 OW_READ | b,t,reset:u8=1,selection,n | n,data[n] |
| 23 OW_WRITE | b,t,reset:u8=1,selection,n,data[n] | n |
| 30 EMU_CONFIG | mode:u8,b,identity,read_only:u8 bool,n,image[n] | empty |
| 31 EMU_START | empty | empty |
| 32 EMU_STOP | empty | empty |
| 33 EMU_STATUS | empty | mode:u8,active:u8 bool,capacity:u16=64,queued:u16 (0..64),dropped:u32,last_error:u8 status |
| 34 EMU_POLL | max_events:u8 (1..16),cursor:u32 | next_cursor:u32,count:u8 (0..16),events[count*24] |

HELLO bitmap bit opcode%8 of byte opcode/8 means supported; other bits reserved
for future opcodes. Firmware advertises only implemented operations. Before HELLO
only HELLO executes; other known well-formed requests return not-ready. HELLO
stops emulation, releases buses, clears configuration and invalidates cursors.
An unsupported requested HELLO version is invalid-request. Header-version errors
are answered independently of handshake state. Disconnect resets session state.

I2C scan interval inclusive, start<=end; reply sorted strictly increasing, addresses
within interval. READ/WRITE/WRITE_READ success count must equal requested count
(read_n for combined); validate_reply enforces this and list maxima. Combined
operation always uses repeated START, no STOP between phases. Register prefixes
are ordinary caller-supplied write bytes. Failed write may have changed hardware.

OW selection = tag:u8: 0 skip (firmware allows single-drop buses only), 1 match
followed by immutable ROM[8]. Every READ/WRITE resets, selects, then transfers
device-command/data bytes; it never programs the ROM ID. SEARCH cursor 0 starts,
next 0 completes. Nonzero tokens opaque, session-local; firmware invalidates on
reset/disconnect/configure (HELLO too), stale => stale-cursor. SEARCH checks each
physical ROM's CRC-8 in firmware, invalid ROM => crc-error with no partial list.
Codec checks representation only; ROM search bus algorithms are outside scope.

## Emulator semantics (firmware duties)

One configuration active at a time. Modes: 0 unconfigured (STATUS only),
1 I2C register device (identity=a), 2 OW memory device (identity=ROM[8]). CONFIG
only while stopped; START requires configuration; STOP idempotently releases bus.
Master operations on the active emulation bus return busy. CONFIG invalidates
search/poll cursors and empties event queue. START resets pointer, timestamp epoch,
sequence to 1, queue and dropped count. STOP retains config/events for polling.

I2C first written byte sets u8 register pointer; further bytes write sequentially.
Pointer wraps modulo image length 1..256; an initial out-of-map pointer NACKs
without changes. Read-only rejects data writes, still accepts pointer-only writes.
Reads advance pointer; pointer survives repeated START/STOP; CONFIG/START sets 0.
OW immutable ROM supports custom commands 0xf0 + offset:u16 (read to image end)
and 0x0f + offset:u16 + count:u8 (1..255) + data (write). Invalid range/unknown
command reports unsupported transaction and leaves the image unchanged; read-only
rejects writes. No scratchpad, temperature sensor or parasite-power compatibility.

Event record (24 bytes): sequence:u32, timestamp_us:u32, mode:u8, operation:u8,
status:u8, sample_len:u8 (0..8 and <=transferred), offset:u16,
transferred:u16, sample[8] (unused bytes zero). I2C operation 1 address-match,
2 write, 3 read, 4 stop. OW operation 0x10 reset, 0x11 match, 0x12 skip,
0x13 read, 0x14 write, 0x15 unsupported. Mode/operation must agree.
Offset 0xffff when inapplicable. Transferred is full count, sample truncated.
Timestamps are microseconds since START modulo 2^32; sequence modulo 2^32 too.
Queue capacity 64, overflow drops oldest and increments dropped modulo 2^32.
POLL cursor 0 starts at oldest; next 0 means currently caught up. Otherwise tokens
are opaque and independent of sequence values; firmware must detect overwritten
or previous-START tokens and return stale-cursor + oldest token, never silent gaps.
Token exhaustion must invalidate session before reusing an outstanding stale token.
POLL is nondestructive; max count checked against request. No unsolicited events.

## Division of responsibility

Codec validates exact lengths, scalar bounds/enums, canonical booleans, sorted scan
lists, event shape and padding. Borrowed views + checked iterators require no alloc.
Use validate_reply for ID/opcode and requested transfer/list sizes. Dispatch owns
HELLO readiness, supported bitmap, bus counts, single-drop selection, state/cursors,
physical CRC/errors/timeouts, event ring and emulator behavior. Tests use a small
host model to illustrate these state rules, not a production firmware substitute.
Physical timing, USB transport and interoperability remain UNPROVEN until hardware
firmware implements and tests this contract.
