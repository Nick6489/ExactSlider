# ExactSlider

ExactSlider lets you explore a value with a native slider, then press Enter and type an exact number in the same space. It works with wxDragon sizers. A gain control can move in half-decibel steps while accepting -6.125 dB.

## Add the library

Use a current stable Rust toolchain. From an application alongside this checkout, run the following commands. The path dependency works before publication.

```sh
cargo add wxdragon@0.9.25 --no-default-features
cargo add exact-slider --path ../ExactSlider/crates/exact-slider
```

Build on the wx GUI thread with an existing panel and sizer. Import the wxDragon prelude for standard widget operations.

```rust
use exact_slider::{ExactSlider, Mapping};
use wxdragon::prelude::*;

fn add_gain(panel: &Panel, sizer: &BoxSizer, status: TextCtrl) -> ExactSlider {
    let gain = ExactSlider::builder(panel)
        .with_name("Gain")
        .with_range(-60.0, 12.0)
        .with_value(-6.125)
        .with_default_value(0.0)
        .with_detent(0.0)
        .with_resolution(0.001)
        .with_step(0.5)
        .with_page_step(3.0)
        .with_precision(3)
        .with_unit("dB")
        .with_mapping(Mapping::Linear)
        .build().expect("valid gain range");
    sizer.add(&gain, 0, SizerFlag::Expand | SizerFlag::All, 8);
    gain.on_value_changed(move |v| status.change_value(&format!("{v} dB")));
    gain.on_validation_error(move |message| status.change_value(&message));
    gain
}
```

Use a labeled, keyboard-reachable read-only status field. Each registration adds a listener. Avoid retaining a clone of a slider inside its own listener as this creates a reference cycle. Clones share the same native children and state. The parent owns the windows.

## Keyboard and editing

| Key | Slider | Editor |
| --- | --- | --- |
| Right or Up | Add one step | Native text navigation |
| Left or Down | Subtract one step | Native text navigation |
| Page Up or Page Down | Add or subtract a page | Native editing |
| Home or End | Minimum or maximum | Start or end of text |
| 0 or keypad 0 | Jump to the configured detent, if enabled | Type a zero |
| Enter or keypad Enter | Select the whole number for editing | Validate, close and focus the slider |
| Escape | Leave to the host | Discard and focus the slider |
| Tab or Shift+Tab | Navigate | Discard and continue navigation |

The detent is an optional target for the unmodified 0 key. It is off by default. Use `.with_detent(0.0)` for neutral gain or `.with_detent(50.0)` for the center of a percentage range. The target is independent of reset and uses the slider resolution. Pressing 0 keeps focus on the slider and fires a user change only if the value changes. It does not affect mouse movement.

Use `set_detent(value)` to change the target and `set_detent(None)` to disable it. Invalid or out-of-range targets are rejected. If a later range change excludes the target, the shortcut stays inactive until the target is in range again. Read the effective target with `detent()`.

Clicking away also cancels. Copy, paste and modified navigation remain native. Unmodified keypad navigation codes are supported. The character hook consumes handled keys before dialog defaults, with a key-down fallback. wxDragon's natural keys use one native tick and a tenth of the native range, so they are left off. Only one path handles a consumed adjustment.

Use `begin_edit`, `commit_edit`, `cancel_edit` and `is_editing` for explicit transitions. The text control owns the draft. A call to `set_value` changes the committed value without rewriting the draft. Cancel keeps that latest committed value. A valid commit replaces it. Invalid input restores the slider and leaves the committed value intact. The error becomes the slider description where supported and goes to `on_validation_error`.

`value()` returns the authoritative number. `set_value` and `reset` are silent. Use `set_value_notify(v, true)` to request notification. Listeners run synchronously once per actual change. Setters for range, resolution, step, page step and unit return a Result and leave the old configuration intact on failure. Range and resolution changes clamp and snap the current and reset values. The reset point defaults to the initial value. Use `set_name`, `enable`, `show` and `set_focus` through WxWidget. Hiding or disabling cancels editing.

## Numbers and mapping

Input is locale independent. Use ASCII digits, an optional leading sign, a period for fractions and optionally the exact case-sensitive suffix with or without a space. Surrounding whitespace is ignored. Commas, grouping, scientific notation, non-finite numbers and values outside the closed range are rejected. Choose a nonnumeric unit such as Hz or dB.

Values use f64. The grid starts at minimum. Entry rounds to the closest resolution interval, and both endpoints are reachable even for a partial last interval. Precision controls fractional display digits (0 through 15). The editor uses more digits when needed to open a value losslessly. Choose steps at least as large as the resolution to avoid no-op adjustments.

Linear positions span the grid. Logarithmic positions require a positive minimum and use enough integer ticks to resolve the highest, most widely spaced part of the curve. The count is bounded using max × ln(max/min) / resolution. A partial final interval is extended to a full cell for mapping and capped at the actual maximum. Arrow and page steps are additive under both mappings. Configurations exceeding signed 32-bit tick capacity or the floating-point precision guard return an error. Native pointer travel is limited by screen pixels. The control retains its own value independently of thumb position.

## Accessibility and platform status

The widget uses a stable Panel with a visible StaticText label and retained Slider and single-line TextCtrl children. Only the active input is shown. A panel idle handler finishes focus-loss cancellation after native navigation. It checks the window handle and current focus. No deferred task holds raw window pointers. Hosts suppressing idle events should test focus loss explicitly.

wxDragon 0.9.25 receives stable accessibility labels, descriptions and formatted slider values. Native edit text supplies its own value. No speech API, custom drawing or JUCE dependency is used.

- Windows gives keyboard focus to a wxPanel with the MSAA and UI Automation slider role. The native trackbar inside handles drawing and mouse input. It is skipped during keyboard navigation. The host uses the system highlight color to indicate focus and sends an MSAA value-change event when the engineering value changes. UIA Value exposes formatted text such as -6.125 dB. RangeValue supplies the engineering number, min, max and both increments. Both support writes and change events. The Windows-only windows and windows-core bindings are needed because wxDragon 0.9.25 does not expose a trackbar UIA provider hook. COM reads use snapshots, and changes return to the wx thread. The edit field stays native.
- On macOS wxDragon sends the value to the native accessibility view. Verify the spoken result with VoiceOver.
- GTK's wxDragon setters for accessible names, values and descriptions currently do nothing. Adjacent labels and the status field help, but Orca may expose native ticks and may lack the intended association.

On Windows, the default hint uses a single [UI Automation notification](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationcoreapi/nf-uiautomationcoreapi-uiaraisenotificationevent) after 1.5 seconds of uninterrupted slider focus. Moving away or changing the value cancels the pending hint. Once the window sends the hint or the user opens exact entry, all sliders sharing that window skip subsequent notifications. This resets when the window is recreated.

NVDA can speak both the focus description and the notification. To avoid duplication, the default mode omits the hint from MSAA Description and UIA HelpText. Validation errors still use the description. Readers that suppress notifications may skip the hint. Use `.with_entry_hint_notification(false)` for persistent help text alone. The notification API requires Windows 10 version 1709 or later. Other platforms retain the regular description.

Why a separate Windows focus target? NVDA spoke the engineering values with the original native trackbar. JAWS still announced percentages even after UIA and the standard OLEACC proxy both returned formatted values. With JAWS running, the focused trackbar received direct position and range queries. The midpoint of the gain range is 0 dB, which those numbers can express as 50%. The new focus target has no native trackbar position API. A JAWS user confirmed that this restored engineering values. The child keeps its OLEACC value map for clients that query it directly. Repeat the JAWS and NVDA listening checks after changes. A reusable upstream wxDragon slider host and GTK label and formatted range value support would simplify this implementation.

JAWS speaks the previous value on Up Arrow and Down Arrow. Its default `SayLineUnit` script speaks its cached value right away. Left/Right, Page Up/Down and Home/End wait two tenths of a second first. The slider updates within milliseconds, but JAWS processes the change event after speaking. No change in the application can avoid this. It affects any custom MSAA slider that JAWS cannot read directly. Other keys and NVDA are unaffected. [jaws/SliderUpDownFix.jss](https://github.com/Nick6489/ExactSlider/blob/main/jaws/SliderUpDownFix.jss) is an app script scaffold that adds the same wait for Up/Down. It explains how to adapt it to any program. The issue is reported to Freedom Scientific in [jaws/freedom-scientific-report.md](https://github.com/Nick6489/ExactSlider/blob/main/jaws/freedom-scientific-report.md).

## License

MIT. See LICENSE.
