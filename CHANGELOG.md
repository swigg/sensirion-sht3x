# Changelog

## 0.2.2 - 2026-12-07

- The `blocking` and `asynchronous` modules each carry a worked example in
  their documentation, so both halves of the driver are shown rather than
  only the blocking one in the README. Both are doctested.
- Added `examples/blocking.rs` and `examples/asynchronous.rs`: the same
  sequence as runnable programs against a mocked bus, differing only by
  `.await`. They assert the exact bus traffic they expect and CI runs them,
  so a command code drifting breaks the build.
- Depends on the published `sensirion-core` 0.2.0 from crates.io rather than
  a git revision of it, so the repo builds what a downstream gets. This is
  what `cargo publish` was already emitting, so the dependency is unchanged
  for anyone using 0.2.x of this crate.
- The README documents the cargo features, and its capability matrix is no
  longer also called "Features".

## 0.2.1 - 2026-12-05

### Fixed

- Every measurement command sent the opposite repeatability to the one asked
  for: `High` sent the datasheet's low-repeatability code and `Low` the
  high one, for single-shot (with and without clock stretching) and periodic
  acquisition alike. `Medium` was unaffected. Besides giving roughly four
  times the noise when `High` was requested, `measure_singleshot(Low)` waited
  only the 4 ms a low-repeatability measurement needs while the sensor was
  running a 15 ms one, so on real hardware the read was NACKed.
- The command table is now tested against literal datasheet values rather
  than against itself, which is how the swap went unnoticed.
- Single-shot measurements without clock stretching now wait the datasheet's
  maximum durations for a 2.15 V to 2.4 V supply (4.5 / 6.5 / 15.5 ms)
  rather than those for 2.4 V and above (4 / 6 / 15 ms). Below 2.4 V the
  shorter waits could have the read NACKed. The ≥2.4 V supply assumption is
  gone from the README.

### Documentation

- `new` notes the sensor's power-up time.
- `AlertLimitKind` explains how to disable alerting for one quantity.
- `Rate::R10` carries the datasheet's self-heating warning.

## 0.2.0 - 2026-12-04

First tagged release. The version starts at 0.2.0 rather than 0.1.0 to line
up with sensirion-core, whose traits this driver implements; there is no
0.1.x of this crate.

- Blocking and `embedded-hal-async` drivers over the same command set, the
  async half behind the `embedded-hal-async` feature.
- `new` takes an `AddressPin`, `new_with_address` a raw 7-bit address.
- Periodic acquisition is a typestate: `periodic_measurement_start` consumes
  an `Sht3x<_, _, Idle>` and returns an `Sht3x<_, _, Periodic>`. Single-shot
  measurement, the serial number, the alert limits and the resets stay
  `Idle`-only, so the commands the datasheet forbids during periodic
  acquisition are not callable then; the status register and the heater are
  reachable in either mode. A failed transition hands the driver back
  unmoved inside `ModeChangeError`.
- Single-shot measurement at each repeatability, with or without clock
  stretching; periodic acquisition at every supported rate, plus ART.
- Status register read/clear, heater enable/disable, 32-bit serial number,
  the four alert limits, soft reset and I2C general-call reset.
- Measurements come back as `measurements` `Temperature`/`Humidity`, or as
  `RawMeasurement` sensor words for callers that want to skip the float
  conversion.
- `AlertLimit` round-trips the datasheet's truncated 7+9-bit alert encoding
  for every representable word.
- The drivers implement `Debug` without requiring it of the bus or the delay
  provider; the output names the mode the driver is in.
- No heap allocation, and `#![no_std]` outside of tests.
- No direct `log` dependency. Nothing here logs, so the `log` feature only
  forwards to sensirion-core's bus tracing, which is all it ever did.
- Release tooling: a `cargo-deny` policy in `deny.toml` checked by CI, and a
  release checklist in `RELEASING.md`.
