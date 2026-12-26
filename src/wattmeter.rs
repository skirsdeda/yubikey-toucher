use embedded_hal::i2c::I2c;

const REG_CONFIG: u8 = 0x00;
const REG_CURRENT: u8 = 0x04;
const REG_CALIBRATION: u8 = 0x05;

const CONFIG_32V_320MV_12BIT_8_SAMPLES_CONTINUOUS: u16 = 0x3DDF;
const CALIBRATION_1MA_PER_BIT: u16 = 4096;

pub struct Wattmeter<I2C> {
    i2c: I2C,
    address: u8,
}

impl<I2C> Wattmeter<I2C>
where
    I2C: I2c,
{
    pub fn new(i2c: I2C, address: u8) -> Result<Self, I2C::Error> {
        let mut wattmeter = Self { i2c, address };
        wattmeter.write_register(REG_CONFIG, CONFIG_32V_320MV_12BIT_8_SAMPLES_CONTINUOUS)?;
        wattmeter.write_register(REG_CALIBRATION, CALIBRATION_1MA_PER_BIT)?;
        Ok(wattmeter)
    }

    pub fn current_ma(&mut self) -> Result<i16, I2C::Error> {
        Ok(self.read_register(REG_CURRENT)? as i16)
    }

    fn read_register(&mut self, register: u8) -> Result<u16, I2C::Error> {
        let mut bytes = [0; 2];
        self.i2c.write_read(self.address, &[register], &mut bytes)?;
        Ok(u16::from_be_bytes(bytes))
    }

    fn write_register(&mut self, register: u8, value: u16) -> Result<(), I2C::Error> {
        let [high, low] = value.to_be_bytes();
        self.i2c.write(self.address, &[register, high, low])
    }
}
