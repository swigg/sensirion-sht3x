use crate::{command::Command, ClockStretching, Measurement, Rate, Repeatability, Status};
use core::time::Duration;
use embedded_hal_async::i2c::{Operation, SevenBitAddress};
use sensirion_core::{asynchronous::SensirionI2c, Error};

/// Represents an async driver for the SHT3x device.
pub struct Sht3x<I2C, D> {
    i2c: I2C,
    address: SevenBitAddress,
    delay: D,
}

impl<I2C, D> SensirionI2c<I2C, D> for Sht3x<I2C, D>
where
    I2C: embedded_hal_async::i2c::I2c,
    D: embedded_hal_async::delay::DelayNs,
{
    fn i2c(&mut self) -> &mut I2C {
        &mut self.i2c
    }

    fn address(&mut self) -> SevenBitAddress {
        self.address
    }

    fn delay(&mut self) -> &mut D {
        &mut self.delay
    }
}

impl<I2C, D> Sht3x<I2C, D>
where
    I2C: embedded_hal_async::i2c::I2c,
    D: embedded_hal_async::delay::DelayNs,
{
    /// Instantiate a new async SHT3x device driver.
    pub fn new(i2c: I2C, address: SevenBitAddress, delay: D) -> Self {
        Self {
            address,
            i2c,
            delay,
        }
    }

    /// Send a command that has no response, then wait until the sensor is
    /// ready to accept the next command.
    async fn send_command(&mut self, command: Command) -> Result<(), Error<I2C::Error>> {
        self.write_command(command).await?;
        let wait: Duration = command.into();
        self.delay.delay_ns(wait.as_nanos() as u32).await;
        Ok(())
    }

    /// Perform a single-shot measurement with the given repeatability.
    pub async fn measure_singleshot(
        &mut self,
        repeatability: Repeatability,
    ) -> Result<Measurement, Error<I2C::Error>> {
        let mut buffer = [0u8; 6];
        self.read_command(
            Command::SingleShot(ClockStretching::Disabled, repeatability),
            &mut buffer,
        )
        .await?;
        Ok(Measurement::from_words(&buffer))
    }

    /// Perform a single-shot measurement with clock stretching.
    pub async fn measure_singleshot_with_clock_stretching(
        &mut self,
        repeatability: Repeatability,
    ) -> Result<Measurement, Error<I2C::Error>> {
        let mut buffer = [0u8; 6];
        let command = u16::from(Command::SingleShot(ClockStretching::Enabled, repeatability));

        self.i2c
            .transaction(
                self.address,
                &mut [
                    Operation::Write(&command.to_be_bytes()),
                    Operation::Read(&mut buffer),
                ],
            )
            .await
            .map_err(Error::I2c)?;

        sensirion_i2c::crc8::validate(&buffer).map_err(|_| Error::Crc)?;
        Ok(Measurement::from_words(&buffer))
    }

    /// Begin publishing periodic measurements.
    pub async fn periodic_measurement_start(
        &mut self,
        repeatability: Repeatability,
        rate: Rate,
    ) -> Result<(), Error<I2C::Error>> {
        self.send_command(Command::Periodic(rate, repeatability))
            .await
    }

    /// Fetch the latest periodic measurement.
    pub async fn periodic_measurement_fetch(&mut self) -> Result<Measurement, Error<I2C::Error>> {
        let mut buffer = [0u8; 6];
        self.read_command(Command::FetchData, &mut buffer).await?;
        Ok(Measurement::from_words(&buffer))
    }

    /// Start periodic measurements using Accelerated Response Time (ART).
    pub async fn periodic_measurement_start_with_art(&mut self) -> Result<(), Error<I2C::Error>> {
        self.send_command(Command::PeriodicWithART).await
    }

    /// Stop publishing periodic measurements.
    pub async fn periodic_measurement_stop(&mut self) -> Result<(), Error<I2C::Error>> {
        self.send_command(Command::Break).await
    }

    /// Issue a soft reset to the device.
    pub async fn soft_reset(&mut self) -> Result<(), Error<I2C::Error>> {
        self.send_command(Command::SoftReset).await
    }

    /// Enable the onboard heater.
    pub async fn heater_enable(&mut self) -> Result<(), Error<I2C::Error>> {
        self.send_command(Command::HeaterEnable).await
    }

    /// Disable the onboard heater.
    pub async fn heater_disable(&mut self) -> Result<(), Error<I2C::Error>> {
        self.send_command(Command::HeaterDisable).await
    }

    /// Read the contents of the status register.
    pub async fn status_fetch(&mut self) -> Result<Status, Error<I2C::Error>> {
        let mut buffer = [0u8; 3];
        self.read_command(Command::StatusFetch, &mut buffer).await?;
        Ok(Status::from_words(&buffer))
    }

    /// Clear the status register.
    pub async fn status_clear(&mut self) -> Result<(), Error<I2C::Error>> {
        self.send_command(Command::StatusClear).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AddressPin;
    use core::ops::AsyncFnOnce;
    use embedded_hal_mock::eh1::{
        delay::{CheckedDelay, Transaction as DelayTransaction},
        i2c::{Mock as I2cMock, Transaction},
    };
    use measurements::{Humidity, Temperature};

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
        futures::executor::block_on(action(Sht3x::new(&mut i2c, address.into(), &mut delay)));
        i2c.done();
        delay.done();
    }

    fn write(command: Command) -> Transaction {
        Transaction::write(ADDRESS, u16::from(command).to_be_bytes().to_vec())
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

    #[test]
    fn test_secondary_address() {
        let command = Command::HeaterEnable;
        run(
            AddressPin::High,
            &[Transaction::write(
                0x45,
                u16::from(command).to_be_bytes().to_vec(),
            )],
            &[DelayTransaction::delay_ns(MIN_WAIT_NS)],
            async |mut device| device.heater_enable().await.unwrap(),
        );
    }

    #[test]
    fn test_command_break() {
        run(
            AddressPin::Low,
            &[write(Command::Break)],
            &[DelayTransaction::delay_ns(MIN_WAIT_NS)],
            async |mut device| device.periodic_measurement_stop().await.unwrap(),
        );
    }

    #[test]
    fn test_command_fetchdata() {
        let measurement = sample_measurement();
        run(
            AddressPin::Low,
            &[
                write(Command::FetchData),
                Transaction::read(ADDRESS, measurement.into()),
            ],
            &[DelayTransaction::delay_ns(MIN_WAIT_NS)],
            async |mut device| {
                assert_close(
                    device.periodic_measurement_fetch().await.unwrap(),
                    measurement,
                )
            },
        );
    }

    #[test]
    fn test_command_fetchdata_bad_crc() {
        let mut response: Vec<u8> = sample_measurement().into();
        response[5] ^= 0xff;
        run(
            AddressPin::Low,
            &[
                write(Command::FetchData),
                Transaction::read(ADDRESS, response),
            ],
            &[DelayTransaction::delay_ns(MIN_WAIT_NS)],
            async |mut device| {
                assert!(matches!(
                    device.periodic_measurement_fetch().await,
                    Err(Error::Crc)
                ))
            },
        );
    }

    #[test]
    fn test_command_heater_disable() {
        run(
            AddressPin::Low,
            &[write(Command::HeaterDisable)],
            &[DelayTransaction::delay_ns(MIN_WAIT_NS)],
            async |mut device| device.heater_disable().await.unwrap(),
        );
    }

    #[test]
    fn test_command_heater_enable() {
        run(
            AddressPin::Low,
            &[write(Command::HeaterEnable)],
            &[DelayTransaction::delay_ns(MIN_WAIT_NS)],
            async |mut device| device.heater_enable().await.unwrap(),
        );
    }

    #[test]
    fn test_command_periodic_measurements_start() {
        run(
            AddressPin::Low,
            &[write(Command::Periodic(Rate::R1, Repeatability::High))],
            &[DelayTransaction::delay_ns(MIN_WAIT_NS)],
            async |mut device| {
                device
                    .periodic_measurement_start(Repeatability::High, Rate::R1)
                    .await
                    .unwrap()
            },
        );
    }

    #[test]
    fn test_command_periodic_measurement_start_with_art() {
        run(
            AddressPin::Low,
            &[write(Command::PeriodicWithART)],
            &[DelayTransaction::delay_ns(MIN_WAIT_NS)],
            async |mut device| device.periodic_measurement_start_with_art().await.unwrap(),
        );
    }

    #[test]
    fn test_command_measure_singleshot() {
        let measurement = sample_measurement();
        run(
            AddressPin::Low,
            &[
                write(Command::SingleShot(
                    ClockStretching::Disabled,
                    Repeatability::High,
                )),
                Transaction::read(ADDRESS, measurement.into()),
            ],
            &[DelayTransaction::delay_ns(15_000_000)],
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
    fn test_command_measure_singleshot_with_clock_stretching() {
        let measurement = sample_measurement();
        let command = u16::from(Command::SingleShot(
            ClockStretching::Enabled,
            Repeatability::Medium,
        ));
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
        let command = u16::from(Command::SingleShot(
            ClockStretching::Enabled,
            Repeatability::High,
        ));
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
                        .measure_singleshot_with_clock_stretching(Repeatability::High)
                        .await,
                    Err(Error::Crc)
                ))
            },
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
    fn test_command_status() {
        let status = Status::HEATER | Status::ALERT_PENDING | Status::RESET;
        run(
            AddressPin::Low,
            &[
                write(Command::StatusFetch),
                Transaction::read(ADDRESS, status.into()),
            ],
            &[DelayTransaction::delay_ns(MIN_WAIT_NS)],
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
            &[DelayTransaction::delay_ns(MIN_WAIT_NS)],
            async |mut device| device.status_clear().await.unwrap(),
        );
    }
}
