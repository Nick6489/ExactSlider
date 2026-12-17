#![cfg(windows)]
//! Interactive regression test. Run with the release basic example built.
use std::{process::Command, sync::mpsc, thread::sleep, time::Duration};
use windows::Win32::{
    Foundation::*,
    System::Com::*,
    UI::{Accessibility::*, WindowsAndMessaging::*},
};
use windows_core::{BSTR, Ref, Result, implement, w};

#[implement(IUIAutomationNotificationEventHandler)]
struct Listener(mpsc::Sender<String>);

impl IUIAutomationNotificationEventHandler_Impl for Listener_Impl {
    fn HandleNotificationEvent(
        &self,
        _: Ref<IUIAutomationElement>,
        _: NotificationKind,
        _: NotificationProcessing,
        text: &BSTR,
        id: &BSTR,
    ) -> Result<()> {
        if id == "ExactSlider.ExactEntryHint" {
            let _ = self.0.send(text.to_string());
        }
        Ok(())
    }
}

#[test]
#[ignore = "Needs an interactive desktop and target/release/examples/basic.exe"]
fn announces_once_after_pausing() {
    // Run serially because the probes need foreground focus.
    check_hint(false);
    check_hint(true);
}

fn check_hint(enter_before_hint: bool) {
    let exe = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/release/examples/basic.exe");
    let mut app = Command::new(exe).spawn().unwrap();
    let result = std::panic::catch_unwind(|| unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let automation: IUIAutomation5 =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
        let hwnd = (0..100)
            .find_map(|_| {
                sleep(Duration::from_millis(30));
                let h = FindWindowW(None, w!("ExactSlider")).ok()?;
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                (pid == app.id() && IsWindowVisible(h).as_bool()).then_some(h)
            })
            .expect("Example window not found");
        let root = automation.ElementFromHandle(hwnd).unwrap();
        let (tx, rx) = mpsc::channel();
        let handler: IUIAutomationNotificationEventHandler = Listener(tx).into();
        automation
            .AddNotificationEventHandler(&root, TreeScope_Subtree, None, &handler)
            .unwrap();
        let _ = SetForegroundWindow(hwnd);
        let key = |code, scan| {
            sleep(Duration::from_millis(250));
            let focused = automation.GetFocusedElement().unwrap();
            assert_eq!(
                focused.CurrentProcessId().unwrap() as u32,
                app.id(),
                "Test window lost focus"
            );
            let target = focused.CurrentNativeWindowHandle().unwrap();
            PostMessageW(Some(target), WM_KEYDOWN, WPARAM(code), LPARAM(scan)).unwrap();
            PostMessageW(
                Some(target),
                WM_KEYUP,
                WPARAM(code),
                LPARAM(scan | 0xc0000000u32 as isize),
            )
            .unwrap();
        };
        let tab = || key(9, 0xf0001);
        tab();
        if enter_before_hint {
            key(13, 0x1c0001);
            sleep(Duration::from_millis(200));
            assert_eq!(
                automation
                    .GetFocusedElement()
                    .unwrap()
                    .CurrentControlType()
                    .unwrap(),
                UIA_EditControlTypeId
            );
            // Zero in the editor belongs to the draft, even on a slider with a detent.
            key(0x30, 0x0b0001);
            sleep(Duration::from_millis(100));
            let editor = automation.GetFocusedElement().unwrap();
            assert_eq!(editor.CurrentControlType().unwrap(), UIA_EditControlTypeId);
            assert_eq!(editor.CurrentProcessId().unwrap() as u32, app.id());
            let mut text = [0u16; 32];
            let len = SendMessageW(
                editor.CurrentNativeWindowHandle().unwrap(),
                WM_GETTEXT,
                Some(WPARAM(text.len())),
                Some(LPARAM(text.as_mut_ptr() as isize)),
            )
            .0 as usize;
            assert_eq!(String::from_utf16_lossy(&text[..len]), "0");
            key(27, 0x10001);
            sleep(Duration::from_millis(100));
            let gain = automation.GetFocusedElement().unwrap();
            assert_eq!(gain.CurrentName().unwrap(), "Gain");
            let range: IUIAutomationRangeValuePattern =
                gain.GetCurrentPatternAs(UIA_RangeValuePatternId).unwrap();
            assert_eq!(range.CurrentValue().unwrap(), -4.25);
            tab();
            assert!(
                matches!(
                    rx.recv_timeout(Duration::from_secs(2)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ),
                "Hint after learning Enter"
            );
        } else {
            tab();
            assert!(
                rx.recv_timeout(Duration::from_millis(1200)).is_err(),
                "Hint from an abandoned slider"
            );
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(2)).unwrap(),
                "Press Enter to type an exact value."
            );
            tab();
            assert!(
                rx.recv_timeout(Duration::from_secs(2)).is_err(),
                "Repeated hint"
            );
        }
        automation
            .RemoveNotificationEventHandler(&root, &handler)
            .unwrap();
        PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
        drop(root);
        drop(handler);
        drop(automation);
        CoUninitialize();
    });
    for _ in 0..30 {
        if app.try_wait().unwrap().is_some() {
            break;
        }
        sleep(Duration::from_millis(50));
    }
    if app.try_wait().unwrap().is_none() {
        let _ = app.kill();
    }
    let status = app.wait().unwrap();
    if let Err(e) = result {
        std::panic::resume_unwind(e)
    }
    assert!(status.success());
}
