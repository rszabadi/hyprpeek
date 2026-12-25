//! What you can do with a row: go to its window, close or end it, copy.

use std::rc::Rc;
use std::time::Duration;

use gtk::gio;
use gtk::glib::{self, clone};
use gtk::prelude::*;
use hyprpeek::data::processes::{Signal, signal_processes};
use hyprpeek::data::state::Panel;
use hyprpeek::view::text::plural;
use hyprpeek::view::windows::Target;

use crate::window::{MainWindow, action};

/// Until the list shows what an action did.
const FOLLOW_UP: Duration = Duration::from_millis(500);

/// How to end something.
#[derive(Clone, Copy)]
enum Ending {
    /// Ask the desktop to close the windows.
    Close,
    Terminate,
    Kill,
}

impl MainWindow {
    pub fn add_actions(self: &Rc<Self>) {
        type Run = fn(&Rc<MainWindow>, Target);
        // Name, what it does, and whether it can do that.
        type Can = fn(&Target) -> bool;
        let actions: [(&str, Run, Can); 4] = [
            ("end-task", Self::confirm_end, |_| true),
            (
                "go-to-window",
                |this, target| this.go_to(&target),
                |target| !target.windows.is_empty(),
            ),
            (
                "copy-pid",
                |this, target| this.copy(&target.procs[0].pid.to_string(), "PID"),
                |target| !target.procs.is_empty(),
            ),
            (
                "copy-command",
                |this, target| this.copy(&target.procs[0].cmdline, "command"),
                |target| target.procs.first().is_some_and(|p| !p.cmdline.is_empty()),
            ),
        ];
        let actions: Rc<[(gio::SimpleAction, Can)]> = actions
            .into_iter()
            .map(|(name, run, can)| {
                let run = clone!(
                    #[weak(rename_to = this)]
                    self,
                    move || {
                        let target = this.windows.selected_target();
                        target
                            .filter(can)
                            .into_iter()
                            .for_each(|target| run(&this, target));
                    }
                );
                (action(&self.window, name, run), can)
            })
            .collect();
        // After every refresh too: that selects the row again.
        let update = clone!(
            #[weak(rename_to = this)]
            self,
            move || {
                let target = this.windows.selected_target();
                for (action, can) in &*actions {
                    action.set_enabled(target.as_ref().is_some_and(can));
                }
            }
        );
        update();
        self.windows.connect_changed(update);
    }

    pub fn go_to(&self, target: &Target) {
        let Some(window) = target.windows.first() else {
            return;
        };
        if !self.desktop.focus_window(*window) {
            self.toast.show(&format!(
                "{} could not switch to {}",
                self.desktop.name, target.name
            ));
        }
    }

    fn copy(&self, text: &str, what: &str) {
        self.window.clipboard().set_text(text);
        self.toast.show(&format!("Copied the {what}"));
    }

    /// A program clicked in the privacy panel: select it in the windows panel.
    pub fn show_in_windows(self: &Rc<Self>, pids: &[u32]) {
        if self.is_hidden(Panel::Windows) {
            self.toggle_panel(Panel::Windows);
        }
        if self.windows.reveal(pids) {
            return;
        }
        if self.windows.is_filtered() {
            self.filter.set_text(""); // it may hide the row
            self.windows.set_filter("");
            if self.windows.reveal(pids) {
                return;
            }
        }
        self.toast.show("It is not running any more");
    }

    fn confirm_end(self: &Rc<Self>, target: Target) {
        let detail = match target.detail.char_indices().nth(120) {
            Some((end, _)) => &target.detail[..end],
            None => &target.detail,
        };
        let detail = if detail.is_empty() {
            String::new()
        } else {
            format!("{detail}\n\n")
        };
        let procs = plural(target.procs.len() as u64, "process", "es");
        let is_window = !target.windows.is_empty();
        let (heading, body, choice) = if is_window {
            let windows = plural(target.windows.len() as u64, "window", "s");
            let mut body = format!(
                "{detail}Close asks the app to close {windows}, like the × button, so it can still \
                 ask about unsaved work."
            );
            if !target.procs.is_empty() {
                body +=
                    &format!(" Force end stops its {procs} right away, and unsaved work is lost.");
            }
            (
                format!("Close {}?", target.name),
                body,
                ("Close", Ending::Close),
            )
        } else {
            let body = format!(
                "{detail}{procs}: {}.\n\nEnd asks them to quit. Force end stops them right away, \
                 and unsaved work is lost.",
                names(&target)
            );
            (
                format!("End {}?", target.name),
                body,
                ("End", Ending::Terminate),
            )
        };
        let mut answers = vec![
            ("Cancel", "", None),
            (choice.0, "suggested-action", Some(choice.1)),
        ];
        if !target.procs.is_empty() {
            answers.push(("Force end", "destructive-action", Some(Ending::Kill)));
        }
        // It gets the target that was confirmed: the list may change while the question is open.
        self.ask(&heading, &body, &answers, move |this, ending| {
            this.end(&target, ending)
        });
    }

    fn end(self: &Rc<Self>, target: &Target, ending: Ending) {
        let message = match ending {
            Ending::Close => self.close(target),
            Ending::Terminate => send(target, Signal::TERM),
            Ending::Kill => send(target, Signal::KILL),
        };
        self.toast.show(&message);
        glib::timeout_add_local_once(
            FOLLOW_UP,
            clone!(
                #[weak(rename_to = this)]
                self,
                move || this.refresh()
            ),
        );
    }

    fn close(&self, target: &Target) -> String {
        let windows = target.windows.iter();
        let refused = windows
            .filter(|window| !self.desktop.close_window(**window))
            .count();
        let name = &target.name;
        if refused == 0 {
            return format!("Asked {name} to close");
        }
        let refused = plural(refused as u64, "window", "s");
        format!(
            "Asked {name} to close. {} refused {refused}",
            self.desktop.name
        )
    }
}

fn send(target: &Target, signal: Signal) -> String {
    // Not how many: the rest of a tree often goes by itself, before its turn.
    let (sent, failed) = signal_processes(&target.procs, signal);
    let name = &target.name;
    let message = if signal == Signal::TERM {
        format!("Asked {name} to quit")
    } else {
        format!("Force ended {name}")
    };
    match failed.first() {
        Some(first) if sent == 0 => format!("Could not end {name}: {first}"),
        Some(first) => format!("{message}. {} failed: {first}", failed.len()),
        None => message,
    }
}

/// The first processes by name, and how many more there are.
fn names(target: &Target) -> String {
    const SHOWN: usize = 6;
    let names: Vec<&str> = target.procs.iter().take(SHOWN).map(|p| &*p.name).collect();
    match target.procs.len().saturating_sub(SHOWN) {
        0 => names.join(", "),
        more => format!("{} and {more} more", names.join(", ")),
    }
}
