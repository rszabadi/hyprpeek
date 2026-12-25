//! A text with figures that change all the time.
//!
//! A Label asks for another size with every new text, and then GTK measures the whole window. So an
//! invisible one, with a 0 for every digit, only sets the size. The Inscription on top of it shows the
//! text, and never asks for another size.

pub struct Figures {
    pub widget: gtk::Overlay,
    size: gtk::Label,
    text: gtk::Inscription,
}

impl Figures {
    /// The style has to give all digits the same width ("tnum").
    pub fn new(classes: &[&str]) -> Self {
        let size = gtk::Label::builder()
            .xalign(0.0)
            .opacity(0.0)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .css_classes(classes)
            .build();
        let text = gtk::Inscription::builder()
            .xalign(0.0)
            .yalign(0.0)
            .css_classes(classes)
            .build();
        let widget = gtk::Overlay::builder().child(&size).build();
        widget.add_overlay(&text);
        Self { widget, size, text }
    }

    /// More lines when there is no room for it in one.
    pub fn wrapping(classes: &[&str]) -> Self {
        let this = Self::new(classes);
        this.size.set_wrap(true);
        this.text.set_wrap_mode(gtk::pango::WrapMode::Word);
        this
    }

    pub fn show(&self, text: &str) {
        self.size
            .set_label(&text.replace(|c: char| c.is_ascii_digit(), "0"));
        self.text.set_text(Some(text));
    }
}
