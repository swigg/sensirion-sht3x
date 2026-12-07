# sensirion-sht3x

This is a platform agnostic driver for Sensirion SHT3x series of temperature and humidity sensors using traits from [`embedded-hal`](https://docs.rs/embedded-hal/latest/embedded_hal/) and [`embedded-hal-async`](https://docs.rs/embedded-hal-async/latest/embedded_hal_async/) to allow generalized use on any [`no_std`](https://docs.rust-embedded.org/book/intro/no-std.html) platform. It provides both a blocking interface by default and
an asynchronous interface by enabling the `embedded-hal-async` feature.

## Device

The digital SHT3x humidity sensor series takes sensor technology to a new level. As the successor of the SHT2x series it sets the industry standard in humidity sensing. The SHT3x humidity sensor series consists of a low-cost version with the SHT30 humidity sensor, a standard version with the SHT31 humidity sensor, and a high-end version with the SHT35 humidity sensor. The SHT3x humidity sensor series combines multiple functions and various interfaces (I<sup>2</sup>C, analog voltage output) with an applications-friendly, very wide operating voltage range (2.15 to 5.5 V). 

| Model  | Humidity Accuracy | Temperature Accuracy | Use Case |
|--------|------------------|---------------------|----------|
| SHT30  | ±3% RH          | ±0.3°C              | Cost-sensitive applications |
| SHT31  | ±2% RH          | ±0.3°C              | Home automation, HVAC |
| SHT35  | ±1.5% RH        | ±0.2°C              | Industrial, medical |

> [!NOTE]  
> Measurement waits use the datasheet's maximum durations for the whole 2.15–5.5 V supply range, so no supply voltage needs to be configured.

> [!NOTE]  
> As this library uses hal implementations of generic traits to interface with hardware some functionality could differ from platform to platform. Specifically
> users of this library should be sure their platform supports any feature they're trying to use. As an example ESP32 I<sup>2</sup>C controllers don't
> natively support clock stretching calling `measure_singleshot_with_clock_stretching` would have undefined behavior.

- [Datasheet](https://sensirion.com/media/documents/213E6A3B/63A5A569/Datasheet_SHT3x_DIS.pdf)

## Capabilities

| Command                                   | Blocking  | Async |
| ----------------------------------------- | --------- | ----- |
| Fetch status                              | ✅        | ✅    |
| Clear status                              | ✅        | ✅    |
| Enable heater                             | ✅        | ✅    |
| Disable heater                            | ✅        | ✅    |
| Single measurement                        | ✅        | ✅    |
| Single measurement w/clock stretching     | ✅        | ✅    |
| Periodic measurement (incl. ART)          | ✅        | ✅    |
| Raw / integer (no floating point) readings| ✅        | ✅    |
| Serial number                             | ✅        | ✅    |
| Read/write alert limits                   | ✅        | ✅    |
| Soft reset / general call reset           | ✅        | ✅    |

## Feature flags

| Feature              | Default | Effect |
| -------------------- | ------- | ------ |
| `embedded-hal-async` | no      | The `asynchronous` module, mirroring `blocking` over `embedded-hal-async`. |
| `log`                | no      | Bus tracing from `sensirion-core`. This crate logs nothing of its own. |

## Comparison with other SHT3x crates

There are several SHT3x drivers on crates.io. This is how they differed as of
December 2026; check each crate for its current state.

|                                       | `sensirion-sht3x` (this crate) | [`embedded-sht3x`] | [`sht31`] | [`sht3x`] |
| ------------------------------------- | ------------------------------ | ------------------ | --------- | --------- |
| `embedded-hal`                        | 1.0                            | 1.0                | 1.0       | 0.2       |
| Blocking / async                      | Both, async behind a feature   | Either, chosen by a feature | Blocking | Blocking |
| Single shot without clock stretching  | ✅                             | ❌                 | ✅ (caller times the read) | ✅ |
| Single shot with clock stretching     | ✅                             | ✅ (only option)   | ✅        | ✅        |
| Periodic and ART                      | ✅                             | ❌                 | ✅        | ❌        |
| Heater                                | ✅                             | ✅                 | ✅        | ❌        |
| Status register                       | ✅                             | ✅                 | ✅        | ✅        |
| Serial number                         | ✅                             | ❌                 | ❌        | ❌        |
| Alert limits                          | ✅                             | ❌                 | ❌        | ❌        |
| Result type                           | [`measurements`] (f64), plus an integer path | [`weather-utils`] (f32 °C) | f32, °F by default | Integer hundredths |
| Mode misuse rejected at compile time  | ✅ (typestate)                 | n/a (no periodic)  | ❌        | n/a (no periodic) |
| Underlying I²C error preserved        | ✅                             | ✅                 | ❌        | ✅        |

[`embedded-sht3x`]: https://crates.io/crates/embedded-sht3x
[`sht31`]: https://crates.io/crates/sht31
[`sht3x`]: https://crates.io/crates/sht3x
[`measurements`]: https://crates.io/crates/measurements
[`weather-utils`]: https://crates.io/crates/weather-utils

## Modes

The driver tracks the sensor's mode in its type: `Sht3x<I2C, D, Idle>` (the default) or
`Sht3x<I2C, D, Periodic>`. Starting periodic acquisition consumes the idle driver and returns a
periodic one, which offers fetching, stopping and soft reset, plus status and heater commands
(the datasheet recommends stopping first, but these are often needed while measuring).
Single-shot measurements, serial number and alert limits need the idle driver. If a mode change
fails, the original driver is returned inside the error.

## Usage

Both halves of the driver are documented and runnable: the `blocking` and
`asynchronous` module docs each carry a worked example, and the `examples/`
directory has the same sequence as two programs you can run against a mocked
bus —

```text
cargo run --example blocking
cargo run --example asynchronous --features embedded-hal-async
```

### Blocking

```rust,no_run
use sensirion_sht3x::{AddressPin, Rate, Repeatability, blocking::Sht3x};
use embedded_hal_mock::eh1::{delay::NoopDelay, i2c};

fn main() {
    // Create the I2C device from the chosen embedded-hal implementation,
    // in this case embedded_hal_mock
    let i2c = i2c::Mock::new(&[]);

    // Create the sensor (or `Sht3x::new_with_address(i2c, 0x45, delay)`)
    let mut sensor = Sht3x::new(i2c, AddressPin::High, NoopDelay::default());

    // Perform a single measurement
    let measurement = sensor.measure_singleshot(Repeatability::High).expect("Unable to get measurement");
    println!(
        "Temperature: {:.2} °C, Relative humidity: {:.2} %",
        measurement.temperature,
        measurement.relative_humidity
    );

    // Without floating point: thousandths of a degree / percent
    let raw = sensor.measure_singleshot_raw(Repeatability::High).expect("Unable to get measurement");
    println!("{} m°C, {} m%RH", raw.temperature_milli_celsius(), raw.humidity_milli_percent());

    // Periodic mode: the idle driver is consumed and a periodic one returned
    let mut periodic = sensor
        .periodic_measurement_start(Repeatability::High, Rate::R1)
        .map_err(|e| e.error)
        .expect("Unable to start periodic measurements");
    let measurement = periodic.periodic_measurement_fetch().expect("No new measurement yet");
    println!("{:.2} °C", measurement.temperature);

    // Stop and get the idle driver back, then hand the bus back
    let sensor = periodic.periodic_measurement_stop().map_err(|e| e.error).expect("Unable to stop");
    let (_i2c, _delay) = sensor.release();
}
```

### Async

Enable the `embedded-hal-async` feature and the API is the same, awaited:
`sensirion_sht3x::asynchronous::Sht3x` in place of the blocking one, with the
same `Idle`/`Periodic` typestate. The
[module's documentation](https://docs.rs/sensirion-sht3x/latest/sensirion_sht3x/asynchronous/)
carries a full worked example, and `examples/asynchronous.rs` is the blocking
example with `.await` added — diffing the two shows the entire difference.
