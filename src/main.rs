#![no_std]
#![no_main]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]

use embassy_executor::Spawner;
use embassy_time::{Duration, Instant, Ticker};
use esp_backtrace as _;
use esp_hal::{
    Blocking,
    analog::adc::{Adc, AdcConfig, AdcPin, Attenuation},
    clock::CpuClock,
    gpio::{DriveMode, Flex, Input, InputConfig, Level, Output, OutputConfig},
    i2c::master::{Config as I2cConfig, I2c},
    ledc::{
        LSGlobalClkSource, Ledc, LowSpeed,
        channel::{self, ChannelIFace},
        timer::{self, TimerIFace},
    },
    peripherals::{ADC1, GPIO34},
    time::Rate,
    timer::timg::TimerGroup,
};
use log::{debug, info, warn};
use ssd1306::{I2CDisplayInterface, Ssd1306, prelude::*};

mod buttons;
mod detector;
mod menu;
mod motor;
mod range;

use buttons::{Buttons, POLL_INTERVAL_MS};
use detector::{BlinkDetector, MAX_BLINK_INTERVAL_MS, MIN_BLINK_INTERVAL_MS};
use menu::{MenuItem, draw_menu};
use motor::MotorArm;
use range::SignalRanger;

esp_bootloader_esp_idf::esp_app_desc!();

// Release LTO otherwise discards the descriptor before espflash can validate it.
#[used]
static KEEP_ESP_APP_DESC: &esp_bootloader_esp_idf::EspAppDesc = &ESP_APP_DESC;

pub mod config {
    // Pinout (classic ESP32):
    //   Phototransistor -> GPIO34 (ADC1_CH6, input-only)
    //   22k ladder      -> GPIO32
    //   47k ladder      -> GPIO33
    //   100k ladder     -> GPIO18
    //   1M ladder       -> GPIO19
    //   Limit LED       -> GPIO23, active high
    //   TB6612FNG AIN1  -> GPIO25
    //   TB6612FNG AIN2  -> GPIO26
    //   TB6612FNG PWMA  -> GPIO27
    //   TB6612FNG BIN1  -> GPIO16
    //   TB6612FNG BIN2  -> GPIO17
    //   TB6612FNG PWMB  -> GPIO13
    //   TB6612FNG STBY  -> GPIO14

    // ADC & sampling
    pub const ADC_SAMPLE_INTERVAL_MS: u64 = 10;
    pub const ADC_FULL_SCALE_MV: u32 = 3300;
    pub const ADC_MAX_RAW: u32 = 4095;
    pub const ADC_LOG_INTERVAL_MS: u64 = 500;
    pub const SIGNAL_AVERAGE_WINDOW_MS: u64 = 1_000;
    pub const SIGNAL_AVERAGE_SAMPLES: usize =
        (SIGNAL_AVERAGE_WINDOW_MS / ADC_SAMPLE_INTERVAL_MS) as usize;
    pub const SIGNAL_LOW_THRESHOLD_MV: i32 = 1_000;
    pub const SIGNAL_HIGH_THRESHOLD_MV: i32 = 2_000;

    // YubiKey blink detection
    pub const EDGE_THRESHOLD_MV: i32 = 100;
    pub const EDGE_MAX_TRANSITION_MS: u64 = 50;
    pub const BLINK_EDGE_INTERVAL_MS: u64 = 380;
    pub const BLINK_TIMING_TOLERANCE_PERCENT: u64 = 5;
    pub const BLINK_EDGE_DELTA_TOLERANCE_PERCENT: i32 = 20;

    // Motor & TB6612FNG PWM (60% of 5V rail ~= 3V effective for 3VDC motor)
    pub const MOTOR_PWM_FREQ_KHZ: u32 = 20;
    pub const MOTOR_PWM_DUTY_PERCENT: u8 = 60;
    pub const MOTOR_DOWN_MS: u64 = 500;
    pub const MOTOR_HOLD_MS: u64 = 500;
    pub const MOTOR_UP_MS: u64 = 500;
}

fn raw_to_mv(raw: u16) -> i32 {
    ((raw as u32 * config::ADC_FULL_SCALE_MV) / config::ADC_MAX_RAW) as i32
}

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();
    info!("Booting yubikey-toucher");

    let hal_config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(hal_config);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0);
    info!("esp-rtos Embassy scheduler started");

    // Phototransistor ADC1 on GPIO34
    let mut adc1_config = AdcConfig::new();
    let mut photo_pin = adc1_config.enable_pin(peripherals.GPIO34, Attenuation::_11dB);
    let mut adc1 = Adc::new(peripherals.ADC1, adc1_config);

    let mut ranger = SignalRanger::new([
        Flex::new(peripherals.GPIO32),
        Flex::new(peripherals.GPIO33),
        Flex::new(peripherals.GPIO18),
        Flex::new(peripherals.GPIO19),
    ]);

    let mut limit_led = Output::new(peripherals.GPIO23, Level::Low, OutputConfig::default());

    let ain1 = Output::new(peripherals.GPIO25, Level::Low, OutputConfig::default());
    let ain2 = Output::new(peripherals.GPIO26, Level::Low, OutputConfig::default());
    let bin1 = Output::new(peripherals.GPIO16, Level::Low, OutputConfig::default());
    let bin2 = Output::new(peripherals.GPIO17, Level::Low, OutputConfig::default());
    let stby = Output::new(peripherals.GPIO14, Level::Low, OutputConfig::default());

    let mut ledc = Ledc::new(peripherals.LEDC);
    ledc.set_global_slow_clock(LSGlobalClkSource::APBClk);

    let mut lstimer0 = ledc.timer::<LowSpeed>(timer::Number::Timer0);
    lstimer0
        .configure(timer::config::Config {
            duty: timer::config::Duty::Duty10Bit,
            clock_source: timer::LSClockSource::APBClk,
            frequency: Rate::from_khz(config::MOTOR_PWM_FREQ_KHZ),
        })
        .expect("Failed to configure LEDC timer");

    let mut arm_pwm = ledc.channel(channel::Number::Channel0, peripherals.GPIO27);
    arm_pwm
        .configure(channel::config::Config {
            timer: &lstimer0,
            duty_pct: 0,
            drive_mode: DriveMode::PushPull,
        })
        .expect("Failed to configure arm LEDC PWM channel");

    let mut grip_pwm = ledc.channel(channel::Number::Channel1, peripherals.GPIO13);
    grip_pwm
        .configure(channel::config::Config {
            timer: &lstimer0,
            duty_pct: 0,
            drive_mode: DriveMode::PushPull,
        })
        .expect("Failed to configure grip LEDC PWM channel");

    let mut arm = MotorArm::new(ain1, ain2, bin1, bin2, stby, arm_pwm, grip_pwm);

    let i2c = I2c::new(
        peripherals.I2C0,
        I2cConfig::default().with_frequency(Rate::from_khz(400)),
    )
    .expect("Failed to initialize I2C")
    .with_sda(peripherals.GPIO21)
    .with_scl(peripherals.GPIO22);
    let interface = I2CDisplayInterface::new(i2c);
    let mut display = Ssd1306::new(interface, DisplaySize128x32, DisplayRotation::Rotate0)
        .into_buffered_graphics_mode();
    display.init().expect("Failed to initialize OLED");

    let input_config = InputConfig::default();
    let mut buttons = Buttons::new(
        Input::new(peripherals.GPIO35, input_config),
        Input::new(peripherals.GPIO36, input_config),
        Input::new(peripherals.GPIO39, input_config),
        Input::new(peripherals.GPIO4, input_config),
    );

    info!(
        "Auto-range: {} ms average, target={}..={} mV, default={}",
        config::SIGNAL_AVERAGE_WINDOW_MS,
        config::SIGNAL_LOW_THRESHOLD_MV,
        config::SIGNAL_HIGH_THRESHOLD_MV,
        ranger.current_label()
    );
    info!(
        "Config: sample={} ms, edge>{} mV within {} ms, blink={}..={} ms ({} ms +/- {}%), edge delta +/- {}%",
        config::ADC_SAMPLE_INTERVAL_MS,
        config::EDGE_THRESHOLD_MV,
        config::EDGE_MAX_TRANSITION_MS,
        MIN_BLINK_INTERVAL_MS,
        MAX_BLINK_INTERVAL_MS,
        config::BLINK_EDGE_INTERVAL_MS,
        config::BLINK_TIMING_TOLERANCE_PERCENT,
        config::BLINK_EDGE_DELTA_TOLERANCE_PERCENT
    );
    info!(
        "Motor config: {} kHz @ {}% duty, down={} ms, hold={} ms, up={} ms",
        config::MOTOR_PWM_FREQ_KHZ,
        config::MOTOR_PWM_DUTY_PERCENT,
        config::MOTOR_DOWN_MS,
        config::MOTOR_HOLD_MS,
        config::MOTOR_UP_MS
    );

    let mut selected = MenuItem::Timings;

    loop {
        draw_menu(&mut display, selected).expect("Failed to draw menu");
        display.flush().expect("Failed to update OLED");

        let events = buttons.next_event().await;
        if events.up {
            selected = selected.previous();
            continue;
        }
        if events.down {
            selected = selected.next();
            continue;
        }
        if !events.enter {
            continue;
        }

        selected
            .draw_view(&mut display)
            .expect("Failed to draw view");
        display.flush().expect("Failed to update OLED");

        if selected == MenuItem::HomePosition {
            jog_loop(
                &mut arm,
                &mut buttons,
                "Home position",
                MotorArm::raise_arm,
                MotorArm::lower_arm,
            )
            .await;
            selected = MenuItem::Grip;
        } else if selected == MenuItem::Grip {
            jog_loop(
                &mut arm,
                &mut buttons,
                "Grip",
                MotorArm::grip,
                MotorArm::release_grip,
            )
            .await;
            selected = MenuItem::Timings;
        } else if selected == MenuItem::Operation {
            operation_loop(
                &mut adc1,
                &mut photo_pin,
                &mut ranger,
                &mut limit_led,
                &mut arm,
                &mut buttons,
            )
            .await;
            selected = MenuItem::Timings;
        } else {
            buttons.wait_for_exit().await;
            selected = selected.next();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JogAction {
    Stopped,
    Forward,
    Reverse,
}

async fn jog_loop<'d>(
    arm: &mut MotorArm<'d>,
    buttons: &mut Buttons<'_>,
    view: &'static str,
    forward: fn(&mut MotorArm<'d>),
    reverse: fn(&mut MotorArm<'d>),
) {
    info!("Entering {}", view);
    let mut ticker = Ticker::every(Duration::from_millis(POLL_INTERVAL_MS));
    let mut action = JogAction::Stopped;
    arm.stop();

    loop {
        ticker.next().await;

        let events = buttons.update();
        if events.escape || events.enter {
            arm.stop();
            info!("Leaving {}; motors stopped", view);
            return;
        }

        let next_action = match (buttons.is_up_pressed(), buttons.is_down_pressed()) {
            (true, false) => JogAction::Forward,
            (false, true) => JogAction::Reverse,
            _ => JogAction::Stopped,
        };
        if next_action == action {
            continue;
        }

        match next_action {
            JogAction::Stopped => arm.stop(),
            JogAction::Forward => forward(arm),
            JogAction::Reverse => reverse(arm),
        }
        action = next_action;
    }
}

async fn operation_loop<'d>(
    adc1: &mut Adc<'d, ADC1<'d>, Blocking>,
    photo_pin: &mut AdcPin<GPIO34<'d>, ADC1<'d>>,
    ranger: &mut SignalRanger<'_>,
    limit_led: &mut Output<'_>,
    arm: &mut MotorArm<'_>,
    buttons: &mut Buttons<'_>,
) {
    info!("Entering Operation with static timing configuration");
    let mut detector = BlinkDetector::new();
    let mut ticker = Ticker::every(Duration::from_millis(config::ADC_SAMPLE_INTERVAL_MS));
    let mut last_status_log = Instant::now();

    loop {
        ticker.next().await;

        let events = buttons.update();
        if events.escape || events.enter {
            info!("Leaving Operation");
            return;
        }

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

        let now = Instant::now();
        let now_ms = now.as_millis();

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

        if ranger.update(mv) {
            detector.reset();
            continue;
        }

        if detector.update(now_ms, mv) {
            arm.trigger_touch().await;
            ranger.reset_average();
            last_status_log = Instant::now();
        }
    }
}
