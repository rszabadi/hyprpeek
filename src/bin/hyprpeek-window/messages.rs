//! What appears on top of the panels: a short message, and the question before something ends.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gtk::glib::{self, clone};
use gtk::prelude::*;
use gtk::{Align, accessible};

use crate::table::shortcut;
use crate::window::MainWindow;

/// How long a message stays.
const MESSAGE_TIME: Duration = Duration::from_secs(5);

/// The message at the bottom of the window. A new one takes the place of the last.
pub struct Toast {
    pub widget: gtk::Revealer,
    text: gtk::Label,
    timer: RefCell<Option<glib::SourceId>>,
}

impl Toast {
    pub fn new() -> Rc<Self> {
        let text = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["heading"])
            .build();
        let close = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .css_classes(["circular", "flat"])
            .valign(Align::Center)
            .tooltip_text("Close")
            .build();
        let toast = gtk::Box::builder().css_name("toast").build();
        toast.append(&text);
        toast.append(&close);
        let widget = gtk::Revealer::builder()
            .child(&toast)
            .transition_type(gtk::RevealerTransitionType::SlideUp)
            .halign(Align::Center)
            .valign(Align::End)
            .visible(false) // or GTK gets it ready at the start
            .build();
        close.connect_clicked(clone!(
            #[weak]
            widget,
            move |_| widget.set_reveal_child(false)
        ));
        Rc::new(Self {
            widget,
            text,
            timer: RefCell::default(),
        })
    }

    pub fn hide(&self) {
        self.widget.set_reveal_child(false);
    }

    pub fn show(self: &Rc<Self>, message: &str) {
        self.text.set_label(message);
        self.widget.set_visible(true);
        self.widget.set_reveal_child(true);
        let timer = glib::timeout_add_local_once(
            MESSAGE_TIME,
            clone!(
                #[weak(rename_to = this)]
                self,
                move || {
                    this.timer.take();
                    this.widget.set_reveal_child(false);
                }
            ),
        );
        if let Some(old) = self.timer.replace(Some(timer)) {
            old.remove();
        }
    }
}

/// A possible answer: the text of its button, its style, and what it stands for. Without that it only
/// closes the question, like Escape.
pub type Answer<'a, T> = (&'a str, &'a str, Option<T>);

impl MainWindow {
    /// Ask something, and call `then` with the answer. The first answer is the lowest button, and the
    /// suggested one gets the keyboard.
    pub fn ask<T: Copy + 'static>(
        self: &Rc<Self>,
        heading: &str,
        body: &str,
        answers: &[Answer<T>],
        then: impl Fn(&Rc<Self>, T) + 'static,
    ) {
        let text = |text: &str, class| {
            gtk::Label::builder()
                .label(text)
                .css_classes([class])
                .wrap(true)
                .max_width_chars(32)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .justify(gtk::Justification::Center)
                .build()
        };
        let (heading, body) = (text(heading, "title-2"), text(body, "body"));
        let sheet = gtk::Box::builder()
            .css_name("sheet")
            .orientation(gtk::Orientation::Vertical)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .build();
        sheet.append(&heading);
        sheet.append(&body);
        // It covers the window, so a click beside the question does nothing.
        let dialog = gtk::Box::builder()
            .css_name("dialog")
            .accessible_role(gtk::AccessibleRole::AlertDialog)
            .build();
        dialog.update_relation(&[
            accessible::Relation::LabelledBy(&[heading.upcast_ref()]),
            accessible::Relation::DescribedBy(&[body.upcast_ref()]),
        ]);
        dialog.append(&sheet);

        let close = clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            dialog,
            move || {
                this.overlay.remove_overlay(&dialog);
                this.page.set_can_focus(true);
                this.windows.table.view.grab_focus();
            }
        );
        let then = Rc::new(then);
        for (label, style, answer) in answers {
            let button = gtk::Button::builder()
                .label(*label)
                .css_classes([*style])
                .build();
            sheet.insert_child_after(&button, Some(&body));
            let (close, then, answer) = (close.clone(), then.clone(), *answer);
            button.connect_clicked(clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    close();
                    if let Some(answer) = answer {
                        then(&this, answer);
                    }
                }
            ));
        }
        let keys = gtk::ShortcutController::new();
        keys.add_shortcut(shortcut("Escape", close));
        dialog.add_controller(keys);

        self.overlay.add_overlay(&dialog);
        self.page.set_can_focus(false); // Tab stays with the question
        let mut buttons =
            std::iter::successors(sheet.first_child(), |widget| widget.next_sibling());
        if let Some(suggested) = buttons.find(|widget| widget.has_css_class("suggested-action")) {
            suggested.grab_focus();
        }
    }
}
