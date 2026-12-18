# ExactSlider release notes

## 0.1.1

- Add `with_value_label(true)` to show the formatted value beside the name, as `SliderStyle::ValueLabel` does for a standard slider. It is off by default, so existing layouts do not change. What screen readers report stays the same.

## 0.1.0

First release of the `exact-slider` library for wxDragon.

- Adjust a native slider with the mouse or keyboard. Press Enter (Return on macOS) to select the current number and type an exact value. Escape cancels the edit.
- Configure the range, resolution, display precision, units, arrow and page increments, and linear or logarithmic mapping independently.
- Assign an optional target to 0 and keypad 0, such as neutral gain. The shortcut leaves text editing alone.
- Register listeners for value changes and invalid entries. Programmatic updates can be silent and preserve an active draft.
- On Windows, expose formatted values through MSAA and UI Automation and offer a one-time exact-entry hint per window. On macOS, use native VoiceOver help.

### Known limitations

- JAWS 2027 can announce the previous value on Up and Down. Left and Right adjust by the same step. An [optional JAWS script](jaws/SliderUpDownFix.jss) is available.
- On GTK, wxDragon 0.9.25 does not expose the custom accessible name, value or description. Orca may announce native slider positions.

The [basic example](crates/exact-slider/examples/basic.rs) ships with the crate. The [ExactEQ demo](README.md#exacteq) is available separately in this repository.
