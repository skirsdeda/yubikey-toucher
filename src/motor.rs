use embassy_time::Timer;
use esp_hal::{
    gpio::Output,
    ledc::{
        LowSpeed,
        channel::{Channel, ChannelIFace},
    },
};
use log::{debug, error, info};

use crate::config;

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

    pub async fn trigger_touch(&mut self) {
        info!(
            "Triggering sausage arm: DOWN {} ms -> HOLD {} ms -> UP {} ms (PWM {}%)",
            config::MOTOR_DOWN_MS,
            config::MOTOR_HOLD_MS,
            config::MOTOR_UP_MS,
            config::MOTOR_PWM_DUTY_PERCENT
        );

        self.stop();
        self.stby.set_high();

        debug!("Motor: running DOWN for {} ms", config::MOTOR_DOWN_MS);
        self.ain1.set_high();
        self.ain2.set_low();
        self.set_arm_duty_checked(config::MOTOR_PWM_DUTY_PERCENT);
        Timer::after_millis(config::MOTOR_DOWN_MS).await;

        debug!("Motor: holding touch for {} ms", config::MOTOR_HOLD_MS);
        self.set_arm_duty_checked(0);
        self.ain1.set_low();
        self.ain2.set_low();
        Timer::after_millis(config::MOTOR_HOLD_MS).await;

        debug!("Motor: running UP for {} ms", config::MOTOR_UP_MS);
        self.ain1.set_low();
        self.ain2.set_high();
        self.set_arm_duty_checked(config::MOTOR_PWM_DUTY_PERCENT);
        Timer::after_millis(config::MOTOR_UP_MS).await;

        self.stop();
        info!("Sausage arm sequence complete; motor stopped");
    }

    pub fn raise_arm(&mut self) {
        info!("Main arm: raising");
        self.drive_arm(true);
    }

    pub fn lower_arm(&mut self) {
        info!("Main arm: lowering");
        self.drive_arm(false);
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
