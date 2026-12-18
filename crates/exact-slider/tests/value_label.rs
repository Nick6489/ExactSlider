//! Compares the value label of an ExactSlider with the one of a standard wxSlider. Both get the
//! same keys, mouse input and calls, and are compared by text, pixels, size, state and events.
//! Runs on a desktop of its own, so it needs no foreground window and disturbs nobody.

#[cfg(not(windows))]
fn main() {
    println!("skipped: the comparison reads native Windows controls");
}

#[cfg(windows)]
fn main() {
    std::process::exit(windows_test::run());
}

#[cfg(windows)]
mod windows_test {
    use exact_slider::{ExactSlider, Mapping};
    use std::{
        cell::RefCell,
        collections::BTreeMap,
        rc::Rc,
        sync::{Mutex, mpsc},
        time::Duration,
    };
    use windows::Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
            StationsAndDesktops::*,
        },
        UI::{
            Accessibility::{
                AccessibleObjectFromWindow, HWINEVENTHOOK, IAccessible, SetWinEventHook,
                UnhookWinEvent,
            },
            Controls::*,
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    };
    use windows_core::{BOOL, Interface, w};
    use wxdragon::prelude::{
        BoxSizer, Frame, Orientation, Panel, Size, SizerFlag, Slider, SliderStyle, Timer, WxWidget,
    };

    /// What a listener saw: the value, and the text of the label at that moment.
    type Log = Rc<RefCell<Vec<(f64, String)>>>;

    struct Ui {
        frame: Frame,
        /// Runs the jobs. Must not tick any more once the window is gone.
        timer: Rc<Timer<Frame>>,
        standard_panel: Panel,
        standard: Slider,
        exact: ExactSlider,
        /// The same without a value label.
        plain: ExactSlider,
        gain: ExactSlider,
        frequency: ExactSlider,
        standard_log: Log,
        exact_log: Log,
    }

    type Job = Box<dyn FnOnce(&Ui) + Send>;

    /// Runs code on the thread of the windows, after all input sent so far.
    struct Remote(mpsc::Sender<Job>);
    impl Remote {
        fn run<T: Send + 'static>(&self, f: impl FnOnce(&Ui) -> T + Send + 'static) -> T {
            let (tx, rx) = mpsc::channel();
            let job: Job = Box::new(move |ui| {
                let _ = tx.send(f(ui));
            });
            self.0.send(job).unwrap();
            rx.recv_timeout(Duration::from_secs(20))
                .expect("the windows do not answer")
        }
        fn settle(&self) {
            // Windows makes a timer message when no posted input is left. The first job may still
            // meet a tick from before the input, and input can cause more input.
            for _ in 0..3 {
                self.run(|_| ());
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Window(usize);
    impl Window {
        fn h(self) -> HWND {
            HWND(self.0 as _)
        }
        fn text(self) -> String {
            let mut buffer = [0; 200];
            let n = unsafe { GetWindowTextW(self.h(), &mut buffer) };
            String::from_utf16_lossy(&buffer[..n as usize])
        }
        fn class(self) -> String {
            let mut buffer = [0; 100];
            let n = unsafe { GetClassNameW(self.h(), &mut buffer) };
            String::from_utf16_lossy(&buffer[..n as usize])
        }
        fn rect(self) -> (i32, i32, i32, i32) {
            let mut r = RECT::default();
            unsafe { GetWindowRect(self.h(), &mut r) }.unwrap();
            (r.left, r.top, r.right, r.bottom)
        }
        fn width(self) -> i32 {
            self.rect().2 - self.rect().0
        }
        fn exists(self) -> bool {
            unsafe { IsWindow(Some(self.h())) }.as_bool()
        }
        fn is_visible(self) -> bool {
            unsafe { IsWindowVisible(self.h()) }.as_bool()
        }
        fn is_enabled(self) -> bool {
            // a window in a disabled parent takes no input either
            let mut w = self.h();
            loop {
                if !unsafe { IsWindowEnabled(w) }.as_bool() {
                    return false;
                }
                match unsafe { GetAncestor(w, GA_PARENT) } {
                    p if p.is_invalid() || p == unsafe { GetDesktopWindow() } => return true,
                    p => w = p,
                }
            }
        }
        fn style(self) -> u32 {
            unsafe { GetWindowLongW(self.h(), GWL_STYLE) as u32 }
        }
        fn send(self, message: u32, w: usize, l: isize) -> isize {
            unsafe { SendMessageW(self.h(), message, Some(WPARAM(w)), Some(LPARAM(l))) }.0
        }
        fn post(self, message: u32, w: usize, l: isize) {
            unsafe { PostMessageW(Some(self.h()), message, WPARAM(w), LPARAM(l)) }.unwrap();
        }
        fn children(self) -> Vec<Window> {
            unsafe extern "system" fn add(h: HWND, all: LPARAM) -> BOOL {
                unsafe { &mut *(all.0 as *mut Vec<Window>) }.push(Window(h.0 as usize));
                true.into()
            }
            let mut all = Vec::new();
            let _ = unsafe {
                EnumChildWindows(Some(self.h()), Some(add), LPARAM(&raw mut all as isize))
            };
            all
        }
        fn child(self, class: &str) -> Window {
            let all = self.children();
            *all.iter()
                .find(|w| w.class().eq_ignore_ascii_case(class))
                .unwrap_or_else(|| panic!("no {class}"))
        }
        /// The static texts that take up space.
        fn texts(self) -> Vec<Window> {
            let mut all = self.children();
            all.retain(|w| w.class().eq_ignore_ascii_case("static") && w.width() > 0);
            all
        }
        /// Size of a text in the font of this window.
        fn extent(self, text: &str) -> (i32, i32) {
            unsafe {
                let dc = GetDC(Some(self.h()));
                let font = HGDIOBJ(self.send(WM_GETFONT, 0, 0) as _);
                let before = SelectObject(dc, font);
                let mut size = SIZE::default();
                let text: Vec<u16> = text.encode_utf16().collect();
                assert!(GetTextExtentPoint32W(dc, &text, &mut size).as_bool());
                SelectObject(dc, before);
                ReleaseDC(Some(self.h()), dc);
                (size.cx, size.cy)
            }
        }
        fn font(self) -> (i32, i32, [u16; 32]) {
            let mut font = LOGFONTW::default();
            let handle = HGDIOBJ(self.send(WM_GETFONT, 0, 0) as _);
            let size = size_of::<LOGFONTW>() as i32;
            assert!(unsafe { GetObjectW(handle, size, Some(&raw mut font as _)) } > 0);
            (font.lfHeight, font.lfWeight, font.lfFaceName)
        }
        /// The drawn text, cut out of its background: width and pixels.
        fn ink(self) -> (usize, Vec<u32>) {
            // print the whole window, as controls do not all print alone, and cut out this one
            let root = Window(unsafe { GetAncestor(self.h(), GA_ROOT) }.0 as usize);
            let (left, top, right, bottom) = root.rect();
            let (w, h) = ((right - left) as usize, (bottom - top) as usize);
            let mut picture = vec![0u32; w * h];
            unsafe {
                let screen = GetDC(None);
                let dc = CreateCompatibleDC(Some(screen));
                let bitmap = CreateCompatibleBitmap(screen, w as i32, h as i32);
                let before = SelectObject(dc, bitmap.into());
                assert!(
                    PrintWindow(root.h(), dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool()
                );
                SelectObject(dc, before);
                let mut info = BITMAPINFO::default();
                info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = w as i32;
                info.bmiHeader.biHeight = -(h as i32);
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                let buffer = Some(picture.as_mut_ptr() as _);
                let lines = GetDIBits(dc, bitmap, 0, h as u32, buffer, &mut info, DIB_RGB_COLORS);
                assert_eq!(lines, h as i32);
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
                ReleaseDC(None, screen);
            }
            let own = self.rect();
            let (x0, y0) = ((own.0 - left) as usize, (own.1 - top) as usize);
            let (whole, w, h) = (w, (own.2 - own.0) as usize, (own.3 - own.1) as usize);
            let pixels: Vec<u32> = (y0..y0 + h)
                .flat_map(|y| &picture[y * whole + x0..][..w])
                .map(|p| p & 0xff_ffff)
                .collect();
            let paper = pixels[0];
            let inked = |x: usize, y: usize| pixels[y * w + x] != paper;
            let columns: Vec<_> = (0..w).filter(|x| (0..h).any(|y| inked(*x, y))).collect();
            let rows: Vec<_> = (0..h).filter(|y| (0..w).any(|x| inked(x, *y))).collect();
            let (Some(x0), Some(x1)) = (columns.first(), columns.last()) else {
                return (0, Vec::new());
            };
            let cut = (rows[0]..=rows[rows.len() - 1])
                .flat_map(|y| pixels[y * w + x0..=y * w + x1].to_vec())
                .collect();
            (x1 - x0 + 1, cut)
        }
        /// Name, value and role through MSAA, and whether there is a description.
        fn accessible(self) -> (String, String, i32) {
            unsafe {
                let mut object = std::ptr::null_mut();
                AccessibleObjectFromWindow(
                    self.h(),
                    OBJID_CLIENT.0 as u32,
                    &IAccessible::IID,
                    &mut object,
                )
                .unwrap();
                let object = IAccessible::from_raw(object);
                let me = windows::Win32::System::Variant::VARIANT::from(0i32);
                let role = object.get_accRole(&me).unwrap();
                (
                    object.get_accName(&me).unwrap_or_default().to_string(),
                    object.get_accValue(&me).unwrap_or_default().to_string(),
                    i32::try_from(&role).unwrap(),
                )
            }
        }
    }

    /// One of the two sliders, as the keyboard and mouse see it.
    #[derive(Clone, Copy)]
    struct Side {
        track: Window,
        focus: Window,
        label: Window,
    }
    impl Side {
        fn key(self, ui: &Remote, key: VIRTUAL_KEY) {
            // whatever the user holds down on the real keyboard meanwhile must not matter
            ui.run(|_| unsafe { SetKeyboardState(&[0; 256]) }.unwrap());
            // arrows and the like are extended keys; without the flag they are those of the keypad
            let flags = 1 | 1 << 24;
            self.focus.post(WM_KEYDOWN, key.0 as usize, flags);
            self.focus
                .post(WM_KEYUP, key.0 as usize, flags | 0xc000_0000);
        }
        fn mouse(self, message: u32, x: i32, y: i32) {
            let buttons = if message == WM_LBUTTONUP { 0 } else { 1 };
            self.track
                .post(message, buttons, (y << 16 | x & 0xffff) as isize);
        }
        fn rect(self, message: u32) -> RECT {
            let mut r = RECT::default();
            self.track.send(message, 0, &raw mut r as isize);
            r
        }
        /// Drags the thumb to fractions of the channel.
        fn drag(self, ui: &Remote, ways: &[f64]) {
            let (thumb, channel) = (self.rect(TBM_GETTHUMBRECT), self.rect(TBM_GETCHANNELRECT));
            let y = (thumb.top + thumb.bottom) / 2;
            self.mouse(WM_LBUTTONDOWN, (thumb.left + thumb.right) / 2, y);
            ui.settle();
            let mut x = 0;
            for way in ways {
                x = channel.left + ((channel.right - channel.left) as f64 * way) as i32;
                self.mouse(WM_MOUSEMOVE, x, y);
                ui.settle();
            }
            self.mouse(WM_LBUTTONUP, x, y);
            ui.settle();
        }
        fn click_channel(self, ui: &Remote, way: f64) {
            let channel = self.rect(TBM_GETCHANNELRECT);
            let x = channel.left + ((channel.right - channel.left) as f64 * way) as i32;
            let y = (channel.top + channel.bottom) / 2;
            self.mouse(WM_LBUTTONDOWN, x, y);
            self.mouse(WM_LBUTTONUP, x, y);
            ui.settle();
        }
    }

    fn values(log: &Log) -> Vec<f64> {
        // the standard slider repeats events without a change, which ExactSlider leaves out
        let mut all: Vec<_> = log.borrow().iter().map(|(v, _)| *v).collect();
        all.dedup();
        all
    }

    static EVENTS: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());
    unsafe extern "system" fn note(
        _: HWINEVENTHOOK,
        event: u32,
        window: HWND,
        _: i32,
        _: i32,
        _: u32,
        _: u32,
    ) {
        EVENTS.lock().unwrap().push((window.0 as usize, event));
    }
    /// The accessibility events that windows raise while `f` runs, with their number.
    fn events(ui: &Remote, of: &[Window], f: impl FnOnce()) -> Vec<BTreeMap<u32, usize>> {
        EVENTS.lock().unwrap().clear();
        let me = std::process::id();
        unsafe {
            let hook = SetWinEventHook(
                EVENT_MIN,
                EVENT_MAX,
                None,
                Some(note),
                me,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            assert!(!hook.is_invalid());
            f();
            ui.settle();
            let end = std::time::Instant::now() + Duration::from_millis(300);
            while std::time::Instant::now() < end {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(UnhookWinEvent(hook).as_bool());
        }
        let all = EVENTS.lock().unwrap();
        of.iter()
            .map(|w| {
                let mut counts = BTreeMap::new();
                for (_, event) in all.iter().filter(|(window, _)| *window == w.0) {
                    *counts.entry(*event).or_default() += 1;
                }
                counts
            })
            .collect()
    }

    fn window_of(w: &impl WxWidget) -> Window {
        Window(w.get_handle() as usize)
    }

    /// Waits until both labels have been drawn alike. Windows draws when nothing else is to do.
    fn assert_same_pixels(a: Window, b: Window, what: &str) {
        let end = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            let (x, y) = (a.ink(), b.ink());
            if x.0 > 0 && x == y {
                return;
            }
            if std::time::Instant::now() > end {
                for (width, pixels) in [x, y] {
                    for row in pixels.chunks(width.max(1)) {
                        let row: Vec<_> = row.iter().map(|p| format!("{p:06x}")).collect();
                        println!("{}", row.join(" "));
                    }
                    println!();
                }
                panic!("the pixels differ: {what}");
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    struct Report(usize);
    impl Report {
        fn passed(&mut self, what: &str) {
            self.0 += 1;
            println!("ok  {what}");
        }
    }

    fn compare(ui: &Remote) -> usize {
        let mut report = Report(0);
        let (standard, exact, plain, gain, frequency) = ui.run(|ui| {
            (
                window_of(&ui.standard_panel),
                window_of(&ui.exact),
                window_of(&ui.plain),
                window_of(&ui.gain),
                window_of(&ui.frequency),
            )
        });
        const TRACK: &str = "msctls_trackbar32";
        let track = standard.child(TRACK);
        let [label] = standard.texts()[..] else {
            panic!("the standard slider shows one text")
        };
        let a = Side {
            track,
            focus: track,
            label,
        };
        let side = |panel: Window| {
            let [_, label] = panel.texts()[..] else {
                panic!("ExactSlider shows its name and its value")
            };
            let track = panel.child(TRACK);
            let focus = Window(unsafe { GetParent(track.h()) }.unwrap().0 as usize);
            Side {
                track,
                focus,
                label,
            }
        };
        let b = side(exact);
        let same = |what: &str, expected: &str| {
            ui.settle();
            assert_eq!(a.label.text(), expected, "standard slider, {what}");
            assert_eq!(b.label.text(), expected, "ExactSlider, {what}");
            let of_exact = ui.run(|ui| (ui.standard.value(), ui.exact.value()));
            assert_eq!(f64::from(of_exact.0), of_exact.1, "values, {what}");
        };

        // ---- the same as in a standard slider

        same("at first", "50");
        report.passed("both show the initial value");

        assert_eq!(a.label.font(), b.label.font());
        let height = |s: Side| s.label.rect().3 - s.label.rect().1;
        // wxStaticText adds a pixel to the height of its text, the standard slider does not
        assert!((0..=2).contains(&(height(b) - height(a))));
        report.passed("the same font and room for its height");

        assert_same_pixels(a.label, b.label, "at first");
        report.passed("the same pixels");

        let mut steps = 0;
        for (key, expected) in [
            (VK_RIGHT, "51"),
            (VK_UP, "52"),
            (VK_LEFT, "51"),
            (VK_DOWN, "50"),
            (VK_DOWN, "49"),
            (VK_PRIOR, "59"),
            (VK_NEXT, "49"),
            (VK_HOME, "0"),
            (VK_LEFT, "0"),
            (VK_NEXT, "0"),
            (VK_PRIOR, "10"),
            (VK_END, "100"),
            (VK_RIGHT, "100"),
            (VK_PRIOR, "100"),
            (VK_LEFT, "99"),
        ] {
            a.key(ui, key);
            b.key(ui, key);
            same(&format!("key {}", key.0), expected);
            assert_same_pixels(a.label, b.label, expected);
            steps += 1;
        }
        report.passed(&format!(
            "{steps} key presses, with text and pixels of each"
        ));
        let (x, y) = ui.run(|ui| (values(&ui.standard_log), values(&ui.exact_log)));
        assert_eq!(y, [51., 52., 51., 50., 49., 59., 49., 0., 10., 100., 99.]);
        // the standard slider also reports a key at the end of the range
        assert_eq!(x, y);
        report.passed("the same changes reported");
        let is_current = |log: &Log| {
            log.borrow()
                .iter()
                .all(|(value, text)| value.to_string() == *text)
        };
        assert!(ui.run(move |ui| is_current(&ui.standard_log)));
        assert!(ui.run(move |ui| is_current(&ui.exact_log)));
        report.passed("a listener already finds the new text");

        ui.run(|ui| {
            ui.standard_log.borrow_mut().clear();
            ui.exact_log.borrow_mut().clear();
        });
        let place = (a.label.rect(), b.label.rect());
        for value in 0..=100 {
            ui.run(move |ui| {
                ui.standard.set_value(value);
                ui.exact.set_value(value.into()).unwrap();
            });
            same("set by the program", &value.to_string());
            assert_eq!(place, (a.label.rect(), b.label.rect()), "moved at {value}");
            for s in [a, b] {
                let (width, height) = s.label.extent(&s.label.text());
                let (left, top, right, bottom) = s.label.rect();
                assert!(width <= right - left && height <= bottom - top, "cut off");
            }
            assert_same_pixels(a.label, b.label, &value.to_string());
        }
        assert!(
            ui.run(|ui| ui.standard_log.borrow().is_empty() && ui.exact_log.borrow().is_empty())
        );
        report.passed("all 101 values set by the program: silent, in place, complete, same pixels");

        for (ways, expected) in [(&[0.6, 0.2, -0.5][..], "0"), (&[0.1, 0.9, 1.5][..], "100")] {
            a.drag(ui, ways);
            b.drag(ui, ways);
            same("drag", expected);
        }
        for s in [a, b] {
            s.drag(ui, &[0.8, 0.4]);
            let value = s.track.send(TBM_GETPOS, 0, 0);
            assert!((20..60).contains(&value), "dragged to {value}");
            assert_eq!(s.label.text(), value.to_string());
        }
        assert!(ui.run(move |ui| is_current(&ui.standard_log) && is_current(&ui.exact_log)));
        assert!(ui.run(|ui| values(&ui.exact_log).len()) > 5);
        report.passed("the label follows the mouse while it drags the thumb");

        ui.run(|ui| {
            ui.standard.set_value(50);
            ui.exact.set_value(50.).unwrap();
        });
        for (way, expected) in [(0.95, "60"), (0.95, "70"), (0.05, "60")] {
            a.click_channel(ui, way);
            b.click_channel(ui, way);
            same("click beside the thumb", expected);
        }
        report.passed("a click beside the thumb");

        for delta in [120i32, -120, -120] {
            for s in [a, b] {
                s.track
                    .post(WM_MOUSEWHEEL, (delta << 16) as u32 as usize, 0);
            }
            ui.settle();
            let text = a.label.text();
            same("wheel", &text);
        }
        assert_ne!(a.label.text(), "60");
        report.passed("the mouse wheel");

        for enabled in [false, true] {
            ui.run(move |ui| {
                ui.standard.enable(enabled);
                ui.exact.enable(enabled);
            });
            ui.settle();
            assert_eq!(a.label.is_enabled(), enabled);
            assert_eq!(b.label.is_enabled(), enabled);
            assert_same_pixels(a.label, b.label, "enabled or disabled");
        }
        report.passed("disabled and enabled with the slider");
        let black = b.label.ink();
        ui.run(|ui| {
            ui.standard.enable(false);
            ui.exact.enable(false);
        });
        ui.settle();
        let end = std::time::Instant::now() + Duration::from_secs(2);
        while b.label.ink() == black || b.label.ink().0 == 0 {
            let in_time = std::time::Instant::now() < end;
            assert!(in_time, "a disabled value looks enabled");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_same_pixels(a.label, b.label, "gray");
        ui.run(|ui| {
            ui.standard.enable(true);
            ui.exact.enable(true);
        });
        report.passed("the same gray when disabled");

        for shown in [false, true] {
            ui.run(move |ui| {
                ui.standard.show(shown);
                ui.exact.show(shown);
            });
            ui.settle();
            assert_eq!(a.label.is_visible(), shown);
            assert_eq!(b.label.is_visible(), shown);
        }
        report.passed("hidden and shown with the slider");

        for s in [a, b] {
            assert_eq!(s.label.style() & WS_TABSTOP.0, 0);
        }
        let stops = |panel: Window| {
            panel
                .children()
                .iter()
                .filter(|w| w.is_visible() && w.style() & WS_TABSTOP.0 != 0)
                .count()
        };
        assert_eq!((stops(standard), stops(exact), stops(plain)), (1, 1, 1));
        report.passed("no extra Tab stop");

        let found = events(ui, &[a.label, b.label], || {
            ui.run(|ui| {
                ui.standard.set_value(20);
                ui.exact.set_value(20.).unwrap();
            });
            a.key(ui, VK_RIGHT);
            b.key(ui, VK_RIGHT);
        });
        // the standard slider writes the same text again when a key is let go
        assert!(found[0].keys().eq([&EVENT_OBJECT_NAMECHANGE]));
        assert!(found[0][&EVENT_OBJECT_NAMECHANGE] >= 2);
        assert_eq!(found[1], BTreeMap::from([(EVENT_OBJECT_NAMECHANGE, 2)]));
        report.passed("the same kind of accessibility event, once per change, and no alerts");

        for (max, expected) in [(30, "21"), (10, "10"), (100_000, "10")] {
            ui.run(move |ui| {
                ui.standard.set_range(0, max);
                ui.exact.set_range(0., max.into()).unwrap();
            });
            same("a new range", expected);
        }
        for s in [a, b] {
            s.key(ui, VK_END);
        }
        same("the end of the new range", "100000");
        for s in [a, b] {
            assert!(s.label.extent("100000").0 <= s.label.width(), "cut off");
        }
        assert_same_pixels(a.label, b.label, "100000");
        report.passed("a new range: value kept inside, room for the longer number");

        // ---- what only ExactSlider does

        let (with, without) = (exact.texts().len(), plain.texts().len());
        assert_eq!((with, without), (2, 1));
        let heights = ui.run(|ui| {
            (
                ui.exact.get_min_size().height,
                ui.plain.get_min_size().height,
            )
        });
        assert_eq!(heights.0, heights.1);
        report.passed("off by default, and no higher when on");

        let (_, top, right, _) = b.label.rect();
        assert_eq!(top, exact.texts()[0].rect().1);
        assert_eq!(right, b.focus.rect().2);
        report.passed("on the line of the name, at the right end of the slider");

        ui.run(|ui| {
            ui.plain.set_value(42.).unwrap();
            ui.exact.set_range(0., 100.).unwrap();
            ui.exact.set_value(42.).unwrap();
        });
        ui.settle();
        let of_plain = Window(unsafe { GetParent(plain.child(TRACK).h()) }.unwrap().0 as usize);
        let (name, value, role) = b.focus.accessible();
        assert_eq!((name.as_str(), value.as_str()), ("Exact", "42"));
        let (name, value, plain_role) = of_plain.accessible();
        assert_eq!((name.as_str(), value.as_str()), ("Plain", "42"));
        assert_eq!((role, plain_role), (ROLE_SLIDER, ROLE_SLIDER));
        println!(
            "    MSAA: with label {:?}, without {:?}",
            b.focus.accessible(),
            of_plain.accessible()
        );
        report.passed("name, value and role for screen readers as without the label");
        println!(
            "    the standard slider for comparison: {:?}",
            a.focus.accessible()
        );

        let g = side(gain);
        let f = side(frequency);
        assert_eq!(g.label.text(), "-4.250 dB");
        assert_eq!(f.label.text(), "1000.0 Hz");
        let place = (g.label.rect(), f.label.rect());
        for (value, expected) in [
            (-60., "-60.000 dB"),
            (-0.001, "-0.001 dB"),
            (0., "0.000 dB"),
            (12., "12.000 dB"),
            (-6.125, "-6.125 dB"),
        ] {
            ui.run(move |ui| ui.gain.set_value(value).unwrap());
            assert_eq!(g.label.text(), expected);
            assert!(g.label.extent(expected).0 <= g.label.width(), "cut off");
            assert_eq!(g.focus.accessible().1, expected);
        }
        for (value, expected) in [(20., "20.0 Hz"), (20000., "20000.0 Hz"), (82.4, "82.4 Hz")] {
            ui.run(move |ui| ui.frequency.set_value(value).unwrap());
            assert_eq!(f.label.text(), expected);
            assert!(f.label.extent(expected).0 <= f.label.width(), "cut off");
        }
        g.key(ui, VK_RIGHT);
        f.key(ui, VK_RIGHT);
        ui.settle();
        assert_eq!(g.label.text(), "-5.625 dB");
        assert_eq!(f.label.text(), "92.4 Hz");
        assert_eq!(place, (g.label.rect(), f.label.rect()));
        report.passed("decimals, signs, units and a logarithmic range, always in place");

        ui.run(|ui| {
            ui.gain.set_focus();
            ui.gain.begin_edit();
        });
        ui.settle();
        let edit = gain.child("Edit");
        assert!(edit.is_visible() && g.label.is_visible());
        let type_in = |text: &str| {
            let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
            edit.send(WM_SETTEXT, 0, text.as_ptr() as isize);
        };
        type_in("3.5");
        ui.settle();
        assert_eq!(g.label.text(), "-5.625 dB", "a draft is not the value yet");
        ui.run(|ui| ui.gain.commit_edit());
        assert_eq!(g.label.text(), "3.500 dB");
        for (text, commit) in [("999", true), ("-1", false)] {
            ui.run(|ui| ui.gain.begin_edit());
            type_in(text);
            ui.run(move |ui| match commit {
                true => ui.gain.commit_edit(),
                false => ui.gain.cancel_edit(),
            });
            assert_eq!(g.label.text(), "3.500 dB");
        }
        ui.settle();
        assert_eq!(place.0, g.label.rect());
        report.passed("typing a number: shown when committed, not when wrong or canceled");

        ui.run(|ui| ui.gain.set_unit("R&B units").unwrap());
        ui.settle();
        // an ampersand that is to be seen is doubled in the text of the window
        assert_eq!(g.label.text(), "3.500 R&&B units");
        assert!(g.label.extent("-60.000 R&B units").0 <= g.label.width());
        assert_eq!(g.focus.accessible().1, "3.500 R&B units");
        ui.run(|ui| {
            ui.gain.set_unit("dB").unwrap();
            ui.gain.set_resolution(0.25).unwrap();
            ui.gain.reset();
            ui.gain
                .set_name("A name that is much longer than the one before it");
        });
        ui.settle();
        assert_eq!(g.label.text(), "-4.250 dB");
        assert_eq!(g.label.rect().2, g.focus.rect().2);
        let [name, value] = gain.texts()[..] else {
            panic!()
        };
        assert!(name.rect().2 <= value.rect().0, "name and value overlap");
        report.passed("unit, resolution, reset and name changed while running");

        ui.run(|ui| ui.frame.set_size(Size::new(300, 700)));
        ui.settle();
        for s in [b, g, f] {
            assert_eq!(s.label.rect().2, s.focus.rect().2);
            assert!(s.label.extent(&s.label.text()).0 <= s.label.width());
        }
        report.passed("a narrow window");

        // ---- the end

        ui.run(|ui| {
            ui.standard.destroy();
            ui.exact.destroy();
        });
        ui.settle();
        assert!(!a.label.exists() && !b.label.exists());
        ui.run(|ui| {
            let _ = ui.exact.set_value(7.);
            let _ = ui.exact.set_range(0., 5.);
            ui.exact.set_name("gone");
        });
        report.passed("destroyed with the slider, and later calls do no harm");
        report.0
    }

    const ROLE_SLIDER: i32 = 51;
    const TBM_GETPOS: u32 = WM_USER;

    fn build(jobs: mpsc::Receiver<Job>) {
        let frame = Frame::builder()
            .with_title("Value label")
            .with_size(Size::new(500, 700))
            .build();
        let panel = Panel::builder(&frame).build();
        let column = BoxSizer::builder(Orientation::Vertical).build();
        let sides = SizerFlag::Expand | SizerFlag::All;

        let standard_panel = Panel::builder(&panel).build();
        let standard = Slider::builder(&standard_panel)
            .with_min_value(0)
            .with_max_value(100)
            .with_value(50)
            .with_style(SliderStyle::ValueLabel)
            // as in ExactSlider, Up and Page Up raise the value
            .with_natural_keys(true)
            .build();
        let row = BoxSizer::builder(Orientation::Vertical).build();
        row.add(&standard, 0, SizerFlag::Expand, 0);
        standard_panel.set_sizer(row, true);
        column.add(&standard_panel, 0, sides, 8);

        let percent = |name: &str| {
            ExactSlider::builder(&panel)
                .with_name(name)
                .with_range(0., 100.)
                .with_value(50.)
        };
        let exact = percent("Exact").with_value_label(true).build().unwrap();
        let plain = percent("Plain").build().unwrap();
        let gain = ExactSlider::builder(&panel)
            .with_name("Gain")
            .with_range(-60., 12.)
            .with_value(-4.25)
            .with_resolution(0.001)
            .with_step(0.5)
            .with_precision(3)
            .with_unit("dB")
            .with_value_label(true)
            .build()
            .unwrap();
        let frequency = ExactSlider::builder(&panel)
            .with_name("Frequency")
            .with_range(20., 20000.)
            .with_value(1000.)
            .with_resolution(0.1)
            .with_step(10.)
            .with_precision(1)
            .with_unit("Hz")
            .with_mapping(Mapping::Logarithmic)
            .with_value_label(true)
            .build()
            .unwrap();
        for x in [&exact, &plain, &gain, &frequency] {
            column.add(x, 0, sides, 8);
        }
        panel.set_sizer(column, true);
        frame.show(true);

        let (standard_log, exact_log) = (Log::default(), Log::default());
        let log = standard_log.clone();
        let label = window_of(&standard_panel).texts()[0];
        standard.on_slider(move |_| {
            log.borrow_mut()
                .push((standard.value().into(), label.text()));
        });
        let log = exact_log.clone();
        let label = window_of(&exact).texts()[1];
        exact.on_value_changed(move |value| log.borrow_mut().push((value, label.text())));

        let timer = Rc::new(Timer::new(&frame));
        let ui = Ui {
            frame,
            timer: timer.clone(),
            standard_panel,
            standard,
            exact,
            plain,
            gain,
            frequency,
            standard_log,
            exact_log,
        };
        timer.on_tick(move |_| {
            // one at a time, as `settle` relies on
            if let Ok(job) = jobs.try_recv() {
                job(&ui);
            }
        });
        timer.start(2, false);
    }

    pub fn run() -> i32 {
        let desktop = unsafe {
            CreateDesktopW(
                w!("ExactSliderValueLabel"),
                None,
                None,
                DESKTOP_CONTROL_FLAGS(0),
                GENERIC_ALL.0,
                None,
            )
        }
        .unwrap();
        let handle = desktop.0 as usize;
        let enter = move || unsafe { SetThreadDesktop(HDESK(handle as _)) }.unwrap();
        enter();
        let (tx, jobs) = mpsc::channel::<Job>();
        let driver = std::thread::spawn(move || {
            enter();
            // like a screen reader, in an apartment of its own
            let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            com.ok().unwrap();
            let ui = Remote(tx);
            let passed = compare(&ui);
            ui.run(|ui| {
                ui.timer.stop();
                ui.frame.close(true);
            });
            passed
        });
        let watch = std::thread::spawn(move || match driver.join() {
            Ok(passed) => println!("{passed} comparisons passed"),
            // the message of the panic is already out; the windows are still open
            Err(_) => std::process::exit(1),
        });
        wxdragon::main(|_| build(jobs)).unwrap();
        watch.join().unwrap();
        0
    }
}
