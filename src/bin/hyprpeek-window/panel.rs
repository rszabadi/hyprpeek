//! A panel: a box with its title cut into the top border, like a fieldset.
//!
//! There is no custom drawing: the border is made of plain boxes, each drawing one part of it with
//! CSS (see .panel in style.css), so every theme can colour and round it.
//!
//! ```text
//! ╭─ title ¹ ─────────── value ─╮   top: start edge, title, key, fill edge, value, end edge
//! │ child                       │   body: left, right (and bottom) border
//! ╰─ hints ─────────────────────╯   bottom: only when there are hints
//! ```

use gtk::prelude::*;

use crate::figures::Figures;

pub struct Panel {
    pub widget: gtk::Box,
    value: Figures,
}

impl Panel {
    /// `class` is its name in the stylesheet, `key` the one that shows and hides it.
    pub fn new(title: &str, key: &str, class: &str, child: &impl IsA<gtk::Widget>) -> Self {
        let value = Figures::new(&["panel-value"]);
        let shortcut = label(key, "panel-key");
        shortcut.set_valign(gtk::Align::Start);
        let top = gtk::Box::builder().css_classes(["panel-top"]).build();
        top.append(&edge("start"));
        top.append(&label(title, "panel-title"));
        top.append(&shortcut);
        top.append(&edge("fill"));
        top.append(&value.widget);
        top.append(&edge("end"));

        // Vertical, so the child gets the full width; it decides itself whether it grows taller.
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.add_css_class("panel-body");
        body.append(child);

        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        widget.set_css_classes(&["panel", class]);
        widget.append(&top);
        widget.append(&body);
        Self { widget, value }
    }

    /// The same with a line about its keys in the bottom border.
    pub fn with_hints(self, hints: &str) -> Self {
        if let Some(body) = self.widget.last_child() {
            body.add_css_class("open-bottom");
        }
        let hints = label(hints, "panel-hints");
        // Shortened on a narrow tile instead of making the panel wider than the tile.
        hints.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let bottom = gtk::Box::builder().css_classes(["panel-bottom"]).build();
        bottom.append(&edge("start"));
        bottom.append(&hints);
        bottom.append(&edge("fill"));
        bottom.append(&edge("end"));
        self.widget.append(&bottom);
        self
    }

    /// Text on the right of the top border, like the total CPU.
    pub fn set_value(&self, text: &str) {
        self.value.show(text);
        self.value.widget.set_visible(!text.is_empty());
    }
}

fn edge(part: &str) -> gtk::Box {
    gtk::Box::builder()
        .css_classes(["edge", part])
        .hexpand(part == "fill")
        .build()
}

fn label(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .css_classes([class])
        .build()
}
