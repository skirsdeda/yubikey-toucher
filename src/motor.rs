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
    stby: Output<'d>,
    pwm: Channel<'d, LowSpeed>,
}

impl<'d> MotorArm<'d> {
    pub fn new(
        mut ain1: Output<'d>,
        mut ain2: Output<'d>,
        mut stby: Output<'d>,
        pwm: Channel<'d, LowSpeed>,
    ) -> Self {
        ain1.set_low();
        ain2.set_low();
        stby.set_low();
        if let Err(err) = pwm.set_duty(0) {
            error!("Failed to initialize motor PWM duty to 0%: {:?}", err);
        }
        Self {
            ain1,
            ain2,
            stby,
            pwm,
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

        self.stby.set_high();

        debug!("Motor: running DOWN for {} ms", config::MOTOR_DOWN_MS);
        self.ain1.set_high();
        self.ain2.set_low();
        self.set_duty_checked(config::MOTOR_PWM_DUTY_PERCENT);
        Timer::after_millis(config::MOTOR_DOWN_MS).await;

        debug!("Motor: holding touch for {} ms", config::MOTOR_HOLD_MS);
        self.set_duty_checked(0);
        self.ain1.set_low();
        self.ain2.set_low();
        Timer::after_millis(config::MOTOR_HOLD_MS).await;

        debug!("Motor: running UP for {} ms", config::MOTOR_UP_MS);
        self.ain1.set_low();
        self.ain2.set_high();
        self.set_duty_checked(config::MOTOR_PWM_DUTY_PERCENT);
        Timer::after_millis(config::MOTOR_UP_MS).await;

        self.stop();
        info!("Sausage arm sequence complete; motor stopped");
    }

    fn stop(&mut self) {
        self.set_duty_checked(0);
        self.ain1.set_low();
        self.ain2.set_low();
        self.stby.set_low();
        debug!("Motor: coasting in standby");
    }

    fn set_duty_checked(&self, duty_pct: u8) {
        if let Err(err) = self.pwm.set_duty(duty_pct) {
            error!("Failed to set motor PWM duty to {}%: {:?}", duty_pct, err);
        }
    }
}
