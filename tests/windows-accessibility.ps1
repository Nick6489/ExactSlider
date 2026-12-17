param([string]$Exe = 'target/release/examples/basic.exe')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,Accessibility
Add-Type -CompilerOptions "/nowarn:1701" -ReferencedAssemblies UIAutomationClient,UIAutomationTypes,WindowsBase,Accessibility -TypeDefinition 'using System.Windows.Automation; using System; using System.Runtime.InteropServices;
public class SliderProbe {
    [DllImport("user32.dll")] public static extern IntPtr GetNextDlgTabItem(IntPtr dialog, IntPtr current, bool previous);
    [DllImport("user32.dll")] private static extern bool PostMessageW(IntPtr hwnd, uint msg, int key, int flags);
    public static void Zero(IntPtr hwnd, bool keypad) {
        int key = keypad ? 0x60 : 0x30;
        int flags = keypad ? 0x520001 : 0x0b0001;
        if (!PostMessageW(hwnd, 0x100, key, flags) || !PostMessageW(hwnd, 0x101, key, flags | unchecked((int)0xc0000000)))
            throw new InvalidOperationException("Cannot send zero key");
    }
    // MSAA may return a null BSTR for an absent description.
    public static string Description(object obj) {
        return ((Accessibility.IAccessible)obj).get_accDescription(0);
    }
    [DllImport("oleacc.dll")] public static extern int CreateStdAccessibleObject(IntPtr h,int id,ref Guid iid,[MarshalAs(UnmanagedType.Interface)] out object o);
    public static volatile bool TextEvent, NumericEvent;
    public static void Watch(AutomationElement element) {
        Automation.AddAutomationPropertyChangedEventHandler(element, TreeScope.Element,
            (sender, args) => {
                if (args.Property == ValuePattern.ValueProperty && Equals(args.NewValue, "-6.125 dB")) TextEvent = true;
                if (args.Property == RangeValuePattern.ValueProperty && Equals(args.NewValue, -5.625)) NumericEvent = true;
            }, ValuePattern.ValueProperty, RangeValuePattern.ValueProperty);
    }
    [DllImport("oleacc.dll")] public static extern int AccessibleObjectFromWindow(IntPtr h,uint id,ref Guid iid,[MarshalAs(UnmanagedType.Interface)] out object o);
}'
function Wait-SliderValue([scriptblock]$MatchesValue, [string]$Failure) {
    # Posted keys and cross-process accessibility updates can arrive after a fixed delay.
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 50
        if (& $MatchesValue) { return }
    } while ($timer.ElapsedMilliseconds -lt 2000)
    throw "$Failure (UIA $($r.Current.Value), MSAA $($obj.accValue(0)), OLEACC $($std.accValue(0)))"
}
$p = Start-Process -FilePath $Exe -PassThru
try {
    for ($i=0; $i -lt 100 -and !$p.MainWindowHandle.ToInt64(); $i++) { Start-Sleep -Milliseconds 100; $p.Refresh() }
    Start-Sleep -Milliseconds 650
    $p.Refresh()
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle)
    $els = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
    $sliders = @($els | Where-Object { $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::Slider })
    $tracks = @($els | Where-Object { $_.Current.ClassName -eq 'msctls_trackbar32' })
    if ($sliders.Count -ne $tracks.Count) { throw "Duplicate or missing slider" }
    $trackIndex = 0
    foreach ($s in $sliders) {
        $track=$tracks[$trackIndex++]
        if ($track.Current.IsKeyboardFocusable -or !$s.Current.IsKeyboardFocusable) { throw "Incorrect keyboard focus target" }
        $g = [Guid]'618736e0-3c3d-11cf-810c-00aa00389b71'
        $obj = $null
        [void][SliderProbe]::AccessibleObjectFromWindow($s.Current.NativeWindowHandle,4294967292,[ref]$g,[ref]$obj)
        # Ask OLEACC for the stock proxy directly, bypassing wxAccessible.
        $std = $null
        $hr = [SliderProbe]::CreateStdAccessibleObject($track.Current.NativeWindowHandle,-4,[ref]$g,[ref]$std)
        if ($hr -ne 0) { throw "Cannot create standard MSAA proxy. HRESULT $hr" }
        $v = $s.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
        $r = $s.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern)
        "$($s.Current.Name) $($s.Current.ControlType.ProgrammaticName) UIA $($v.Current.Value) numeric $($r.Current.Value) MSAA $($obj.accName(0)) $($obj.accValue(0)) OLEACC $($std.accValue(0))"
        $hint = "Press Enter to type an exact value."
        if ($s.Current.HelpText -eq $hint -or [SliderProbe]::Description($obj) -eq $hint) { throw "Notification would duplicate the focus description" }
        if ($std.accValue(0) -ne $v.Current.Value) { throw "Stock trackbar proxy value mismatch" }
        if ($s.Current.ControlType -ne [System.Windows.Automation.ControlType]::Slider) { throw "Incorrect UIA role" }
        if ($s.Current.Name -eq "Sine frequency" -and $s.Current.IsEnabled) { throw "Inactive sine frequency reported enabled" }
        if ($s.Current.Name -ne $obj.accName(0) -or $v.Current.Value -ne $obj.accValue(0) -or $obj.accRole(0) -ne 51) { throw 'MSAA mismatch' }
        if ($s.Current.Name -in 'Filter frequency','Sine frequency') {
            if ($v.Current.Value -ne '1000.000 Hz' -or $r.Current.SmallChange -ne 10 -or $r.Current.LargeChange -ne 100) {
                throw "Incorrect frequency precision or increments"
            }
            if ($s.Current.IsEnabled) {
                $v.SetValue('1000.001 Hz')
                if ($r.Current.Value -ne 1000.001 -or $obj.accValue(0) -ne '1000.001 Hz') { throw 'Frequency resolution lost' }
            }
        }
        if ($s.Current.Name -in 'Gain','Filter gain') {
            $gain = $true
            if ($r.Current.SmallChange -ne 0.5 -or $r.Current.LargeChange -ne 3) { throw "Incorrect gain increments" }
            [SliderProbe]::Watch($s)
            $v.SetValue('-6.125 dB')
            Wait-SliderValue { $std.accValue(0) -eq '-6.125 dB' -and $r.Current.Value -eq -6.125 -and $obj.accValue(0) -eq '-6.125 dB' } 'Text write failed'
            # A single resolution step stays inside the same percentage bucket.
            $r.SetValue(-6.124)
            Wait-SliderValue { $std.accValue(0) -eq '-6.124 dB' -and $v.Current.Value -eq '-6.124 dB' -and $obj.accValue(0) -eq '-6.124 dB' } 'Fine adjustment lost'
            $r.SetValue(-5.625)
            Wait-SliderValue { $std.accValue(0) -eq '-5.625 dB' -and $v.Current.Value -eq '-5.625 dB' -and $obj.accValue(0) -eq '-5.625 dB' } 'Numeric write failed'
            for ($i=0; $i -lt 20 -and !([SliderProbe]::TextEvent -and [SliderProbe]::NumericEvent); $i++) { Start-Sleep -Milliseconds 100 }
            if (![SliderProbe]::TextEvent -or ![SliderProbe]::NumericEvent) { throw "Missing change events. Text $([SliderProbe]::TextEvent), numeric $([SliderProbe]::NumericEvent)" }
            foreach ($keypad in $false, $true) {
                $r.SetValue(-5.625)
                [SliderProbe]::Zero($s.Current.NativeWindowHandle, $keypad)
                Wait-SliderValue { $r.Current.Value -eq 0 -and $obj.accValue(0) -eq "0.000 dB" } "Gain detent failed, keypad=$keypad"
                if ($s.Current.Name -eq 'Filter gain') {
                    $frequency = $sliders | Where-Object { $_.Current.Name -eq 'Filter frequency' }
                    $previous = [SliderProbe]::GetNextDlgTabItem($p.MainWindowHandle, $s.Current.NativeWindowHandle, $true)
                    if ($previous.ToInt64() -ne $frequency.Current.NativeWindowHandle) { throw 'Shift+Tab target after 0 must be Filter frequency' }
                    $next = [SliderProbe]::GetNextDlgTabItem($p.MainWindowHandle, $previous, $false)
                    if ($next.ToInt64() -ne $s.Current.NativeWindowHandle) { throw 'Tab must return to the accessible Filter gain slider' }
                }
            }
            "Gain writes, fine adjustment, events and detent passed"
        }
        if ($s.Current.Name -eq "Percentage") {
            $r.SetValue(73)
            [SliderProbe]::Zero($s.Current.NativeWindowHandle, $false)
            Wait-SliderValue { $r.Current.Value -eq 50 } "Nonzero detent failed"
        }
    }
    if (!$gain) { throw 'No gain slider found' }
} finally {
    [System.Windows.Automation.Automation]::RemoveAllEventHandlers()
    $p.Refresh()
    [void]$p.CloseMainWindow()
    if (!$p.WaitForExit(5000)) { throw 'Test window failed to close' }
    if ($p.ExitCode -ne 0) { throw "Unexpected process exit $($p.ExitCode)" }
}
