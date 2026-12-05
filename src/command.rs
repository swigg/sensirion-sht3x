use core::time::Duration;

use crate::{AlertLimitKind, ClockStretching, Rate, Repeatability};
use sensirion_core::SensirionCommand;

/// Minimum wait time between two commands.
const MIN_WAIT_BETWEEN_COMMANDS: Duration = Duration::from_millis(1);

/// Enumeration of all possible commands.
#[derive(Debug, Copy, Clone)]
pub(crate) enum Command {
    /// Execute a single measurement.
    SingleShot(ClockStretching, Repeatability),

    /// Initiate periodic data acquisition.
    Periodic(Rate, Repeatability),

    /// Retrieve data from a periodic measurement.
    FetchData,

    /// Initiate periodic data acquisition with Accelerated Response
    /// Time (ART).
    PeriodicWithART,

    /// Halt periodic data acquisition.
    Break,

    /// Perform a soft reset to bring the system to a predetermined
    /// state without disconnecting the power supply.
    SoftReset,

    /// Enable the heater.
    HeaterEnable,

    /// Disable the heater.
    HeaterDisable,

    /// Read the status register.
    ///
    /// # See also
    /// - [`crate::Status`]
    StatusFetch,

    /// Clear specific flags (Bit 15, 11, 10, 4) in the status
    /// register, setting them to zero.
    StatusClear,

    /// Read the 32-bit serial number (no clock stretching).
    SerialNumberFetch,

    /// Read one of the alert limits.
    AlertLimitFetch(AlertLimitKind),

    /// Write one of the alert limits (followed by the limit word and CRC).
    AlertLimitWrite(AlertLimitKind),
}

impl SensirionCommand for Command {
    fn code(&self) -> u16 {
        match *self {
            Command::SingleShot(clock_stretching, repeatability) => match clock_stretching {
                ClockStretching::Enabled => match repeatability {
                    Repeatability::High => 0x2c06,
                    Repeatability::Medium => 0x2c0d,
                    Repeatability::Low => 0x2c10,
                },
                ClockStretching::Disabled => match repeatability {
                    Repeatability::High => 0x2400,
                    Repeatability::Medium => 0x240b,
                    Repeatability::Low => 0x2416,
                },
            },
            Command::Periodic(rate, repeatability) => match rate {
                Rate::R0_5 => match repeatability {
                    Repeatability::High => 0x2032,
                    Repeatability::Medium => 0x2024,
                    Repeatability::Low => 0x202f,
                },
                Rate::R1 => match repeatability {
                    Repeatability::High => 0x2130,
                    Repeatability::Medium => 0x2126,
                    Repeatability::Low => 0x212d,
                },
                Rate::R2 => match repeatability {
                    Repeatability::High => 0x2236,
                    Repeatability::Medium => 0x2220,
                    Repeatability::Low => 0x222b,
                },
                Rate::R4 => match repeatability {
                    Repeatability::High => 0x2334,
                    Repeatability::Medium => 0x2322,
                    Repeatability::Low => 0x2329,
                },
                Rate::R10 => match repeatability {
                    Repeatability::High => 0x2737,
                    Repeatability::Medium => 0x2721,
                    Repeatability::Low => 0x272a,
                },
            },
            Command::FetchData => 0xe000,
            Command::PeriodicWithART => 0x2b32,
            Command::Break => 0x3093,
            Command::SoftReset => 0x30a2,
            Command::HeaterEnable => 0x306d,
            Command::HeaterDisable => 0x3066,
            Command::StatusFetch => 0xf32d,
            Command::StatusClear => 0x3041,
            Command::SerialNumberFetch => 0x3682,
            Command::AlertLimitFetch(kind) => match kind {
                AlertLimitKind::HighSet => 0xe11f,
                AlertLimitKind::HighClear => 0xe114,
                AlertLimitKind::LowClear => 0xe109,
                AlertLimitKind::LowSet => 0xe102,
            },
            Command::AlertLimitWrite(kind) => match kind {
                AlertLimitKind::HighSet => 0x611d,
                AlertLimitKind::HighClear => 0x6116,
                AlertLimitKind::LowClear => 0x610b,
                AlertLimitKind::LowSet => 0x6100,
            },
        }
    }

    /// How long to wait after issuing a command before the sensor is ready
    /// for the next bus transaction (result read-out or the next command).
    fn execution_time(&self) -> Duration {
        match *self {
            // Maximum measurement duration across the whole supply range:
            // below 2.4 V (datasheet table 5) each is 0.5 ms longer than at
            // 2.4 V and above (table 4), so these cover both.
            Command::SingleShot(_, repeatability) => match repeatability {
                Repeatability::Low => Duration::from_micros(4500),
                Repeatability::Medium => Duration::from_micros(6500),
                Repeatability::High => Duration::from_micros(15500),
            },
            Command::SoftReset => Duration::from_micros(1500),
            _ => MIN_WAIT_BETWEEN_COMMANDS,
        }
    }
}

/// The I2C general call address. Writing [`GENERAL_CALL_RESET`] to it resets
/// every device on the bus that supports general call.
pub(crate) const GENERAL_CALL_ADDRESS: u8 = 0x00;

/// Second byte of the general call reset sequence (datasheet table 15).
pub(crate) const GENERAL_CALL_RESET: u8 = 0x06;

/// Maximum time from a reset until the sensor is idle (t_SR), in µs.
pub(crate) const RESET_TIME_US: u32 = 1500;

#[cfg(test)]
mod tests {
    use super::*;

    // Expected values are copied from the datasheet (sections 4.3 and 4.5), not
    // derived from `Command::code`, so a mistake in the table cannot agree
    // with itself.

    #[test]
    fn single_shot_codes_match_datasheet() {
        use ClockStretching::{Disabled, Enabled};
        use Repeatability::{High, Low, Medium};
        for (stretching, repeatability, code) in [
            (Enabled, High, 0x2c06),
            (Enabled, Medium, 0x2c0d),
            (Enabled, Low, 0x2c10),
            (Disabled, High, 0x2400),
            (Disabled, Medium, 0x240b),
            (Disabled, Low, 0x2416),
        ] {
            assert_eq!(
                Command::SingleShot(stretching, repeatability).code(),
                code,
                "{stretching:?} {repeatability:?}"
            );
        }
    }

    #[test]
    fn periodic_codes_match_datasheet() {
        use Rate::*;
        use Repeatability::{High, Low, Medium};
        for (rate, repeatability, code) in [
            (R0_5, High, 0x2032),
            (R0_5, Medium, 0x2024),
            (R0_5, Low, 0x202f),
            (R1, High, 0x2130),
            (R1, Medium, 0x2126),
            (R1, Low, 0x212d),
            (R2, High, 0x2236),
            (R2, Medium, 0x2220),
            (R2, Low, 0x222b),
            (R4, High, 0x2334),
            (R4, Medium, 0x2322),
            (R4, Low, 0x2329),
            (R10, High, 0x2737),
            (R10, Medium, 0x2721),
            (R10, Low, 0x272a),
        ] {
            assert_eq!(
                Command::Periodic(rate, repeatability).code(),
                code,
                "{rate:?} {repeatability:?}"
            );
        }
    }

    #[test]
    fn single_shot_waits_match_datasheet() {
        // Maximum measurement duration for a 2.15 V to 2.4 V supply
        // (datasheet table 5), the longest across the supply range. Waiting
        // less than this makes the sensor NACK the read.
        for (repeatability, us) in [
            (Repeatability::High, 15_500),
            (Repeatability::Medium, 6_500),
            (Repeatability::Low, 4_500),
        ] {
            assert_eq!(
                Command::SingleShot(ClockStretching::Disabled, repeatability).execution_time(),
                Duration::from_micros(us),
                "{repeatability:?}"
            );
        }
    }
}
