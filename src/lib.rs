// Enabled only on docs.rs (see `[package.metadata.docs.rs]`), where rustdoc
// runs on nightly; `doc_cfg` is what renders the "Available on crate feature"
// badges on feature-gated items.
#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc = include_str!("../README.md")]
#![deny(unsafe_code, missing_docs)]
#![cfg_attr(not(test), no_std)]

use bitflags::bitflags;
use core::fmt;

/// Provides blocking implementation
pub mod blocking;

/// Provides asynchronous implementation with feature `embedded-hal-async`
#[cfg(feature = "embedded-hal-async")]
#[cfg_attr(docsrs, doc(cfg(feature = "embedded-hal-async")))]
pub mod asynchronous;

mod command;

use embedded_hal::i2c::SevenBitAddress;
use measurements::{Humidity, Temperature};

/// Errors returned by the driver.
pub use sensirion_core::Error;

#[derive(Debug, Clone, Copy, Default)]
/// The sensor’s I2C address
pub enum AddressPin {
    /// The default address is 0x44
    #[default]
    Low,

    /// The optional secondary address is 0x45
    High,
}

impl From<AddressPin> for SevenBitAddress {
    fn from(value: AddressPin) -> Self {
        match value {
            AddressPin::Low => 0x44,
            AddressPin::High => 0x45,
        }
    }
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::Idle {}
    impl Sealed for super::Periodic {}
}

/// Operating mode of the driver, tracked in the type system.
///
/// Implemented only by [`Idle`] and [`Periodic`].
pub trait Mode: sealed::Sealed {
    /// The mode's name, for the driver's [`Debug`](core::fmt::Debug) output.
    const NAME: &'static str;
}

/// Single-shot mode: the sensor is idle between commands. Every command is
/// available: single-shot measurements, heater, status, serial number, alert
/// limits and resets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Idle;

/// Periodic data acquisition mode: the sensor measures on its own schedule.
///
/// Available here: fetching, stopping, soft reset, plus status read/clear and
/// heater on/off. The datasheet (section 4.8) recommends sending Break before
/// any command other than Fetch Data; status and heater are allowed anyway
/// because they are commonly needed while measuring. Single-shot
/// measurements, serial number, alert limits and general call reset require
/// [`Idle`] and are rejected at compile time:
///
/// ```compile_fail
/// # use sensirion_sht3x::{AddressPin, Rate, Repeatability, blocking::Sht3x};
/// # use embedded_hal_mock::eh1::{delay::NoopDelay, i2c};
/// let sensor = Sht3x::new(i2c::Mock::new(&[]), AddressPin::Low, NoopDelay::new());
/// let mut periodic = sensor
///     .periodic_measurement_start(Repeatability::High, Rate::R1)
///     .map_err(|e| e.error)
///     .unwrap();
/// periodic.measure_singleshot(Repeatability::High); // error: idle-only
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Periodic;

impl Mode for Idle {
    const NAME: &'static str = "Idle";
}

impl Mode for Periodic {
    const NAME: &'static str = "Periodic";
}

/// A failed mode transition. The driver is handed back, still in its
/// original mode, so the caller can retry, reset or release the bus.
pub struct ModeChangeError<E: embedded_hal::i2c::Error, S> {
    /// What went wrong on the bus.
    pub error: Error<E>,
    /// The driver, still in the mode it was in before the attempt.
    pub device: S,
}

impl<E: embedded_hal::i2c::Error, S> ModeChangeError<E, S> {
    /// Splits the error into the underlying error and the driver.
    pub fn into_parts(self) -> (Error<E>, S) {
        (self.error, self.device)
    }
}

impl<E: embedded_hal::i2c::Error, S> fmt::Debug for ModeChangeError<E, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModeChangeError")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl<E: embedded_hal::i2c::Error, S> fmt::Display for ModeChangeError<E, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "mode change failed: {}", self.error)
    }
}

impl<E: embedded_hal::i2c::Error, S> core::error::Error for ModeChangeError<E, S> {}

/// When a command with clock stretching is issued, the sensor acknowledges
/// with an ACK upon receiving a read header and then pulls down the SCL
/// line. The SCL line remains pulled down until the measurement is
/// completed. Once finished, the sensor releases the SCL line and
/// transmits the measurement results.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ClockStretching {
    /// Enable clock stretching
    Enabled,

    /// Disable clock stretching
    Disabled,
}

/// The specified repeatability corresponds to three times the standard
/// deviation (3σ) of multiple consecutive measurements, taken at the
/// specified repeatability under constant ambient conditions. It measures
/// the noise present on the sensor's physical output. Various measurement
/// modes provide options for high, medium, or low repeatability.
#[derive(Debug, Clone, Copy)]
pub enum Repeatability {
    /// 3 times the standard deviation: 0.15 °C, 0.21 %RH
    Low,
    /// 3 times the standard deviation: 0.08 °C, 0.15 %RH
    Medium,
    /// 3 times the standard deviation: 0.04 °C, 0.08 %RH
    High,
}

/// Represents the data acquisition rate settings for periodic measurements.
#[derive(Debug, Clone, Copy)]
pub enum Rate {
    /// Rate: 0.5 measurements per second.
    R0_5,
    /// Rate: 1 measurement per second.
    R1,
    /// Rate: 2 measurements per second.
    R2,
    /// Rate: 4 measurements per second.
    R4,
    /// Rate: 10 measurements per second.
    ///
    /// The datasheet warns that the sensor may self-heat at this rate.
    R10,
}

bitflags! {
    /// The status register provides operational status details of the
    /// sensor. It indicates the heater status, alert mode, and execution
    /// status of the last command and write sequence.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Status: u16 {
        /// Indicates an incorrect checksum in the last write operation.
        const WRITE_DATA_CHECKSUM = 1 << 0;

        /// Indicates that the last command was not executed successfully.
        const COMMAND = 1 << 1;

        /// Indicates a system reset was detected.
        const RESET = 1 << 4;

        /// Indicates a temperature tracking alert has occurred.
        const T_TRACKING_ALERT = 1 << 10;

        /// Indicates a relative humidity tracking alert has occurred.
        const RH_TRACKING_ALERT = 1 << 11;

        /// Indicates whether the heater is currently active.
        const HEATER = 1 << 13;

        /// Indicates if any alert is pending.
        const ALERT_PENDING = 1 << 15;
    }
}

impl Status {
    /// Checks if the heater is enabled.
    pub fn heater_enabled(&self) -> bool {
        self.intersects(Status::HEATER)
    }

    /// Determines if there is a write data checksum error.
    pub fn write_data_checksum_error(&self) -> bool {
        self.intersects(Status::WRITE_DATA_CHECKSUM)
    }

    /// Indicates if the last command execution was unsuccessful.
    pub fn command_execution_failed(&self) -> bool {
        self.intersects(Status::COMMAND)
    }

    /// Checks if a system reset was detected.
    pub fn system_reset_detected(&self) -> bool {
        self.intersects(Status::RESET)
    }

    /// Verifies if a temperature tracking alert has occurred.
    pub fn temperature_tracking_alert_occurred(&self) -> bool {
        self.intersects(Status::T_TRACKING_ALERT)
    }

    /// Verifies if a relative humidity tracking alert has occurred.
    pub fn relative_humidity_tracking_alert_occurred(&self) -> bool {
        self.intersects(Status::RH_TRACKING_ALERT)
    }

    /// Checks if any alert is pending.
    pub fn alert_pending(&self) -> bool {
        self.intersects(Status::ALERT_PENDING)
    }

    /// Parses the status register from the 3-byte bus response (word + CRC).
    ///
    /// The CRC is expected to have been validated already.
    pub(crate) fn from_words(buffer: &[u8; 3]) -> Self {
        Status::from_bits_retain(u16::from_be_bytes([buffer[0], buffer[1]]))
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        bitflags::parser::to_writer(self, f)
    }
}

#[cfg(test)]
impl From<Status> for Vec<u8> {
    fn from(value: Status) -> Self {
        word_with_crc(value.bits())
    }
}

/// A measurement as the raw 16-bit sensor words, before conversion.
///
/// Use this on targets without a floating-point unit: the integer
/// accessors avoid `f64` entirely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawMeasurement {
    /// Raw temperature word (`S_T` in the datasheet).
    pub temperature: u16,

    /// Raw relative humidity word (`S_RH` in the datasheet).
    pub humidity: u16,
}

impl RawMeasurement {
    /// Temperature in thousandths of a degree Celsius.
    ///
    /// Uses Sensirion's integer approximation (dividing by 2¹⁶ instead of
    /// 2¹⁶ − 1), which is within 4 m°C of the exact formula and fits in
    /// `i32` arithmetic.
    pub fn temperature_milli_celsius(&self) -> i32 {
        ((21875 * self.temperature as i32) >> 13) - 45000
    }

    /// Relative humidity in thousandths of a percent.
    ///
    /// Uses Sensirion's integer approximation (dividing by 2¹⁶ instead of
    /// 2¹⁶ − 1), which is within 3 m%RH of the exact formula and fits in
    /// `u32` arithmetic.
    pub fn humidity_milli_percent(&self) -> u32 {
        (12500 * self.humidity as u32) >> 13
    }

    /// Parses a measurement from the 6-byte bus response
    /// (temperature word, CRC, humidity word, CRC).
    ///
    /// The CRCs are expected to have been validated already.
    pub(crate) fn from_words(buffer: &[u8; 6]) -> Self {
        RawMeasurement {
            temperature: u16::from_be_bytes([buffer[0], buffer[1]]),
            humidity: u16::from_be_bytes([buffer[3], buffer[4]]),
        }
    }
}

impl From<RawMeasurement> for Measurement {
    fn from(raw: RawMeasurement) -> Self {
        Measurement {
            temperature: temperature_from_raw(raw.temperature),
            relative_humidity: relative_humidity_from_raw(raw.humidity),
        }
    }
}

#[cfg(test)]
impl From<RawMeasurement> for Vec<u8> {
    fn from(value: RawMeasurement) -> Self {
        let mut bytes = word_with_crc(value.temperature);
        bytes.extend(word_with_crc(value.humidity));
        bytes
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Represents a sensor measurement.
pub struct Measurement {
    /// The temperature reported by the sensor.
    pub temperature: Temperature,

    /// The relative humidity reported by the sensor.
    pub relative_humidity: Humidity,
}

#[cfg(test)]
impl From<Measurement> for Vec<u8> {
    fn from(value: Measurement) -> Self {
        RawMeasurement {
            temperature: temperature_to_raw(value.temperature.as_celsius()),
            humidity: humidity_to_raw(value.relative_humidity.as_percent()),
        }
        .into()
    }
}

/// Which of the four alert thresholds to read or write.
///
/// The ALERT pin rises when a reading passes a *set* limit and falls again
/// when it passes back over the matching *clear* limit, which gives
/// hysteresis. Alerts are only evaluated in periodic mode.
///
/// To disable alerting for temperature or humidity, set its [`LowSet`]
/// limit above its [`HighSet`] limit.
///
/// [`LowSet`]: AlertLimitKind::LowSet
/// [`HighSet`]: AlertLimitKind::HighSet
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertLimitKind {
    /// Alert turns on above this limit (default 80 %RH / 60 °C).
    HighSet,
    /// High alert turns off below this limit (default ≈79 %RH / 58 °C).
    HighClear,
    /// Low alert turns off above this limit (default ≈22 %RH / −9 °C).
    LowClear,
    /// Alert turns on below this limit (default ≈20 %RH / −10 °C).
    LowSet,
}

/// One alert threshold, holding both a temperature and a humidity limit.
///
/// The sensor stores each limit in a single 16-bit word: the 7 most
/// significant bits of the raw humidity value and the 9 most significant
/// bits of the raw temperature value. Limits therefore have a resolution
/// of about 0.78 %RH and 0.34 °C: constructors round to the nearest step,
/// and values read back are the lower edge of their step (as the Linux
/// driver reports them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlertLimit(u16);

impl AlertLimit {
    /// Wraps a raw limit word as stored by the sensor.
    pub const fn from_raw(raw: u16) -> Self {
        AlertLimit(raw)
    }

    /// The raw limit word as stored by the sensor.
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// Builds a limit from temperature in m°C and relative humidity in
    /// m%RH, without floating point. Out-of-range values are clamped to the
    /// sensor's range (−45…130 °C, 0…100 %RH).
    pub fn from_milli(temperature_milli_celsius: i32, humidity_milli_percent: u32) -> Self {
        let t = (i64::from(temperature_milli_celsius) + 45_000) * 65_535 / 175_000;
        let h = i64::from(humidity_milli_percent) * 65_535 / 100_000;
        Self::from_raw_values(t.clamp(0, 65_535) as u16, h.clamp(0, 65_535) as u16)
    }

    /// Builds a limit from a temperature and a relative humidity.
    /// Out-of-range values are clamped to the sensor's range.
    pub fn new(temperature: Temperature, humidity: Humidity) -> Self {
        Self::from_raw_values(
            temperature_to_raw(temperature.as_celsius()),
            humidity_to_raw(humidity.as_percent()),
        )
    }

    /// The temperature limit in m°C.
    pub fn temperature_milli_celsius(self) -> i32 {
        self.as_raw_measurement().temperature_milli_celsius()
    }

    /// The humidity limit in m%RH.
    pub fn humidity_milli_percent(self) -> u32 {
        self.as_raw_measurement().humidity_milli_percent()
    }

    /// The temperature limit.
    pub fn temperature(self) -> Temperature {
        temperature_from_raw(self.as_raw_measurement().temperature)
    }

    /// The humidity limit.
    pub fn humidity(self) -> Humidity {
        relative_humidity_from_raw(self.as_raw_measurement().humidity)
    }

    /// Packs raw values into a limit word, rounding each to the nearest
    /// representable step so that a decoded limit re-encodes unchanged.
    fn from_raw_values(temperature: u16, humidity: u16) -> Self {
        let t_bits = ((u32::from(temperature) + 64) >> 7).min(0x1ff);
        let h_bits = ((u32::from(humidity) + 256) >> 9).min(0x7f);
        AlertLimit(((h_bits << 9) | t_bits) as u16)
    }

    fn as_raw_measurement(self) -> RawMeasurement {
        RawMeasurement {
            temperature: (self.0 & 0x01ff) << 7,
            humidity: self.0 & 0xfe00,
        }
    }
}

/// Converts a raw sensor measurement into a [`measurements::Temperature`].
fn temperature_from_raw(raw: u16) -> Temperature {
    Temperature::from_celsius(-45.0 + 175.0 * raw as f64 / u16::MAX as f64)
}

/// Converts a raw sensor measurement into a [`measurements::Humidity`].
fn relative_humidity_from_raw(raw: u16) -> Humidity {
    Humidity::from_percent(raw as f64 / u16::MAX as f64 * 100.0)
}

/// Converts °C to the sensor's raw temperature scale, clamping to range.
fn temperature_to_raw(celsius: f64) -> u16 {
    let raw = (celsius + 45.0) * u16::MAX as f64 / 175.0;
    raw.clamp(0.0, u16::MAX as f64) as u16
}

/// Converts %RH to the sensor's raw humidity scale, clamping to range.
fn humidity_to_raw(percent: f64) -> u16 {
    let raw = percent * u16::MAX as f64 / 100.0;
    raw.clamp(0.0, u16::MAX as f64) as u16
}

/// A word followed by its CRC, as sent on the bus (test helper).
#[cfg(test)]
pub(crate) fn word_with_crc(word: u16) -> Vec<u8> {
    let bytes = word.to_be_bytes();
    vec![bytes[0], bytes[1], sensirion_i2c::crc8::calculate(&bytes)]
}

#[cfg(test)]
mod tests {
    use ctor::ctor;
    use embedded_hal::i2c::SevenBitAddress;
    use env_logger::{Builder, Env};

    use crate::{
        relative_humidity_from_raw, temperature_from_raw, AddressPin, AlertLimit, Measurement,
        RawMeasurement, Status,
    };

    #[ctor]
    fn init_logger() {
        let _ = Builder::from_env(Env::default()).try_init();
    }

    #[test]
    fn test_temperature_from_raw() {
        let temperature = temperature_from_raw(35576);
        assert!(
            (49.9..50.0).contains(&temperature.as_celsius()),
            "Expected 50ºC"
        );
    }

    #[test]
    fn test_humidity_from_raw() {
        let relative_humidity = relative_humidity_from_raw(32767);
        assert!(
            (49.9..50.0).contains(&relative_humidity.as_percent()),
            "Expected 50% humidity"
        );
    }

    #[test]
    fn test_raw_measurement_from_words() {
        // Temperature word 0x6666 (-45 + 175 * 0x6666 / 0xffff = 25 °C),
        // humidity word 0x8000 (~50 %RH). CRC bytes are ignored by the parser.
        let raw = RawMeasurement::from_words(&[0x66, 0x66, 0x93, 0x80, 0x00, 0xa2]);
        assert_eq!(
            raw,
            RawMeasurement {
                temperature: 0x6666,
                humidity: 0x8000
            }
        );

        let measurement = Measurement::from(raw);
        assert!((measurement.temperature.as_celsius() - 25.0).abs() < 0.01);
        assert!((measurement.relative_humidity.as_percent() - 50.0).abs() < 0.01);
    }

    #[test]
    fn test_measurement_extremes() {
        let min = Measurement::from(RawMeasurement {
            temperature: 0,
            humidity: 0,
        });
        assert!((min.temperature.as_celsius() - -45.0).abs() < f64::EPSILON);
        assert!(min.relative_humidity.as_percent().abs() < f64::EPSILON);

        let max = Measurement::from(RawMeasurement {
            temperature: 0xffff,
            humidity: 0xffff,
        });
        assert!((max.temperature.as_celsius() - 130.0).abs() < 1e-9);
        assert!((max.relative_humidity.as_percent() - 100.0).abs() < 1e-9);
    }

    #[test]
    fn test_integer_conversion_matches_float_within_tolerance() {
        for raw in 0..=u16::MAX {
            let r = RawMeasurement {
                temperature: raw,
                humidity: raw,
            };
            let exact = Measurement::from(r);
            let t_err = (r.temperature_milli_celsius() as f64
                - exact.temperature.as_celsius() * 1000.0)
                .abs();
            let h_err = (r.humidity_milli_percent() as f64
                - exact.relative_humidity.as_percent() * 1000.0)
                .abs();
            assert!(t_err < 4.0, "raw {raw}: temperature off by {t_err} m°C");
            assert!(h_err < 3.0, "raw {raw}: humidity off by {h_err} m%RH");
        }
    }

    #[test]
    fn test_integer_conversion_endpoints() {
        let r = RawMeasurement {
            temperature: 0,
            humidity: 0,
        };
        assert_eq!(r.temperature_milli_celsius(), -45000);
        assert_eq!(r.humidity_milli_percent(), 0);
    }

    #[test]
    fn test_alert_limit_encoding_matches_datasheet() {
        // Default limits from the alert-mode app note. (Its "79 %RH / 58 °C"
        // high-clear default, 0xc92d, actually decodes to 78.1 %RH.)
        assert_eq!(AlertLimit::from_milli(60_000, 80_000).raw(), 0xcd33);
        assert_eq!(AlertLimit::from_milli(-9_000, 22_000).raw(), 0x3869);
        assert_eq!(AlertLimit::from_milli(-10_000, 20_000).raw(), 0x3466);
    }

    #[test]
    fn test_alert_limit_decodes_datasheet_defaults() {
        // (word, °C, %RH) from the app note's default-limit table. The table's
        // labels are approximate (0xc92d is 78.1 %RH, labelled 79 %RH).
        for (word, t, h) in [
            (0xcd33, 60.0, 80.0),
            (0xc92d, 58.0, 79.0),
            (0x3869, -9.0, 22.0),
            (0x3466, -10.0, 20.0),
        ] {
            let limit = AlertLimit::from_raw(word);
            assert!(
                (limit.temperature().as_celsius() - t).abs() < 0.35,
                "{word:#x}"
            );
            assert!((limit.humidity().as_percent() - h).abs() < 1.0, "{word:#x}");
        }
    }

    #[test]
    fn test_alert_limit_float_and_integer_constructors_agree() {
        use measurements::{Humidity, Temperature};
        let float = AlertLimit::new(
            Temperature::from_celsius(60.0),
            Humidity::from_percent(80.0),
        );
        assert_eq!(float, AlertLimit::from_milli(60_000, 80_000));
    }

    #[test]
    fn test_alert_limit_clamps() {
        assert_eq!(AlertLimit::from_milli(-100_000, 0).raw(), 0x0000);
        assert_eq!(AlertLimit::from_milli(200_000, 150_000).raw(), 0xffff);
    }

    #[test]
    fn test_alert_limit_round_trips_for_every_word() {
        use measurements::{Humidity, Temperature};
        for word in 0..=u16::MAX {
            let limit = AlertLimit::from_raw(word);
            assert_eq!(
                AlertLimit::from_milli(
                    limit.temperature_milli_celsius(),
                    limit.humidity_milli_percent()
                ),
                limit,
                "integer round trip of {word:#06x}"
            );
            assert_eq!(
                AlertLimit::new(
                    Temperature::from_celsius(limit.temperature().as_celsius()),
                    Humidity::from_percent(limit.humidity().as_percent())
                ),
                limit,
                "float round trip of {word:#06x}"
            );
        }
    }

    #[test]
    fn test_status_from_words() {
        let status = Status::from_words(&[0x20, 0x10, 0x00]);
        assert!(status.heater_enabled());
        assert!(status.system_reset_detected());
        assert!(!status.alert_pending());
        assert!(!status.command_execution_failed());
    }

    #[test]
    fn test_address_pin() {
        assert_eq!(SevenBitAddress::from(AddressPin::Low), 0x44);
        assert_eq!(SevenBitAddress::from(AddressPin::High), 0x45);
        assert_eq!(SevenBitAddress::from(AddressPin::default()), 0x44);
    }
}
