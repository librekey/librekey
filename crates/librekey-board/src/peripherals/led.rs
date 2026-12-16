//! Status LED abstraction.

/// Single status LED. `set(true)` lights it; polarity is handled by the
/// board driver.
pub trait Led {
    fn set(&mut self, on: bool);
}

/// LED sink for boards without a status LED.
pub struct NoLed;

impl Led for NoLed {
    fn set(&mut self, _on: bool) {}
}
