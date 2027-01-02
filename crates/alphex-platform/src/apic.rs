//! LAPIC timer and IPI arithmetic/validation models.
//!
//! This module never touches APIC MMIO or MSRs. It models the pure math and
//! field validation needed by a future interrupt-controller driver:
//!
//! - decoding the LAPIC timer divide configuration encoding;
//! - computing timer interrupt frequency / initial count with checked
//!   arithmetic (no overflow or division by zero);
//! - validating IPI delivery mode, vector and destination rules and encoding
//!   the xAPIC/x2APIC ICR low/high words.
//!
//! Limits: the LAPIC timer is assumed to be driven by the CPU bus/tsc-like
//! base frequency supplied by the caller; actual calibration, APIC register
//! access, delivery status polling and SMP startup sequencing are out of
//! scope.

/// APIC model error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApicError {
    /// The 4-bit timer divide encoding is reserved/invalid, or upper bits were set.
    InvalidTimerDivide,
    /// Bus/base frequency was zero.
    ZeroBusFrequency,
    /// Initial timer count was zero.
    ZeroInitialCount,
    /// Target timer frequency was zero.
    ZeroTargetFrequency,
    /// Checked intermediate arithmetic overflowed.
    ArithmeticOverflow,
    /// Computed timer value did not fit the register or was zero.
    ResultOutOfRange,
    /// Interrupt vector is not valid for the selected delivery mode.
    InvalidVector,
    /// Delivery mode field is reserved.
    InvalidDeliveryMode,
    /// Destination APIC id does not fit the selected IPI addressing mode.
    InvalidDestination,
}

/// Decodes an xAPIC LAPIC timer divide configuration encoding to its divisor.
///
/// Valid encodings (low nibble): `0b1011` -> 1, `0b0000` -> 2, `0b0001` -> 4,
/// `0b0010` -> 8, `0b0011` -> 16, `0b1000` -> 32, `0b1001` -> 64,
/// `0b1010` -> 128. All other values (including reserved bits above bit 3)
/// are rejected.
pub fn decode_timer_divisor(encoding: u8) -> Result<u32, ApicError> {
    match encoding {
        0b1011 => Ok(1),
        0b0000 => Ok(2),
        0b0001 => Ok(4),
        0b0010 => Ok(8),
        0b0011 => Ok(16),
        0b1000 => Ok(32),
        0b1001 => Ok(64),
        0b1010 => Ok(128),
        _ => Err(ApicError::InvalidTimerDivide),
    }
}

/// Computes the LAPIC timer interrupt frequency in Hz for an initial count.
///
/// `frequency = bus_hz / (divisor * initial_count)` using floor division.
/// Returns an error for zero bus frequency, zero initial count, invalid
/// divisor encoding, or arithmetic overflow. The result is always <=
/// `bus_hz`, so it fits in `u64`.
pub fn lapic_timer_frequency_hz(
    bus_hz: u64,
    divisor_encoding: u8,
    initial_count: u32,
) -> Result<u64, ApicError> {
    if bus_hz == 0 {
        return Err(ApicError::ZeroBusFrequency);
    }
    if initial_count == 0 {
        return Err(ApicError::ZeroInitialCount);
    }
    let divisor = decode_timer_divisor(divisor_encoding)? as u128;
    let denom = divisor
        .checked_mul(initial_count as u128)
        .ok_or(ApicError::ArithmeticOverflow)?;
    if denom == 0 {
        return Err(ApicError::ArithmeticOverflow);
    }
    let hz = (bus_hz as u128) / denom;
    if hz > u64::MAX as u128 {
        return Err(ApicError::ResultOutOfRange);
    }
    Ok(hz as u64)
}

/// Computes the LAPIC timer initial count for a target interrupt frequency.
///
/// `initial_count = floor(bus_hz / (divisor * target_hz))`, clamped only by
/// validation: a zero result or a value above `u32::MAX` is rejected as
/// [`ApicError::ResultOutOfRange`]. All intermediate products use `u128` so
/// wide bus frequencies cannot overflow.
pub fn lapic_timer_initial_count(
    bus_hz: u64,
    divisor_encoding: u8,
    target_hz: u32,
) -> Result<u32, ApicError> {
    if bus_hz == 0 {
        return Err(ApicError::ZeroBusFrequency);
    }
    if target_hz == 0 {
        return Err(ApicError::ZeroTargetFrequency);
    }
    let divisor = decode_timer_divisor(divisor_encoding)? as u128;
    let denom = divisor
        .checked_mul(target_hz as u128)
        .ok_or(ApicError::ArithmeticOverflow)?;
    if denom == 0 {
        return Err(ApicError::ArithmeticOverflow);
    }
    let count = (bus_hz as u128) / denom;
    if count == 0 || count > u32::MAX as u128 {
        return Err(ApicError::ResultOutOfRange);
    }
    Ok(count as u32)
}

/// APIC IPI delivery mode (ICR bits 10:8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryMode {
    Fixed,
    LowestPriority,
    Smi,
    Nmi,
    Init,
    Startup,
}

impl DeliveryMode {
    /// Decodes the 3-bit delivery mode field; `0b011` and `0b111` are reserved.
    pub fn from_bits(bits: u8) -> Result<Self, ApicError> {
        match bits {
            0b000 => Ok(DeliveryMode::Fixed),
            0b001 => Ok(DeliveryMode::LowestPriority),
            0b010 => Ok(DeliveryMode::Smi),
            0b100 => Ok(DeliveryMode::Nmi),
            0b101 => Ok(DeliveryMode::Init),
            0b110 => Ok(DeliveryMode::Startup),
            _ => Err(ApicError::InvalidDeliveryMode),
        }
    }

    /// 3-bit field encoding.
    pub fn bits(self) -> u8 {
        match self {
            DeliveryMode::Fixed => 0b000,
            DeliveryMode::LowestPriority => 0b001,
            DeliveryMode::Smi => 0b010,
            DeliveryMode::Nmi => 0b100,
            DeliveryMode::Init => 0b101,
            DeliveryMode::Startup => 0b110,
        }
    }

    /// Returns `true` when the delivery mode requires an interrupt vector.
    pub fn requires_vector(self) -> bool {
        matches!(
            self,
            DeliveryMode::Fixed | DeliveryMode::LowestPriority | DeliveryMode::Startup
        )
    }
}

/// IPI destination/shorthand selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IpiTarget {
    /// Physical APIC id (8-bit in xAPIC mode, 32-bit in x2APIC mode).
    Physical(u32),
    /// Current CPU only (shorthand `0b01`).
    SelfOnly,
    /// All CPUs including self (shorthand `0b10`).
    AllIncludingSelf,
    /// All CPUs excluding self (shorthand `0b11`).
    AllExcludingSelf,
}

/// A complete IPI request to validate/encode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IpiRequest {
    pub target: IpiTarget,
    pub vector: u8,
    pub delivery: DeliveryMode,
    /// ICR level field (bit 14): `true` = assert, `false` = deassert.
    pub level_assert: bool,
    /// ICR trigger mode field (bit 15): `true` = level, `false` = edge.
    pub trigger_level: bool,
}

/// Encoded xAPIC/x2APIC ICR low and high 32-bit words.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IcrWords {
    pub low: u32,
    pub high: u32,
}

/// Validates an IPI request against vector, delivery and destination rules.
///
/// - Fixed and LowestPriority deliveries require a vector in `0x10..=0xFE`
///   (0x00..=0x0F are CPU exceptions; 0xFF is reserved for the spurious
///   interrupt vector).
/// - Startup (SIPI) requires a non-zero page vector (`0x01..=0xFF`).
/// - NMI, SMI and INIT ignore the vector, so the vector field must be zero.
/// - A physical destination must fit in 8 bits in xAPIC mode; x2APIC mode
///   accepts any 32-bit id.
pub fn validate_ipi(request: &IpiRequest, x2apic: bool) -> Result<(), ApicError> {
    match request.delivery {
        DeliveryMode::Fixed | DeliveryMode::LowestPriority => {
            if !(0x10..=0xFE).contains(&request.vector) {
                return Err(ApicError::InvalidVector);
            }
        }
        DeliveryMode::Startup => {
            if request.vector == 0 {
                return Err(ApicError::InvalidVector);
            }
        }
        DeliveryMode::Smi | DeliveryMode::Nmi | DeliveryMode::Init => {
            if request.vector != 0 {
                return Err(ApicError::InvalidVector);
            }
        }
    }
    if let IpiTarget::Physical(id) = request.target {
        if !x2apic && id > 0xFF {
            return Err(ApicError::InvalidDestination);
        }
    }
    Ok(())
}

/// Validates and encodes an IPI request into ICR low/high words.
///
/// Destination mode is always physical (ICR bit 11 = 0); logical
/// destination mode and self-IPI shorthand quirks are not modeled. For xAPIC
/// the physical id occupies bits 31:24 of `high`; for x2APIC the full 32-bit
/// id occupies `high`. Reserved ICR bits are always encoded as zero.
pub fn encode_ipi(request: &IpiRequest, x2apic: bool) -> Result<IcrWords, ApicError> {
    validate_ipi(request, x2apic)?;
    let mut low = request.vector as u32;
    low |= (request.delivery.bits() as u32) << 8;
    if request.level_assert {
        low |= 1 << 14;
    }
    if request.trigger_level {
        low |= 1 << 15;
    }
    let (shorthand, destination) = match request.target {
        IpiTarget::Physical(id) => (0u32, id),
        IpiTarget::SelfOnly => (1, 0),
        IpiTarget::AllIncludingSelf => (2, 0),
        IpiTarget::AllExcludingSelf => (3, 0),
    };
    low |= shorthand << 18;
    let high = if x2apic {
        destination
    } else {
        (destination & 0xFF) << 24
    };
    Ok(IcrWords { low, high })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(
        target: IpiTarget,
        vector: u8,
        delivery: DeliveryMode,
        level_assert: bool,
        trigger_level: bool,
    ) -> IpiRequest {
        IpiRequest {
            target,
            vector,
            delivery,
            level_assert,
            trigger_level,
        }
    }

    #[test]
    fn timer_divisor_decoding_all_valid_values() {
        let cases = [
            (0b1011, 1),
            (0b0000, 2),
            (0b0001, 4),
            (0b0010, 8),
            (0b0011, 16),
            (0b1000, 32),
            (0b1001, 64),
            (0b1010, 128),
        ];
        for (encoding, expected) in cases {
            assert_eq!(decode_timer_divisor(encoding), Ok(expected));
        }
    }

    #[test]
    fn timer_divisor_rejects_reserved_and_high_bits() {
        for encoding in [0b0100u8, 0b0101, 0b0110, 0b0111, 0b1100, 0b1101, 0b1110, 0b1111] {
            assert_eq!(
                decode_timer_divisor(encoding),
                Err(ApicError::InvalidTimerDivide)
            );
        }
        assert_eq!(
            decode_timer_divisor(0x80),
            Err(ApicError::InvalidTimerDivide)
        );
        assert_eq!(
            decode_timer_divisor(0x1B),
            Err(ApicError::InvalidTimerDivide)
        );
    }

    #[test]
    fn timer_frequency_matches_known_values() {
        // 100 MHz bus, divide-by-16 (0b0011), initial count 62500 -> 100 Hz.
        assert_eq!(
            lapic_timer_frequency_hz(100_000_000, 0b0011, 62_500),
            Ok(100)
        );
        // 100 MHz bus, divide-by-1 (0b1011), initial count 1000000 -> 100 Hz.
        assert_eq!(
            lapic_timer_frequency_hz(100_000_000, 0b1011, 1_000_000),
            Ok(100)
        );
        // Floor rounding: 100 MHz / (1 * 3_000_000) = 33 Hz.
        assert_eq!(
            lapic_timer_frequency_hz(100_000_000, 0b1011, 3_000_000),
            Ok(33)
        );
        // Very slow tick: denominator larger than bus -> 0 Hz floor.
        assert_eq!(lapic_timer_frequency_hz(1_000, 0b1010, u32::MAX), Ok(0));
    }

    #[test]
    fn timer_frequency_rejects_zero_and_extremes() {
        assert_eq!(
            lapic_timer_frequency_hz(0, 0b1011, 1),
            Err(ApicError::ZeroBusFrequency)
        );
        assert_eq!(
            lapic_timer_frequency_hz(100_000_000, 0b1011, 0),
            Err(ApicError::ZeroInitialCount)
        );
        assert_eq!(
            lapic_timer_frequency_hz(100_000_000, 0b0111, 100),
            Err(ApicError::InvalidTimerDivide)
        );
        assert_eq!(
            lapic_timer_frequency_hz(u64::MAX, 0b1011, u32::MAX),
            Ok(4_294_967_297)
        );
        assert_eq!(
            lapic_timer_frequency_hz(u64::MAX, 0b1010, u32::MAX),
            Ok(33_554_432)
        );
    }

    #[test]
    fn timer_initial_count_matches_known_values() {
        assert_eq!(
            lapic_timer_initial_count(100_000_000, 0b0011, 100),
            Ok(62_500)
        );
        assert_eq!(
            lapic_timer_initial_count(1_000_000_000, 0b1011, 1_000),
            Ok(1_000_000)
        );
        // Floor: 1000 / (1 * 300) = 3.
        assert_eq!(lapic_timer_initial_count(1_000, 0b1011, 300), Ok(3));
    }

    #[test]
    fn timer_initial_count_rejects_invalid_or_out_of_range() {
        assert_eq!(
            lapic_timer_initial_count(0, 0b1011, 100),
            Err(ApicError::ZeroBusFrequency)
        );
        assert_eq!(
            lapic_timer_initial_count(100_000_000, 0b1011, 0),
            Err(ApicError::ZeroTargetFrequency)
        );
        assert_eq!(
            lapic_timer_initial_count(100_000_000, 0b1111, 100),
            Err(ApicError::InvalidTimerDivide)
        );
        // Target too high for the bus: quotient floors to zero.
        assert_eq!(
            lapic_timer_initial_count(1_000, 0b1011, 100_000),
            Err(ApicError::ResultOutOfRange)
        );
        // Target too low: quotient exceeds u32::MAX.
        assert_eq!(
            lapic_timer_initial_count(u64::MAX, 0b1011, 1),
            Err(ApicError::ResultOutOfRange)
        );
    }

    #[test]
    fn timer_round_trip_frequency_and_count() {
        let bus = 250_000_000u64;
        let divisor = 0b0010u8; // 8
        let count = lapic_timer_initial_count(bus, divisor, 1000).unwrap();
        assert_eq!(count, 31_250);
        let hz = lapic_timer_frequency_hz(bus, divisor, count).unwrap();
        assert_eq!(hz, 1000);
    }

    #[test]
    fn delivery_mode_bits_round_trip_and_reserved_rejected() {
        for mode in [
            DeliveryMode::Fixed,
            DeliveryMode::LowestPriority,
            DeliveryMode::Smi,
            DeliveryMode::Nmi,
            DeliveryMode::Init,
            DeliveryMode::Startup,
        ] {
            assert_eq!(DeliveryMode::from_bits(mode.bits()), Ok(mode));
        }
        assert_eq!(
            DeliveryMode::from_bits(0b011),
            Err(ApicError::InvalidDeliveryMode)
        );
        assert_eq!(
            DeliveryMode::from_bits(0b111),
            Err(ApicError::InvalidDeliveryMode)
        );
        assert!(DeliveryMode::Fixed.requires_vector());
        assert!(DeliveryMode::LowestPriority.requires_vector());
        assert!(DeliveryMode::Startup.requires_vector());
        assert!(!DeliveryMode::Nmi.requires_vector());
        assert!(!DeliveryMode::Init.requires_vector());
        assert!(!DeliveryMode::Smi.requires_vector());
    }

    #[test]
    fn fixed_ipi_encoding_xapic() {
        let request = req(
            IpiTarget::Physical(0x12),
            0x30,
            DeliveryMode::Fixed,
            true,
            true,
        );
        let icr = encode_ipi(&request, false).unwrap();
        assert_eq!(icr.low, 0x0000_C030);
        assert_eq!(icr.high, 0x1200_0000);
    }

    #[test]
    fn fixed_ipi_encoding_x2apic() {
        let request = req(
            IpiTarget::Physical(0x1234_5678),
            0x41,
            DeliveryMode::LowestPriority,
            false,
            false,
        );
        let icr = encode_ipi(&request, true).unwrap();
        assert_eq!(icr.low, 0x0000_0141);
        assert_eq!(icr.high, 0x1234_5678);
    }

    #[test]
    fn shorthand_encodings() {
        let cases = [
            (IpiTarget::SelfOnly, 1u32 << 18),
            (IpiTarget::AllIncludingSelf, 2u32 << 18),
            (IpiTarget::AllExcludingSelf, 3u32 << 18),
        ];
        for (target, expected_low) in cases {
            let request = req(target, 0x20, DeliveryMode::Fixed, false, false);
            let icr = encode_ipi(&request, false).unwrap();
            assert_eq!(icr.low, 0x20 | expected_low);
            assert_eq!(icr.high, 0);
        }
    }

    #[test]
    fn ipi_vector_validation_rules() {
        // Fixed / lowest priority vector range.
        for bad in [0x00u8, 0x0F, 0xFF] {
            let request = req(
                IpiTarget::Physical(1),
                bad,
                DeliveryMode::Fixed,
                false,
                false,
            );
            assert_eq!(validate_ipi(&request, false), Err(ApicError::InvalidVector));
            let request = req(
                IpiTarget::Physical(1),
                bad,
                DeliveryMode::LowestPriority,
                false,
                false,
            );
            assert_eq!(validate_ipi(&request, false), Err(ApicError::InvalidVector));
        }
        for good in [0x10u8, 0x20, 0xFE] {
            let request = req(
                IpiTarget::Physical(1),
                good,
                DeliveryMode::Fixed,
                false,
                false,
            );
            assert_eq!(validate_ipi(&request, false), Ok(()));
        }
        // Startup SIPI requires non-zero page vector.
        let bad_sipi = req(
            IpiTarget::AllExcludingSelf,
            0,
            DeliveryMode::Startup,
            false,
            false,
        );
        assert_eq!(
            validate_ipi(&bad_sipi, false),
            Err(ApicError::InvalidVector)
        );
        let good_sipi = req(
            IpiTarget::AllExcludingSelf,
            0x08,
            DeliveryMode::Startup,
            false,
            false,
        );
        assert_eq!(validate_ipi(&good_sipi, false), Ok(()));
        // NMI / SMI / INIT require vector 0.
        for delivery in [DeliveryMode::Nmi, DeliveryMode::Smi, DeliveryMode::Init] {
            let bad = req(IpiTarget::AllIncludingSelf, 0x20, delivery, false, false);
            assert_eq!(validate_ipi(&bad, false), Err(ApicError::InvalidVector));
            let good = req(IpiTarget::AllIncludingSelf, 0, delivery, true, true);
            assert_eq!(validate_ipi(&good, false), Ok(()));
        }
    }

    #[test]
    fn ipi_destination_bounds_by_mode() {
        let request = req(
            IpiTarget::Physical(0x100),
            0x20,
            DeliveryMode::Fixed,
            false,
            false,
        );
        assert_eq!(
            validate_ipi(&request, false),
            Err(ApicError::InvalidDestination)
        );
        assert_eq!(validate_ipi(&request, true), Ok(()));
        let icr = encode_ipi(&request, true).unwrap();
        assert_eq!(icr.high, 0x100);

        let request = req(
            IpiTarget::Physical(0xFF),
            0x20,
            DeliveryMode::Fixed,
            false,
            false,
        );
        assert_eq!(validate_ipi(&request, false), Ok(()));
        let icr = encode_ipi(&request, false).unwrap();
        assert_eq!(icr.high, 0xFF00_0000);
    }

    #[test]
    fn init_and_nmi_ipi_encodings() {
        let init = req(
            IpiTarget::AllExcludingSelf,
            0,
            DeliveryMode::Init,
            true,
            true,
        );
        let icr = encode_ipi(&init, false).unwrap();
        // delivery 101b << 8 = 0x500; level/trigger bits 14/15; shorthand 11b << 18.
        assert_eq!(icr.low, 0x000C_C500);
        assert_eq!(icr.high, 0);

        let nmi = req(
            IpiTarget::Physical(0x02),
            0,
            DeliveryMode::Nmi,
            false,
            false,
        );
        let icr = encode_ipi(&nmi, false).unwrap();
        assert_eq!(icr.low, 0x0000_0400);
        assert_eq!(icr.high, 0x0200_0000);
    }
}
