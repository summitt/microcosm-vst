/// A Blackfin core register visible through [`crate::Machine::reg`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reg {
    /// Data register R0-R7.
    R(u8),
    /// Pointer register P0-P5.
    P(u8),
    SP,
    FP,
    /// DAG index register I0-I3.
    I(u8),
    /// DAG modify register M0-M3.
    M(u8),
    /// DAG base register B0-B3.
    B(u8),
    /// DAG length register L0-L3.
    L(u8),
    RETS,
    LC0,
    LC1,
    /// Arithmetic status, packed from the spec's individual flag registers.
    ASTAT,
}

impl Reg {
    /// SLEIGH register name, or `None` for ASTAT (which has no single varnode)
    /// and out-of-range indices.
    pub(crate) fn sleigh_name(self) -> Option<String> {
        let indexed = |prefix: &str, n: u8, max: u8| (n < max).then(|| format!("{prefix}{n}"));
        match self {
            Reg::R(n) => indexed("R", n, 8),
            Reg::P(n) => indexed("P", n, 6),
            Reg::I(n) => indexed("I", n, 4),
            Reg::M(n) => indexed("M", n, 4),
            Reg::B(n) => indexed("B", n, 4),
            Reg::L(n) => indexed("L", n, 4),
            Reg::SP => Some("SP".into()),
            Reg::FP => Some("FP".into()),
            Reg::RETS => Some("RETS".into()),
            Reg::LC0 => Some("LC0".into()),
            Reg::LC1 => Some("LC1".into()),
            Reg::ASTAT => None,
        }
    }
}

/// ASTAT flag registers and their bit positions (see `packastat` in
/// `sleigh/bfin_macros.sinc`).
pub(crate) const ASTAT_BITS: &[(&str, u32)] = &[
    ("AZ", 0),
    ("AN", 1),
    ("AC0_COPY", 2),
    ("V_COPY", 3),
    ("CC", 5),
    ("AQ", 6),
    ("RND_MOD", 8),
    ("AC0", 12),
    ("AC1", 13),
    ("AV0", 16),
    ("AV0S", 17),
    ("AV1", 18),
    ("AV1S", 19),
    ("V", 24),
    ("VS", 25),
];

/// ASTAT bits with no flag register; they live in `ASTAT_RSV`.
pub(crate) const ASTAT_RSV_MASK: u32 = 0xfcf0_ce90;
