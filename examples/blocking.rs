//! The blocking driver, start to finish, against a mocked I2C bus so that it
//! runs anywhere:
//!
//! ```text
//! cargo run --example blocking
//! ```
//!
//! On real hardware, replace `i2c::Mock` with your platform's I2C bus
//! (`linux_embedded_hal::I2cdev`, `esp_hal::i2c::I2c`, …) and `NoopDelay`
//! with its delay provider. Everything between the two rules below is
//! unchanged by that swap. `examples/asynchronous.rs` is the same sequence
//! awaited — diff the two to see exactly what the async half costs you.

use embedded_hal_mock::eh1::{delay::NoopDelay, i2c::Mock as I2cMock};
use sensirion_sht3x::{blocking::Sht3x, AddressPin, Rate, Repeatability};

#[path = "shared/transactions.rs"]
mod transactions;

use transactions::expectations;

fn main() {
    let mut i2c = I2cMock::new(&expectations());
    let mut sensor = Sht3x::new(&mut i2c, AddressPin::Low, NoopDelay::new());

    // ---- everything below is what you write on real hardware ------------

    println!("serial number: {:#010x}", sensor.serial_number().unwrap());

    let status = sensor.status_fetch().unwrap();
    println!("status: {status}");
    if status.system_reset_detected() {
        // Expected after a power cycle; clear it so the next read is news.
        sensor.status_clear().unwrap();
    }

    // A single reading on demand. Higher repeatability costs time: 4 ms at
    // low, 15 ms at high, which the driver waits for you.
    let measurement = sensor.measure_singleshot(Repeatability::High).unwrap();
    println!(
        "single shot: {:.2} °C, {:.2} %RH",
        measurement.temperature.as_celsius(),
        measurement.relative_humidity.as_percent(),
    );

    // The same reading without floating point, for a target with no FPU:
    // thousandths of a degree and of a percent.
    let raw = sensor.measure_singleshot_raw(Repeatability::Low).unwrap();
    println!(
        "single shot, integer: {} m°C, {} m%RH",
        raw.temperature_milli_celsius(),
        raw.humidity_milli_percent(),
    );

    // Periodic acquisition is a typestate. Starting it consumes the idle
    // driver and returns a periodic one, on which the commands the datasheet
    // forbids while measuring simply do not exist. A failed transition hands
    // the driver back unmoved inside the error, so nothing is lost.
    let mut periodic = sensor
        .periodic_measurement_start(Repeatability::High, Rate::R1)
        .map_err(|error| error.error)
        .expect("could not start periodic acquisition");

    // Each measurement can be fetched once. Polling faster than the
    // configured rate gets a NACK rather than a stale reading, so on hardware
    // this would be driven by a timer.
    let measurement = periodic.periodic_measurement_fetch().unwrap();
    println!(
        "periodic: {:.2} °C, {:.2} %RH",
        measurement.temperature.as_celsius(),
        measurement.relative_humidity.as_percent(),
    );

    // Stopping returns the idle driver, which is the only thing that can hand
    // the bus back.
    let sensor = periodic
        .periodic_measurement_stop()
        .map_err(|error| error.error)
        .expect("could not stop periodic acquisition");

    let (i2c, _delay) = sensor.release();

    // ---- end of the part that is the same on hardware -------------------

    i2c.done();
}
