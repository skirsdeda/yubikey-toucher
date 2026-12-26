# YubiKey Toucher

A small ESP32 device that watches a YubiKey's user-presence LED and operates a motorized touch arm when the LED blinks. It uses a Keyestudio KS5016 ESP32 PLUS board and both channels of a TB6612FNG H-bridge:

- **Motor A / main axis:** moves the robotic arm up and down.
- **Motor B / grip:** grips or releases the grounded sausage that substitutes for a finger touching the YubiKey.

The firmware is written in Rust with `esp-hal` and Embassy. The phototransistor input is sampled through ADC1, and each motor is driven with 20 kHz PWM at 60% duty while moving. During the final upward approach, the arm slows to 50% of its normal speed. The expanded wiring is documented below. The Grip view provides hold-to-run grip/release control, and the Timings view records and persists the durations used by Operation.

## Schematic

![YubiKey Toucher wiring schematic](schematic.svg)

The ESP32 board is USB-powered. Its 5 V output passes through a DFRobot SEN0291 INA219 wattmeter before powering the motor stage, while 3.3 V powers the TB6612FNG logic, phototransistor circuit, OLED, wattmeter logic, Modulino Distance sensor, and button pull-ups. All grounds are common, including the grounded sausage contact. Only one of the driver's redundant GND pins needs an external ground connection.

The drawing preserves the driver's physical pin order. Side A is `VM, VCC, GND, AO1, AO2, BO2, BO1, GND`; Side B is `PWMA, AIN2, AIN1, STBY, BIN1, BIN2, PWMB, GND`.

### Pin assignments

| ESP32 / driver signal | Connection                                        | Purpose                                      |
| --------------------- | ------------------------------------------------- | -------------------------------------------- |
| 5V                    | SEN0291 IN+                                       | Motor-supply measurement input               |
| SEN0291 IN−           | TB6612FNG VM                                      | Measured motor supply                        |
| 3V3                   | Driver, Q1, OLED filter, SEN0291, DIST, R5-R8     | Logic, sensors, display, and button pull-ups |
| GND                   | Driver, OLED, SEN0291, DIST, D9, buttons, sausage | Common ground                                |
| GPIO34 / ADC1_CH6     | Q1 emitter and R1-R4 high sides                   | Phototransistor measurement                  |
| GPIO32                | R1 (22 kΩ) low side                               | 22 kΩ range select                           |
| GPIO33                | R2 (47 kΩ) low side                               | 47 kΩ range select                           |
| GPIO18                | R3 (100 kΩ) low side                              | 100 kΩ range select                          |
| GPIO19                | R4 (1 MΩ) low side                                | 1 MΩ range select                            |
| GPIO23                | Red limit LED D9 through R9                       | Immediate out-of-range indication            |
| GPIO21 / SDA          | OLED SDA, SEN0291 SDA, DIST SDA                   | I²C data                                     |
| GPIO22 / SCL          | OLED SCL, SEN0291 SCL, DIST SCL                   | I²C clock                                    |
| GPIO35                | SW1 and R5                                        | Esc button, active low                       |
| GPIO36 / SVP          | SW2 and R6                                        | Up button, active low                        |
| GPIO39 / SVN          | SW3 and R7                                        | Down button, active low                      |
| GPIO4                 | SW4 and R8                                        | Enter button, active low                     |
| GPIO25                | AIN1                                              | Main-arm direction input 1                   |
| GPIO26                | AIN2                                              | Main-arm direction input 2                   |
| GPIO27                | PWMA                                              | Main-arm speed/PWM                           |
| GPIO16                | BIN1                                              | Grip direction input 1                       |
| GPIO17                | BIN2                                              | Grip direction input 2                       |
| GPIO13                | PWMB                                              | Grip speed/PWM                               |
| GPIO14                | STBY                                              | Shared motor-driver enable                   |
| AO1, AO2              | M1 pins 1(+), 2(−)                                | Main-arm motor output                        |
| BO2, BO1              | M2 pins 1(+), 2(−)                                | Grip motor output in physical pin order      |

The DFRobot DFR0648 is a monochrome 128×32 I²C OLED. Power it from 3.3 V so any on-module I²C pull-ups remain at an ESP32-safe voltage; do not assume the KS5016 I²C header's `V` pin is 3.3 V. Its I²C address is typically `0x3C`, but the implementation should confirm this with a bus scan.

The SEN0291 shares the OLED's I²C bus and is also powered from 3.3 V. Connect MCU 5 V to `IN+` and `IN−` to the driver's `VM`, so motor current reads positive. Set its address DIP switches to `0x45`, or change `config::WATTMETER_I2C_ADDRESS` to match. Firmware uses DFRobot's fixed 1 mA/bit calibration; for safety-critical use, verify the 330 mA trip point against an external meter.

The Arduino Modulino Distance (`DIST`), based on the VL53L4CDV0DH/1, shares the same 3.3 V I²C bus. Mount it on the grip arm facing downward. It will provide Home Position feedback, allowing a future firmware change to stop the upward approach at the measured home position instead of timing the drive from the bottom, which is prone to position drift. The current firmware does not yet read this sensor.

### Buttons

All four buttons are momentary and active low. Each has an external 10 kΩ pull-up to 3.3 V and connects its GPIO to ground when pressed. The external resistors are required on `GPIO35`, `GPIO36`, and `GPIO39`, which are input-only and have no internal pull-ups. R8 gives Enter the same electrical behavior even though GPIO4 has an internal pull-up.

Arrange the controls physically as follows:

```text
[Esc]       [Up]       [Enter]
           [Down]
```

Esc is on the left, Up and Down are aligned vertically in the center, and Enter is on the right.

### Phototransistor and auto-ranging

Q1 is an NPN phototransistor aimed at the YubiKey LED. R1-R4 form a switchable pull-down ladder: darkness produces a low ADC voltage, while light makes Q1 conduct and raises the voltage. The firmware starts with 1 MΩ grounded, then switches one resistor at a time to keep the one-second average signal between 0.5 V and 2.5 V. The selected pin is output-low and all other ladder pins are inputs. Below 0.5 V it selects the next higher resistance; above 2.5 V it selects the next lower resistance.

The red limit LED turns on immediately whenever any single ADC sample is below 0.5 V or above 2.5 V. The Sensor view shows a four-segment range/voltage bar, min/avg/max and latest detected edge amplitudes, measured voltage, raw ADC value, selected resistance, and whether the signal is inside the 0.5-2.5 V window.

Blink candidates require a greater-than-100 mV transition. A blink is accepted only when the opposite edge arrives within 361-399 ms (380 ms +/- 5%) and its amplitude is within 20% of the first edge's amplitude. Range changes reset the detector so switching cannot produce a false blink.

### Motors

Channel A drives the main arm axis. Channel B grips or releases the sausage; no DPDT relay is required. Each channel has independent direction and PWM control, while `STBY` is shared. The firmware should prevent simultaneous motor operation and keep both channels stopped while switching between them.

If a motor moves opposite to its firmware label, swap its two output leads. The 5 V supply and driver must remain within the selected motor's stall-current limits. Only one motor runs at a time, so adding the grip motor does not add a second simultaneous motor load.

Motor starts ramp PWM linearly from 30% to the normal 60% over 150 ms to reduce inrush current. Stopping or changing direction cancels the ramp, and the existing final upward slow-down takes precedence over it.

The wattmeter is checked every 10 ms while motor controls or sequences are active. Four consecutive readings above 330 mA (approximately 40 ms) stop both motors, filtering normal startup spikes while retaining sustained-stall protection. Home position, Grip, Test, and Operation show a live 0-400 mA bar on the fourth display row.

In Home position and Grip, the active command stays inhibited until all direction buttons are released. The fourth row blinks the stall current until a motor is started again. In Test and Operation, a stall aborts the sequence and leaves the view showing the same blinking warning until Esc or Enter exits; Operation also stops all phototransistor and blink processing. Timings retains the full Safety Mode screen, which displays the maximum sampled current and returns to the main menu only on Esc or Enter.

## Firmware plan

The remaining UI work, hardware validation, and implementation tasks are in [PLAN.md](PLAN.md).

## Render the schematic

The schematic source uses [schematic.txt](https://github.com/FelixLttks/schematic.txt). The Python package is named `schematic-txt`, and its command is `schematic`. uv installs it into the project-local environment using `pyproject.toml` and `uv.lock`.

```sh
uv sync
uv run render-schematic
```

The render script compacts the OLED, button, and limit-LED groups, then reroutes the affected connections without crossing component bodies or labels. `I2C_SDA` and `I2C_SCL` use per-pin net labels, so additional I2C modules can share the buses without long wires across the drawing. Strict routing tries up to 10 increasingly spacious placements and then renders the attempt with the fewest open nets, printing a warning if any remain. The live preview below shows the automatic layout without these adjustments.

For a live preview while editing the main wiring:

```sh
uv run schematic serve schematic.txt
```

The custom phototransistor, main-motor, and grip/sausage artwork is in `parts/`. These images are embedded in the generated SVG, so `schematic.svg` is self-contained. Commit both the source and rendered SVG after making wiring changes.

## Build and run the current firmware

Install the Espressif Rust toolchain required by `rust-toolchain.toml` and the `espflash` runner. Connect the ESP32 board over USB, then run:

```sh
cargo run --release
```

This builds for `xtensa-esp32-none-elf`, flashes the board, and opens the serial monitor using the runner configured in `.cargo/config.toml`. Logs are set to `debug` by default.

The firmware opens a menu on the OLED. Home position provides hold-to-run arm raising and lowering; Grip provides hold-to-run grip and release control. Releasing either direction button stops the motor. Timings records the Down hold, the pause before Up is pressed, and the Up hold. After the arm has risen for the recorded Down duration, its speed drops to 50% both while recording Up and during Operation. Valid timings require Up to be longer than Down. Enter saves valid measurements to the dedicated `settings` flash partition; Esc discards them. Test and Operation remain disabled until valid timings are saved. Operation detects the expected YubiKey blink and runs a non-blocking down/pause/up sequence using the persisted durations. Esc or Enter cancels an active sequence and stops both motors. The runner flashes `partitions.csv` along with the application.

## Project files

- `src/main.rs` — current pin assignments, ADC sampling, limit indicator, PWM setup, and application loop
- `src/range.rs` — resistor ladder control and moving-average auto-ranging
- `src/detector.rs` — timing- and amplitude-matched YubiKey blink-edge detection
- `src/sensor.rs` — live sensor diagnostics, auto-range progress, and edge-level statistics
- `src/motor.rs` — main-arm jogging and non-blocking touch/retract sequence, grip/release control, and overcurrent safety
- `src/wattmeter.rs` — DFRobot SEN0291 / INA219 configuration and current readings
- `src/settings.rs` — validated, persistent timing settings
- `src/timings.rs` — three-phase timing recorder
- `partitions.csv` — application and dedicated settings partition layout
- `PLAN.md` — planned UI, persistence, and firmware implementation tasks
- `schematic.txt` — editable wiring description
- `schematic.svg` — rendered and compacted wiring diagram
- `scripts/render_schematic.py` — rendering, generic placement compaction, and collision-aware routing
- `parts/` — custom schematic artwork
