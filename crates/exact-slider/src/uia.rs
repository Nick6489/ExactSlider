//! Windows exposes one slider on a focusable wx host. The child trackbar
//! retains native drawing and mouse input. Some clients read TBM_GETPOS on
//! a focused trackbar and normalize it even when MSAA and UIA supply units.
//! COM callers only see snapshots. wx handles and callbacks stay on the UI thread.
use super::{ExactSlider, Inner, Model};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
    sync::RwLock,
};
use windows::Win32::{
    Foundation::*,
    System::{
        Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        Variant::VARIANT,
    },
    UI::{
        Accessibility::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};
use windows_core::{
    BOOL, BSTR, ComObject, Error, HRESULT, IUnknown, IUnknownImpl, Interface, PCWSTR, Result,
    implement, w,
};
use wxdragon::prelude::{Panel, Timer, WindowEvents, WxWidget};

#[implement(IRawElementProviderSimple, IValueProvider, IRangeValueProvider)]
struct Provider {
    hwnd: usize,
    message: u32,
    notify_hint: bool,
    state: RwLock<Option<(String, Model)>>,
}
fn unavailable() -> Error {
    HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into()
}
impl Provider {
    fn snapshot(&self) -> Result<(String, Model)> {
        self.state
            .read()
            .map_err(|_| unavailable())?
            .clone()
            .ok_or_else(unavailable)
    }
    fn apply(&self, value: f64) -> Result<()> {
        let (_, mut m) = self.snapshot()?;
        m.update(value, false)
            .map_err(|_| Error::from(E_INVALIDARG))?;
        let bits = value.to_bits();
        let mut result = 0;
        // No pointers cross the message boundary. Revalidate on the receiving thread.
        let sent = unsafe {
            SendMessageTimeoutW(
                HWND(self.hwnd as _),
                self.message,
                WPARAM(bits as u32 as usize),
                LPARAM((bits >> 32) as isize),
                SMTO_ABORTIFHUNG,
                1500,
                Some(&mut result),
            )
        };
        if sent.0 == 0 {
            return Err(unavailable());
        }
        match result {
            1 => Ok(()),
            2 => Err(HRESULT(UIA_E_ELEMENTNOTENABLED as i32).into()),
            _ => Err(E_INVALIDARG.into()),
        }
    }
}
#[allow(non_upper_case_globals)] // Windows SDK identifiers
impl IRawElementProviderSimple_Impl for Provider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        self.snapshot()?;
        unsafe { UiaHostProviderFromHwnd(HWND(self.hwnd as _)) }
    }
    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        match id {
            UIA_ValuePatternId => self.to_interface::<IValueProvider>().cast(),
            UIA_RangeValuePatternId => self.to_interface::<IRangeValueProvider>().cast(),
            // An unsupported pattern is a null interface with S_OK.
            _ => Err(Error::empty()),
        }
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let (name, m) = self.snapshot()?;
        Ok(match id {
            UIA_ControlTypePropertyId => UIA_SliderControlTypeId.0.into(),
            UIA_NamePropertyId => name.as_str().into(),
            UIA_HelpTextPropertyId if !self.notify_hint => super::ENTRY_HINT.into(),
            UIA_IsKeyboardFocusablePropertyId => true.into(),
            UIA_ValueValuePropertyId => m.display().as_str().into(),
            UIA_RangeValueValuePropertyId => m.value.into(),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
            _ => VARIANT::default(),
        })
    }
}
impl IValueProvider_Impl for Provider_Impl {
    fn Value(&self) -> Result<BSTR> {
        Ok(self.snapshot()?.1.display().as_str().into())
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn SetValue(&self, text: &PCWSTR) -> Result<()> {
        if text.is_null() {
            return Err(E_INVALIDARG.into());
        }
        // UIA supplies a NUL-terminated string valid for the duration of the call.
        let text = unsafe { text.to_string() }.map_err(|_| Error::from(E_INVALIDARG))?;
        let (_, mut m) = self.snapshot()?;
        m.editing = true;
        m.finish(Some(&text))
            .map_err(|_| Error::from(E_INVALIDARG))?;
        self.apply(m.value)
    }
}
impl IRangeValueProvider_Impl for Provider_Impl {
    fn Value(&self) -> Result<f64> {
        Ok(self.snapshot()?.1.value)
    }
    fn Minimum(&self) -> Result<f64> {
        Ok(self.snapshot()?.1.min)
    }
    fn Maximum(&self) -> Result<f64> {
        Ok(self.snapshot()?.1.max)
    }
    fn SmallChange(&self) -> Result<f64> {
        Ok(self.snapshot()?.1.step)
    }
    fn LargeChange(&self) -> Result<f64> {
        Ok(self.snapshot()?.1.page)
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn SetValue(&self, v: f64) -> Result<()> {
        self.apply(v)
    }
}

#[derive(Clone)]
struct Binding {
    provider: ComObject<Provider>,
    owner: Weak<Inner>,
    annotations: Option<IAccPropServices>,
    track: HWND,
    root: HWND,
    hint_used: Rc<Cell<bool>>,
    hint_timer: Option<Rc<Timer<Panel>>>,
}
thread_local! {static BINDINGS:RefCell<HashMap<usize,Binding>>=RefCell::default();}
fn lookup(hwnd: usize) -> Option<Binding> {
    BINDINGS.with_borrow(|all| all.get(&hwnd).cloned())
}

pub(super) fn compose(face: wxdragon::prelude::Panel, slider: wxdragon::prelude::Slider) {
    use wxdragon::{
        accessible::{AccRole, AccState},
        prelude::*,
    };
    slider.set_can_focus(false);
    slider.disable_focus_from_keyboard();
    slider.set_accessibility_state(AccState::INVISIBLE);
    face.set_can_focus(true);
    face.enable_focus_from_keyboard();
    face.set_accessibility_role(AccRole::Slider);
    // wx keyboard traversal and the Win32 dialog manager must agree. A
    // WS_EX_CONTROLPARENT is traversed as a container, so a reverse lookup
    // starting at the focused face can miss it and wrap to the last control.
    let host = HWND(face.get_handle());
    let track = HWND(slider.get_handle());
    unsafe {
        let tab = WS_TABSTOP.0 as i32;
        SetWindowLongW(track, GWL_STYLE, GetWindowLongW(track, GWL_STYLE) & !tab);
        SetWindowLongW(host, GWL_STYLE, GetWindowLongW(host, GWL_STYLE) | tab);
        SetWindowLongW(
            host,
            GWL_EXSTYLE,
            GetWindowLongW(host, GWL_EXSTYLE) & !(WS_EX_CONTROLPARENT.0 as i32),
        );
    }
    let size = slider.get_best_size();
    let pad = face.from_dip(Size::new(2, 2)).width.max(1);
    face.set_min_size(Size::new(size.width + 2 * pad, size.height + 2 * pad));
    let background = face.get_background_color();
    slider.set_background_color(background);
    face.on_set_focus(move |e| {
        face.set_background_color(SystemSettings::get_colour(SystemColour::Highlight));
        face.refresh(true, None);
        e.skip(true)
    });
    face.on_kill_focus(move |e| {
        face.set_background_color(background);
        face.refresh(true, None);
        e.skip(true)
    });
    let s = BoxSizer::builder(Orientation::Vertical).build();
    s.add(&slider, 1, SizerFlag::Expand | SizerFlag::All, pad);
    face.set_sizer(s, true);
    slider.on_set_focus(move |e| {
        face.set_focus();
        e.skip(true)
    });
}
// A shared flag prevents a tutorial on every Tab. The flag dies with the
// last slider in this window. No native handles are kept in a global cache.
pub(super) fn entry_used(x: &ExactSlider) {
    if let Some(b) = lookup(x.0.slider_host.get_handle() as usize) {
        b.hint_used.set(true);
    }
}

fn hint_timer(face: Panel, key: usize, used: Rc<Cell<bool>>) -> Rc<Timer<Panel>> {
    let timer = Rc::new(Timer::new(&face));
    timer.on_tick(move |_| {
        let Some(b) = lookup(key) else { return };
        let Some(inner) = b.owner.upgrade() else {
            return;
        };
        if b.hint_used.get()
            || !face.is_valid()
            || !face.has_focus()
            || !face.is_shown()
            || !inner.panel.is_enabled()
            || inner.m.borrow().editing
            || unsafe { GetForegroundWindow() } != b.root
            || !unsafe { UiaClientsAreListening() }.as_bool()
        {
            return;
        }
        // Use the standard UIA notification channel. A reader can queue or
        // suppress this independently of how it presents control descriptions.
        b.hint_used.set(true);
        let result = unsafe {
            UiaRaiseNotificationEvent(
                &b.provider.to_interface::<IRawElementProviderSimple>(),
                NotificationKind_Other,
                NotificationProcessing_CurrentThenMostRecent,
                &BSTR::from(super::ENTRY_HINT),
                &BSTR::from("ExactSlider.ExactEntryHint"),
            )
        };
        if result.is_err() {
            b.hint_used.set(false)
        }
    });
    let start = timer.clone();
    face.on_set_focus(move |event| {
        if !used.get() {
            start.start(1500, true);
        }
        event.skip(true);
    });
    let stop = timer.clone();
    face.on_kill_focus(move |event| {
        stop.stop();
        event.skip(true)
    });
    timer
}

pub(super) fn install(x: &ExactSlider, name: &str) -> super::Result {
    let hwnd = HWND(x.0.slider_host.get_handle());
    let key = hwnd.0 as usize;
    let message = unsafe {
        RegisterWindowMessageW(w!(
            "ExactSlider.SetValue.7B824BAF-487D-4C87-938E-4429D81266BD"
        ))
    };
    if message == 0 || !unsafe { SetWindowSubclass(hwnd, Some(subclass), key, 0) }.as_bool() {
        return Err("Could not attach slider accessibility provider");
    }
    let provider = ComObject::new(Provider {
        hwnd: key,
        message,
        notify_hint: x.0.notify_hint,
        state: RwLock::new(Some((name.into(), x.0.m.borrow().clone()))),
    });
    // Retain the wxDragon and UIA paths even if OLEACC is unavailable.
    let annotations =
        unsafe { CoCreateInstance(&CAccPropServices, None, CLSCTX_INPROC_SERVER) }.ok();
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    let hint_used = BINDINGS.with_borrow(|all| {
        all.values()
            .find(|b| b.root == root)
            .map(|b| b.hint_used.clone())
            .unwrap_or_default()
    });
    let hint_timer =
        x.0.notify_hint
            .then(|| hint_timer(x.0.slider_host, key, hint_used.clone()));
    BINDINGS.with_borrow_mut(|all| {
        all.insert(
            key,
            Binding {
                provider,
                owner: Rc::downgrade(&x.0),
                annotations,
                track: HWND(x.0.slider.get_handle()),
                root,
                hint_used,
                hint_timer,
            },
        );
    });
    if let Some(svc) = lookup(key).and_then(|b| b.annotations) {
        for prop in [
            IsControlElement_Property_GUID,
            IsContentElement_Property_GUID,
        ] {
            let _ = unsafe {
                svc.SetHwndProp(
                    HWND(x.0.slider.get_handle()),
                    OBJID_CLIENT.0 as u32,
                    CHILDID_SELF,
                    prop,
                    &false.into(),
                )
            };
        }
    }
    let initial = x.0.m.borrow().clone();
    annotate(x, &initial);
    Ok(())
}

// The stock OLEACC trackbar proxy bypasses wxAccessible and normally
// normalizes every position to 0..100. Map only the active tick to keep
// storage bounded even for fine logarithmic ranges.
pub(super) fn annotate(x: &ExactSlider, m: &Model) {
    let hwnd = HWND(x.0.slider_host.get_handle());
    let Some(service) = lookup(hwnd.0 as usize).and_then(|b| b.annotations) else {
        return;
    };
    let hwnd = HWND(x.0.slider.get_handle());
    let value = m.display();
    // The delimiter must be absent from the label, including the unit.
    let Some(d) = (33..=0xffff)
        .filter_map(char::from_u32)
        .find(|c| !c.is_ascii_digit() && !value.contains(*c))
    else {
        return;
    };
    let map = windows_core::HSTRING::from(format!("A{d}0{d}{}{d}{value}{d}", m.position()));
    unsafe {
        let _ = service.SetHwndPropStr(
            hwnd,
            OBJID_CLIENT.0 as u32,
            CHILDID_SELF,
            PROPID_ACC_VALUEMAP,
            &map,
        );
    }
}

pub(super) fn refresh(x: &ExactSlider, name: Option<&str>, m: &Model) {
    if let Some(p) = publish(x, name, m) {
        p.announce(x, name, m)
    }
}

/// The provider state replaced by [`publish`], kept to announce the change.
pub(super) struct Published {
    b: Binding,
    previous_name: Option<String>,
    old: Model,
}

/// Make every value source current without raising events. Call this before
/// moving the native trackbar: its own value-change WinEvent can reach an
/// in-context hook synchronously, and a reader that queries the focused
/// slider at that moment must not receive the previous value.
pub(super) fn publish(x: &ExactSlider, name: Option<&str>, m: &Model) -> Option<Published> {
    let b = lookup(x.0.slider_host.get_handle() as usize)?;
    let (previous_name, old) = {
        let mut state = b.provider.state.write().ok()?;
        let (label, model) = state.as_mut()?;
        let previous = name.map(|s| std::mem::replace(label, s.into()));
        (previous, std::mem::replace(model, m.clone()))
    };
    Some(Published {
        b,
        previous_name,
        old,
    })
}

impl Published {
    pub(super) fn announce(self, x: &ExactSlider, name: Option<&str>, m: &Model) {
        let Published {
            b,
            previous_name,
            old,
        } = self;
        announce(x, &b, previous_name, &old, name, m)
    }
}

fn announce(
    x: &ExactSlider,
    b: &Binding,
    previous_name: Option<String>,
    old: &Model,
    name: Option<&str>,
    m: &Model,
) {
    if old.value != m.value {
        if let Some(timer) = &b.hint_timer {
            timer.stop();
        }
        unsafe {
            NotifyWinEvent(
                EVENT_OBJECT_VALUECHANGE,
                HWND(x.0.slider_host.get_handle()),
                OBJID_CLIENT.0,
                0,
            );
        }
    }
    if !unsafe { UiaClientsAreListening() }.as_bool() {
        return;
    }
    let p = b.provider.to_interface::<IRawElementProviderSimple>();
    let raise = |property, from: VARIANT, to: VARIANT| {
        let _ = unsafe { UiaRaiseAutomationPropertyChangedEvent(&p, property, &from, &to) };
    };
    if let (Some(previous), Some(current)) = (previous_name, name)
        && previous != current
    {
        raise(UIA_NamePropertyId, previous.as_str().into(), current.into());
    }
    if old.display() != m.display() {
        raise(
            UIA_ValueValuePropertyId,
            old.display().as_str().into(),
            m.display().as_str().into(),
        )
    }
    for (id, from, to) in [
        (UIA_RangeValueValuePropertyId, old.value, m.value),
        (UIA_RangeValueMinimumPropertyId, old.min, m.min),
        (UIA_RangeValueMaximumPropertyId, old.max, m.max),
        (UIA_RangeValueSmallChangePropertyId, old.step, m.step),
        (UIA_RangeValueLargeChangePropertyId, old.page, m.page),
    ] {
        if from != to {
            raise(id, from.into(), to.into())
        }
    }
}

// The subclass is installed and removed on the wx thread. Never retain a map
// borrow across UIA calls, which can synchronously reenter the window procedure.
unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    key: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_SETFOCUS {
        // Let wx establish focus first. The HWND focus event alone can leave
        // NVDA silent on return visits, even when GetFocusedElement is correct.
        let result = unsafe { DefSubclassProc(hwnd, msg, w, l) };
        if unsafe { UiaClientsAreListening() }.as_bool()
            && let Some(b) = lookup(key)
        {
            let _ = unsafe {
                UiaRaiseAutomationEvent(
                    &b.provider.to_interface::<IRawElementProviderSimple>(),
                    UIA_AutomationFocusChangedEventId,
                )
            };
        }
        return result;
    }
    if msg == WM_GETDLGCODE {
        let base = unsafe { DefSubclassProc(hwnd, msg, w, l) };
        return LRESULT(
            base.0
                | DLGC_WANTARROWS as isize
                | if w.0 == 13 {
                    DLGC_WANTALLKEYS as isize
                } else {
                    0
                },
        );
    }
    if msg == WM_NCDESTROY {
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(subclass), key);
        }
        let removed = BINDINGS.with_borrow_mut(|all| all.remove(&key));
        if let Some(b) = removed {
            if let Some(service) = b.annotations {
                unsafe {
                    let _ = service.ClearHwndProps(
                        b.track,
                        OBJID_CLIENT.0 as u32,
                        CHILDID_SELF,
                        &[
                            PROPID_ACC_VALUEMAP,
                            IsControlElement_Property_GUID,
                            IsContentElement_Property_GUID,
                        ],
                    );
                }
            }
            if let Ok(mut state) = b.provider.state.write() {
                *state = None
            }
            unsafe {
                let _ =
                    UiaDisconnectProvider(&b.provider.to_interface::<IRawElementProviderSimple>());
            }
        }
    } else if msg == WM_GETOBJECT
        && l.0 as i32 == UiaRootObjectId
        && let Some(b) = lookup(key)
    {
        return unsafe {
            UiaReturnRawElementProvider(
                hwnd,
                w,
                l,
                &b.provider.to_interface::<IRawElementProviderSimple>(),
            )
        };
    } else if msg >= 0xc000
        && let Some(b) = lookup(key)
        && msg == b.provider.message
    {
        let Some(owner) = b.owner.upgrade() else {
            return LRESULT(0);
        };
        let x = ExactSlider(owner);
        if !x.is_enabled()
            || !x.0.slider_host.is_shown()
            || !unsafe { IsWindowVisible(hwnd) }.as_bool()
        {
            return LRESULT(2);
        }
        let value = f64::from_bits((l.0 as u64) << 32 | w.0 as u32 as u64);
        return LRESULT(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                x.set_value_notify(value, true).is_ok()
            }))
            .unwrap_or(false) as isize,
        );
    }
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}
