# YubiKey Toucher

A small ESP32 device that watches a YubiKey's user-presence LED and operates a motorized touch arm when the LED blinks. The firmware runs on a Keyestudio KS5016 ESP32 PLUS board and uses a TB6612FNG H-bridge to drive a 3 V geared motor.

The firmware is written in Rust with `esp-hal` and Embassy. The phototransistor input is sampled through ADC1, and the motor is driven with 20 kHz PWM at 60% duty while moving.

## Schematic

![YubiKey Toucher wiring schematic](schematic.svg)

The ESP32 board is USB-powered. Its 5 V output powers the motor stage, while 3.3 V powers the TB6612FNG logic and the phototransistor circuit. Only one of the module's redundant GND pins needs an external ground connection.

The drawing preserves the module's physical pin order. Side A is `VM, VCC, GND, AO1, AO2, BO2, BO1, GND`; Side B is `PWMA, AIN2, AIN1, STBY, BIN1, BIN2, PWMB, GND`.

| ESP32 / driver signal | Connection                                           | Purpose                                    |
| --------------------- | ---------------------------------------------------- | ------------------------------------------ |
| 5V                    | TB6612FNG VM                                         | Motor supply                               |
| 3V3                   | TB6612FNG VCC and Q1 collector                       | Logic and sensor supply                    |
| GND                   | One TB6612FNG GND, red LED cathode, BIN1, BIN2, PWMB | Common ground and safe unused-input levels |
| GPIO34 / ADC1_CH6     | Q1 emitter and R1-R4 high sides                      | Phototransistor measurement                |
| GPIO32                | R1 (22 kΩ) low side                                  | 22 kΩ range select                         |
| GPIO33                | R2 (47 kΩ) low side                                  | 47 kΩ range select                         |
| GPIO18                | R3 (100 kΩ) low side                                 | 100 kΩ range select                        |
| GPIO19                | R4 (1 MΩ) low side                                   | 1 MΩ range select                          |
| GPIO23                | Red limit LED D9 through R9                          | Immediate out-of-range indication          |
| GPIO25                | AIN1                                                 | Motor direction input 1                    |
| GPIO26                | AIN2                                                 | Motor direction input 2                    |
| GPIO27                | PWMA                                                 | Motor speed/PWM                            |
| GPIO14                | STBY                                                 | Motor-driver enable                        |
| AO1                   | Motor pin 1 (+)                                      | Channel A output                           |
| AO2                   | Motor pin 2 (−)                                      | Channel A output                           |

Q1 is an NPN phototransistor aimed at the YubiKey LED. R1-R4 form a switchable pull-down ladder: darkness produces a low ADC voltage, while light makes Q1 conduct and raises the voltage. The firmware starts with 1 MΩ grounded, then switches one resistor at a time to keep the one-second average signal between 1 V and 2 V. The selected pin is output-low and all other ladder pins are inputs. Below 1 V it selects the next higher resistance; above 2 V it selects the next lower resistance.

The red limit LED turns on immediately whenever any single ADC sample is below 1 V or above 2 V.

Blink candidates require a greater-than-100 mV transition. A blink is accepted only when the opposite edge arrives within 361-399 ms (380 ms +/- 5%) and its amplitude is within 20% of the first edge's amplitude. Range changes reset the detector so switching cannot produce a false blink.

Channel B outputs BO1 and BO2 are not connected. If the arm moves in the opposite direction from the firmware's DOWN/UP labels, swap the two motor leads.

## Render the schematic

The schematic source uses [schematic.txt](https://github.com/FelixLttks/schematic.txt). The Python package is named `schematic-txt`, and its command is `schematic`. uv installs it into the project-local environment using `pyproject.toml` and `uv.lock`.

```sh
uv sync
uv run schematic render schematic.txt -o schematic.svg --effort thorough
```

For a live preview while editing the main wiring:

```sh
uv run schematic serve schematic.txt
```

The custom phototransistor and motor artwork is in `parts/`. These images are embedded in the generated SVG, so `schematic.svg` is self-contained. Commit both the source and rendered SVG after making wiring changes.

## Build and run the firmware

Install the Espressif Rust toolchain required by `rust-toolchain.toml` and the `espflash` runner. Connect the ESP32 board over USB, then run:

```sh
cargo run --release
```

This builds for `xtensa-esp32-none-elf`, flashes the board, and opens the serial monitor using the runner configured in `.cargo/config.toml`. Logs are set to `debug` by default.

After detecting the expected YubiKey blink, the arm runs down for 500 ms, holds for 500 ms, retracts for 500 ms, and returns the driver to standby.

## Project files

- `src/main.rs` — pin assignments, ADC sampling, limit indicator, PWM setup, and application loop
- `src/range.rs` — resistor ladder control and moving-average auto-ranging
- `src/detector.rs` — timing- and amplitude-matched YubiKey blink-edge detection
- `src/motor.rs` — motor touch/retract sequence
- `schematic.txt` — editable wiring description
- `schematic.svg` — rendered wiring diagram
- `parts/` — custom schematic artwork
