//! Serial port wrapper (analog of Python pyserial).
pub mod worker;

use serialport::{DataBits, FlowControl, Parity, StopBits};
use std::time::Duration;

pub struct SerialPort {
    port_name: String,
    baud_rate: u32,
}

impl SerialPort {
    #[inline]
    pub fn new(port_name: &str, baud_rate: u32) -> Self {
        Self {
            port_name: port_name.to_string(),
            baud_rate,
        }
    }

    /// Connect to the serial port.
    /// Returns a boxed trait object that implements Write + Read via serialport crate.
    pub fn connect(&self) -> Result<Box<dyn serialport::SerialPort>, serialport::Error> {
        serialport::new(&self.port_name, self.baud_rate)
            .data_bits(DataBits::Eight)
            .parity(Parity::None)
            .stop_bits(StopBits::One)
            .flow_control(FlowControl::None)
            .timeout(Duration::from_millis(40))
            .open()
    }

    /// List available serial ports sorted naturally (COM3, COM9, COM10...).
    pub fn list_ports() -> Vec<String> {
        match serialport::available_ports() {
            Ok(ports) => {
                let mut names: Vec<String> = ports.into_iter().map(|p| p.port_name).collect();
                names.sort_by_cached_key(|name| {
                    let num = name
                        .strip_prefix("COM")
                        .or_else(|| name.strip_prefix("com"))
                        .and_then(|s| s.parse::<u32>().ok())
                        .unwrap_or(u32::MAX);
                    (num, name.clone())
                });
                names
            }
            Err(_) => Vec::new(),
        }
    }

    /// Calculate total LEDs.
    #[inline]
    pub const fn total_leds(top: u32, bot: u32, side: u32) -> u32 {
        top + bot + side * 2
    }
}