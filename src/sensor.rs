use core::fmt::{Debug, Write};

use embassy_time::{Duration, Instant, Ticker};
use embedded_graphics::{
    pixelcolor::BinaryColor,
    prelude::*,
    primitives::{PrimitiveStyle, Rectangle},
};
use esp_hal::{
    Blocking,
    analog::adc::{Adc, AdcPin},
    gpio::Output,
    peripherals::{ADC1, GPIO34},
};
use heapless::String;
use log::{debug, info, warn};

use crate::{
    buttons::Buttons,
    config,
    detector::{BlinkDetector, Detection, Edge, EdgeReading},
    display::OledDisplay,
    menu::draw_line,
    range::{RANGE_COUNT, SignalRanger},
    raw_to_mv,
};

const DISPLAY_WIDTH: u32 = 128;
const BAR_HEIGHT: u32 = 8;
const SEGMENT_GAP: u32 = 1;
const SEGMENT_WIDTH: u32 =
    (DISPLAY_WIDTH - SEGMENT_GAP * (RANGE_COUNT as u32 - 1)) / RANGE_COUNT as u32;

#[derive(Clone, Copy, Default)]
struct EdgeStats {
    count: u64,
    sum_mv: i64,
    min_mv: i32,
    max_mv: i32,
    latest: Option<EdgeReading>,
}

impl EdgeStats {
    fn new() -> Self {
        Self::default()
    }

    fn reset(&mut self) {
        *self = Self::new();
    }

    fn record(&mut self, reading: EdgeReading) {
        if self.count == 0 {
            self.min_mv = reading.level_mv;
            self.max_mv = reading.level_mv;
        } else {
            self.min_mv = self.min_mv.min(reading.level_mv);
            self.max_mv = self.max_mv.max(reading.level_mv);
        }
        self.count = self.count.saturating_add(1);
        self.sum_mv = self.sum_mv.saturating_add(reading.level_mv as i64);
        self.latest = Some(reading);
    }

    fn min_avg_max(&self) -> Option<(i32, i32, i32)> {
        (self.count > 0).then(|| {
            (
                self.min_mv,
                (self.sum_mv / self.count as i64) as i32,
                self.max_mv,
            )
        })
    }
}

pub async fn run_sensor<'d, D>(
    display: &mut D,
    adc1: &mut Adc<'d, ADC1<'d>, Blocking>,
    photo_pin: &mut AdcPin<GPIO34<'d>, ADC1<'d>>,
    ranger: &mut SignalRanger<'d>,
    limit_led: &mut Output<'d>,
    buttons: &mut Buttons<'_>,
) where
    D: OledDisplay,
    D::Error: Debug,
{
    info!("Entering Sensor");
    ranger.reset_average();
    let mut detector = BlinkDetector::new();
    let mut stats = EdgeStats::new();
    let mut ticker = Ticker::every(Duration::from_millis(config::ADC_SAMPLE_INTERVAL_MS));
    let mut last_status_log = Instant::now();
    let mut last_display_update = Instant::now();

    loop {
        ticker.next().await;

        let events = buttons.update();
        if events.escape || events.enter {
            info!("Leaving Sensor");
            return;
        }

        let now = Instant::now();
        let raw = match nb::block!(adc1.read_oneshot(photo_pin)) {
            Ok(val) => val,
            Err(err) => {
                warn!("ADC read error: {:?}", err);
                continue;
            }
        };
        let mv = raw_to_mv(raw);

        if !(config::SIGNAL_LOW_THRESHOLD_MV..=config::SIGNAL_HIGH_THRESHOLD_MV).contains(&mv) {
            limit_led.set_high();
        } else {
            limit_led.set_low();
        }

        if now.duration_since(last_status_log) >= Duration::from_millis(config::ADC_LOG_INTERVAL_MS)
        {
            debug!(
                "Phototransistor: raw={}, {} mV, range={}",
                raw,
                mv,
                ranger.current_label()
            );
            last_status_log = now;
        }

        let detection = if ranger.update(mv) {
            detector.reset();
            stats.reset();
            Detection::default()
        } else {
            detector.update(now.as_millis(), mv)
        };
        if let Some(reading) = detection.edge {
            stats.record(reading);
        }

        if now.duration_since(last_display_update)
            >= Duration::from_millis(config::SENSOR_DISPLAY_INTERVAL_MS)
        {
            draw_sensor_display(display, ranger, &stats, mv, raw);
            last_display_update = now;
        }
    }
}

fn draw_sensor_display<D>(
    display: &mut D,
    ranger: &SignalRanger<'_>,
    stats: &EdgeStats,
    mv: i32,
    raw: u16,
) where
    D: OledDisplay,
    D::Error: Debug,
{
    let mut aggregates = String::<32>::new();
    if let Some((min, avg, max)) = stats.min_avg_max() {
        write!(aggregates, "min/avg/max {}/{}/{}", min, avg, max).unwrap();
    } else {
        write!(aggregates, "min/avg/max -/-/-").unwrap();
    }

    let mut latest = String::<32>::new();
    if let Some(reading) = stats.latest {
        let direction = match reading.edge {
            Edge::Rising => "R",
            Edge::Falling => "F",
        };
        write!(latest, "Latest {}: {}mV", direction, reading.level_mv).unwrap();
    } else {
        write!(latest, "Latest edge: -").unwrap();
    }

    let status = if mv < config::SIGNAL_LOW_THRESHOLD_MV {
        "LOW"
    } else if mv > config::SIGNAL_HIGH_THRESHOLD_MV {
        "HIGH"
    } else {
        "OK"
    };
    let mut current = String::<32>::new();
    write!(
        current,
        "{}mV raw{} {} {}",
        mv,
        raw,
        ranger.current_label(),
        status
    )
    .unwrap();

    display
        .clear(BinaryColor::Off)
        .expect("Failed to clear Sensor");
    draw_range_bar(display, ranger.sensitivity_index(), mv).expect("Failed to draw range bar");
    draw_line(display, 1, aggregates.as_str(), false).expect("Failed to draw edge aggregates");
    draw_line(display, 2, latest.as_str(), false).expect("Failed to draw latest edge");
    draw_line(display, 3, current.as_str(), false).expect("Failed to draw sensor status");
    display.present();
}

fn draw_range_bar<D>(display: &mut D, active_segment: usize, mv: i32) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let active_level = mv.clamp(0, config::ADC_FULL_SCALE_MV as i32) as u32;

    for segment in 0..RANGE_COUNT {
        let x = (segment as u32 * (SEGMENT_WIDTH + SEGMENT_GAP)) as i32;
        Rectangle::new(Point::new(x, 0), Size::new(SEGMENT_WIDTH, BAR_HEIGHT))
            .into_styled(PrimitiveStyle::with_stroke(BinaryColor::On, 1))
            .draw(display)?;

        let fill_width = if segment < active_segment {
            SEGMENT_WIDTH
        } else if segment == active_segment {
            SEGMENT_WIDTH * active_level / config::ADC_FULL_SCALE_MV
        } else {
            0
        };
        if fill_width > 0 {
            Rectangle::new(Point::new(x, 0), Size::new(fill_width, BAR_HEIGHT))
                .into_styled(PrimitiveStyle::with_fill(BinaryColor::On))
                .draw(display)?;
        }
    }

    Ok(())
}
