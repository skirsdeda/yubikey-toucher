use embassy_time::{Duration, Instant};
use esp_hal::{
    gpio::Output,
    ledc::{
        LowSpeed,
        channel::{Channel, ChannelIFace},
    },
};
use log::{debug, error, info};

use crate::{config, settings::Timings};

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

pub struct MotorArm<'d> {
    ain1: Output<'d>,
    ain2: Output<'d>,
    bin1: Output<'d>,
    bin2: Output<'d>,
    stby: Output<'d>,
    arm_pwm: Channel<'d, LowSpeed>,
    grip_pwm: Channel<'d, LowSpeed>,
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
        self.set_arm_duty_checked(config::MOTOR_PWM_DUTY_PERCENT);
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
        self.set_grip_duty_checked(config::MOTOR_PWM_DUTY_PERCENT);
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
