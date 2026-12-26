use core::fmt::{Debug, Write};

use embassy_time::{Duration, Instant, Ticker};
use embedded_hal::i2c::I2c;
use heapless::String;
use log::info;

use crate::{
    buttons::{Buttons, POLL_INTERVAL_MS},
    display::OledDisplay,
    menu::draw_screen,
    motor::{MotorArm, MotorSafety},
    settings::Timings,
};

#[derive(Clone, Copy)]
enum Phase {
    Down,
    Touch,
    Up,
    Complete,
}

pub enum TimingAction {
    Save(Timings),
    Discard,
    Safety,
}

pub async fn record_timings<D, I2C>(
    display: &mut D,
    arm: &mut MotorArm<'_>,
    buttons: &mut Buttons<'_>,
    safety: &mut MotorSafety<I2C>,
) -> TimingAction
where
    D: OledDisplay,
    D::Error: Debug,
    I2C: I2c,
    I2C::Error: Debug,
{
    info!("Entering Timings");
    arm.stop();

    let mut ticker = Ticker::every(Duration::from_millis(POLL_INTERVAL_MS));
    let mut phase = Phase::Down;
    let mut movement_started = None;
    let mut touch_started = Instant::now();
    let mut down_ms = 0;
    let mut touch_ms = 0;
    let mut up_ms = 0;
    let mut up_slowed = false;

    draw_screen(
        display,
        [
            "TIMINGS 1/3",
            "Hold Down",
            "Until contact",
            "Esc/Enter: cancel",
        ],
    )
    .expect("Failed to draw Timings");
    display.present();

    loop {
        ticker.next().await;
        let events = buttons.update();
        let now = Instant::now();

        if safety.check(arm) {
            info!("Aborting timing measurement due to overcurrent");
            return TimingAction::Safety;
        }
        arm.update();

        if matches!(phase, Phase::Complete) {
            if events.enter {
                return TimingAction::Save(Timings {
                    down_ms,
                    touch_ms,
                    up_ms,
                });
            }
            if events.escape {
                info!("Discarding measured timings");
                return TimingAction::Discard;
            }
            continue;
        }

        if events.escape || events.enter {
            arm.stop();
            info!("Aborting timing measurement; motors stopped");
            return TimingAction::Discard;
        }

        match phase {
            Phase::Down => {
                if buttons.is_down_pressed() {
                    if movement_started.is_none() {
                        arm.lower_arm();
                        movement_started = Some(now);
                    }
                } else if let Some(started) = movement_started.take() {
                    arm.stop();
                    down_ms = elapsed_ms(started, now);
                    touch_started = now;
                    phase = Phase::Touch;

                    let mut down_line = String::<32>::new();
                    write!(down_line, "Down: {} ms", down_ms).unwrap();
                    draw_screen(
                        display,
                        [
                            "TIMINGS 2/3",
                            down_line.as_str(),
                            "Hold Up on touch",
                            "Esc/Enter: cancel",
                        ],
                    )
                    .expect("Failed to draw Timings");
                    display.present();
                }
            }
            Phase::Touch => {
                if buttons.is_up_pressed() {
                    touch_ms = elapsed_ms(touch_started, now);
                    movement_started = Some(now);
                    up_slowed = false;
                    arm.raise_arm();
                    phase = Phase::Up;

                    let mut touch_line = String::<32>::new();
                    write!(touch_line, "Pause: {} ms", touch_ms).unwrap();
                    draw_screen(
                        display,
                        [
                            "TIMINGS 3/3",
                            touch_line.as_str(),
                            "Hold Up until home",
                            "Esc/Enter: cancel",
                        ],
                    )
                    .expect("Failed to draw Timings");
                    display.present();
                }
            }
            Phase::Up => {
                let started = movement_started.unwrap_or(now);
                if !up_slowed && elapsed_ms(started, now) >= down_ms {
                    arm.slow_arm();
                    up_slowed = true;
                }

                if !buttons.is_up_pressed() {
                    arm.stop();
                    up_ms = elapsed_ms(started, now);
                    phase = Phase::Complete;

                    let mut down_touch_line = String::<32>::new();
                    let mut up_line = String::<32>::new();
                    write!(down_touch_line, "D{} P{} ms", down_ms, touch_ms).unwrap();
                    write!(up_line, "U{} ms", up_ms).unwrap();
                    draw_screen(
                        display,
                        [
                            "TIMINGS",
                            down_touch_line.as_str(),
                            up_line.as_str(),
                            "Enter:save Esc:back",
                        ],
                    )
                    .expect("Failed to draw Timings");
                    display.present();
                }
            }
            Phase::Complete => unreachable!(),
        }
    }
}

fn elapsed_ms(started: Instant, now: Instant) -> u64 {
    now.duration_since(started).as_millis()
}
