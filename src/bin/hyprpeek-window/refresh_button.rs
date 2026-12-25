//! The header button that sets how often everything refreshes.

use std::rc::Rc;

use gtk::glib::{self, clone};
use gtk::prelude::*;
use hyprpeek::view::text::plural;

/// The choices, the lightest first, and what each one costs compared with the default.
const CHOICES: [(u32, &str, &str); 3] = [
    (4, "Uses the least CPU. The default", "dim"),
    (2, "About one and a half times the CPU of 4 seconds", "dim"),
    (
        1,
        "About three times the CPU of 4 seconds. Smoothest graphs",
        "refresh-warning",
    ),
];

/// `pick` gets the seconds that the user chose.
pub fn refresh_button(seconds: u32, pick: impl Fn(u32) + 'static) -> gtk::MenuButton {
    let label = gtk::Label::new(None);
    let face = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    face.append(&gtk::Image::from_icon_name("alarm-symbolic"));
    face.append(&label);
    let button = gtk::MenuButton::builder()
        .child(&face)
        .css_classes(["refresh-button"])
        .build();
    let show = Rc::new(clone!(
        #[weak]
        button,
        move |seconds: u32| {
            label.set_label(&format!("{seconds} s"));
            let every = plural(seconds.into(), "second", "s");
            button.set_tooltip_text(Some(&format!("Refreshes every {every}")));
        }
    ));
    show(seconds);
    let current = std::cell::Cell::new(seconds);
    let pick = Rc::new(pick);
    // Built when it is first opened: most of the time nobody does.
    button.set_create_popup_func(move |button| {
        if button.popover().is_some() {
            return;
        }
        let popover = gtk::Popover::new();
        let (menu, checks) = menu(clone!(
            #[weak]
            popover,
            #[strong]
            show,
            #[strong]
            pick,
            move |seconds| {
                popover.popdown();
                show(seconds);
                pick(seconds);
            }
        ));
        checks(current.get());
        popover.set_child(Some(&menu));
        button.set_popover(Some(&popover));
    });
    button
}

/// The menu, and what puts the check mark next to a choice.
fn menu(pick: impl Fn(u32) + 'static) -> (gtk::Box, impl Fn(u32) + Clone) {
    let rows = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["theme-list"])
        .build();
    let checks = CHOICES.map(|(seconds, note, class)| {
        let title = gtk::Label::builder()
            .label(plural(seconds.into(), "second", "s"))
            .xalign(0.0)
            .build();
        let note = gtk::Label::builder()
            .label(note)
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(30)
            .css_classes(["refresh-note", class])
            .build();
        let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
        text.set_hexpand(true);
        text.append(&title);
        text.append(&note);
        let check = gtk::Image::from_icon_name("object-select-symbolic");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.append(&text);
        row.append(&check);
        rows.append(&row);
        (seconds, check)
    });
    let show = move |current: u32| {
        for (seconds, check) in &checks {
            check.set_opacity(if *seconds == current { 1.0 } else { 0.0 });
        }
    };
    rows.connect_row_activated(clone!(
        #[strong]
        show,
        move |_, row| {
            let index = usize::try_from(row.index()).unwrap_or_default();
            if let Some((seconds, ..)) = CHOICES.get(index) {
                show(*seconds);
                pick(*seconds);
            }
        }
    ));
    let title = gtk::Label::builder()
        .label("Refresh every")
        .xalign(0.0)
        .css_classes(["theme-group"])
        .build();
    let menu = gtk::Box::new(gtk::Orientation::Vertical, 0);
    menu.append(&title);
    menu.append(&rows);
    (menu, show)
}
