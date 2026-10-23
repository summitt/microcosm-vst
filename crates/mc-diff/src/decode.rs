//! Decoders from captured firmware memory (`CallRecord::before` / `after` regions) to the mc-dsp
//! structs of each port: one `pub fn decode_<type>(bytes: &[u8]) -> <Type>` per ported state
//! struct, added by the port that introduces the struct and reused by later tasks.
