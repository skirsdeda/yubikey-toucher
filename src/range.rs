use esp_hal::gpio::{Flex, InputConfig, OutputConfig};
use log::info;

use crate::config;

const RESISTOR_LABELS: [&str; 4] = ["22k", "47k", "100k", "1M"];
pub const RANGE_COUNT: usize = RESISTOR_LABELS.len();
const DEFAULT_RESISTOR_INDEX: usize = RESISTOR_LABELS.len() - 1;

struct SignalAverage {
    samples: [i32; config::SIGNAL_AVERAGE_SAMPLES],
    head: usize,
    count: usize,
    sum_mv: i32,
}

impl SignalAverage {
    const fn new() -> Self {
        Self {
            samples: [0; config::SIGNAL_AVERAGE_SAMPLES],
            head: 0,
            count: 0,
            sum_mv: 0,
        }
    }

    fn reset(&mut self) {
        self.head = 0;
        self.count = 0;
        self.sum_mv = 0;
    }

    fn push(&mut self, mv: i32) -> Option<i32> {
        if self.count == self.samples.len() {
            self.sum_mv -= self.samples[self.head];
        } else {
            self.count += 1;
        }

        self.samples[self.head] = mv;
        self.sum_mv += mv;
        self.head = (self.head + 1) % self.samples.len();

        (self.count == self.samples.len()).then_some(self.sum_mv / self.count as i32)
    }
}

pub struct SignalRanger<'d> {
    pins: [Flex<'d>; 4],
    resistor_index: usize,
    average: SignalAverage,
}

impl<'d> SignalRanger<'d> {
    pub fn new(mut pins: [Flex<'d>; 4]) -> Self {
        for pin in &mut pins {
            pin.apply_input_config(&InputConfig::default());
            pin.apply_output_config(&OutputConfig::default());
            pin.set_low();
            pin.set_input_enable(true);
            pin.set_output_enable(false);
        }

        let mut ranger = Self {
            pins,
            resistor_index: DEFAULT_RESISTOR_INDEX,
            average: SignalAverage::new(),
        };
        ranger.select_resistor(DEFAULT_RESISTOR_INDEX);
        ranger
    }

    pub fn current_label(&self) -> &'static str {
        RESISTOR_LABELS[self.resistor_index]
    }

    pub fn sensitivity_index(&self) -> usize {
        RESISTOR_LABELS.len() - 1 - self.resistor_index
    }

    pub fn reset_average(&mut self) {
        self.average.reset();
    }

    pub fn update(&mut self, mv: i32) -> bool {
        let Some(average_mv) = self.average.push(mv) else {
            return false;
        };

        let next_resistor = if average_mv < config::SIGNAL_LOW_THRESHOLD_MV
            && self.resistor_index + 1 < RESISTOR_LABELS.len()
        {
            Some(self.resistor_index + 1)
        } else if average_mv > config::SIGNAL_HIGH_THRESHOLD_MV && self.resistor_index > 0 {
            Some(self.resistor_index - 1)
        } else {
            None
        };

        let Some(next_resistor) = next_resistor else {
            return false;
        };

        info!(
            "Average signal {} mV: switching range {} -> {}",
            average_mv,
            self.current_label(),
            RESISTOR_LABELS[next_resistor]
        );
        self.select_resistor(next_resistor);
        self.resistor_index = next_resistor;
        self.average.reset();
        true
    }

    fn select_resistor(&mut self, selected: usize) {
        for pin in &mut self.pins {
            pin.set_output_enable(false);
        }
        self.pins[selected].set_low();
        self.pins[selected].set_output_enable(true);
    }
}
