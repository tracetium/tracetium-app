# Bridge protocol

Dependency-free, allocation-free `no_std` framing and validated borrowed message
views for a serial bridge. No transport, runtime, hardware driver or bus execution.

The normative [v1 contract](docs/protocol.md) defines all bytes and firmware duties.
Use `frame::Decoder::feed` for serial chunks, then `message::Message::decode`.
Call `validate_bus` and firmware session/state checks before dispatch; retain the
request and use `validate_reply` on the reply. `message::encode_into` validates
payloads before writing caller-owned storage. `records()` borrows checked ROM/event
records; messages cannot outlive the frame buffer. Envelope decoding alone never
authorizes execution. Reconnect calls `Decoder::reset` and resets firmware state.

Host codecs and tests do not prove physical bus timing or device interoperability.
Both transports must track receive-idle time and call `reset_after_idle` at
1000 ms and before post-gap input. After a missing/invalid reply the host stays
silent for at least 1100 ms after failure detection and its last transmitted byte;
it never automatically replays writes. See the contract for the frozen envelope
and the distinction between decoder recovery and bus/session state.
