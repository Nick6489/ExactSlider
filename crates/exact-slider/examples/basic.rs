use exact_slider::{ExactSlider, Mapping};
use wxdragon::prelude::*;
fn main() {
    wxdragon::main(|_| {
        let frame = Frame::builder()
            .with_title("ExactSlider")
            .with_size(Size::new(480, 550))
            .build();
        let p = Panel::builder(&frame).build();
        let s = BoxSizer::builder(Orientation::Vertical).build();

        let mut controls = Vec::new();
        for (name, min, max, v, r, step, page, precision, unit, map) in [
            (
                "Percentage",
                0.,
                100.,
                50.,
                1.,
                1.,
                10.,
                0,
                "%",
                Mapping::Linear,
            ),
            (
                "Gain",
                -60.,
                12.,
                -4.25,
                0.001,
                0.5,
                3.,
                3,
                "dB",
                Mapping::Linear,
            ),
            (
                "Frequency",
                20.,
                20000.,
                1000.,
                0.1,
                10.,
                100.,
                1,
                "Hz",
                Mapping::Logarithmic,
            ),
            ("Q", 0.1, 10., 0.707, 0.001, 0.1, 1., 3, "", Mapping::Linear),
        ] {
            let x = ExactSlider::builder(&p)
                .with_name(name)
                .with_range(min, max)
                .with_value(v)
                .with_detent(match name {
                    "Percentage" => Some(50.0),
                    "Gain" => Some(0.0),
                    _ => None,
                })
                .with_resolution(r)
                .with_step(step)
                .with_page_step(page)
                .with_precision(precision)
                .with_unit(unit)
                .with_mapping(map)
                .with_value_label(true)
                .build()
                .unwrap();

            s.add(&x, 0, SizerFlag::Expand | SizerFlag::All, 4);
            controls.push((x, name, unit));
        }
        let toggle = Button::builder(&p).with_label("Toggle Q").build();
        let q = controls[3].0.clone();
        toggle.on_click(move |_| q.enable(!q.is_enabled()));
        let update = Button::builder(&p)
            .with_label("Set gain to -6.125 dB")
            .build();
        let label = StaticText::builder(&p).with_label("Status").build();
        let status = TextCtrl::builder(&p)
            .with_style(TextCtrlStyle::ReadOnly)
            .build();
        status.set_accessibility_label("Status");
        for &(ref x, name, unit) in &controls {
            x.on_value_changed(move |v| status.change_value(&format!("{name} {v} {unit}")));
            x.on_validation_error(move |e| status.change_value(&e));
        }
        update.on_click(move |_| {
            controls[1].0.set_value(-6.125).unwrap();
            status.change_value("Gain set to -6.125 dB")
        });
        for b in [toggle, update] {
            s.add(&b, 0, SizerFlag::All, 4);
        }
        s.add(&label, 0, SizerFlag::All, 4);
        s.add(&status, 0, SizerFlag::Expand | SizerFlag::All, 4);
        p.set_sizer(s, true);
        frame.show(true);
    })
    .unwrap()
}
