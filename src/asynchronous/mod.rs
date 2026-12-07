//! Asynchronous driver, available with the `embedded-hal-async` feature.
//!
//! The mirror of [`crate::blocking`]: the same methods, awaited, and the same
//! [`Idle`]/[`Periodic`] typestate. This example drives it with `futures`'
//! executor so it runs on a host; on a target it would be an embassy task or
//! whatever your runtime provides.
//!
//! ```rust,no_run
//! use embedded_hal_mock::eh1::{delay::NoopDelay, i2c};
//! use sensirion_sht3x::{asynchronous::Sht3x, AddressPin, Rate, Repeatability};
//!
//! futures::executor::block_on(async {
//!     // Replace these two with your platform's async I2C bus and delay
//!     // provider; nothing below changes.
//!     let mut sensor = Sht3x::new(i2c::Mock::new(&[]), AddressPin::Low, NoopDelay::new());
//!
//!     let measurement = sensor.measure_singleshot(Repeatability::High).await.unwrap();
//!     println!(
//!         "{:.2} °C, {:.2} %RH",
//!         measurement.temperature.as_celsius(),
//!         measurement.relative_humidity.as_percent(),
//!     );
//!
//!     // Periodic mode is a typestate here too: the idle driver is consumed
//!     // and a periodic one returned, so the commands the datasheet forbids
//!     // while measuring do not exist on it.
//!     let mut periodic = sensor
//!         .periodic_measurement_start(Repeatability::High, Rate::R1)
//!         .await
//!         .map_err(|e| e.error)
//!         .unwrap();
//!
//!     let measurement = periodic.periodic_measurement_fetch().await.unwrap();
//!     println!("{:.2} °C", measurement.temperature.as_celsius());
//!
//!     let sensor = periodic
//!         .periodic_measurement_stop()
//!         .await
//!         .map_err(|e| e.error)
//!         .unwrap();
//!     let (_i2c, _delay) = sensor.release();
//! });
//! ```
//!
//! See `examples/asynchronous.rs` for the same sequence as a program that runs.

use crate::{
    command::{Command, GENERAL_CALL_ADDRESS, GENERAL_CALL_RESET, RESET_TIME_US},
    AddressPin, AlertLimit, AlertLimitKind, ClockStretching, Idle, Measurement, Mode,
    ModeChangeError, Periodic, Rate, RawMeasurement, Repeatability, Status,
};
use core::{fmt, marker::PhantomData};
use embedded_hal_async::i2c::SevenBitAddress;
use sensirion_core::{asynchronous::SensirionI2c, Error};

/// An async driver for the SHT3x.
///
/// `M` is the sensor's operating mode, either [`Idle`] (the default) or
/// [`Periodic`]. Starting and stopping periodic acquisition consumes the
/// driver and returns it in the new mode, so commands the datasheet says
/// not to send during periodic acquisition are not available then.
///
/// If the sensor may have been left in periodic mode (for example after a
/// microcontroller reset without a power cycle), call
/// [`soft_reset`](Sht3x::soft_reset) after [`new`](Sht3x::new).
pub struct Sht3x<I2C, D, M = Idle> {
    i2c: I2C,
    address: SevenBitAddress,
    delay: D,
    mode: PhantomData<M>,
}

impl<I2C, D, M> SensirionI2c<I2C, D> for Sht3x<I2C, D, M>
where
    I2C: embedded_hal_async::i2c::I2c,
    D: embedded_hal_async::delay::DelayNs,
    M: Mode,
{
    fn i2c(&mut self) -> &mut I2C {
        &mut self.i2c
    }

    fn address(&self) -> SevenBitAddress {
        self.address
    }

    fn delay(&mut self) -> &mut D {
        &mut self.delay
    }
}

impl<I2C, D, M: Mode> fmt::Debug for Sht3x<I2C, D, M> {
    /// Reports the address and the mode. The bus and delay providers are left
    /// out deliberately, so that printing a driver does not require
    /// `I2C: Debug`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sht3x")
            .field("address", &self.address)
            .field("mode", &M::NAME)
            .finish_non_exhaustive()
    }
}

impl<I2C, D, M: Mode> Sht3x<I2C, D, M> {
    /// Releases the I2C bus and delay provider.
    pub fn release(self) -> (I2C, D) {
        (self.i2c, self.delay)
    }

    fn into_mode<N: Mode>(self) -> Sht3x<I2C, D, N> {
        Sht3x {
            i2c: self.i2c,
            address: self.address,
            delay: self.delay,
            mode: PhantomData,
        }
    }
}

impl<I2C, D, M> Sht3x<I2C, D, M>
where
    I2C: embedded_hal_async::i2c::I2c,
    D: embedded_hal_async::delay::DelayNs,
    M: Mode,
{
    /// Sends `command` and, if it succeeds, moves the driver to mode `N`.
    #[allow(clippy::type_complexity)]
    async fn transition<N: Mode>(
        mut self,
        command: Command,
    ) -> Result<Sht3x<I2C, D, N>, ModeChangeError<I2C::Error, Self>> {
        match self.write_command(command).await {
            Ok(()) => Ok(self.into_mode()),
            Err(error) => Err(ModeChangeError {
                error,
                device: self,
            }),
        }
    }
}

/// Commands available in both [`Idle`] and [`Periodic`] mode.
///
/// In periodic mode the datasheet (section 4.8) recommends sending Break
/// before any command other than Fetch Data. These are allowed anyway because
/// they are commonly needed while measuring (reading which alert fired,
/// clearing condensation with the heater); stop periodic acquisition first if
/// you want to follow the datasheet strictly.
impl<I2C, D, M> Sht3x<I2C, D, M>
where
    I2C: embedded_hal_async::i2c::I2c,
    D: embedded_hal_async::delay::DelayNs,
    M: Mode,
{
    /// Enable the onboard heater.
    pub async fn heater_enable(&mut self) -> Result<(), Error<I2C::Error>> {
        self.write_command(Command::HeaterEnable).await
    }

    /// Disable the onboard heater.
    pub async fn heater_disable(&mut self) -> Result<(), Error<I2C::Error>> {
        self.write_command(Command::HeaterDisable).await
    }

    /// Read the contents of the status register.
    pub async fn status_fetch(&mut self) -> Result<Status, Error<I2C::Error>> {
        let mut buffer = [0u8; 3];
        self.read_command(Command::StatusFetch, &mut buffer).await?;
        Ok(Status::from_words(&buffer))
    }

    /// Clear the status register.
    pub async fn status_clear(&mut self) -> Result<(), Error<I2C::Error>> {
        self.write_command(Command::StatusClear).await
    }
}

impl<I2C, D> Sht3x<I2C, D, Idle>
where
    I2C: embedded_hal_async::i2c::I2c,
    D: embedded_hal_async::delay::DelayNs,
{
    /// Instantiate a new async SHT3x device driver at the address selected
    /// by the sensor's ADDR pin.
    ///
    /// This sends nothing to the sensor. After power is applied the sensor
    /// needs up to 1.5 ms (t_PU, datasheet tables 4 and 5) before it accepts
    /// commands, so allow for that if the first command follows power-up
    /// immediately.
    pub fn new(i2c: I2C, address: AddressPin, delay: D) -> Self {
        Self::new_with_address(i2c, address.into(), delay)
    }

    /// Instantiate a new async SHT3x device driver at a raw 7-bit address.
    pub fn new_with_address(i2c: I2C, address: SevenBitAddress, delay: D) -> Self {
        Self {
            i2c,
            address,
            delay,
            mode: PhantomData,
        }
    }

    /// Perform a single-shot measurement with the given repeatability.
    pub async fn measure_singleshot(
        &mut self,
        repeatability: Repeatability,
    ) -> Result<Measurement, Error<I2C::Error>> {
        self.measure_singleshot_raw(repeatability)
            .await
            .map(Measurement::from)
    }

    /// Perform a single-shot measurement and return the raw sensor words.
    pub async fn measure_singleshot_raw(
        &mut self,
        repeatability: Repeatability,
    ) -> Result<RawMeasurement, Error<I2C::Error>> {
        let mut buffer = [0u8; 6];
        self.read_command(
            Command::SingleShot(ClockStretching::Disabled, repeatability),
            &mut buffer,
        )
        .await?;
        Ok(RawMeasurement::from_words(&buffer))
    }

    /// Perform a single-shot measurement with clock stretching.
    ///
    /// The bus controller must support clock stretching.
    pub async fn measure_singleshot_with_clock_stretching(
        &mut self,
        repeatability: Repeatability,
    ) -> Result<Measurement, Error<I2C::Error>> {
        self.measure_singleshot_with_clock_stretching_raw(repeatability)
            .await
            .map(Measurement::from)
    }

    /// Perform a single-shot measurement with clock stretching and return
    /// the raw sensor words.
    ///
    /// The bus controller must support clock stretching.
    pub async fn measure_singleshot_with_clock_stretching_raw(
        &mut self,
        repeatability: Repeatability,
    ) -> Result<RawMeasurement, Error<I2C::Error>> {
        let mut buffer = [0u8; 6];
        self.read_command_clock_stretching(
            Command::SingleShot(ClockStretching::Enabled, repeatability),
            &mut buffer,
        )
        .await?;
        Ok(RawMeasurement::from_words(&buffer))
    }

    /// Start periodic measurements, moving the driver into [`Periodic`] mode.
    ///
    /// On failure the driver is returned, still idle, inside the error.
    #[allow(clippy::type_complexity)]
    pub async fn periodic_measurement_start(
        self,
        repeatability: Repeatability,
        rate: Rate,
    ) -> Result<Sht3x<I2C, D, Periodic>, ModeChangeError<I2C::Error, Self>> {
        self.transition(Command::Periodic(rate, repeatability))
            .await
    }

    /// Start periodic measurements at 4 Hz using Accelerated Response Time
    /// (ART), moving the driver into [`Periodic`] mode.
    ///
    /// On failure the driver is returned, still idle, inside the error.
    #[allow(clippy::type_complexity)]
    pub async fn periodic_measurement_start_with_art(
        self,
    ) -> Result<Sht3x<I2C, D, Periodic>, ModeChangeError<I2C::Error, Self>> {
        self.transition(Command::PeriodicWithART).await
    }

    /// Issue a soft reset to the device. Alert limits return to their
    /// defaults.
    pub async fn soft_reset(&mut self) -> Result<(), Error<I2C::Error>> {
        self.write_command(Command::SoftReset).await
    }

    /// Reset **every device on the bus** that supports the I2C general call,
    /// by writing `0x06` to address `0x00`. Functionally identical to
    /// pulsing the nRESET pin. Waits for the sensor's reset time afterwards.
    pub async fn general_call_reset(&mut self) -> Result<(), Error<I2C::Error>> {
        self.i2c
            .write(GENERAL_CALL_ADDRESS, &[GENERAL_CALL_RESET])
            .await
            .map_err(Error::I2c)?;
        self.delay.delay_us(RESET_TIME_US).await;
        Ok(())
    }

    /// Read the sensor's unique 32-bit serial number.
    pub async fn serial_number(&mut self) -> Result<u32, Error<I2C::Error>> {
        let mut buffer = [0u8; 6];
        self.read_command(Command::SerialNumberFetch, &mut buffer)
            .await?;
        Ok(u32::from_be_bytes([
            buffer[0], buffer[1], buffer[3], buffer[4],
        ]))
    }

    /// Read one of the four alert limits.
    pub async fn alert_limit(
        &mut self,
        kind: AlertLimitKind,
    ) -> Result<AlertLimit, Error<I2C::Error>> {
        let mut buffer = [0u8; 3];
        self.read_command(Command::AlertLimitFetch(kind), &mut buffer)
            .await?;
        Ok(AlertLimit::from_raw(u16::from_be_bytes([
            buffer[0], buffer[1],
        ])))
    }

    /// Write one of the four alert limits. Limits are volatile: a reset or
    /// power cycle restores the defaults.
    pub async fn set_alert_limit(
        &mut self,
        kind: AlertLimitKind,
        limit: AlertLimit,
    ) -> Result<(), Error<I2C::Error>> {
        self.write_command_with_args(Command::AlertLimitWrite(kind), &[limit.raw()])
            .await
    }
}

impl<I2C, D> Sht3x<I2C, D, Periodic>
where
    I2C: embedded_hal_async::i2c::I2c,
    D: embedded_hal_async::delay::DelayNs,
{
    /// Fetch the latest periodic measurement.
    ///
    /// Each measurement can be fetched once. If no new measurement is ready
    /// the sensor NACKs the read, which surfaces as
    /// [`Error::I2c`] with a `NoAcknowledge` kind; poll no faster than the
    /// configured [`Rate`].
    pub async fn periodic_measurement_fetch(&mut self) -> Result<Measurement, Error<I2C::Error>> {
        self.periodic_measurement_fetch_raw()
            .await
            .map(Measurement::from)
    }

    /// Fetch the latest periodic measurement as raw sensor words.
    ///
    /// See [`periodic_measurement_fetch`](Self::periodic_measurement_fetch)
    /// for behaviour when no new measurement is ready.
    pub async fn periodic_measurement_fetch_raw(
        &mut self,
    ) -> Result<RawMeasurement, Error<I2C::Error>> {
        let mut buffer = [0u8; 6];
        self.read_command(Command::FetchData, &mut buffer).await?;
        Ok(RawMeasurement::from_words(&buffer))
    }

    /// Stop periodic measurements (Break), returning the driver to [`Idle`].
    ///
    /// On failure the driver is returned, still periodic, inside the error.
    #[allow(clippy::type_complexity)]
    pub async fn periodic_measurement_stop(
        self,
    ) -> Result<Sht3x<I2C, D, Idle>, ModeChangeError<I2C::Error, Self>> {
        self.transition(Command::Break).await
    }

    /// Issue a soft reset, which also stops periodic measurements and
    /// returns the driver to [`Idle`].
    ///
    /// On failure the driver is returned, still periodic, inside the error.
    #[allow(clippy::type_complexity)]
    pub async fn soft_reset(
        self,
    ) -> Result<Sht3x<I2C, D, Idle>, ModeChangeError<I2C::Error, Self>> {
        self.transition(Command::SoftReset).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{word_with_crc, AddressPin};
    use core::ops::AsyncFnOnce;
    use embedded_hal_async::i2c::{ErrorKind, NoAcknowledgeSource};
    use embedded_hal_mock::eh1::{
        delay::{CheckedDelay, Transaction as DelayTransaction},
        i2c::{Mock as I2cMock, Transaction},
    };
    use measurements::{Humidity, Temperature};
    use sensirion_core::SensirionCommand;

    const ADDRESS: SevenBitAddress = 0x44;
    const MIN_WAIT_NS: u32 = 1_000_000;

    type TestDevice<'a> = Sht3x<&'a mut I2cMock, &'a mut CheckedDelay>;

    /// Run `action` against a driver backed by mocks that verify both the bus
    /// traffic and every delay the driver performs.
    fn run<T: AsyncFnOnce(TestDevice)>(
        address: AddressPin,
        i2c_expectations: &[Transaction],
        delay_expectations: &[DelayTransaction],
        action: T,
    ) {
        let mut i2c = I2cMock::new(i2c_expectations);
        let mut delay = CheckedDelay::new(delay_expectations);
        futures::executor::block_on(action(Sht3x::new(&mut i2c, address, &mut delay)));
        i2c.done();
        delay.done();
    }

    fn write(command: Command) -> Transaction {
        Transaction::write(ADDRESS, command.code().to_be_bytes().to_vec())
    }

    fn min_wait() -> DelayTransaction {
        DelayTransaction::delay_ns(MIN_WAIT_NS)
    }

    fn sample_measurement() -> Measurement {
        Measurement {
            temperature: Temperature::from_celsius(50.0),
            relative_humidity: Humidity::from_percent(50.0),
        }
    }

    fn assert_close(actual: Measurement, expected: Measurement) {
        assert!(
            (actual.relative_humidity.as_percent() - expected.relative_humidity.as_percent()).abs()
                < 0.01
        );
        assert!((actual.temperature.as_celsius() - expected.temperature.as_celsius()).abs() < 0.01);
    }

    fn nack() -> ErrorKind {
        ErrorKind::NoAcknowledge(NoAcknowledgeSource::Address)
    }

    #[test]
    fn test_secondary_address() {
        let command = Command::HeaterEnable;
        run(
            AddressPin::High,
            &[Transaction::write(
                0x45,
                command.code().to_be_bytes().to_vec(),
            )],
            &[min_wait()],
            async |mut device| device.heater_enable().await.unwrap(),
        );
    }

    #[test]
    fn test_new_accepts_raw_address() {
        let mut i2c = I2cMock::new(&[Transaction::write(0x45, vec![0x30, 0x6d])]);
        let mut delay = CheckedDelay::new(&[min_wait()]);
        let mut device = Sht3x::new_with_address(&mut i2c, 0x45, &mut delay);
        futures::executor::block_on(device.heater_enable()).unwrap();
        let (i2c, delay) = device.release();
        i2c.done();
        delay.done();
    }

    #[test]
    fn test_command_measure_singleshot() {
        let measurement = sample_measurement();
        run(
            AddressPin::Low,
            &[
                // Datasheet section 4.3: high repeatability, no clock stretching.
                Transaction::write(ADDRESS, vec![0x24, 0x00]),
                Transaction::read(ADDRESS, measurement.into()),
            ],
            &[DelayTransaction::delay_ns(15_500_000)],
            async |mut device| {
                assert_close(
                    device
                        .measure_singleshot(Repeatability::High)
                        .await
                        .unwrap(),
                    measurement,
                )
            },
        );
    }

    #[test]
    fn test_command_measure_singleshot_raw() {
        let raw = RawMeasurement {
            temperature: 0x6666,
            humidity: 0x8000,
        };
        run(
            AddressPin::Low,
            &[
                // Datasheet section 4.3: low repeatability, no clock stretching.
                Transaction::write(ADDRESS, vec![0x24, 0x16]),
                Transaction::read(ADDRESS, raw.into()),
            ],
            &[DelayTransaction::delay_ns(4_500_000)],
            async |mut device| {
                let got = device
                    .measure_singleshot_raw(Repeatability::Low)
                    .await
                    .unwrap();
                assert_eq!(got, raw);
                assert_eq!(got.temperature_milli_celsius(), 24_998);
                assert_eq!(got.humidity_milli_percent(), 50_000);
            },
        );
    }

    #[test]
    fn test_command_measure_singleshot_with_clock_stretching() {
        let measurement = sample_measurement();
        let command = Command::SingleShot(ClockStretching::Enabled, Repeatability::Medium).code();
        run(
            AddressPin::Low,
            &[
                Transaction::transaction_start(ADDRESS),
                Transaction::write(ADDRESS, command.to_be_bytes().to_vec()),
                Transaction::read(ADDRESS, measurement.into()),
                Transaction::transaction_end(ADDRESS),
            ],
            // Clock stretching: the sensor holds SCL, so the driver must not delay.
            &[],
            async |mut device| {
                assert_close(
                    device
                        .measure_singleshot_with_clock_stretching(Repeatability::Medium)
                        .await
                        .unwrap(),
                    measurement,
                )
            },
        );
    }

    #[test]
    fn test_command_measure_singleshot_with_clock_stretching_bad_crc() {
        let mut response: Vec<u8> = sample_measurement().into();
        response[2] ^= 0xff;
        let command = Command::SingleShot(ClockStretching::Enabled, Repeatability::High).code();
        run(
            AddressPin::Low,
            &[
                Transaction::transaction_start(ADDRESS),
                Transaction::write(ADDRESS, command.to_be_bytes().to_vec()),
                Transaction::read(ADDRESS, response),
                Transaction::transaction_end(ADDRESS),
            ],
            &[],
            async |mut device| {
                assert!(matches!(
                    device
                        .measure_singleshot_with_clock_stretching_raw(Repeatability::High)
                        .await,
                    Err(Error::Crc)
                ))
            },
        );
    }

    #[test]
    fn test_periodic_start_fetch_stop() {
        let measurement = sample_measurement();
        run(
            AddressPin::Low,
            &[
                write(Command::Periodic(Rate::R1, Repeatability::High)),
                write(Command::FetchData),
                Transaction::read(ADDRESS, measurement.into()),
                write(Command::Break),
                write(Command::HeaterEnable),
            ],
            &[min_wait(), min_wait(), min_wait(), min_wait()],
            async |device| {
                let mut periodic = device
                    .periodic_measurement_start(Repeatability::High, Rate::R1)
                    .await
                    .unwrap();
                assert_close(
                    periodic.periodic_measurement_fetch().await.unwrap(),
                    measurement,
                );
                let mut idle = periodic.periodic_measurement_stop().await.unwrap();
                // Back in idle mode, configuration commands are available again.
                idle.heater_enable().await.unwrap();
            },
        );
    }

    #[test]
    fn test_periodic_start_with_art() {
        run(
            AddressPin::Low,
            &[write(Command::PeriodicWithART)],
            &[min_wait()],
            async |device| {
                device.periodic_measurement_start_with_art().await.unwrap();
            },
        );
    }

    #[test]
    fn test_periodic_start_failure_returns_idle_device() {
        run(
            AddressPin::Low,
            &[
                write(Command::Periodic(Rate::R10, Repeatability::Low)).with_error(nack()),
                write(Command::HeaterDisable),
            ],
            // The failed write does not wait.
            &[min_wait()],
            async |device| {
                let (error, mut idle) = device
                    .periodic_measurement_start(Repeatability::Low, Rate::R10)
                    .await
                    .map(|_| ())
                    .unwrap_err()
                    .into_parts();
                assert!(matches!(error, Error::I2c(ErrorKind::NoAcknowledge(_))));
                idle.heater_disable().await.unwrap();
            },
        );
    }

    #[test]
    fn test_periodic_fetch_without_new_data_nacks() {
        run(
            AddressPin::Low,
            &[
                write(Command::PeriodicWithART),
                write(Command::FetchData),
                Transaction::read(ADDRESS, vec![0; 6]).with_error(nack()),
            ],
            &[min_wait(), min_wait()],
            async |device| {
                let mut periodic = device.periodic_measurement_start_with_art().await.unwrap();
                assert!(matches!(
                    periodic.periodic_measurement_fetch_raw().await,
                    Err(Error::I2c(ErrorKind::NoAcknowledge(_)))
                ));
            },
        );
    }

    #[test]
    fn test_periodic_fetch_bad_crc() {
        let mut response: Vec<u8> = sample_measurement().into();
        response[5] ^= 0xff;
        run(
            AddressPin::Low,
            &[
                write(Command::PeriodicWithART),
                write(Command::FetchData),
                Transaction::read(ADDRESS, response),
            ],
            &[min_wait(), min_wait()],
            async |device| {
                let mut periodic = device.periodic_measurement_start_with_art().await.unwrap();
                assert!(matches!(
                    periodic.periodic_measurement_fetch().await,
                    Err(Error::Crc)
                ));
            },
        );
    }

    #[test]
    fn test_periodic_allows_status_and_heater() {
        let status = Status::ALERT_PENDING | Status::T_TRACKING_ALERT;
        run(
            AddressPin::Low,
            &[
                write(Command::PeriodicWithART),
                write(Command::StatusFetch),
                Transaction::read(ADDRESS, status.into()),
                write(Command::StatusClear),
                write(Command::HeaterEnable),
                write(Command::HeaterDisable),
            ],
            &[min_wait(), min_wait(), min_wait(), min_wait(), min_wait()],
            async |device| {
                let mut periodic = device.periodic_measurement_start_with_art().await.unwrap();
                assert_eq!(periodic.status_fetch().await.unwrap(), status);
                periodic.status_clear().await.unwrap();
                periodic.heater_enable().await.unwrap();
                periodic.heater_disable().await.unwrap();
            },
        );
    }

    #[test]
    fn test_periodic_soft_reset_returns_idle() {
        run(
            AddressPin::Low,
            &[write(Command::PeriodicWithART), write(Command::SoftReset)],
            &[min_wait(), DelayTransaction::delay_ns(1_500_000)],
            async |device| {
                let periodic = device.periodic_measurement_start_with_art().await.unwrap();
                let _idle: TestDevice = periodic.soft_reset().await.unwrap();
            },
        );
    }

    #[test]
    fn test_command_heater_disable() {
        run(
            AddressPin::Low,
            &[write(Command::HeaterDisable)],
            &[min_wait()],
            async |mut device| device.heater_disable().await.unwrap(),
        );
    }

    #[test]
    fn test_command_heater_enable() {
        run(
            AddressPin::Low,
            &[write(Command::HeaterEnable)],
            &[min_wait()],
            async |mut device| device.heater_enable().await.unwrap(),
        );
    }

    #[test]
    fn test_command_soft_reset() {
        run(
            AddressPin::Low,
            &[write(Command::SoftReset)],
            &[DelayTransaction::delay_ns(1_500_000)],
            async |mut device| device.soft_reset().await.unwrap(),
        );
    }

    #[test]
    fn test_general_call_reset() {
        run(
            AddressPin::Low,
            &[Transaction::write(0x00, vec![0x06])],
            &[DelayTransaction::delay_ns(1_500_000)],
            async |mut device| device.general_call_reset().await.unwrap(),
        );
    }

    #[test]
    fn test_command_status() {
        let status = Status::HEATER | Status::ALERT_PENDING | Status::RESET;
        run(
            AddressPin::Low,
            &[
                write(Command::StatusFetch),
                Transaction::read(ADDRESS, status.into()),
            ],
            &[min_wait()],
            async |mut device| {
                let i2c_status = device.status_fetch().await.unwrap();
                assert_eq!(i2c_status, status);
                assert!(i2c_status.heater_enabled());
                assert!(i2c_status.alert_pending());
                assert!(i2c_status.system_reset_detected());
                assert!(!i2c_status.write_data_checksum_error());
                assert!(!i2c_status.command_execution_failed());
                assert!(!i2c_status.temperature_tracking_alert_occurred());
                assert!(!i2c_status.relative_humidity_tracking_alert_occurred());
            },
        );
    }

    #[test]
    fn test_command_status_clear() {
        run(
            AddressPin::Low,
            &[write(Command::StatusClear)],
            &[min_wait()],
            async |mut device| device.status_clear().await.unwrap(),
        );
    }

    #[test]
    fn test_serial_number() {
        run(
            AddressPin::Low,
            &[
                Transaction::write(ADDRESS, vec![0x36, 0x82]),
                Transaction::read(
                    ADDRESS,
                    [word_with_crc(0x1234), word_with_crc(0x5678)].concat(),
                ),
            ],
            &[min_wait()],
            async |mut device| assert_eq!(device.serial_number().await.unwrap(), 0x1234_5678),
        );
    }

    #[test]
    fn test_alert_limit_read() {
        for (kind, code) in [
            (AlertLimitKind::HighSet, [0xe1, 0x1f]),
            (AlertLimitKind::HighClear, [0xe1, 0x14]),
            (AlertLimitKind::LowClear, [0xe1, 0x09]),
            (AlertLimitKind::LowSet, [0xe1, 0x02]),
        ] {
            run(
                AddressPin::Low,
                &[
                    Transaction::write(ADDRESS, code.to_vec()),
                    Transaction::read(ADDRESS, word_with_crc(0xcd33)),
                ],
                &[min_wait()],
                async |mut device| {
                    assert_eq!(
                        device.alert_limit(kind).await.unwrap(),
                        AlertLimit::from_raw(0xcd33)
                    )
                },
            );
        }
    }

    #[test]
    fn test_alert_limit_write() {
        for (kind, code) in [
            (AlertLimitKind::HighSet, [0x61, 0x1d]),
            (AlertLimitKind::HighClear, [0x61, 0x16]),
            (AlertLimitKind::LowClear, [0x61, 0x0b]),
            (AlertLimitKind::LowSet, [0x61, 0x00]),
        ] {
            let mut bytes = code.to_vec();
            bytes.extend(word_with_crc(0x3466));
            run(
                AddressPin::Low,
                &[Transaction::write(ADDRESS, bytes)],
                &[min_wait()],
                async |mut device| {
                    device
                        .set_alert_limit(kind, AlertLimit::from_raw(0x3466))
                        .await
                        .unwrap()
                },
            );
        }
    }
}
