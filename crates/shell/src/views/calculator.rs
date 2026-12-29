use crate::{
    calculator::Action,
    state::{Act, Field},
    ui::*,
};
use smooth_core::{color::rgb, Rect};

const LINE: f32 = 59.;
const KEYS: [[&str; 5]; 5] = [["AC", "(", ")", "%", "⌫"], ["7", "8", "9", "÷", "√"], ["4", "5", "6", "×", "^"], ["1", "2", "3", "−", "π"], ["0", ".", "Ans", "+", "="]];

pub fn draw(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let pad = &st.pad;
    let mut tape = a.cut_right((a.w * 0.42).round());
    a.cut_right(16.);
    let mut title = a.cut_top(36.);
    ui.icon_button(title.cut_left(36.), g::BACK, "Back to search", Act::Calculate(Action::Back)).tip = Some("Back to search   Esc".into());
    title.cut_left(5.);
    ui.text("Calculator", title, 17., 600, c.text);
    ui.right("Enter to copy", title.inset(4., 0.), 12., 400, c.dim);
    a.cut_top(10.);
    let mut display = a.cut_top(100.);
    ui.card(display);
    display = display.inset(14., 7.);
    let edit = display.cut_top(36.);
    let spot = ui.spot(edit, "Expression", 12., Act::Field(Field::Search));
    spot.role = Role::Field;
    spot.glow = None;
    ui.edit(edit, Field::Search, "Type a calculation", 16.);
    let mut answer = display;
    let value = match &pad.preview {
        None => "0",
        Some(Ok(row)) => row.result.as_str(),
        Some(Err(err)) => {
            if !pad.submitted && *err == "Check the expression" {
                ui.text("…", answer, 24., 500, c.dim);
            } else {
                ui.text(err, answer, 15., 600, c.bad);
            }
            ""
        }
    };
    if !value.is_empty() {
        if pad.preview.is_some() {
            let copy = answer.cut_right(if pad.notice == Some("Clipboard unavailable") { 157. } else { 84. }).inset(0., 7.);
            let (gl, label) = match pad.notice {
                Some("Copied") => (g::CHECK, "Copied"),
                Some(msg) => (g::COPY, msg),
                None => (g::COPY, "Copy"),
            };
            ui.button(copy, Some(gl), label, Kind::Normal, Act::Calculate(Action::Copy));
            answer.cut_right(8.);
        }
        let size = if ui.p.measure(value, 30., 600) > answer.w { 19. } else { 30. };
        ui.text(value, answer, size, 600, c.text);
    }
    a.cut_top(12.);
    let step = (a.h + 7.) / KEYS.len() as f32;
    for row in KEYS {
        for (key, r) in row.into_iter().zip(a.cut_top(step - 7.).columns(5, 7.)) {
            let (label, action) = match key {
                "AC" => ("Clear entry", Action::Reset),
                "⌫" => ("Backspace", Action::Erase),
                "=" => ("Equals", Action::Equals),
                "√" => ("Square root", Action::Insert("sqrt(")),
                "Ans" => ("Last answer", Action::Use(0)),
                _ => (key, Action::Insert(key)),
            };
            let disabled = key == "Ans" && pad.tape.is_empty();
            let mint = rgb(if c.dark { 0x75e2c1 } else { 0x126655 });
            let violet = rgb(if c.dark { 0xb6acff } else { 0x5037a2 });
            let (bg, fg) = match key {
                "=" => (c.accent, c.on_accent),
                "+" | "−" | "×" | "÷" => (c.accent.alpha(0.19), if c.dark { c.accent.mix(c.text, 0.35) } else { c.text }),
                "AC" | "⌫" => (mint.alpha(0.13), mint),
                "√" | "^" | "π" | "(" | ")" | "%" | "Ans" => (violet.alpha(0.13), if disabled { c.faint } else { violet }),
                _ => (c.card, c.text),
            };
            ui.p.fill(r, 14., bg);
            ui.center(key, r, if key.len() > 1 && key.is_ascii() { 15. } else { 20. }, 600, fg);
            if !disabled {
                ui.spot(r, label, 14., Act::Calculate(action));
            }
        }
        a.cut_top(7.);
    }
    let mut top = tape.cut_top(36.);
    ui.p.icon(g::CLOCK, top.cut_left(26.), 15., c.dim);
    top.cut_left(4.);
    ui.text("History", top, 15., 600, c.text);
    if !pad.tape.is_empty() {
        ui.button(top.cut_right(82.).inset(0., 2.), Some(g::DELETE), "Clear", Kind::Normal, Act::Calculate(Action::Clear));
    }
    tape.cut_top(10.);
    if pad.tape.is_empty() {
        ui.card(tape);
        ui.empty(tape, g::CALC, "No calculations yet", "Press = or Enter to save a result");
    } else {
        ui.text("Select a result to reuse it", tape.cut_bottom(26.).inset(6., 0.), 11.8, 400, c.dim);
        ui.out.body = Some((tape, LINE * pad.tape.len() as f32));
    }
}

pub fn body(ui: &mut Ui) {
    let c = ui.c;
    let mut a = ui.p.area();
    for (i, row) in ui.st.pad.tape.iter().enumerate() {
        let mut r = a.cut_top(LINE - 6.);
        a.cut_top(6.);
        ui.p.fill(r, 13., c.card);
        let edit = r.cut_right(42.);
        ui.icon_button(edit.center(32., 32.), g::EDIT, "Edit calculation", Act::Calculate(Action::Edit(i))).tip = Some("Edit calculation".into());
        ui.spot(r, &format!("{} = {}", row.expression, row.result), 13., Act::Calculate(Action::Use(i))).tip = Some("Use result".into());
        r = r.inset(13., 5.);
        ui.text(&row.expression, r.cut_top(19.), 12., 400, c.dim);
        ui.text(&row.result, r, 16., 600, c.text);
    }
}
