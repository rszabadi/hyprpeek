//! The refresh loop. Samples are taken on another thread, so the window never stands still.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use gtk::gio;
use gtk::glib::{self, ControlFlow, clone};
use gtk::prelude::*;
use hyprpeek::data::desktop::Desktop;
use hyprpeek::data::load::Load;
use hyprpeek::data::privacy::Watcher;
use hyprpeek::data::snapshot::{Collector, Privacy, Snapshot};
use hyprpeek::data::state::Panel;
use hyprpeek::view::rows::Row;
use hyprpeek::view::windows;

use crate::looks::Looks;
use crate::table::ROW_HEIGHT;
use crate::window::MainWindow;

/// Seconds. Reading who records and who is online costs the most: never more often than this.
const PRIVACY_INTERVAL: u32 = 4;
/// Seconds. The graphs show the last two minutes, whatever the refresh rate.
const HISTORY: u32 = 120;
/// CPU use needs two samples: the second one comes early.
const FIRST_FOLLOW_UP: Duration = Duration::from_secs(1);
/// Without an answer by then, the window opens empty.
const FIRST_SAMPLE_WAIT: Duration = Duration::from_millis(100);
/// Pixels of the window that aren't rows: the header and the panels above them.
const NOT_ROWS: i32 = 380;

/// The first sample, taken while GTK starts, and what took it.
pub type First = Receiver<io::Result<(Sampler, Sample)>>;

/// Two threads can't share it, so it goes to the other one and comes back with the sample.
pub struct Sampler {
    collector: Collector,
    looks: Looks,
}

pub struct Sample {
    snapshot: Arc<Snapshot>,
    /// What the windows panel shows of it.
    rows: Vec<Row>,
    /// Only in some of them.
    privacy: Option<Privacy>,
}

/// Where the refresh loop is.
pub struct Sampling {
    /// None while it is away, taking a sample.
    sampler: RefCell<Option<Sampler>>,
    /// Where the icons of the apps come from.
    icon_theme: String,
    is_under_way: Cell<bool>,
    /// False: the last update isn't on screen yet.
    is_drawn: Cell<bool>,
    /// Updates were skipped because nobody could see the window.
    has_missed: Cell<bool>,
    /// What the graphs don't have yet.
    unseen: RefCell<VecDeque<Load>>,
    /// Refreshes since the privacy panel was last read.
    since_privacy: Cell<Option<u32>>,
    timer: RefCell<Option<glib::SourceId>>,
    is_watching: Cell<bool>,
}

/// Start on the first sample. The looks come once GTK knows the icon theme.
pub fn first_sample(desktop: Arc<Desktop>, interval: u32, looks: Receiver<Looks>) -> First {
    let (sender, first) = mpsc::channel();
    thread::spawn(move || {
        let result = Collector::new(desktop).and_then(|mut collector| {
            let snapshot = collector.collect(seconds(interval))?;
            Ok((collector, snapshot))
        });
        let Ok(looks) = looks.recv() else {
            return; // there won't be a window
        };
        let result = result.map(|(collector, snapshot)| {
            let mut sampler = Sampler { collector, looks };
            let sample = sampler.look_up(snapshot);
            (sampler, sample)
        });
        let _ = sender.send(result); // the window may be closed already
    });
    first
}

fn seconds(interval: u32) -> Duration {
    Duration::from_secs(interval.into())
}

impl Sampler {
    fn sample(&mut self, interval: u32, with_privacy: bool) -> io::Result<Sample> {
        let snapshot = self.collector.collect(seconds(interval))?;
        let privacy = with_privacy.then(|| self.collector.privacy(&snapshot));
        Ok(Sample {
            privacy: privacy.transpose()?,
            ..self.look_up(snapshot)
        })
    }

    fn look_up(&mut self, snapshot: Snapshot) -> Sample {
        let rows = windows::rows(&snapshot, |class| self.looks.find(class));
        Sample {
            snapshot: snapshot.into(),
            rows,
            privacy: None,
        }
    }
}

impl Sampling {
    pub fn new(icon_theme: String) -> Self {
        Self {
            sampler: RefCell::default(),
            icon_theme,
            is_under_way: Cell::default(),
            is_drawn: Cell::new(true),
            has_missed: Cell::default(),
            unseen: RefCell::default(),
            since_privacy: Cell::default(),
            timer: RefCell::default(),
            is_watching: Cell::default(),
        }
    }
}

impl MainWindow {
    /// Open with what is in view. The privacy panel and the other rows follow right after.
    pub fn begin(self: &Rc<Self>, first: First) {
        self.set_interval(self.interval());
        self.window.connect_suspended_notify(clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.catch_up()
        ));
        // One too few only comes a frame later, and each one too many makes the start slower.
        let in_view = (self.first_height() - NOT_ROWS) / ROW_HEIGHT + 1;
        let in_view = usize::try_from(in_view).unwrap_or_default();
        self.windows.table.show_only(in_view);
        let privacy = Rc::new(RefCell::new(None));
        match first.recv_timeout(FIRST_SAMPLE_WAIT) {
            Ok(Ok((sampler, sample))) => {
                self.sampling.sampler.replace(Some(sampler));
                if !self.is_hidden(Panel::Privacy) {
                    let (snapshot, privacy) = (sample.snapshot.clone(), privacy.clone());
                    self.take(
                        move |sampler| sampler.collector.privacy(&snapshot),
                        move |_, read| drop(privacy.replace(Some(read))),
                    );
                }
                self.show(sample);
            }
            Ok(Err(error)) => eprintln!("hyprpeek: {error}"),
            Err(_) => {} // the refresh below takes another one
        }
        let is_first = Cell::new(true);
        self.window.add_tick_callback(clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            ControlFlow::Break,
            move |_, _| {
                if is_first.replace(false) {
                    return ControlFlow::Continue; // this frame is the first picture
                }
                if let Some(privacy) = privacy.take() {
                    this.show_privacy(Some(privacy));
                    return ControlFlow::Continue;
                }
                // Some in every frame, so the window never stands still.
                let more = this.windows.table.show_more_rows();
                if more.is_break() {
                    this.start_over(); // the first sample could not say how busy anything is
                    this.follow_looks();
                }
                more
            }
        ));
    }

    /// `seconds` between refreshes.
    pub fn set_interval(self: &Rc<Self>, seconds: u32) {
        let timer = glib::timeout_add_seconds_local(
            seconds,
            clone!(
                #[weak(rename_to = this)]
                self,
                #[upgrade_or]
                ControlFlow::Break,
                move || {
                    this.refresh();
                    ControlFlow::Continue
                }
            ),
        );
        if let Some(old) = self.sampling.timer.replace(Some(timer)) {
            old.remove();
        }
        let room = usize::try_from(HISTORY / seconds).unwrap_or_default();
        self.cpu.graph.set_room(room);
        self.memory.graph.set_room(room);
    }

    /// Refresh everything now, and again soon.
    fn start_over(self: &Rc<Self>) {
        self.refresh_everything();
        // One sample can't say how busy anything is: don't wait a whole interval for the second.
        glib::timeout_add_local_once(
            FIRST_FOLLOW_UP,
            clone!(
                #[weak(rename_to = this)]
                self,
                move || this.refresh()
            ),
        );
    }

    /// Refresh, with the privacy panel.
    pub fn refresh_everything(self: &Rc<Self>) {
        let now = &self.sampling;
        now.since_privacy.set(None);
        if now.is_under_way.get() {
            now.has_missed.set(true); // that sample may be too old: take another one after it
        }
        self.refresh();
    }

    /// Show when a recording starts or stops. The next refresh may be seconds away.
    fn watch_recordings(self: &Rc<Self>, mut watcher: Watcher) {
        let this = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            loop {
                let wait = move || {
                    watcher.wait();
                    watcher
                };
                let Ok(back) = gio::spawn_blocking(wait).await else {
                    return; // it panicked, and has said why
                };
                watcher = back;
                let Some(this) = this.upgrade() else {
                    return;
                };
                if !this.is_hidden(Panel::Privacy) {
                    this.refresh_everything();
                }
            }
        });
    }

    /// Take a sample and show it, unless one is still under way.
    pub fn refresh(self: &Rc<Self>) {
        let now = &self.sampling;
        if now.is_under_way.get() {
            return;
        }
        // On Wayland a window that is minimized or on another workspace isn't drawn. On X11 it is,
        // but there "suspended" tells that it's minimized.
        // limitation: on another workspace of an X11 desktop it goes on as if it were in view.
        if !now.is_drawn.get() || self.window.is_suspended() {
            // Nobody can see it, so only the graphs go on: that costs next to nothing.
            now.has_missed.set(true);
            let load = |sampler: &mut Sampler| sampler.collector.load();
            self.take(load, |this, load| {
                let mut unseen = this.sampling.unseen.borrow_mut();
                unseen.push_back(load);
                let too_many = unseen.len().saturating_sub(HISTORY as usize);
                unseen.drain(..too_many);
                drop(unseen);
                this.show_unseen();
            });
            return;
        }
        let every = (PRIVACY_INTERVAL / self.interval()).max(1);
        let since = now.since_privacy.get();
        let is_due = since.is_none_or(|since| since + 1 >= every);
        let with_privacy = is_due && !self.is_hidden(Panel::Privacy);
        now.since_privacy.set(if is_due {
            Some(0)
        } else {
            since.map(|since| since + 1)
        });
        let interval = self.interval();
        self.take(
            move |sampler| sampler.sample(interval, with_privacy),
            |this, sample| this.show(sample),
        );
    }

    /// Run `sample` on another thread, and `show` its result here.
    fn take<T: Send + 'static>(
        self: &Rc<Self>,
        sample: impl FnOnce(&mut Sampler) -> io::Result<T> + Send + 'static,
        show: impl FnOnce(&Rc<Self>, T) + 'static,
    ) {
        self.sampling.is_under_way.set(true);
        let sampler = self.sampling.sampler.take();
        let (desktop, icon_theme) = (self.desktop.clone(), self.sampling.icon_theme.clone());
        let work = gio::spawn_blocking(move || {
            let mut sampler = match sampler {
                Some(sampler) => sampler,
                None => Sampler {
                    collector: Collector::new(desktop)?,
                    looks: Looks::new(icon_theme),
                },
            };
            let result = sample(&mut sampler);
            io::Result::Ok((sampler, result))
        });
        let this = self.clone();
        glib::spawn_future_local(async move {
            let result = work.await;
            this.sampling.is_under_way.set(false);
            let Ok(result) = result else {
                return; // it panicked, and has said why
            };
            let result = result.and_then(|(sampler, result)| {
                if !this.sampling.is_watching.replace(true) {
                    this.watch_recordings(sampler.collector.watcher());
                }
                this.sampling.sampler.replace(Some(sampler));
                result
            });
            match result {
                Ok(result) => show(&this, result),
                Err(error) => eprintln!("hyprpeek: {error}"),
            }
            this.catch_up(); // somebody may have asked for a refresh meanwhile
        });
    }

    /// Refresh everything once the window is in view again.
    fn catch_up(self: &Rc<Self>) {
        let now = &self.sampling;
        if now.has_missed.get() && now.is_drawn.get() && !self.window.is_suspended() {
            now.has_missed.set(false);
            self.start_over();
        }
    }

    fn show_unseen(&self) {
        // X11 would draw a minimized window as well.
        while !self.window.is_suspended() {
            let Some(load) = self.sampling.unseen.borrow_mut().pop_front() else {
                return;
            };
            self.show_load(&load);
        }
    }

    fn show_load(&self, load: &Load) {
        self.cpu.update(load);
        self.panel(Panel::Cpu)
            .set_value(&format!("{:.0}%", load.cpu));
        self.memory.update(load);
        #[expect(clippy::cast_precision_loss, reason = "memory is far below 2^53 bytes")]
        let used = 100.0 * load.memory_used as f64 / load.memory_total as f64;
        self.panel(Panel::Memory).set_value(&format!("{used:.0}%"));
    }

    fn show(self: &Rc<Self>, sample: Sample) {
        let Sample {
            snapshot,
            rows,
            privacy,
        } = sample;
        self.show_unseen();
        self.show_load(&snapshot.load);
        if let Some(gpu) = &snapshot.gpu {
            self.gpu.update(gpu);
            self.panel(Panel::Gpu)
                .set_value(&format!("{:.0}%", gpu.busy));
        }
        self.set_has_gpu(snapshot.gpu.is_some());
        if let Some(problem) = &snapshot.problem {
            self.problem.set_label(problem);
        }
        self.problem.set_visible(snapshot.problem.is_some());
        let summary = windows::summary(&snapshot);
        self.panel(Panel::Windows).set_value(&summary);
        self.windows.update(snapshot, rows, &self.desktop.name);
        self.show_privacy(privacy);
        if self.sampling.is_drawn.replace(false) {
            // GTK calls this when it draws the next frame.
            self.window.add_tick_callback(clone!(
                #[weak(rename_to = this)]
                self,
                #[upgrade_or]
                ControlFlow::Break,
                move |_, _| {
                    this.sampling.is_drawn.set(true);
                    this.catch_up();
                    ControlFlow::Break
                }
            ));
        }
    }

    /// Without a new sample of it, only the network speed changes.
    fn show_privacy(&self, privacy: Option<Privacy>) {
        let warning = self.windows.with_snapshot(|snapshot| {
            if let Some(privacy) = privacy {
                self.privacy.keep(privacy, snapshot);
            }
            self.privacy.update(&snapshot.load)
        });
        let Some(warning) = warning.flatten() else {
            return;
        };
        let panel = self.panel(Panel::Privacy);
        panel.set_value(&warning);
        if warning.is_empty() {
            panel.widget.remove_css_class("alert");
        } else {
            panel.widget.add_css_class("alert");
        }
    }
}
