# Firmware implementation plan

The current firmware only implements the original single-motor touch sequence. This document describes the planned OLED UI, calibration workflows, second-motor control, and persistent settings. Hardware connections are documented in [README.md](README.md) and `schematic.txt`.

## Operating modes and calibration UI

### Startup and mode switching

- At startup, read the persisted calibration settings.
- If no complete, valid calibration exists, automatically open the **Calibration** menu.
- If valid calibration exists, start in **Operation** mode.
- Operation mode assumes the grip is already holding the sausage. Automated grip sequencing is not planned; if the sausage is not held at startup, the user must enter Calibration mode and operate the grip manually before returning to Operation.
- In Operation mode, pressing **Esc** gracefully stops any active motor sequence, disables motor drive, and opens the Calibration menu.
- Calibration mode includes a menu item that saves valid settings as needed and switches to Operation mode.
- Button presses must remain responsive while a motor sequence or repetition test is running.

### Calibration mode

The menu should support:

1. Manually jogging the main arm up and down to establish its starting position.
2. Gripping and releasing the sausage with motor B.
3. Adjusting and saving the main-arm down and up movement durations.
4. Adjusting and saving the touch pause: the time the arm remains down while the sausage touches the YubiKey.
5. Running a configurable number of down/pause/up repetitions and showing progress.
6. Displaying live phototransistor voltage/raw ADC, selected auto-range resistance, and 1-2 V window status.
7. Switching to Operation mode after valid calibration has been saved.

The repetition test can help the user inspect mechanical position drift. Because the motors are controlled open-loop, the device cannot automatically measure position or drift without additional feedback such as limit switches or encoders.

### Operation mode

Operation mode watches for the expected YubiKey blink and performs the touch cycle using the persisted down, pause, and up durations. It should display the current state and provide the Esc-to-Calibration behavior above. Grip/release actions are available only during calibration; the grip remains in its manually established state throughout Operation.

The 128×32 OLED can show approximately four lines of 8-pixel-high text. Use compact menus and status screens, and refresh the display at a moderate rate so I²C transfers do not interfere with ADC sampling or motor timing.

## Persistent calibration settings

Persist at least:

- A schema/version or calibration-valid marker.
- Main-arm down duration in milliseconds.
- Main-arm up duration in milliseconds.
- Touch pause duration in milliseconds.

Validate all values before marking calibration complete. Settings must survive power loss and reboot, and incomplete or invalid data must cause startup to enter Calibration mode.

Use the Rust-native [`sequential-storage`](https://docs.rs/sequential-storage/) key-value map as the Preferences equivalent, backed by a partition-scoped `FlashRegion` from the existing `esp-bootloader-esp-idf` dependency with its `embedded-storage` feature. This preserves the current `no_std` Rust/`esp-hal` architecture and provides CRC-protected records, power-fail recovery, and wear leveling.

Reserve a dedicated settings partition that cannot overlap the bootloader or application. Treat flash-write futures as non-cancellable and save settings at controlled UI transitions rather than on every button repeat. The deprecated `esp-storage` crate and Arduino/ESP-IDF Preferences bindings are not needed.

## Remaining implementation tasks

1. **Add Rust-native persistent storage.** Reserve the settings partition, enable the `embedded-storage` integration, and integrate `sequential-storage`. Define the keys, schema version, validation limits, and calibration-valid marker.
2. **Add the OLED driver.** Initialize I²C on GPIO21/22, detect the display address, and add a non-blocking 128×32 text/graphics interface.
3. **Add button input.** Configure the four active-low inputs, debounce them, and generate press, release, and optional hold/repeat events. A jog command must stop when its button is released or Esc is pressed.
4. **Generalize motor control.** Represent main-arm and grip channels separately, add a second LEDC PWM channel on GPIO13, and implement safe start, stop, direction, and standby handling. Ensure Esc stops both channels.
5. **Make sequences non-blocking.** Replace the fixed-delay touch sequence with a motor/application state machine so UI, buttons, ADC sampling, and LED updates continue during motion.
6. **Implement settings and startup selection.** Load and validate calibration, enter Calibration when it is absent, and enter Operation when it is valid. Save edited down/up/pause timings before enabling Operation.
7. **Implement the menu and calibration workflows.** Add axis jogging, grip/release, timing editors, live sensor diagnostics, the repetition test, and the Calibration-to-Operation menu action.
8. **Update Operation mode.** Use persisted timings for blink-triggered touches and implement graceful Esc cancellation. Keep the grip motor stopped during automatic touch cycles.
9. **Validate on hardware.** Check I²C communication, every button, both motor directions, safe stopping, persistence across reboot, startup mode selection, timing accuracy, interrupted writes, and long repetition runs. Retain unit tests for blink detection and add tests for settings validation and UI/state transitions where practical.
