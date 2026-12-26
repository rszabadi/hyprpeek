//! What goes inside the windows panel: the table, or a line saying the filter found nothing.

use std::cell::{Cell, RefCell};
use std::process;
use std::rc::Rc;
use std::sync::Arc;

use gtk::gio;
use gtk::prelude::*;
use hyprpeek::data::snapshot::Snapshot;
use hyprpeek::view::rows::{Row, filter};
use hyprpeek::view::windows::{self, Target};

use crate::table::Table;

/// The entries of the menu on a row, and the actions behind them.
const MENU: [(&str, &str); 4] = [
    ("Go to window", "win.go-to-window"),
    ("End task…", "win.end-task"),
    ("Copy PID", "win.copy-pid"),
    ("Copy command", "win.copy-command"),
];

pub struct WindowsView {
    pub widget: gtk::Stack,
    pub table: Rc<Table>,
    /// What is wrong with the list, if anything.
    note: gtk::Label,
    empty: gtk::Label,
    snapshot: RefCell<Option<Arc<Snapshot>>>,
    /// All of them, whatever the filter says.
    rows: RefCell<Vec<Row>>,
    filter: RefCell<String>,
    is_empty: Cell<bool>,
}

impl WindowsView {
    /// `go_to` gets what Enter or a double click on a window's row is about.
    pub fn new(go_to: impl Fn(&Target) + 'static) -> Rc<Self> {
        Rc::new_cyclic(|view: &std::rc::Weak<Self>| {
            let view = view.clone();
            let on_activate = move |_: &_| {
                let target = view.upgrade().and_then(|view| view.selected_target());
                let target = target.filter(|target| !target.windows.is_empty());
                target.inspect(&go_to).is_some()
            };
            let table = Table::new(on_activate, menu());
            let note = gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .visible(false)
                .margin_start(8)
                .margin_top(6)
                .css_classes(["dim"])
                .build();
            let scroller = gtk::ScrolledWindow::builder()
                .child(&table.view)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_width(true)
                .vexpand(true)
                .build();
            let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
            page.append(&note);
            page.append(&scroller);
            let empty = gtk::Label::builder()
                .wrap(true)
                .justify(gtk::Justification::Center)
                .css_classes(["dim", "empty-state"])
                .build();
            let widget = gtk::Stack::builder().hexpand(true).vexpand(true).build();
            widget.add_named(&page, Some("table"));
            widget.add_named(&empty, Some("empty"));
            Self {
                widget,
                table,
                note,
                empty,
                snapshot: RefCell::default(),
                rows: RefCell::default(),
                filter: RefCell::default(),
                is_empty: Cell::default(),
            }
        })
    }

    /// `rows` are the ones for this snapshot.
    pub fn update(&self, snapshot: Arc<Snapshot>, rows: Vec<Row>, desktop: &str) {
        *self.rows.borrow_mut() = rows;
        // Where grouping should work the banner explains it; elsewhere this is just how it is.
        let is_normal = snapshot.windows_from.is_some() || snapshot.problem.is_some();
        if is_normal == self.note.is_visible() {
            let note = match desktop {
                "KDE" => "Grouping by window needs Plasma 6.7 or newer".to_owned(),
                _ => format!("{desktop} does not tell apps which windows are open"),
            };
            self.note.set_label(&note);
            self.note.set_visible(!is_normal);
        }
        *self.snapshot.borrow_mut() = Some(snapshot);
        self.show_rows();
    }

    pub fn set_filter(&self, text: &str) {
        text.trim().clone_into(&mut self.filter.borrow_mut());
        self.show_rows();
    }

    pub fn is_filtered(&self) -> bool {
        !self.filter.borrow().is_empty()
    }

    fn show_rows(&self) {
        let wanted = self.filter.borrow().clone();
        let rows = filter(&self.rows.borrow(), &wanted);
        let is_empty = rows.is_empty() && !wanted.is_empty();
        self.table.update(rows);
        if is_empty {
            let text =
                format!("Nothing matches “{wanted}”\nThe filter looks at names, commands and pids");
            self.empty.set_label(&text);
        }
        if self.is_empty.replace(is_empty) != is_empty {
            self.widget
                .set_visible_child_name(if is_empty { "empty" } else { "table" });
        }
    }

    /// What the actions work on: the selected row.
    pub fn selected_target(&self) -> Option<Target> {
        let line = self.table.selected()?;
        let snapshot = self.snapshot.borrow();
        let (name, detail) = (&line.values.name, &line.values.detail);
        windows::target(snapshot.as_deref()?, &line.key, process::id(), name, detail)
    }

    /// Calls it whenever the actions may work on something else.
    pub fn connect_changed(&self, changed: impl Fn() + 'static) {
        self.table.connect_selected(changed);
    }

    pub fn with_snapshot<T>(&self, look: impl FnOnce(&Snapshot) -> T) -> Option<T> {
        self.snapshot.borrow().as_deref().map(look)
    }

    /// Go to the first of these processes that is there.
    pub fn reveal(&self, pids: &[u32]) -> bool {
        self.table.reveal(|row| {
            let numbers = row.values.numbers.as_ref();
            numbers
                .and_then(|numbers| numbers.pid)
                .is_some_and(|pid| pids.contains(&pid))
        })
    }
}

fn menu() -> gio::MenuModel {
    let menu = gio::Menu::new();
    for (label, action) in MENU {
        let entry = gio::MenuItem::new(Some(label), Some(action));
        entry.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        menu.append_item(&entry);
    }
    menu.upcast()
}
