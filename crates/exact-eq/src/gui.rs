use crate::{
    audio::{self, Params, Wave},
    dsp::limit,
};
use cpal::traits::*;
use exact_slider::{ExactSlider, Mapping::*};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, atomic::Ordering::Relaxed},
};
use wxdragon::prelude::*;

fn choice(p: &Panel, s: &BoxSizer, name: &str, items: &[&str]) -> Choice {
    let label = StaticText::builder(p).with_label(name).build();
    let c = Choice::builder(p).build();
    c.set_accessibility_label(name);
    for item in items {
        c.append(item)
    }
    if !items.is_empty() {
        c.set_selection(0)
    }
    s.add(&label, 0, SizerFlag::All, 2);
    s.add(&c, 0, SizerFlag::Expand | SizerFlag::All, 2);
    c
}
fn index(c: Choice) -> usize {
    c.get_selection().unwrap_or(0) as usize
}

pub fn run() {
    let frame = Frame::builder()
        .with_title("ExactEQ")
        .with_size(Size::new(550, 660))
        .build();
    let p = Panel::builder(&frame).build();
    let s = BoxSizer::builder(Orientation::Vertical).build();
    let host = cpal::default_host();
    let mut devices: Vec<_> = host.output_devices().into_iter().flatten().collect();
    if let Some(default) = host.default_output_device() {
        devices.retain(|d| d.id().is_err() || d.id() != default.id());
        devices.insert(0, default)
    }
    let device = choice(&p, &s, "Output device", &[]);
    for d in &devices {
        device.append(
            &d.description()
                .map(|x| x.name().to_string())
                .unwrap_or_else(|_| "Audio device".into()),
        )
    }
    if !devices.is_empty() {
        device.set_selection(0)
    }
    let source = choice(
        &p,
        &s,
        "Source",
        &["Pink noise", "White noise", "Sine", "Looping WAV"],
    );
    let open = Button::builder(&p).with_label("Choose WAV...").build();
    s.add(&open, 0, SizerFlag::All, 2);
    let kind = choice(
        &p,
        &s,
        "Filter",
        &[
            "Peaking EQ",
            "Low pass",
            "High pass",
            "Low shelf",
            "High shelf",
        ],
    );
    let params = Arc::new(Params::default());
    let mut sliders = Vec::new();
    for (i, (name, min, max, value, r, step, page, digits, unit, map, detent)) in [
        (
            "Filter frequency",
            20.,
            20000.,
            1000.,
            0.001,
            10.,
            100.,
            3,
            "Hz",
            Logarithmic,
            None,
        ),
        (
            "Filter gain",
            -18.,
            18.,
            0.,
            0.001,
            0.5,
            3.,
            3,
            "dB",
            Linear,
            Some(0.0),
        ),
        ("Q", 0.1, 10., 0.707, 0.001, 0.1, 1., 3, "", Linear, None),
        (
            "Output level",
            -60.,
            0.,
            -30.,
            0.01,
            1.,
            6.,
            2,
            "dB",
            Linear,
            None,
        ),
        (
            "Sine frequency",
            20.,
            20000.,
            1000.,
            0.001,
            10.,
            100.,
            3,
            "Hz",
            Logarithmic,
            None,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let x = ExactSlider::builder(&p)
            .with_name(name)
            .with_range(min, max)
            .with_value(value)
            .with_detent(detent)
            .with_resolution(r)
            .with_step(step)
            .with_page_step(page)
            .with_precision(digits)
            .with_unit(unit)
            .with_mapping(map)
            .build()
            .unwrap();
        s.add(&x, 0, SizerFlag::Expand | SizerFlag::All, 3);
        let a = params.clone();
        a.set(i, value);
        x.on_value_changed(move |v| a.set(i, v));
        sliders.push(x)
    }
    let bypass = CheckBox::builder(&p).with_label("Bypass filter").build();
    s.add(&bypass, 0, SizerFlag::All, 2);
    let play = Button::builder(&p).with_label("Play").build();
    let reset = Button::builder(&p)
        .with_label("Reset filter parameters")
        .build();
    let buttons = BoxSizer::builder(Orientation::Horizontal).build();
    for b in [play, reset] {
        buttons.add(&b, 0, SizerFlag::All, 3);
    }
    s.add_sizer(&buttons, 0, SizerFlag::Expand, 0);
    let label = StaticText::builder(&p).with_label("Status").build();
    s.add(&label, 0, SizerFlag::All, 2);
    let status = TextCtrl::builder(&p)
        .with_style(TextCtrlStyle::ReadOnly)
        .build();
    status.set_accessibility_label("Status");
    s.add(&status, 0, SizerFlag::Expand | SizerFlag::All, 2);
    for x in &sliders {
        x.on_validation_error(move |e| status.change_value(&e))
    }
    let sliders = Rc::new(sliders);
    let devices = Rc::new(devices);
    let update_range = {
        let devices = devices.clone();
        let a = params.clone();
        let xs = sliders.clone();
        move || {
            let rate = devices
                .get(index(device))
                .and_then(|d| d.default_output_config().ok())
                .map(|c| c.sample_rate())
                .filter(|r| *r >= 100);
            let max = limit(rate.unwrap_or(48000) as f64);
            for i in [0, 4] {
                let _ = xs[i].set_range(20., max);
                a.set(i, xs[i].value())
            }
            play.enable(rate.is_some());
            status.change_value(&rate.map_or_else(
                || "No usable output device. Sliders remain available.".into(),
                |rate| {
                    let key = if cfg!(target_os = "macos") {
                        "Return"
                    } else {
                        "Enter"
                    };
                    format!("Stopped. {rate} Hz. Press {key} on a slider for exact entry.")
                },
            ))
        }
    };
    update_range();
    device.on_selection_changed(move |_| update_range());
    let xs = sliders.clone();
    let a = params.clone();
    kind.on_selection_changed(move |_| {
        let k = index(kind);
        a.kind.store(k, Relaxed);
        xs[1].enable(!matches!(k, 1 | 2));
        xs[2].enable(k < 3)
    });
    let a = params.clone();
    bypass.on_toggled(move |_| a.bypass.store(bypass.is_checked(), Relaxed));
    let a = params.clone();
    let xs = sliders.clone();
    reset.on_click(move |_| {
        for i in 0..3 {
            xs[i].reset();
            a.set(i, xs[i].value())
        }
        status.change_value("Filter parameters reset")
    });
    let sine = sliders[4].clone();
    sine.enable(false);
    let a = params.clone();
    let select = move || {
        let i = index(source);
        sine.enable(i == 2);
        a.source.store(i, Relaxed)
    };
    let changed = select.clone();
    source.on_selection_changed(move |_| changed());
    let wave = Rc::new(RefCell::new(None));
    let slot = wave.clone();
    open.on_click(move |_| {
        let file = FileDialog::builder(&frame)
            .with_message("Choose WAV")
            .with_wildcard("WAV files|*.wav;*.WAV")
            .build();
        if file.show_modal() == ID_OK
            && let Some(path) = file.get_path()
        {
            match Wave::read(&path) {
                Ok(w) => {
                    *slot.borrow_mut() = Some(w);
                    source.set_selection(3);
                    select();
                    status.change_value(&format!("Loaded {path}"))
                }
                Err(e) => {
                    status.change_value(&format!("Cannot load WAV. {e}"));
                    status.set_focus()
                }
            }
        }
    });
    let stream = Rc::new(RefCell::new(None));
    let running = move |yes: bool| {
        device.enable(!yes);
        source.enable(!yes);
        open.enable(!yes);
        play.set_label(if yes { "Stop" } else { "Play" })
    };
    let a = params.clone();
    let slot = stream.clone();
    play.on_click(move |_| {
        if slot.borrow().is_some() {
            a.stop.store(true, Relaxed);
            status.change_value("Stopping...");
            return;
        }
        if let Some(d) = devices.get(index(device)) {
            match audio::play(d, a.clone(), wave.borrow().clone()) {
                Ok(handle) => {
                    *slot.borrow_mut() = Some(handle);
                    running(true);
                    status.change_value("Playing")
                }
                Err(e) => {
                    status.change_value(&format!("Cannot play. {e}"));
                    status.set_focus()
                }
            }
        }
    });
    let timer = Timer::new(&frame);
    let slot = stream.clone();
    timer.on_tick(move |_| {
        if slot.borrow().is_none() {
            return;
        }
        let failed = params.failed.load(Relaxed);
        if failed || params.silent.load(Relaxed) {
            slot.borrow_mut().take();
            running(false);
            if failed {
                status.change_value("Output stream failed. Choose another device or retry.");
                status.set_focus()
            } else {
                status.change_value("Stopped")
            }
        }
    });
    timer.start(80, false);
    frame.on_close(move |e| {
        timer.stop();
        stream.borrow_mut().take();
        e.skip(true)
    });
    p.set_sizer(s, true);
    frame.show(true);
}
