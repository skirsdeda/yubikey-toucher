use core::fmt::{Debug, Write};

use embassy_time::{Duration, Instant, Ticker};
use heapless::String;
use log::info;

use crate::{
    buttons::{Buttons, POLL_INTERVAL_MS},
    config,
    display::OledDisplay,
    menu::draw_screen,
    motor::{MotorArm, TouchSequence},
    settings::Timings,
};

const DEFAULT_REPETITIONS: u16 = 3;
const INTER_REPETITION_PAUSE_MS: u64 = 500;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Configure,
    Running,
    Pause { started: Instant },
    Complete,
}

pub async fn run_test<D>(
    display: &mut D,
    arm: &mut MotorArm<'_>,
    buttons: &mut Buttons<'_>,
    timings: Timings,
) where
    D: OledDisplay,
    D::Error: Debug,
{
    info!("Entering Test with persisted timings: {:?}", timings);
    arm.stop();

    let mut state = State::Configure;
    let mut repetitions = DEFAULT_REPETITIONS;
    let mut current_repetition = 0;
    let mut sequence: Option<TouchSequence> = None;
    let mut ticker = Ticker::every(Duration::from_millis(POLL_INTERVAL_MS));
    let mut last_display_update = Instant::now();
    let mut display_dirty = true;

    loop {
        ticker.next().await;
        let events = buttons.update();
        let now = Instant::now();

        if events.escape || (events.enter && state != State::Configure) {
            arm.stop();
            info!("Leaving Test; motors stopped");
            return;
        }

        match state {
            State::Configure => {
                if events.up {
                    repetitions = repetitions.saturating_add(1);
                    display_dirty = true;
                }
                if events.down {
                    repetitions = repetitions.saturating_sub(1).max(1);
                    display_dirty = true;
                }
                if events.enter {
                    current_repetition = 1;
                    sequence = Some(TouchSequence::start(arm, timings, now));
                    state = State::Running;
                    display_dirty = true;
                    info!("Starting {} test repetitions", repetitions);
                }
            }
            State::Running => {
                if let Some(active) = sequence.as_mut()
                    && active.update(arm, now)
                {
                    display_dirty = true;
                    if current_repetition == repetitions {
                        sequence = None;
                        state = State::Complete;
                        info!("Test complete after {} repetitions", repetitions);
                    } else {
                        sequence = None;
                        state = State::Pause { started: now };
                    }
                }
            }
            State::Pause { started } => {
                if now.duration_since(started).as_millis() >= INTER_REPETITION_PAUSE_MS {
                    current_repetition += 1;
                    sequence = Some(TouchSequence::start(arm, timings, now));
                    state = State::Running;
                    display_dirty = true;
                }
            }
            State::Complete => {}
        }

        if display_dirty
            || now.duration_since(last_display_update)
                >= Duration::from_millis(config::TEST_DISPLAY_INTERVAL_MS)
        {
            draw_test_display(
                display,
                state,
                repetitions,
                current_repetition,
                sequence.as_ref(),
                now,
                timings,
            );
            last_display_update = now;
            display_dirty = false;
        }
    }
}

fn draw_test_display<D>(
    display: &mut D,
    state: State,
    repetitions: u16,
    current_repetition: u16,
    sequence: Option<&TouchSequence>,
    now: Instant,
    timings: Timings,
) where
    D: OledDisplay,
    D::Error: Debug,
{
    let mut status = String::<32>::new();
    let mut detail = String::<32>::new();
    let mut summary = String::<32>::new();
    write!(
        summary,
        "D{} P{} U{} ms",
        timings.down_ms, timings.touch_ms, timings.up_ms
    )
    .unwrap();

    let (title, second_line, footer) = match state {
        State::Configure => {
            write!(status, "Repetitions: {}", repetitions).unwrap();
            ("TEST", status.as_str(), "Enter:start Esc:menu")
        }
        State::Running => {
            write!(status, "TEST {}/{}", current_repetition, repetitions).unwrap();
            if let Some(sequence) = sequence {
                write!(
                    detail,
                    "{}: {} ms left",
                    sequence.phase().label(),
                    sequence.remaining_ms(now)
                )
                .unwrap();
            }
            (status.as_str(), detail.as_str(), "Esc/Enter: stop")
        }
        State::Pause { started } => {
            write!(status, "TEST {}/{}", current_repetition, repetitions).unwrap();
            let remaining_ms =
                INTER_REPETITION_PAUSE_MS.saturating_sub(now.duration_since(started).as_millis());
            write!(detail, "Next in {} ms", remaining_ms).unwrap();
            (status.as_str(), detail.as_str(), "Esc/Enter: stop")
        }
        State::Complete => {
            write!(status, "Complete: {} reps", repetitions).unwrap();
            ("TEST", status.as_str(), "Esc/Enter: menu")
        }
    };

    draw_screen(display, [title, second_line, summary.as_str(), footer])
        .expect("Failed to draw Test");
    display.present();
}
