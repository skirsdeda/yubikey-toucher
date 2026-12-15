use embassy_time::{Duration, Ticker};
use esp_hal::gpio::Input;

pub const POLL_INTERVAL_MS: u64 = 10;
const DEBOUNCE_POLLS: u8 = 3;

#[derive(Default)]
pub struct ButtonEvents {
    pub escape: bool,
    pub up: bool,
    pub down: bool,
    pub enter: bool,
}

impl ButtonEvents {
    fn any(&self) -> bool {
        self.escape || self.up || self.down || self.enter
    }
}

pub struct Buttons<'d> {
    escape: DebouncedButton<'d>,
    up: DebouncedButton<'d>,
    down: DebouncedButton<'d>,
    enter: DebouncedButton<'d>,
}

impl<'d> Buttons<'d> {
    pub fn new(escape: Input<'d>, up: Input<'d>, down: Input<'d>, enter: Input<'d>) -> Self {
        Self {
            escape: DebouncedButton::new(escape),
            up: DebouncedButton::new(up),
            down: DebouncedButton::new(down),
            enter: DebouncedButton::new(enter),
        }
    }

    pub fn update(&mut self) -> ButtonEvents {
        ButtonEvents {
            escape: self.escape.update(),
            up: self.up.update(),
            down: self.down.update(),
            enter: self.enter.update(),
        }
    }

    pub fn is_up_pressed(&self) -> bool {
        self.up.pressed
    }

    pub fn is_down_pressed(&self) -> bool {
        self.down.pressed
    }

    pub async fn next_event(&mut self) -> ButtonEvents {
        let mut ticker = Ticker::every(Duration::from_millis(POLL_INTERVAL_MS));
        loop {
            ticker.next().await;
            let events = self.update();
            if events.any() {
                return events;
            }
        }
    }

    pub async fn wait_for_exit(&mut self) {
        loop {
            let events = self.next_event().await;
            if events.escape || events.enter {
                return;
            }
        }
    }
}

struct DebouncedButton<'d> {
    input: Input<'d>,
    sample: bool,
    pressed: bool,
    matching_polls: u8,
}

impl<'d> DebouncedButton<'d> {
    fn new(input: Input<'d>) -> Self {
        Self {
            input,
            sample: false,
            pressed: false,
            matching_polls: 0,
        }
    }

    fn update(&mut self) -> bool {
        let sample = self.input.is_low();
        if sample != self.sample {
            self.sample = sample;
            self.matching_polls = 1;
            return false;
        }

        self.matching_polls = self.matching_polls.saturating_add(1);
        if self.matching_polls >= DEBOUNCE_POLLS && self.pressed != self.sample {
            self.pressed = self.sample;
            return self.pressed;
        }

        false
    }
}
