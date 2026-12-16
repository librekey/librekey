//! Display panel abstraction: a 128x64 1-bit framebuffer sink.

pub use librekey_ui::DisplayBuffer;

/// Monochrome 128x64 display panel (OLED or LCD).
pub trait Display {
    /// Push `fb` to the panel. Returns `Err(())` when the bus/panel failed;
    /// the caller retries later. Implementations should skip unchanged pages
    /// so a partial redraw is cheap.
    fn flush(&mut self, fb: &DisplayBuffer) -> Result<(), ()>;
}

/// Display sink for boards without a panel.
pub struct NullDisplay;

impl Display for NullDisplay {
    fn flush(&mut self, _fb: &DisplayBuffer) -> Result<(), ()> {
        Ok(())
    }
}
