//! What goes inside the privacy panel. A click on a program shows it in the windows panel.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use hyprpeek::data::load::Load;
use hyprpeek::data::snapshot::{Privacy, Snapshot};
use hyprpeek::view::privacy;

use crate::table::List;

pub struct PrivacyView {
    pub widget: gtk::ScrolledWindow,
    pub list: List,
    sample: Rc<RefCell<Option<Sample>>>,
}

/// It is taken less often than the others, so it is kept with the names from its time.
struct Sample {
    privacy: Privacy,
    names: HashMap<u32, Arc<str>>,
}

impl PrivacyView {
    /// `pick` gets the processes of the program that was clicked.
    pub fn new(pick: impl Fn(&[u32]) + 'static) -> Self {
        let sample = Rc::new(RefCell::new(None::<Sample>));
        let shown = sample.clone();
        let list = List::new(move |key| {
            let shown = shown.borrow();
            let pids = shown
                .as_ref()
                .map(|sample| privacy::pids(&sample.privacy, key));
            drop(shown);
            if let Some(pids) = pids.filter(|pids| !pids.is_empty()) {
                pick(&pids);
            }
        });
        let widget = gtk::ScrolledWindow::builder()
            .child(&list.view)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        Self {
            widget,
            list,
            sample,
        }
    }

    pub fn keep(&self, privacy: Privacy, snapshot: &Snapshot) {
        let names = snapshot.processes().map(|p| (p.pid, (*p.name).into()));
        *self.sample.borrow_mut() = Some(Sample {
            privacy,
            names: names.collect(),
        });
    }

    /// Show what was kept last. Only the network speed is newer: that changes on every refresh.
    /// Returns what to say next to the title.
    pub fn update(&self, load: &Load) -> Option<String> {
        let sample = self.sample.borrow();
        let sample = sample.as_ref()?;
        let name_of = |pid| sample.names.get(&pid).cloned();
        self.list
            .update(privacy::rows(&sample.privacy, load, name_of));
        Some(privacy::warning(&sample.privacy))
    }
}
