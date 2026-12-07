//! Bus traffic for the mocked I2C bus the examples run against.
//!
//! Shared by `examples/blocking.rs` and `examples/asynchronous.rs` so that
//! the only visible difference between them is the `.await`. None of this is
//! needed on real hardware, where the sensor answers for itself: the CRC byte
//! after every word is the sensor's, and the driver checks each one.
//!
//! Not an example target itself — Cargo only picks up `examples/*.rs` and
//! `examples/*/main.rs`.

use embedded_hal::i2c::SevenBitAddress;
use embedded_hal_mock::eh1::i2c::Transaction;
use sensirion_i2c::crc8;
use sensirion_sht3x::AddressPin;

/// The sensor with its ADDR pin low answers on 0x44.
pub const ADDRESS: SevenBitAddress = 0x44;

/// Raw temperature word for 25 °C: −45 + 175 × 0x6666 / 0xffff.
const TEMPERATURE_25C: u16 = 0x6666;

/// Raw humidity word for 50 %RH.
const HUMIDITY_50: u16 = 0x8000;

/// The bus traffic the driver is expected to produce, in order.
pub fn expectations() -> Vec<Transaction> {
    assert_eq!(ADDRESS, SevenBitAddress::from(AddressPin::Low));

    vec![
        // Serial number: two words.
        Transaction::write(ADDRESS, command(0x3682)),
        Transaction::read(ADDRESS, words(&[0x1234, 0x5678])),
        // Status register: bit 4 set, i.e. a reset was detected, which is
        // what a freshly powered sensor reports.
        Transaction::write(ADDRESS, command(0xf32d)),
        Transaction::read(ADDRESS, words(&[0x0010])),
        // Clearing the status register, having seen that reset flag.
        Transaction::write(ADDRESS, command(0x3041)),
        // Single shot at high repeatability, without clock stretching.
        Transaction::write(ADDRESS, command(0x2400)),
        Transaction::read(ADDRESS, words(&[TEMPERATURE_25C, HUMIDITY_50])),
        // Single shot at low repeatability, for the integer read-out.
        Transaction::write(ADDRESS, command(0x2416)),
        Transaction::read(ADDRESS, words(&[TEMPERATURE_25C, HUMIDITY_50])),
        // Start periodic acquisition: 1 measurement per second, high
        // repeatability. No response -- the sensor just starts measuring.
        Transaction::write(ADDRESS, command(0x2130)),
        // Fetch one periodic measurement.
        Transaction::write(ADDRESS, command(0xe000)),
        Transaction::read(ADDRESS, words(&[TEMPERATURE_25C, HUMIDITY_50])),
        // Break, which stops periodic acquisition.
        Transaction::write(ADDRESS, command(0x3093)),
    ]
}

/// A bare command code, which is all these commands carry.
fn command(code: u16) -> Vec<u8> {
    code.to_be_bytes().to_vec()
}

/// Words as the sensor sends them: two bytes each, followed by a CRC.
fn words(values: &[u16]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| {
            let bytes = value.to_be_bytes();
            [bytes[0], bytes[1], crc8::calculate(&bytes)]
        })
        .collect()
}
