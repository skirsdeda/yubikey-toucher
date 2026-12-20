# Firmware implementation plan

The current firmware only implements the original single-motor touch sequence. This document describes the planned OLED UI, calibration workflows, second-motor control, and persistent settings. Hardware connections are documented in [README.md](README.md) and `schematic.txt`.

## Operating modes and UI

### Startup and menu navigation

- At startup, read and validate the persisted calibration settings, then always open the main menu. There is no first-boot wizard or automatic transition into Operation.
- Highlight **Timings** initially when no complete, valid calibration exists; otherwise highlight **Operation**.
- Keep the menu labels short and in this exact order: **Home position**, **Grip**, **Timings**, **Test**, **Operation**, **Sensor**.
- Up/Down move the menu highlight and Enter opens the selected view. The menu scrolls as needed on the four-line display.
- Normally, exiting a view returns to the menu with the next item highlighted: Home position → Grip → Timings, Test → Operation, and Sensor → Home position.
- In any view where Enter has no special function, pressing Enter behaves exactly like Esc, including motor stopping and menu-return behavior.
- Timings has explicit save/discard selection behavior described below. Esc or Enter in Operation returns to the menu with **Timings** highlighted instead of advancing to Sensor.
- Operation can only be entered after valid timings have been saved. It assumes the grip is already holding the sausage; automated grip sequencing is not planned.
- Button presses must remain responsive while a motor sequence or repetition test is running.

### Home position

- Show the view name and compact instructions for raising and lowering the main arm.
- Holding Up raises the arm and holding Down lowers it. Releasing the button stops the motor immediately.
- Esc or Enter stops the motor and returns to the menu with **Grip** highlighted.
- This view establishes the physical home position; it does not save a numerical position.

### Grip

- Show the view name and compact grip/release instructions.
- Holding Up grips the sausage with motor B and holding Down releases it. Releasing the button stops the motor immediately; these are hold-to-run controls rather than latching commands.
- Esc or Enter stops the motor and returns to the menu with **Timings** highlighted.

### Timings

The user establishes all three durations by operating the device, not by editing millisecond values manually. The Down and Up movement phases require continuous holds; the touch duration is the interval between Down being released and Up being pressed:

1. Prompt the user to hold **Down until contact**. Run the main arm downward only while Down is held, and record the hold duration as the down movement time.
2. When Down is released, stop the arm at the contact position and immediately start counting the touch duration. Keep both motors stopped while waiting; no button is held during this phase.
3. Prompt the user to press and hold **Up once the YubiKey senses the touch**, continuing until the arm reaches the home position. The Up press ends the touch-duration measurement and starts upward motion. Record the Up hold duration as the up movement time, and stop the arm when Up is released.

After Up is released, show the measured down, touch-pause, and up durations in milliseconds:

- **Enter** validates and saves all three timings, then returns to the menu with **Test** highlighted.
- **Esc** discards the new measurement and returns to the menu with **Timings** highlighted. Previously saved timings remain unchanged.
- Esc during any recording phase immediately stops motor drive, aborts the measurement without saving, and returns to the menu with **Timings** highlighted.

### Test

- Before starting, show a configurable repetition count, defaulting to 3, and a compact summary of the saved down/pause/up timings. Up/Down adjust the count and Enter starts the test.
- While running, show the current repetition and total, the current down/pause/up phase, and progress or phase time remaining.
- Esc gracefully stops the sequence, disables motor drive, and returns to the menu with **Operation** highlighted. Exiting a completed test has the same menu-selection behavior.
- The test uses the saved timings and requires valid calibration.

The repetition test can help the user inspect mechanical position drift. Because the motors are controlled open-loop, the device cannot automatically measure position or drift without additional feedback such as limit switches or encoders.

### Operation

- Enter Operation only through its menu action, using valid persisted down, touch-pause, and up durations.
- While waiting, show a ready/watching state, a session touch count, and compact sensor status. Indicate that the grip is manually established rather than sensed by the firmware.
- During a touch cycle, show the current down/pause/up phase and its progress or time remaining.
- Esc or Enter gracefully stops any active sequence, disables both motor channels, and opens the main menu with **Timings** highlighted.
- Grip/release actions are unavailable in Operation, and the grip motor remains stopped during automatic touch cycles.

### Sensor

- Display live phototransistor voltage, raw ADC, selected auto-range resistance, and clear LOW/OK/HIGH status for the 0.5-2.5 V window.
- Esc or Enter returns to the menu with **Home position** highlighted, wrapping the normal next-item navigation order.

The 128×32 OLED can show approximately four lines of 8-pixel-high text. Use compact menus and status screens, and refresh the display at a moderate rate so I²C transfers do not interfere with ADC sampling or motor timing.

### Display and text-rendering decision

Use the `ssd1306` crate for the 128×32 I²C OLED and `embedded-graphics` for drawing. Both support the existing `no_std`, allocator-free architecture. Use the built-in monospace `FONT_5X8`, which provides four 8-pixel rows and approximately 25 characters per row. Render ordinary text as white-on-black; highlight the selected menu row with a white rectangle and black text. Rectangles also suffice for simple progress indicators, so no separate GUI, layout, or font crate is needed.

## Persistent calibration settings

Persist at least:

- A schema/version or calibration-valid marker.
- Main-arm down duration in milliseconds.
- Main-arm up duration in milliseconds.
- Touch pause duration in milliseconds.

Validate all values before marking calibration complete. Settings must survive power loss and reboot. Incomplete or invalid data must leave Operation unavailable and cause startup to highlight Timings in the main menu.

Use the Rust-native [`sequential-storage`](https://docs.rs/sequential-storage/) key-value map as the Preferences equivalent, backed by a partition-scoped `FlashRegion` from the existing `esp-bootloader-esp-idf` dependency with its `embedded-storage` feature. This preserves the current `no_std` Rust/`esp-hal` architecture and provides CRC-protected records, power-fail recovery, and wear leveling.

Reserve a dedicated settings partition that cannot overlap the bootloader or application. Treat flash-write futures as non-cancellable and save settings at controlled UI transitions rather than on every button repeat. The deprecated `esp-storage` crate and Arduino/ESP-IDF Preferences bindings are not needed.

## Remaining implementation tasks

1. **Add Rust-native persistent storage.** Reserve the settings partition, enable the `embedded-storage` integration, and integrate `sequential-storage`. Define the keys, schema version, validation limits, and calibration-valid marker.
2. **Add the OLED driver.** Initialize I²C on GPIO21/22, detect the display address, and add a non-blocking 128×32 text/graphics interface.
3. **Add button input.** Configure the four active-low inputs, debounce them, and generate press, release, and optional hold/repeat events. A jog command must stop when its button is released or Esc is pressed.
4. **Generalize motor control.** Represent main-arm and grip channels separately, add a second LEDC PWM channel on GPIO13, and implement safe start, stop, direction, and standby handling. Ensure Esc stops both channels.
5. **Make sequences non-blocking.** Replace the fixed-delay touch sequence with a motor/application state machine so UI, buttons, ADC sampling, and LED updates continue during motion.
6. **Implement settings and startup selection.** Load and validate calibration, always open the main menu, and highlight Timings or Operation according to calibration validity. Save measured down/pause/up timings before enabling Operation.
7. **Implement the menu and calibration workflows.** Add the specified menu order and return-highlight rules, hold-to-run axis jogging and grip/release, the three-phase timing recorder, live sensor diagnostics, and the repetition test.
8. **Update Operation mode.** Use persisted timings for blink-triggered touches and implement graceful Esc/Enter cancellation with a return to Timings in the menu. Keep the grip motor stopped during automatic touch cycles.
9. **Validate on hardware.** Check I²C communication, every button, both motor directions, continuous-hold timing capture, safe stopping, persistence across reboot, startup menu highlighting, timing accuracy, interrupted writes, and long repetition runs. Retain unit tests for blink detection and add tests for settings validation and UI/state transitions where practical.
