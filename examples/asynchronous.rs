//! The async driver, start to finish, against a mocked I2C bus so that it
//! runs anywhere:
//!
//! ```text
//! cargo run --example asynchronous --features embedded-hal-async
//! ```
//!
//! This is `examples/blocking.rs` with `.await` added and the body moved into
//! an async block — diff the two. `futures`' executor stands in for a real
//! runtime here; on a target this would be an embassy task.
//!
//! On real hardware, replace `i2c::Mock` with your platform's
//! `embedded-hal-async` I2C bus and `NoopDelay` with its delay provider.

use embedded_hal_mock::eh1::{delay::NoopDelay, i2c::Mock as I2cMock};
use sensirion_sht3x::{asynchronous::Sht3x, AddressPin, Rate, Repeatability};

#[path = "shared/transactions.rs"]
mod transactions;

use transactions::expectations;

fn main() {
    let mut i2c = I2cMock::new(&expectations());

    futures::executor::block_on(async {
        let mut sensor = Sht3x::new(&mut i2c, AddressPin::Low, NoopDelay::new());

        // ---- everything below is what you write on real hardware --------

        println!(
            "serial number: {:#010x}",
            sensor.serial_number().await.unwrap()
        );

        let status = sensor.status_fetch().await.unwrap();
        println!("status: {status}");
        if status.system_reset_detected() {
            // Expected after a power cycle; clear it so the next read is news.
            sensor.status_clear().await.unwrap();
        }

        // A single reading on demand. Higher repeatability costs time: 4 ms
        // at low, 15 ms at high, which the driver awaits for you.
        let measurement = sensor
            .measure_singleshot(Repeatability::High)
            .await
            .unwrap();
        println!(
            "single shot: {:.2} °C, {:.2} %RH",
            measurement.temperature.as_celsius(),
            measurement.relative_humidity.as_percent(),
        );

        // The same reading without floating point, for a target with no FPU:
        // thousandths of a degree and of a percent.
        let raw = sensor
            .measure_singleshot_raw(Repeatability::Low)
            .await
            .unwrap();
        println!(
            "single shot, integer: {} m°C, {} m%RH",
            raw.temperature_milli_celsius(),
            raw.humidity_milli_percent(),
        );

        // Periodic acquisition is a typestate here too. Starting it consumes
        // the idle driver and returns a periodic one, on which the commands
        // the datasheet forbids while measuring simply do not exist. A failed
        // transition hands the driver back unmoved inside the error.
        let mut periodic = sensor
            .periodic_measurement_start(Repeatability::High, Rate::R1)
            .await
            .map_err(|error| error.error)
            .expect("could not start periodic acquisition");

        // Each measurement can be fetched once. Polling faster than the
        // configured rate gets a NACK rather than a stale reading, so on
        // hardware this would await a timer.
        let measurement = periodic.periodic_measurement_fetch().await.unwrap();
        println!(
            "periodic: {:.2} °C, {:.2} %RH",
            measurement.temperature.as_celsius(),
            measurement.relative_humidity.as_percent(),
        );

        // Stopping returns the idle driver, which is the only thing that can
        // hand the bus back.
        let _sensor = periodic
            .periodic_measurement_stop()
            .await
            .map_err(|error| error.error)
            .expect("could not stop periodic acquisition");

        // ---- end of the part that is the same on hardware ---------------
    });

    i2c.done();
}
