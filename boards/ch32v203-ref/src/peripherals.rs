//! CH32V203 reference-board peripheral drivers.
//!
//! Pins (see `docs/ch32v203.md`):
//! * 4x3 matrix keypad: rows PC0..PC3 (drive low one at a time, idle high),
//!   columns PC4..PC6 (pull-up inputs, low = pressed);
//! * SSD1306 128x64 OLED on I2C1 remap 1: SCL = PB8, SDA = PB9, 400 kHz,
//!   address 0x3C;
//! * confirm button PA0 (active high, pull-down), cancel button PA2;
//! * status LED PC13 (active low).

use ch32_hal as hal;
use hal::Peri;
use hal::gpio::{Input, Level, Output, Pull, Speed};
use hal::i2c::{self, I2c};
use hal::mode::Blocking;
use hal::peripherals::{I2C1, PA0, PA2, PB8, PB9, PC0, PC1, PC2, PC3, PC4, PC5, PC6, PC13};
use hal::time::Hertz;

use librekey_board::{Buttons, Display, DisplayBuffer, KeyMatrix, Led};
use librekey_ui::{SSD1306_ADDR, SSD1306_INIT, SSD1306_PAGE_STRIDE, page_header};

/// 4x3 keypad matrix (rows PC0..PC3, columns PC4..PC6).
///
/// Layout:
/// ```text
///  1 2 3      PC0
///  4 5 6      PC1
///  7 8 9      PC2
///  * 0 #      PC3
///   ^ ^ ^
///  PC4 PC5 PC6
/// ```
pub struct KeypadHw<'d> {
    rows: [Output<'d>; 4],
    cols: [Input<'d>; 3],
}

impl<'d> KeypadHw<'d> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        row0: Peri<'d, PC0>,
        row1: Peri<'d, PC1>,
        row2: Peri<'d, PC2>,
        row3: Peri<'d, PC3>,
        col0: Peri<'d, PC4>,
        col1: Peri<'d, PC5>,
        col2: Peri<'d, PC6>,
    ) -> Self {
        Self {
            rows: [
                Output::new(row0, Level::High, Speed::Low),
                Output::new(row1, Level::High, Speed::Low),
                Output::new(row2, Level::High, Speed::Low),
                Output::new(row3, Level::High, Speed::Low),
            ],
            cols: [
                Input::new(col0, Pull::Up),
                Input::new(col1, Pull::Up),
                Input::new(col2, Pull::Up),
            ],
        }
    }
}

impl KeyMatrix for KeypadHw<'_> {
    /// Scan the matrix once; returns the 12-bit active mask
    /// (`bit = row * 3 + col`).
    fn scan(&mut self) -> u16 {
        let mut mask = 0u16;
        for (r, row) in self.rows.iter_mut().enumerate() {
            row.set_low();
            // Let the column pull-ups settle (~microseconds).
            for _ in 0..400 {
                core::hint::black_box(0u32);
            }
            for (c, col) in self.cols.iter().enumerate() {
                if col.is_low() {
                    mask |= 1 << (r * 3 + c);
                }
            }
            row.set_high();
        }
        mask
    }
}

/// Confirm (PA0) and cancel (PA2) buttons, active high with pull-downs.
pub struct ButtonsHw<'d> {
    confirm: Input<'d>,
    cancel: Input<'d>,
}

impl<'d> ButtonsHw<'d> {
    pub fn new(confirm: Peri<'d, PA0>, cancel: Peri<'d, PA2>) -> Self {
        Self {
            confirm: Input::new(confirm, Pull::Down),
            cancel: Input::new(cancel, Pull::Down),
        }
    }
}

impl Buttons for ButtonsHw<'_> {
    fn confirm(&mut self) -> bool {
        self.confirm.is_high()
    }

    fn cancel(&mut self) -> bool {
        self.cancel.is_high()
    }
}

/// Status LED on PC13 (active low).
pub struct StatusLed<'d> {
    pin: Output<'d>,
}

impl<'d> StatusLed<'d> {
    pub fn new(pin: Peri<'d, PC13>) -> Self {
        // Start off (active-low output high).
        Self {
            pin: Output::new(pin, Level::High, Speed::Low),
        }
    }
}

impl Led for StatusLed<'_> {
    fn set(&mut self, on: bool) {
        if on {
            self.pin.set_low();
        } else {
            self.pin.set_high();
        }
    }
}

/// Blocking SSD1306 driver over I2C1. Only pages that differ from the last
/// successfully flushed framebuffer are sent.
pub struct Ssd1306<'d> {
    i2c: I2c<'d, I2C1, Blocking>,
    shadow: DisplayBuffer,
    ready: bool,
}

impl<'d> Ssd1306<'d> {
    pub fn new(peri: Peri<'d, I2C1>, scl: Peri<'d, PB8>, sda: Peri<'d, PB9>) -> Self {
        // Short bus timeout: a missing/unresponsive OLED must not stall the
        // 5 ms USB ticker for a full second.
        let mut cfg = i2c::Config::default();
        cfg.timeout = embassy_time::Duration::from_millis(20);
        let i2c = I2c::new_blocking::<1>(peri, scl, sda, Hertz::khz(400), cfg);
        Self {
            i2c,
            shadow: DisplayBuffer::new(),
            ready: false,
        }
    }

    /// Send the SSD1306 power-on command list. Safe to call again after an
    /// error (the controller is re-initialised lazily by `flush`).
    fn init(&mut self) -> Result<(), i2c::Error> {
        let mut buf = [0x00u8; 1 + SSD1306_INIT.len()];
        buf[1..].copy_from_slice(SSD1306_INIT);
        self.i2c.blocking_write(SSD1306_ADDR, &buf)?;
        self.ready = true;
        self.shadow = DisplayBuffer::new();
        Ok(())
    }

    fn write_fb(&mut self, fb: &DisplayBuffer) -> Result<(), i2c::Error> {
        if !self.ready {
            self.init()?;
        }
        let mut buf = [0u8; 1 + SSD1306_PAGE_STRIDE];
        for page in 0..8usize {
            if !fb.page_differs(page, &self.shadow) {
                continue;
            }
            self.i2c
                .blocking_write(SSD1306_ADDR, &page_header(page as u8))?;
            buf[0] = 0x40;
            buf[1..].copy_from_slice(fb.page(page));
            self.i2c.blocking_write(SSD1306_ADDR, &buf)?;
            self.shadow.copy_page_from(page, fb);
        }
        Ok(())
    }
}

impl Display for Ssd1306<'_> {
    /// Push changed pages to the display. When the panel is missing or the
    /// bus errors the call returns `Err` and the shadow is left unchanged so
    /// the next flush retries.
    fn flush(&mut self, fb: &DisplayBuffer) -> Result<(), ()> {
        self.write_fb(fb).map_err(|_| ())
    }
}
