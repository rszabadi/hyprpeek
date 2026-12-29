//! The main window: five panels on one screen, and what it remembers.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use gtk::gio;
use gtk::glib::{self, clone};
use gtk::prelude::*;
use hyprpeek::data::desktop::Desktop;
use hyprpeek::data::state::{self, State};

use crate::messages::Toast;
use crate::panel::Panel;
use crate::privacy_view::PrivacyView;
use crate::refresh_button::refresh_button;
use crate::resources::{CpuView, GpuView, MemoryView};
use crate::sampling::{First, Sampling};
use crate::table::shortcut;
use crate::theme_button::theme_button;
use crate::themes::Styles;
use crate::windows_view::WindowsView;

/// The smallest window, on each side.
const MIN_SIZE: i32 = 400;
/// Memory, gpu and privacy, so the two columns line up like tiles. In a big window it is a third.
const SIDE_WIDTH: i32 = 400;
/// Memory and gpu in a narrow window, where they only have to fit next to the cpu.
const SIDE_WIDTH_NARROW: i32 = 186;
/// Around the windows panel, see `.panels` and `.panel` in style.css.
const GAPS: i32 = 20;
const DEFAULT_SIZE: (i32, i32) = (1100, 760);
const HINTS: &str = "↑↓ select   ←→ open   ⏎ go to   del end   / filter   0-5 panels";

pub struct MainWindow {
    pub window: gtk::ApplicationWindow,
    /// The page, and what appears on top of it.
    pub overlay: gtk::Overlay,
    pub page: gtk::Box,
    pub desktop: Arc<Desktop>,
    pub cpu: CpuView,
    pub memory: MemoryView,
    pub gpu: GpuView,
    pub windows: Rc<WindowsView>,
    pub privacy: PrivacyView,
    /// In the order of `state::Panel::ALL`.
    panels: [Panel; 5],
    /// Memory and gpu.
    side: gtk::Box,
    /// Windows and privacy.
    bottom: gtk::Box,
    header: gtk::HeaderBar,
    /// The name of the program in the header.
    name: gtk::Label,
    pub filter: gtk::SearchEntry,
    /// A line about what is wrong, under the header.
    pub problem: gtk::Label,
    pub toast: Rc<Toast>,
    width: Cell<i32>,
    is_narrow: Cell<bool>,
    state_file: PathBuf,
    state: RefCell<State>,
    styles: Rc<Styles>,
    has_gpu: Cell<bool>,
    pub sampling: Sampling,
}

/// What the window opens with.
pub struct Start {
    pub desktop: Arc<Desktop>,
    pub state_file: PathBuf,
    pub state: State,
    /// Where the icons of the apps come from.
    pub icon_theme: String,
    pub styles: Rc<Styles>,
    pub first: First,
}

impl MainWindow {
    pub fn new(app: &gtk::Application, start: Start) -> Rc<Self> {
        let (width, height) = start.state.size.unwrap_or(DEFAULT_SIZE);
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("hyprpeek")
            .default_width(width)
            .default_height(height)
            .width_request(MIN_SIZE)
            .height_request(MIN_SIZE)
            .build();
        // The only one that blurs what is behind a window.
        if start.desktop.windows_from() != Some("Hyprland") {
            window.add_css_class("no-blur");
        }
        let header = gtk::HeaderBar::new();
        // Otherwise GTK shows the buttons that the user of this desktop wants, on the side they want.
        if !start.desktop.has_window_buttons {
            header.set_decoration_layout(Some(":close"));
        }
        let first = start.first;
        let this = Rc::new_cyclic(|this: &Weak<Self>| {
            let (cpu, memory, gpu) = (CpuView::new(), MemoryView::new(), GpuView::new());
            let weak = this.clone();
            let windows = WindowsView::new(move |target| {
                weak.upgrade().inspect(|this| this.go_to(target));
            });
            let weak = this.clone();
            let privacy = PrivacyView::new(move |pids| {
                weak.upgrade().inspect(|this| this.show_in_windows(pids));
            });
            let panels = [
                Panel::new("cpu", "¹", "cpu", &cpu.widget),
                Panel::new("memory", "²", "mem", &memory.widget),
                Panel::new("windows", "³", "proc", &windows.widget).with_hints(HINTS),
                Panel::new("privacy", "⁴", "privacy", &privacy.widget),
                Panel::new("gpu", "⁵", "gpu", &gpu.widget),
            ];
            Self {
                window,
                overlay: gtk::Overlay::new(),
                page: gtk::Box::new(gtk::Orientation::Vertical, 0),
                desktop: start.desktop,
                cpu,
                memory,
                gpu,
                windows,
                privacy,
                panels,
                side: gtk::Box::new(gtk::Orientation::Vertical, 0),
                bottom: gtk::Box::new(gtk::Orientation::Horizontal, 0),
                header,
                name: gtk::Label::builder()
                    .label("hyprpeek")
                    .css_classes(["app-name"])
                    .build(),
                filter: gtk::SearchEntry::builder()
                    .placeholder_text("Filter by name, command or pid")
                    .max_width_chars(45)
                    .build(),
                problem: gtk::Label::builder()
                    .visible(false)
                    .css_name("banner")
                    .css_classes(["heading"])
                    .wrap(true)
                    .justify(gtk::Justification::Center)
                    .build(),
                toast: Toast::new(),
                width: width.into(),
                is_narrow: Cell::default(),
                state_file: start.state_file,
                state: start.state.into(),
                styles: start.styles,
                has_gpu: Cell::default(),
                sampling: Sampling::new(start.icon_theme),
            }
        });
        this.build();
        this.windows.table.fit_columns();
        this.show_panels();
        this.show_header();
        this.connect();
        this.begin(first);
        this.windows.table.view.grab_focus(); // so the arrow keys and Delete work right away
        this
    }

    pub fn panel(&self, panel: state::Panel) -> &Panel {
        &self.panels[panel as usize]
    }

    // --- layout ---

    fn build(self: &Rc<Self>) {
        let [cpu, memory, windows, privacy, gpu] =
            self.panels.each_ref().map(|panel| &panel.widget);
        self.side.append(memory);
        self.side.append(gpu);
        if let Some(body) = gpu.last_child() {
            body.set_vexpand(true); // the one next to it may be taller
        }
        cpu.set_hexpand(true);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        top.set_vexpand(false); // said on purpose: the panels inside would make it grow
        top.append(cpu);
        top.append(&self.side);
        self.bottom.set_vexpand(true);
        self.bottom.append(windows);
        self.bottom.append(privacy);
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.add_css_class("panels");
        body.append(&top);
        body.append(&self.bottom);
        self.fill_header();
        self.page.append(&self.header);
        self.page.append(&self.problem);
        self.page.append(&body);

        // Nothing to see: this one is told the size of the window before the page gets it. The page
        // lies on top, because an overlay passes on only what the first child needs. Otherwise the
        // window could never be smaller than the wide layout.
        let ruler = gtk::DrawingArea::new();
        ruler.connect_resize(clone!(
            #[weak(rename_to = this)]
            self,
            move |_, width, _| {
                this.width.set(width);
                this.fit();
            }
        ));
        self.overlay.set_child(Some(&ruler));
        self.overlay.add_overlay(&self.page);
        self.overlay.add_overlay(&self.toast.widget);
        self.window.set_child(Some(&self.overlay));
        // The header is part of the page, so a question can cover it. Without this, GTK adds its own.
        self.window
            .set_titlebar(Some(&gtk::Box::builder().visible(false).build()));
    }

    fn fill_header(self: &Rc<Self>) {
        let interval = self.state.borrow().interval;
        let refresh = refresh_button(
            interval,
            clone!(
                #[weak(rename_to = this)]
                self,
                move |seconds| {
                    this.set_interval(seconds);
                    this.remember(|state| state.interval = seconds);
                }
            ),
        );
        let end = gtk::Button::builder()
            .label("End task")
            .action_name("win.end-task")
            .valign(gtk::Align::Center)
            .tooltip_text("Close the selected window, or end the selected process (Delete)")
            .build();
        end.add_css_class("end-task");
        self.header.set_title_widget(Some(&self.filter));
        self.header.pack_start(&self.name);
        self.header.pack_end(&theme_button(self.styles.clone()));
        self.header.pack_end(&refresh);
        self.header.pack_end(&end);
    }

    /// Those who don't want it still see it as long as there is something in the filter.
    fn show_header(&self) {
        let is_wanted = self.state.borrow().header;
        self.header
            .set_visible(is_wanted || !self.filter.text().is_empty());
    }

    /// Give the names enough room at this width: first the pids go, then the second column.
    fn fit(&self) {
        let width = self.width.get();
        let table = &self.windows.table;
        let (names, names_and_pids) = table.roomy_widths();
        let side = SIDE_WIDTH.max(width / 3);
        let alone = width - GAPS;
        let beside_privacy = alone - side;
        let is_narrow = beside_privacy < names;
        if self.is_narrow.replace(is_narrow) != is_narrow {
            self.set_narrow(is_narrow);
        }
        // The cpu and the names in the windows panel need the room more. Without them the rest gets it,
        // and memory and gpu fit next to each other.
        let no_cpu = self.is_hidden(state::Panel::Cpu);
        self.side.set_hexpand(is_narrow || no_cpu);
        self.side.set_homogeneous(no_cpu);
        self.side.set_orientation(if no_cpu {
            gtk::Orientation::Horizontal
        } else {
            gtk::Orientation::Vertical
        });
        let no_windows = self.is_hidden(state::Panel::Windows);
        self.panel(state::Panel::Privacy)
            .widget
            .set_hexpand(no_windows);
        let top = if is_narrow || no_cpu {
            SIDE_WIDTH_NARROW
        } else {
            side
        };
        let bottom = if is_narrow { -1 } else { side };
        for (panel, width) in [
            (state::Panel::Memory, top),
            (state::Panel::Gpu, top),
            (state::Panel::Privacy, bottom),
        ] {
            self.panel(panel).widget.set_width_request(width);
        }
        let room = if is_narrow || self.is_hidden(state::Panel::Privacy) {
            alone
        } else {
            beside_privacy
        };
        table.pid_column().set_visible(room >= names_and_pids);
        // Many cores need more width than the names. What the page needs beyond the window would be
        // cut off. Before the window is there, measuring only takes time: everything still changes.
        self.cpu.cores.set_visible(!is_narrow);
        if !self.window.is_visible() {
            return;
        }
        let needed = || self.page.measure(gtk::Orientation::Horizontal, -1).0;
        if !is_narrow && needed() > width {
            self.cpu.cores.set_visible(false);
        }
        // The window buttons would be cut off first, so a narrow window can't get smaller than its page.
        // A wide one has to be able to get narrow, and where windows are tiled the desktop decides.
        if self.desktop.has_window_buttons {
            let limit = if is_narrow { needed() } else { -1 };
            self.overlay.set_width_request(limit);
        }
    }

    fn set_narrow(&self, is_narrow: bool) {
        self.bottom.set_orientation(if is_narrow {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        });
        // Under the windows there is room for the three headings; open one to see more.
        self.privacy.widget.set_vexpand(!is_narrow);
        self.privacy.widget.set_propagate_natural_height(is_narrow);
        self.privacy
            .widget
            .set_max_content_height(if is_narrow { 180 } else { -1 });
        self.privacy.list.fold(is_narrow);
        // The bars say enough there; the windows panel needs the height more. The cores: see `fit`.
        self.memory.graph.widget.set_visible(!is_narrow);
        self.gpu.stats.widget.set_visible(!is_narrow);
        self.name.set_visible(!is_narrow);
    }

    /// Use the user's stylesheets as soon as they are saved, and text of another size.
    pub fn follow_looks(self: &Rc<Self>) {
        self.styles.watch(clone!(
            #[weak(rename_to = this)]
            self,
            move |mistake| {
                this.fit_to_new_text();
                match mistake {
                    Some(mistake) => this.toast.show(mistake),
                    None => this.toast.hide(), // it may be about a mistake that is corrected now
                }
            }
        ));
        for setting in ["gtk-font-name", "gtk-xft-dpi"] {
            let fit = clone!(
                #[weak(rename_to = this)]
                self,
                move |_: &gtk::Settings, _: &glib::ParamSpec| this.fit_to_new_text()
            );
            let settings = self.window.settings();
            settings.connect_notify_local(Some(setting), fit);
        }
    }

    /// Once GTK has worked out the new font, which it does while it draws the next frame.
    fn fit_to_new_text(self: &Rc<Self>) {
        let is_drawn = Cell::new(false);
        self.page.add_tick_callback(clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move |_, _| {
                if !is_drawn.replace(true) {
                    return glib::ControlFlow::Continue;
                }
                this.windows.table.fit_columns();
                this.fit();
                glib::ControlFlow::Break
            }
        ));
    }

    fn connect(self: &Rc<Self>) {
        self.add_actions();
        self.add_shortcuts();
        self.filter.connect_search_changed(clone!(
            #[weak(rename_to = this)]
            self,
            move |filter| this.windows.set_filter(&filter.text())
        ));
        self.filter.connect_activate(clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.windows.table.view.grab_focus();
            }
        ));
        self.filter.connect_stop_search(clone!(
            #[weak(rename_to = this)]
            self,
            move |filter| {
                filter.set_text("");
                this.windows.table.view.grab_focus();
            }
        ));
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                // Not when the user goes to another window: the filter still has the focus then.
                if this.window.is_active() {
                    this.show_header();
                }
            }
        ));
        self.filter.add_controller(focus);
        // Busiest first, like btop.
        let sort = self.state.borrow().sort;
        let (column, order) = sort.unwrap_or((state::Column::Cpu, state::Order::Ascending));
        self.windows.table.sort_by(column, order);
        self.windows.table.connect_sorted(clone!(
            #[weak(rename_to = this)]
            self,
            move |sort| this.remember(|state| state.sort = Some(sort))
        ));
        self.window.connect_close_request(clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |window| {
                if !(window.is_maximized() || window.is_fullscreen()) {
                    this.remember(|state| state.size = Some((window.width(), window.height())));
                }
                glib::Propagation::Proceed
            }
        ));
    }

    fn add_shortcuts(self: &Rc<Self>) {
        // On the window, in the bubble phase: keys typed into the filter never get here.
        let keys = gtk::ShortcutController::new();
        keys.add_shortcut(shortcut(
            "slash",
            clone!(
                #[weak(rename_to = this)]
                self,
                move || {
                    this.header.set_visible(true);
                    this.filter.grab_focus();
                }
            ),
        ));
        keys.add_shortcut(shortcut(
            "0",
            clone!(
                #[weak(rename_to = this)]
                self,
                move || {
                    this.remember(|state| state.header = !state.header);
                    this.show_header();
                }
            ),
        ));
        for (key, panel) in ["1", "2", "3", "4", "5"].into_iter().zip(state::Panel::ALL) {
            keys.add_shortcut(shortcut(
                key,
                clone!(
                    #[weak(rename_to = this)]
                    self,
                    move || this.toggle_panel(panel)
                ),
            ));
        }
        self.window.add_controller(keys);
        // Delete only ends a task while the windows panel has the focus.
        let delete = gtk::ShortcutController::new();
        delete.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Delete"),
            Some(gtk::NamedAction::new("win.end-task")),
        ));
        self.panel(state::Panel::Windows)
            .widget
            .add_controller(delete);
    }

    // --- panels and what is remembered ---

    pub fn is_hidden(&self, panel: state::Panel) -> bool {
        self.state.borrow().hidden.contains(&panel)
    }

    pub fn toggle_panel(self: &Rc<Self>, panel: state::Panel) {
        self.remember(|state| {
            let was_hidden = state.hidden.contains(&panel);
            state.hidden = state::Panel::ALL
                .into_iter()
                .filter(|other| {
                    if *other == panel {
                        !was_hidden
                    } else {
                        state.hidden.contains(other)
                    }
                })
                .collect();
        });
        // GTK would move the keyboard from a hidden panel to the filter, and type the next key there.
        let focus = || GtkWindowExt::focus(&self.window);
        if focus().is_some_and(|focus| focus.is_ancestor(&self.panel(panel).widget)) {
            GtkWindowExt::set_focus(&self.window, None::<&gtk::Widget>);
        }
        self.show_panels();
        if focus().is_none() && !self.is_hidden(state::Panel::Windows) {
            self.windows.table.view.grab_focus();
        }
        if panel == state::Panel::Privacy {
            self.refresh_everything(); // it isn't read while hidden, so what it shows is old
        }
    }

    fn show_panels(&self) {
        for panel in state::Panel::ALL {
            let is_there = panel != state::Panel::Gpu || self.has_gpu.get();
            self.panel(panel)
                .widget
                .set_visible(is_there && !self.is_hidden(panel));
        }
        let is_visible = |panel| self.panel(panel).widget.get_visible();
        self.side
            .set_visible(is_visible(state::Panel::Memory) || is_visible(state::Panel::Gpu));
        self.fit();
    }

    pub fn set_has_gpu(&self, has_gpu: bool) {
        if self.has_gpu.replace(has_gpu) != has_gpu {
            self.show_panels();
        }
    }

    pub fn interval(&self) -> u32 {
        self.state.borrow().interval
    }

    /// The size that it opens with.
    pub fn first_height(&self) -> i32 {
        self.state.borrow().size.unwrap_or(DEFAULT_SIZE).1
    }

    fn remember(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state.borrow_mut();
        let old = state.clone();
        change(&mut state);
        if *state == old {
            return;
        }
        // With a read-only home the app works the same, it just forgets.
        if let Err(error) = state.save(&self.state_file) {
            eprintln!(
                "hyprpeek: could not save {}: {error}",
                self.state_file.display()
            );
        }
    }
}

/// A simple action of the window, "win.<name>".
pub fn action(
    window: &gtk::ApplicationWindow,
    name: &str,
    run: impl Fn() + 'static,
) -> gio::SimpleAction {
    let action = gio::SimpleAction::new(name, None);
    action.connect_activate(move |_, _| run());
    window.add_action(&action);
    action
}
