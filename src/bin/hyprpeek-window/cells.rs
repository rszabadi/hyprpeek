//! The widgets that show one row, or one column of it.
//!
//! Any text or CSS class that is set costs GTK a new layout, even when it is the same as before.
//! So everything in here compares first, and only touches what is different.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::{accessible, pango};
use hyprpeek::data::state::Column;
use hyprpeek::view::rows::{Icon, Line, Numbers, Tone};
use hyprpeek::view::text::size;

use crate::pictures;

/// Pixels that a row moves to the right for every row it is inside of.
const INDENT: i32 = 20;
/// Between a name and its detail. An en space is about 8 pixels wide in any font.
const GAP: char = '\u{2002}';
/// Zero would mean that there is nothing special about the text.
const INVISIBLE: u16 = 1;
/// How much room the names in a table ask for, in characters. More than this only if there is some.
const NAME_WIDTH: u32 = 12;

pub enum RowCell {
    Name(NameCell),
    Number(NumberCell),
}

impl RowCell {
    pub fn widget(&self) -> &gtk::Widget {
        match self {
            Self::Name(cell) => cell.widget.upcast_ref(),
            Self::Number(cell) => cell.widget.upcast_ref(),
        }
    }

    pub fn show(&self, line: &Line) {
        match self {
            Self::Name(cell) => cell.show(line),
            Self::Number(cell) => cell.show(line),
        }
    }

    /// The screen has another scale now: the picture was made for the old one.
    pub fn renew_icon(&self) {
        if let Self::Name(cell) = self
            && let Some(line) = &*cell.shown.borrow()
        {
            cell.show_icon(line.values.icon.as_ref());
        }
    }

    /// Whether this is what opens and closes the row.
    pub fn is_arrow(&self, widget: &gtk::Widget) -> bool {
        matches!(self, Self::Name(cell) if cell.arrow.upcast_ref::<gtk::Widget>() == widget)
    }
}

/// A text that is shortened when there is no room for it. Unlike a Label, an Inscription never asks
/// for another size when the text changes.
fn text() -> gtk::builders::InscriptionBuilder {
    gtk::Inscription::builder()
        .min_chars(0)
        .text_overflow(gtk::InscriptionOverflow::EllipsizeEnd)
}

/// A number.
pub struct NumberCell {
    widget: gtk::Inscription,
    column: Column,
    text: RefCell<String>,
    /// How strongly it is shaded, and whether its text is dim.
    look: Cell<Option<(u8, bool)>>,
}

impl NumberCell {
    pub fn new(column: Column) -> Self {
        Self {
            widget: text().xalign(1.0).build(),
            column,
            text: RefCell::default(),
            look: Cell::default(),
        }
    }

    fn show(&self, line: &Line) {
        let numbers = line.values.numbers.as_ref();
        let text = numbers.map_or_else(String::new, |numbers| self.text(numbers, line));
        if *self.text.borrow() != text {
            self.widget.set_text(Some(&text));
            *self.text.borrow_mut() = text;
        }
        let heat = numbers.map_or(0, |numbers| match self.column {
            Column::Cpu => numbers.cpu_heat,
            Column::Memory => numbers.memory_heat,
            _ => 0,
        });
        let is_dim = line.key.is_heading();
        if self.look.replace(Some((heat, is_dim))) != Some((heat, is_dim)) {
            let heat = ["heat-0", "heat-1", "heat-2", "heat-3", "heat-4"][usize::from(heat)];
            let classes = ["cell", heat, "dim"];
            let count = if is_dim { 3 } else { 2 };
            self.widget.set_css_classes(&classes[..count]);
        }
    }

    fn text(&self, numbers: &Numbers, line: &Line) -> String {
        let unknown = || "?".to_owned();
        match self.column {
            Column::Cpu => numbers.cpu.map_or_else(unknown, |cpu| format!("{cpu:.1}%")),
            Column::Memory => numbers.memory.map_or_else(unknown, size),
            Column::Pid => numbers.pid.map_or_else(String::new, |pid| pid.to_string()),
            Column::Name => line.values.name.clone(),
        }
    }
}

/// An arrow for opening it, icon, name and a dim detail, plus a text on the right in lists.
///
/// The detail starts where the name ends, but measuring every new name for that costs more than all
/// the rest. So the detail lies on top of the name, and starts with an invisible copy of it.
pub struct NameCell {
    widget: gtk::Box,
    arrow: gtk::Image,
    icon: gtk::Image,
    name: gtk::Inscription,
    detail: gtk::Inscription,
    info: Option<gtk::Label>,
    shown: RefCell<Option<Line>>,
}

impl NameCell {
    pub fn new(is_list: bool) -> Self {
        let arrow = gtk::Image::builder()
            .pixel_size(16)
            .css_classes(["arrow"])
            .build();
        let icon = gtk::Image::builder()
            .pixel_size(if is_list { 16 } else { 20 })
            .visible(false)
            .build();
        // Centred, because an Inscription draws a shortened text at the top of its space.
        let name = text()
            .nat_chars(if is_list { 0 } else { NAME_WIDTH })
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        let detail = text()
            .valign(gtk::Align::Center)
            .css_classes(["dim"])
            .build();
        let texts = gtk::Grid::builder()
            .column_spacing(8)
            .valign(gtk::Align::Center)
            .build();
        texts.attach(&icon, 0, 0, 1, 1);
        texts.attach(&name, 1, 0, 1, 1);
        texts.attach(&detail, 1, 0, 1, 1);
        let info = is_list.then(|| {
            let info = gtk::Label::builder()
                .xalign(1.0)
                .css_classes(["info"])
                .build();
            texts.attach(&info, 2, 0, 1, 1);
            info
        });
        let widget = gtk::Box::builder()
            .spacing(4)
            .css_classes(["cell", "name"])
            .build();
        widget.append(&arrow);
        widget.append(&texts);
        Self {
            widget,
            arrow,
            icon,
            name,
            detail,
            info,
            shown: RefCell::default(),
        }
    }

    fn show(&self, line: &Line) {
        let old = self.shown.replace(Some(line.clone()));
        let changed =
            |differs: fn(&Line, &Line) -> bool| old.as_ref().is_none_or(|old| differs(old, line));
        let values = &line.values;
        if changed(|a, b| a.depth != b.depth) {
            let depth = i32::try_from(line.depth).unwrap_or_default();
            self.arrow.set_margin_start(depth * INDENT);
        }
        if changed(|a, b| a.open != b.open) {
            self.arrow.set_icon_name(line.open.map(|is_open| {
                if is_open {
                    "pan-down-symbolic"
                } else {
                    "pan-end-symbolic"
                }
            }));
        }
        if changed(|a, b| a.key.is_heading() != b.key.is_heading()) {
            self.show_as_heading(line.key.is_heading());
        }
        let has_new_name = changed(|a, b| a.values.name != b.values.name);
        if has_new_name {
            self.name.set_text(Some(&values.name));
        }
        if has_new_name
            || changed(|a, b| a.values.detail != b.values.detail)
            || changed(|a, b| a.key.is_heading() != b.key.is_heading())
        {
            self.show_detail(line);
        }
        if changed(|a, b| a.values.tooltip != b.values.tooltip) {
            let tooltip = Some(values.tooltip.as_str()).filter(|text| !text.is_empty());
            self.widget.set_tooltip_text(tooltip);
        }
        if changed(|a, b| a.values.icon != b.values.icon) {
            self.show_icon(values.icon.as_ref());
        }
        if changed(|a, b| a.values.tone != b.values.tone) {
            self.icon.set_css_classes(tone_class(values.tone));
        }
        let Some(info) = &self.info else {
            return;
        };
        if changed(|a, b| a.values.info != b.values.info) {
            info.set_label(&values.info);
        }
        if changed(|a, b| a.values.tone != b.values.tone) {
            info.set_css_classes(&[&["info"], tone_class(values.tone)].concat());
        }
    }

    fn show_detail(&self, line: &Line) {
        let (name, detail) = (&line.values.name, &line.values.detail);
        if detail.is_empty() {
            self.detail.set_text(None);
            return;
        }
        let mut copy = vec![pango::AttrInt::new_foreground_alpha(INVISIBLE)];
        if line.key.is_heading() {
            copy.push(pango::AttrInt::new_weight(pango::Weight::Bold)); // like `.section`
        }
        let attributes = pango::AttrList::new();
        for mut attribute in copy {
            attribute.set_end_index(u32::try_from(name.len()).unwrap_or(u32::MAX));
            attributes.insert(attribute);
        }
        self.detail.set_attributes(Some(&attributes));
        self.detail.set_text(Some(&format!("{name}{GAP}{detail}")));
        self.detail
            .update_property(&[accessible::Property::Label(detail)]);
    }

    fn show_icon(&self, icon: Option<&Icon>) {
        self.icon.set_visible(icon.is_some());
        match icon {
            Some(Icon::Named(name)) => self.icon.set_icon_name(Some(name)),
            Some(Icon::File(path)) => {
                let size = self.icon.pixel_size() * self.icon.scale_factor();
                self.icon.set_paintable(Some(&pictures::find(path, size)));
            }
            None => {}
        }
    }

    fn show_as_heading(&self, is_heading: bool) {
        let (row, name): (&[&str], &[&str]) = if is_heading {
            (&["cell", "name", "heading"], &["section"])
        } else {
            (&["cell", "name"], &[])
        };
        self.widget.set_css_classes(row);
        self.name.set_css_classes(name);
    }
}

impl Drop for NameCell {
    fn drop(&mut self) {
        // GTK 4.18 doesn't free the attributes of an Inscription, and rows come and go all day.
        self.detail.set_attributes(None);
    }
}

fn tone_class(tone: Tone) -> &'static [&'static str] {
    match tone {
        Tone::Plain => &[],
        Tone::Dim => &["dim"],
        Tone::Recording => &["recording"],
        Tone::Running => &["running"],
    }
}
