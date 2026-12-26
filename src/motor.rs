use core::fmt::Debug;

use embassy_time::{Duration, Instant};
use embedded_hal::i2c::I2c;
use esp_hal::{
    gpio::Output,
    ledc::{
        LowSpeed,
        channel::{Channel, ChannelIFace},
    },
};
use log::{debug, error, info, warn};

use crate::{config, settings::Timings, wattmeter::Wattmeter};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TouchPhase {
    Down,
    Pause,
    Up,
}

impl TouchPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Down => "Down",
            Self::Pause => "Pause",
            Self::Up => "Up",
        }
    }
}

pub struct TouchSequence {
    timings: Timings,
    phase: TouchPhase,
    phase_started: Instant,
    up_slowed: bool,
}

impl TouchSequence {
    pub fn start(arm: &mut MotorArm<'_>, timings: Timings, now: Instant) -> Self {
        info!(
            "Starting touch: DOWN {} ms -> PAUSE {} ms -> UP {} ms",
            timings.down_ms, timings.touch_ms, timings.up_ms
        );
        arm.lower_arm();
        Self {
            timings,
            phase: TouchPhase::Down,
            phase_started: now,
            up_slowed: false,
        }
    }

    pub fn update(&mut self, arm: &mut MotorArm<'_>, now: Instant) -> bool {
        arm.update();

        if self.phase == TouchPhase::Up
            && !self.up_slowed
            && now.duration_since(self.phase_started) >= Duration::from_millis(self.timings.down_ms)
        {
            arm.slow_arm();
            self.up_slowed = true;
        }

        let duration_ms = match self.phase {
            TouchPhase::Down => self.timings.down_ms,
            TouchPhase::Pause => self.timings.touch_ms,
            TouchPhase::Up => self.timings.up_ms,
        };
        if now.duration_since(self.phase_started) < Duration::from_millis(duration_ms) {
            return false;
        }

        match self.phase {
            TouchPhase::Down => {
                arm.stop();
                self.phase = TouchPhase::Pause;
                self.phase_started = now;
                false
            }
            TouchPhase::Pause => {
                arm.raise_arm();
                self.phase = TouchPhase::Up;
                self.phase_started = now;
                false
            }
            TouchPhase::Up => {
                arm.stop();
                info!("Touch sequence complete; motors stopped");
                true
            }
        }
    }

    pub fn phase(&self) -> TouchPhase {
        self.phase
    }

    pub fn remaining_ms(&self, now: Instant) -> u64 {
        let duration_ms = match self.phase {
            TouchPhase::Down => self.timings.down_ms,
            TouchPhase::Pause => self.timings.touch_ms,
            TouchPhase::Up => self.timings.up_ms,
        };
        duration_ms.saturating_sub(now.duration_since(self.phase_started).as_millis())
    }
}

pub struct MotorSafety<I2C> {
    wattmeter: Wattmeter<I2C>,
    max_current_ma: i16,
    current_ma: i16,
    overcurrent_samples: u8,
}

impl<I2C> MotorSafety<I2C>
where
    I2C: I2c,
    I2C::Error: Debug,
{
    pub fn new(wattmeter: Wattmeter<I2C>) -> Self {
        Self {
            wattmeter,
            max_current_ma: 0,
            current_ma: 0,
            overcurrent_samples: 0,
        }
    }

    pub fn check(&mut self, arm: &mut MotorArm<'_>) -> bool {
        let current_ma = match self.wattmeter.current_ma() {
            Ok(current_ma) => current_ma,
            Err(err) => {
                self.overcurrent_samples = 0;
                warn!("Failed to read motor current: {:?}", err);
                return false;
            }
        };
        self.current_ma = current_ma;
        self.max_current_ma = self.max_current_ma.max(current_ma);

        if current_ma <= config::MOTOR_CURRENT_LIMIT_MA {
            self.overcurrent_samples = 0;
            return false;
        }

        self.overcurrent_samples = self.overcurrent_samples.saturating_add(1);
        if self.overcurrent_samples < config::MOTOR_STALL_DETECTION_SAMPLES {
            return false;
        }

        self.overcurrent_samples = 0;
        arm.stop();
        error!(
            "Motor stall current: {} mA exceeded {} mA for {} consecutive samples; motors stopped",
            current_ma,
            config::MOTOR_CURRENT_LIMIT_MA,
            config::MOTOR_STALL_DETECTION_SAMPLES
        );
        true
    }

    pub fn current_ma(&self) -> i16 {
        self.current_ma
    }

    pub fn max_current_ma(&self) -> i16 {
        self.max_current_ma
    }

    pub fn reset(&mut self) {
        self.max_current_ma = 0;
        self.current_ma = 0;
    }
}

#[derive(Clone, Copy)]
enum MotorChannel {
    Arm,
    Grip,
}

#[derive(Clone, Copy)]
struct SoftStart {
    channel: MotorChannel,
    started: Instant,
}

pub struct MotorArm<'d> {
    ain1: Output<'d>,
    ain2: Output<'d>,
    bin1: Output<'d>,
    bin2: Output<'d>,
    stby: Output<'d>,
    arm_pwm: Channel<'d, LowSpeed>,
    grip_pwm: Channel<'d, LowSpeed>,
    soft_start: Option<SoftStart>,
}

impl<'d> MotorArm<'d> {
    pub fn new(
        mut ain1: Output<'d>,
        mut ain2: Output<'d>,
        mut bin1: Output<'d>,
        mut bin2: Output<'d>,
        mut stby: Output<'d>,
        arm_pwm: Channel<'d, LowSpeed>,
        grip_pwm: Channel<'d, LowSpeed>,
    ) -> Self {
        ain1.set_low();
        ain2.set_low();
        bin1.set_low();
        bin2.set_low();
        stby.set_low();
        if let Err(err) = arm_pwm.set_duty(0) {
            error!("Failed to initialize arm PWM duty to 0%: {:?}", err);
        }
        if let Err(err) = grip_pwm.set_duty(0) {
            error!("Failed to initialize grip PWM duty to 0%: {:?}", err);
        }
        Self {
            ain1,
            ain2,
            bin1,
            bin2,
            stby,
            arm_pwm,
            grip_pwm,
            soft_start: None,
        }
    }

    pub fn update(&mut self) {
        let Some(soft_start) = self.soft_start else {
            return;
        };

        let elapsed_ms = Instant::now()
            .duration_since(soft_start.started)
            .as_millis();
        let initial_duty = config::MOTOR_SOFT_START_INITIAL_DUTY_PERCENT;
        let final_duty = config::MOTOR_PWM_DUTY_PERCENT;
        let complete = elapsed_ms >= config::MOTOR_SOFT_START_DURATION_MS;
        let duty_pct = if complete {
            final_duty
        } else {
            let ramp = u64::from(final_duty - initial_duty) * elapsed_ms
                / config::MOTOR_SOFT_START_DURATION_MS;
            initial_duty + ramp as u8
        };

        match soft_start.channel {
            MotorChannel::Arm => self.set_arm_duty_checked(duty_pct),
            MotorChannel::Grip => self.set_grip_duty_checked(duty_pct),
        }

        if complete {
            self.soft_start = None;
            debug!("Motor soft start complete at {}% duty", final_duty);
        }
    }

    pub fn raise_arm(&mut self) {
        info!("Main arm: raising");
        self.drive_arm(true);
    }

    pub fn lower_arm(&mut self) {
        info!("Main arm: lowering");
        self.drive_arm(false);
    }

    pub fn slow_arm(&mut self) {
        let duty_pct = (u16::from(config::MOTOR_PWM_DUTY_PERCENT)
            * u16::from(config::ARM_UP_SLOW_SPEED_PERCENT)
            / 100) as u8;
        info!("Main arm: slowing to {}% duty", duty_pct);
        self.soft_start = None;
        self.set_arm_duty_checked(duty_pct);
    }

    pub fn grip(&mut self) {
        info!("Grip motor: gripping");
        self.drive_grip(true);
    }

    pub fn release_grip(&mut self) {
        info!("Grip motor: releasing");
        self.drive_grip(false);
    }

    pub fn stop(&mut self) {
        self.soft_start = None;
        self.set_arm_duty_checked(0);
        self.set_grip_duty_checked(0);
        self.ain1.set_low();
        self.ain2.set_low();
        self.bin1.set_low();
        self.bin2.set_low();
        self.stby.set_low();
        debug!("Motors: coasting in standby");
    }

    fn drive_arm(&mut self, raising: bool) {
        self.stop();
        self.stby.set_high();
        if raising {
            self.ain1.set_low();
            self.ain2.set_high();
        } else {
            self.ain1.set_high();
            self.ain2.set_low();
        }
        self.start_soft_start(MotorChannel::Arm);
    }

    fn drive_grip(&mut self, gripping: bool) {
        self.stop();
        self.stby.set_high();
        if gripping {
            self.bin1.set_high();
            self.bin2.set_low();
        } else {
            self.bin1.set_low();
            self.bin2.set_high();
        }
        self.start_soft_start(MotorChannel::Grip);
    }

    fn start_soft_start(&mut self, channel: MotorChannel) {
        self.soft_start = Some(SoftStart {
            channel,
            started: Instant::now(),
        });
        let duty_pct = config::MOTOR_SOFT_START_INITIAL_DUTY_PERCENT;
        match channel {
            MotorChannel::Arm => self.set_arm_duty_checked(duty_pct),
            MotorChannel::Grip => self.set_grip_duty_checked(duty_pct),
        }
    }

    fn set_arm_duty_checked(&self, duty_pct: u8) {
        if let Err(err) = self.arm_pwm.set_duty(duty_pct) {
            error!("Failed to set arm PWM duty to {}%: {:?}", duty_pct, err);
        }
    }

    fn set_grip_duty_checked(&self, duty_pct: u8) {
        if let Err(err) = self.grip_pwm.set_duty(duty_pct) {
            error!("Failed to set grip PWM duty to {}%: {:?}", duty_pct, err);
        }
    }
}
