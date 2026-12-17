use display_interface::WriteOnlyDataCommand;
use embedded_graphics::{pixelcolor::BinaryColor, prelude::DrawTarget};
use log::warn;
use ssd1306::{Ssd1306, mode::BufferedGraphicsMode, size::DisplaySize};

pub trait OledDisplay: DrawTarget<Color = BinaryColor> {
    fn present(&mut self);
}

impl<DI, SIZE> OledDisplay for Ssd1306<DI, SIZE, BufferedGraphicsMode<SIZE>>
where
    DI: WriteOnlyDataCommand,
    SIZE: DisplaySize,
{
    fn present(&mut self) {
        if let Err(err) = self.flush() {
            warn!("Failed to update OLED: {:?}", err);
        }
    }
}
