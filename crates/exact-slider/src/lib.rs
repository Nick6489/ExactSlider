#![doc = include_str!("../README.md")]
mod model;
#[cfg(windows)]
mod uia;
use model::Model;
pub use model::{Mapping, Result};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use wxdragon::{keycode::*, prelude::*};

const ENTRY_HINT: &str = if cfg!(target_os = "macos") {
    "Press Return to type an exact value."
} else {
    "Press Enter to type an exact value."
};

/// wxST_NO_AUTORESIZE, which wxDragon's `StaticTextStyle` does not offer.
const ST_NO_AUTORESIZE: i64 = 1;
/// The least distance between the name and the value label.
const LABEL_GAP: i32 = 8;

/// Configure a slider on the GUI thread. Start with [`ExactSlider::builder`].
pub struct Builder<'a> {
    parent: &'a dyn WxWidget,
    name: String,
    m: Model,
    notify_hint: bool,
    value_label: bool,
    initial: Option<f64>,
    default: Option<f64>,
    detent: Option<f64>,
}
macro_rules! option {
    ($method:ident,$field:ident,$ty:ty,$doc:literal) => {
        #[doc = $doc]
        pub fn $method(mut self, v: $ty) -> Self {
            self.m.$field = v;
            self
        }
    };
}
impl Builder<'_> {
    option!(
        with_resolution,
        resolution,
        f64,
        "Set the positive spacing of representable values, starting at the minimum."
    );
    option!(
        with_step,
        step,
        f64,
        "Set the positive arrow-key increment in value units."
    );
    option!(
        with_page_step,
        page,
        f64,
        "Set the positive Page Up and Page Down increment in value units."
    );
    option!(
        with_mapping,
        mapping,
        Mapping,
        "Choose how the thumb position maps to the value."
    );
    option!(
        with_precision,
        precision,
        usize,
        "Set the number of displayed fractional digits (0 to 15), independently of resolution."
    );
    /// Set the displayed suffix, such as `dB`. Users may include it in exact entry.
    pub fn with_unit(mut self, v: &str) -> Self {
        self.m.unit = v.into();
        self
    }
    /// On Windows, send a one-time UIA notification after a pause on a slider.
    /// Enabled by default. Set to false to use a persistent description instead.
    /// Using only one channel prevents duplicate speech on focus.
    pub fn with_entry_hint_notification(mut self, enabled: bool) -> Self {
        self.notify_hint = enabled;
        self
    }
    /// Show the formatted value beside the name, as `SliderStyle::ValueLabel` does for a
    /// standard slider. Off by default. The text is for sighted users: it takes no focus and is
    /// not part of the accessible name, because the slider itself reports the value.
    pub fn with_value_label(mut self, shown: bool) -> Self {
        self.value_label = shown;
        self
    }
    /// Set the visible label and accessible name for both input modes.
    pub fn with_name(mut self, v: &str) -> Self {
        self.name = v.into();
        self
    }
    /// Set inclusive bounds. The maximum must exceed the minimum.
    pub fn with_range(mut self, min: f64, max: f64) -> Self {
        self.m.min = min;
        self.m.max = max;
        self
    }
    /// Set the initial value within the range. Also sets the reset target unless overridden.
    pub fn with_value(mut self, v: f64) -> Self {
        self.initial = Some(v);
        self
    }
    /// Set the target for [`ExactSlider::reset`] independently of the initial value.
    pub fn with_default_value(mut self, v: f64) -> Self {
        self.default = Some(v);
        self
    }
    /// Enable unmodified 0 and keypad 0 in slider mode. The target is in
    /// engineering units and is independent of the initial and reset values.
    pub fn with_detent(mut self, value: impl Into<Option<f64>>) -> Self {
        self.detent = value.into();
        self
    }
    /// Validate all parameters before creating the native children.
    pub fn build(mut self) -> Result<ExactSlider> {
        let m = &mut self.m;
        m.configure()?;
        m.set_detent(self.detent)?;
        m.update(self.initial.unwrap_or(m.value), false)?;
        m.reset = m.value;
        if let Some(d) = self.default {
            let mut temp = m.clone();
            temp.update(d, false)?;
            m.reset = temp.value
        }
        let panel = Panel::builder(self.parent).build();
        let label = StaticText::builder(&panel).with_label(&self.name).build();
        #[cfg(windows)]
        let slider_host = Panel::builder(&panel).build();
        #[cfg(not(windows))]
        let parent = panel;
        #[cfg(windows)]
        let parent = slider_host;
        let slider = Slider::builder(&parent)
            .with_max_value(m.ticks)
            .with_value(m.position())
            .build();
        #[cfg(windows)]
        {
            uia::compose(slider_host, slider);
            panel.on_set_focus(move |e| {
                if slider_host.is_shown() {
                    slider_host.set_focus()
                }
                e.skip(true)
            });
        }
        #[cfg(not(windows))]
        let slider_host = slider;
        let edit = TextCtrl::builder(&panel)
            .with_style(TextCtrlStyle::ProcessEnter)
            .build();
        edit.show(false);
        // Created last: a screen reader may take the text before a control for its name.
        let value_label = self.value_label.then(|| {
            let text = StaticText::builder(&panel)
                // As in wxSlider. Aligned to the right, the soft edge of the last digit is cut off.
                .with_style(StaticTextStyle::AlignCenterHorizontal)
                .build();
            // Keep the width reserved by `fit` when the text changes.
            text.set_style_raw(text.get_style_raw() | ST_NO_AUTORESIZE);
            text
        });
        let layout = BoxSizer::builder(Orientation::Vertical).build();
        if let Some(text) = &value_label {
            let row = BoxSizer::builder(Orientation::Horizontal).build();
            row.add(&label, 1, SizerFlag::Expand, 0);
            row.add(text, 0, SizerFlag::Left, label.from_dip_int(LABEL_GAP));
            layout.add_sizer(&row, 0, SizerFlag::Expand, 0);
        } else {
            layout.add(&label, 0, SizerFlag::Expand, 0);
        }
        layout.add(&slider_host, 1, SizerFlag::Expand, 0);
        layout.add(&edit, 1, SizerFlag::Expand, 0);
        panel.set_sizer(layout, true);
        let x = ExactSlider(Rc::new(Inner {
            panel,
            label,
            value_label,
            slider,
            slider_host,
            edit,
            notify_hint: cfg!(windows) && self.notify_hint,
            m: RefCell::new(self.m),
            blur: Cell::default(),
            changed: RefCell::default(),
            error: RefCell::default(),
        }));
        x.fit();
        x.set_name(&self.name);
        x.sync(false);
        #[cfg(windows)]
        uia::install(&x, &self.name)?;
        x.bind();
        Ok(x)
    }
}
type Listeners<T> = RefCell<Vec<Rc<dyn Fn(T)>>>;
struct Inner {
    panel: Panel,
    label: StaticText,
    value_label: Option<StaticText>,
    slider: Slider,
    #[cfg(windows)]
    slider_host: Panel,
    #[cfg(not(windows))]
    slider_host: Slider,
    edit: TextCtrl,
    notify_hint: bool,
    m: RefCell<Model>,
    blur: Cell<bool>,
    changed: Listeners<f64>,
    error: Listeners<String>,
}
/// Cloneable handle. Native children are owned by their wx parent.
#[derive(Clone)]
pub struct ExactSlider(Rc<Inner>);
impl WxWidget for ExactSlider {
    fn handle_ptr(&self) -> *mut wxdragon::ffi::wxd_Window_t {
        self.0.panel.handle_ptr()
    }
    fn is_valid(&self) -> bool {
        self.0.panel.is_valid()
    }
    fn has_focus(&self) -> bool {
        self.0.slider_host.has_focus() || self.0.edit.has_focus()
    }
    fn enable(&self, enabled: bool) {
        if !enabled {
            self.finish(false, false)
        }
        self.0.panel.enable(enabled)
    }
    fn show(&self, shown: bool) {
        if !shown {
            self.finish(false, false)
        }
        self.0.panel.show(shown)
    }
    fn set_focus(&self) {
        if self.is_editing() {
            self.0.edit.set_focus()
        } else {
            self.0.slider_host.set_focus()
        }
    }
    fn set_name(&self, name: &str) {
        self.0.label.set_label(name);
        #[cfg(windows)]
        {
            let model = self.0.m.borrow().clone();
            uia::refresh(self, Some(name), &model);
        }
        for w in [&self.0.slider_host as &dyn WxWidget, &self.0.edit] {
            w.set_name(name);
            w.set_accessibility_label(name)
        }
        if self.0.value_label.is_some() {
            self.fit()
        }
    }
}
impl ExactSlider {
    /// Start a linear slider named “Value” from 0 to 100, initially at 0.
    /// Resolution and arrow step default to 1, page step to 10 and precision to 0.
    pub fn builder(parent: &dyn WxWidget) -> Builder<'_> {
        Builder {
            parent,
            name: "Value".into(),
            m: Model::default(),
            notify_hint: true,
            value_label: false,
            initial: None,
            default: None,
            detent: None,
        }
    }
    /// Return the committed value, even while the user is editing a draft.
    pub fn value(&self) -> f64 {
        self.0.m.borrow().value
    }
    /// Return whether the exact-entry field is active.
    pub fn is_editing(&self) -> bool {
        self.0.m.borrow().editing
    }
    /// Add a listener for user changes and explicitly requested programmatic notifications.
    pub fn on_value_changed(&self, f: impl Fn(f64) + 'static) {
        self.0.changed.borrow_mut().push(Rc::new(f))
    }
    /// Add a listener for rejected drafts. The message includes the allowed range.
    pub fn on_validation_error(&self, f: impl Fn(String) + 'static) {
        self.0.error.borrow_mut().push(Rc::new(f))
    }
    /// Snap an in-range value to the grid without calling change listeners.
    pub fn set_value(&self, v: f64) -> Result {
        self.set_value_notify(v, false)
    }
    /// Notify listeners only if requested and the snapped value changes.
    /// An active text draft is left intact.
    pub fn set_value_notify(&self, v: f64, notify: bool) -> Result {
        let fire = self.0.m.borrow_mut().update(v, notify)?;
        self.sync(fire);
        Ok(())
    }
    /// Set the 0-key target without changing the value. Pass None to disable it.
    pub fn set_detent(&self, value: impl Into<Option<f64>>) -> Result {
        self.0.m.borrow_mut().set_detent(value.into())
    }
    /// Effective target at the current resolution, or None if disabled or outside the current range.
    pub fn detent(&self) -> Option<f64> {
        self.0.m.borrow().detent()
    }
    /// Restore the configured default or initial value without calling change listeners.
    pub fn reset(&self) {
        let v = self.0.m.borrow().reset;
        let _ = self.set_value(v);
    }
    fn configure(&self, f: impl FnOnce(&mut Model)) -> Result {
        let mut m = self.0.m.borrow().clone();
        f(&mut m);
        m.configure()?;
        let ticks = m.ticks;
        *self.0.m.borrow_mut() = m;
        self.0.slider.set_range(0, ticks);
        self.sync(false);
        if self.0.value_label.is_some() {
            self.fit()
        }
        Ok(())
    }
    /// Set the minimum size. A value label gets room for every value in the range, so that it
    /// does not move while the value changes.
    fn fit(&self) {
        let x = &self.0;
        let size = x.slider_host.get_best_size();
        let other = x.edit.get_best_size();
        let name = x.label.get_best_size();
        let mut width = size.width.max(other.width);
        if let Some(text) = &x.value_label {
            let widest = (x.m.borrow().widest_displays().iter())
                .map(|s| text.get_text_extent(s).width)
                .max()
                .unwrap_or_default();
            text.set_min_size(Size::new(widest + text.from_dip_int(2), name.height));
            width = width.max(name.width + text.from_dip_int(LABEL_GAP + 2) + widest);
        }
        x.panel.set_min_size(Size::new(
            width,
            size.height.max(other.height) + name.height,
        ));
        x.panel.layout();
    }
    /// Atomically replace the range, clamping the current and reset values.
    pub fn set_range(&self, min: f64, max: f64) -> Result {
        self.configure(|m| {
            m.min = min;
            m.max = max
        })
    }
    /// Change the grid spacing and snap the current and reset values to the new grid.
    pub fn set_resolution(&self, r: f64) -> Result {
        self.configure(|m| m.resolution = r)
    }
    /// Change the displayed and accepted suffix without converting the value.
    pub fn set_unit(&self, u: &str) -> Result {
        self.configure(|m| m.unit = u.into())
    }
    /// Change the arrow-key increment to a positive finite value.
    pub fn set_step(&self, s: f64) -> Result {
        self.configure(|m| m.step = s)
    }
    /// Change the page-key increment to a positive finite value.
    pub fn set_page_step(&self, s: f64) -> Result {
        self.configure(|m| m.page = s)
    }
    fn notify(&self, v: f64) {
        let callbacks = self.0.changed.borrow().clone();
        for f in callbacks {
            f(v)
        }
    }
    fn sync(&self, fire: bool) {
        let m = self.0.m.borrow().clone();
        // Publish the engineering value to MSAA, the trackbar value map and
        // UIA before a native position change can notify AT. Otherwise a
        // reader reacting to the trackbar's own event reads the old value.
        self.0.slider_host.set_accessibility_value(&m.display());
        #[cfg(windows)]
        uia::annotate(self, &m);
        #[cfg(windows)]
        let published = uia::publish(self, None, &m);
        self.0.slider.set_value(m.position());
        if let Some(text) = &self.0.value_label {
            // An ampersand in the unit is no access key.
            text.set_label(&m.display().replace('&', "&&"))
        }
        #[cfg(windows)]
        if let Some(p) = published {
            p.announce(self, None, &m)
        }
        // Clear any old validation error without reintroducing an automatic
        // focus description when the window already manages the hint.
        self.0
            .slider_host
            .set_accessibility_description(if self.0.notify_hint { "" } else { ENTRY_HINT });
        if fire {
            self.notify(m.value)
        }
    }
    /// Show the editor and select the current number if the slider is visible and enabled.
    pub fn begin_edit(&self) {
        if !self.is_valid() || !self.is_enabled() || !self.is_shown() {
            return;
        }
        let draft = self.0.m.borrow_mut().begin();
        if let Some(s) = draft {
            #[cfg(windows)]
            uia::entry_used(self);
            self.0.blur.set(false);
            self.0.edit.change_value(&s);
            self.0.edit.show(true);
            self.0.edit.set_focus();
            self.0.slider_host.show(false);
            self.0.panel.layout();
            self.0.edit.select_all();
        }
    }
    /// Validate the draft and return focus to the slider. Invalid input leaves the value intact.
    pub fn commit_edit(&self) {
        self.finish(true, true)
    }
    /// Discard any draft and return focus to the slider.
    pub fn cancel_edit(&self) {
        self.finish(false, true)
    }
    fn finish(&self, apply: bool, focus: bool) {
        if !self.is_editing() {
            return;
        }
        self.0.blur.set(false);
        let text = apply.then(|| self.0.edit.get_value());
        let result = self.0.m.borrow_mut().finish(text.as_deref());
        self.sync(false);
        let error = result.err().map(|reason| {
            let m = self.0.m.borrow();
            format!(
                "{reason}. Allowed range is {} to {} {}.",
                m.min, m.max, m.unit
            )
        });
        if let Some(s) = &error {
            self.0.slider_host.set_accessibility_description(s)
        }
        self.0.slider_host.show(true);
        if focus {
            self.0.slider_host.set_focus()
        }
        self.0.edit.show(false);
        self.0.panel.layout();
        if let Some(s) = error {
            let callbacks = self.0.error.borrow().clone();
            for f in callbacks {
                f(s.clone())
            }
        } else if result == Ok(true) {
            self.notify(self.value())
        }
    }
    fn bind(&self) {
        let x = self.clone();
        self.0.slider_host.on_key_down(move |e| x.key(e, false));
        let x = self.clone();
        self.0.edit.on_key_down(move |e| x.key(e, true));
        let x = self.clone();
        self.0.slider.on_slider(move |_| {
            let pos = x.0.slider.value();
            let m = x.0.m.borrow();
            if pos == m.position() {
                return;
            }
            let v = m.at(pos);
            drop(m);
            let _ = x.set_value_notify(v, true);
        });
        let x = self.clone();
        self.0.slider_host.on_char_hook(move |e| x.key(e, false));
        let x = self.clone();
        self.0.edit.on_char_hook(move |e| x.key(e, true));
        let x = self.clone();
        self.0.edit.on_kill_focus(move |e| {
            x.0.blur.set(x.is_editing());
            e.skip(true)
        });
        // Let native Tab navigation finish before hiding its origin.
        let x = self.clone();
        self.0.panel.on_idle(move |e| {
            if x.0.blur.replace(false) && x.is_valid() && !x.0.edit.has_focus() {
                x.finish(false, false)
            }
            e.skip(true)
        });
    }
    fn key(&self, e: WindowEventData, editing: bool) {
        e.skip(true);
        let WindowEventData::Keyboard(k) = &e else {
            return;
        };
        if k.control_down() || k.alt_down() || k.meta_down() || k.shift_down() {
            return;
        }
        let code = k.get_key_code().unwrap_or_default();

        if matches!(code, WXK_RETURN | WXK_NUMPAD_ENTER) {
            e.skip(false);
            if editing {
                self.commit_edit()
            } else {
                self.begin_edit()
            }
            return;
        }
        if editing {
            if code == WXK_ESCAPE {
                e.skip(false);
                self.cancel_edit()
            }
            return;
        }
        if (code == i32::from(b'0') || code == WXK_NUMPAD0)
            && let Some(target) = self.detent()
        {
            e.skip(false);
            let _ = self.set_value_notify(target, true);
            return;
        }
        let mut m = self.0.m.borrow_mut();
        let delta = match code {
            WXK_UP | WXK_RIGHT | WXK_NUMPAD_UP | WXK_NUMPAD_RIGHT => m.step,
            WXK_DOWN | WXK_LEFT | WXK_NUMPAD_DOWN | WXK_NUMPAD_LEFT => -m.step,
            WXK_PAGEUP | WXK_NUMPAD_PAGEUP => m.page,
            WXK_PAGEDOWN | WXK_NUMPAD_PAGEDOWN => -m.page,
            WXK_HOME | WXK_NUMPAD_HOME => f64::NEG_INFINITY,
            WXK_END | WXK_NUMPAD_END => f64::INFINITY,
            _ => return,
        };
        e.skip(false);
        let fire = m.adjust(delta);
        drop(m);
        self.sync(fire)
    }
}
