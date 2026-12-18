# JAWS speaks the previous value of MSAA sliders on Up Arrow and Down Arrow

Report for Freedom Scientific technical support.

## Environment

- JAWS 2027 (jfw.exe 28.0.28.0), default scripts, PC cursor
- Windows 11 Pro, build 26300
- Application: ExactEQ, a wxWidgets 3.3 program that uses the ExactSlider library. Source: <https://github.com/Nick6489/ExactSlider>

The slider is a custom window (class `wxWindowNR`) with MSAA role `ROLE_SYSTEM_SLIDER` and a formatted value such as `0.500 dB`. It also has a native UI Automation provider. JAWS reports it as a left-right slider (`GetObjectSubTypeCode` = `WT_LEFTRIGHTSLIDER`, `GetWindowSubTypeCode` = 0).

## Steps

1. Start ExactEQ and press Tab to reach Filter gain (0.000 dB).
2. Press Up Arrow three times, pausing between presses.
3. Press Down Arrow.

## Expected

JAWS speaks 0.500, 1.000 and 1.500 dB, then 1.000 dB.

## Actual

JAWS speaks 0.000, 0.500 and 1.000 dB, then 1.500 dB. Each Up Arrow or Down Arrow press speaks the value before the press. It is most noticeable when the direction changes, because JAWS repeats the last value. Left Arrow, Right Arrow, Page Up, Page Down, Home and End speak the correct value.

NVDA speaks the correct value for every key.

## Cause

A diagnostic app script that logged `SayLineUnit`, `ValueChangedEvent` and the slider value shows this for one Down Arrow press. The times are `GetTickCount` milliseconds. Here, "cached" is `GetObjectValue (SOURCE_CACHED_DATA)` and "live" is `GetFocusObject (0).accValue (0)`.

```text
3735 KEY DownArrow                cached='1.500 dB' live='1.500 dB'
3750 SayLineUnit enter            cached='1.500 dB' live='1.000 dB'
3750 SayWord speaks               cached='1.500 dB' live='1.000 dB'
3766 ValueChangedEvent focus=1    value='1.000 dB'  cached='1.000 dB'
```

By the time `SayLineUnit` runs, the application has already changed the value, but the cache only updates when the value change event is processed about 16 ms later. In `Default.JSS` for JAWS 2027:

- `SayLineUnit` (line 1683) speaks sliders with `SayWord ()` at once, at line 1747.
- `SayCharacterUnit` (lines 1238–1239), `SayPageUpDownUnit` (lines 2089–2090) and `SpeakHomeEndMovement` (lines 954–955) call `delay(2)` before `SayWord()`. This is why the other keys speak correctly.
- `ShouldSayFunctionsSpeakSlider` (lines 1270–1288) calls `slider.accRole()` and `slider.accValue()` without a child ID. In our tests, `GetFocusObject (0).accRole ()` returned 0 for every control, including a standard Windows combo box, while `accRole (0)` returned the correct role. So the function always returns true for these sliders, and the scripts speak the cached value themselves instead of leaving it to `ValueChangedEvent`.
- `ValueChangedEvent` (line 6641) speaks a focused slider only for `WT_SLIDER`, not for `WT_LEFTRIGHTSLIDER` or `WT_UPDOWNSLIDER`. So the correct value that arrives in the event is not spoken.

We tried changing the application first. Changing the order and number of MSAA and UIA value events, removing the native child trackbar's events, treating a missing MSAA child ID as the slider itself and serving MSAA from the UIA provider all made no difference. JAWS speaks before it processes any event the application can raise.

## Suggested fix

Any one of these should resolve it:

1. Add `delay(2)` before `SayWord ()` in the slider branch of `SayLineUnit`, as the other slider movement functions do.
2. In `ShouldSayFunctionsSpeakSlider`, pass the child ID explicitly as `accRole (0)` and `accValue (0)`. Then let `ValueChangedEvent` speak focused `WT_LEFTRIGHTSLIDER` and `WT_UPDOWNSLIDER` values from `sObjValue`, which is already correct.
3. Refresh the MSAA cache before speaking, as `SayCharacterUnit` and `SpeakHomeEndMovement` already do for ARIA sliders in Internet Explorer with `MSAARefresh ()` and `delay(1)`.

An app script that applies the first fix is in the same repository at `jaws/SliderUpDownFix.jss`.
