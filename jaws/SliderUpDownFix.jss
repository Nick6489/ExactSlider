; SliderUpDownFix.jss: JAWS app script scaffold for MSAA sliders that speak
; the previous value on Up Arrow and Down Arrow.
;
; Why
; JAWS speaks a focused slider from its own cached value. Left/Right, Page
; Up/Down and Home/End wait two tenths of a second before speaking it
; (SayCharacterUnit, SayPageUpDownUnit, SpeakHomeEndMovement in Default.JSS).
; Up/Down go through SayLineUnit, which speaks at once, before the cache has
; processed the application's value change event. The application has already
; changed the value, so nothing it does can win that race. This script gives
; Up/Down the same wait as the other keys. Native Windows trackbars are left
; alone because JAWS reads them directly.
;
; Use it for one application
; 1. Copy this file and rename the copy after the program's executable, for
;    example MyApp.jss for MyApp.exe.
; 2. Put it in your JAWS user settings folder:
;      %APPDATA%\Freedom Scientific\JAWS\<version>\Settings\<language>
;    for example %APPDATA%\Freedom Scientific\JAWS\2027\Settings\enu
; 3. Compile it. Either run the compiler from that folder:
;      "C:\Program Files\Freedom Scientific\JAWS\<version>\scompile.exe" MyApp.jss
;    or focus the application, press Insert+0 to open Script Manager on its
;    script, paste the function below and press Ctrl+S.
; 4. Switch away from the application and back. JAWS loads MyApp.jsb.
;
; If the application already has a JAWS script, paste the function below into
; it instead of replacing it, and keep its existing Include lines.
;
; To limit the fix to one toolkit's windows, uncomment the class check. wxWidgets
; and wxDragon windows, including ExactSlider, use the class wxWindowNR.
;
; To remove it, delete MyApp.jss and MyApp.jsb from the settings folder.

Include "HjConst.jsh"

Void Function SayLineUnit (int unitMovement, optional int bMoved)
var
	int windowType,
	int objectType
windowType = GetWindowSubTypeCode (GetCurrentWindow ())
objectType = GetObjectSubTypeCode (SOURCE_CACHED_DATA)
; A window type of 0 means JAWS does not know the window class, so it is
; relying on MSAA and its cache rather than reading a native trackbar.
if IsPCCursor ()
&& !windowType
&& IsSliderControl (objectType)
; && GetWindowClass (GetCurrentWindow ()) == "wxWindowNR"
then
	; Same wait and speech as SayCharacterUnit uses for sliders.
	Delay (2)
	SayWord ()
	return
EndIf
SayLineUnit (unitMovement, bMoved)
EndFunction
