//! Tables and lists with rows that open, updated in place on every refresh.
//!
//! GTK only gets a flat list. What is inside of what, what is open and in which order it all comes
//! is up to `Tree`, which needs no GTK.
//!
//! The items of that list are places: the first row, the second row and so on. Rows move from place
//! to place, items never do. If they did, GTK would scroll after the one at the top of the view.
//!
//! GTK has the widgets of all rows ready and maps the ones in view. The others stay as they are until
//! somebody scrolls: most rows change on every refresh.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk::glib::{self, BoxedAnyObject, ControlFlow, clone};
use gtk::prelude::*;
use gtk::{gdk, gio};
use hyprpeek::data::state::{Column, Order};
use hyprpeek::view::rows::{Key, Line, Row, Tree};

use crate::cells::{NameCell, NumberCell, RowCell};

/// Pixels, the lowest of all our themes.
pub const ROW_HEIGHT: i32 = 30;
/// How many rows `show_more_rows()` adds: about one frame's worth of work.
const MORE_ROWS: usize = 10;
/// The columns with their titles, and the longest text that has to fit. The first one takes what is
/// left.
const COLUMNS: [(Column, &str, &str); 4] = [
    (Column::Name, "Name", ""),
    (Column::Cpu, "CPU", "0000.0%"),
    (Column::Memory, "Memory", "0000.0 MiB"),
    (Column::Pid, "PID", "0000000"), // Linux goes up to 4194304
];
/// Pixels that aren't there for the number: `.cell` in style.css has 8 on each side, and one is the
/// border between the columns.
const CELL_PADDING: i32 = 17;
/// Characters that should fit into the name column, with the arrows and the icon.
const NAME_ROOM: usize = 40;

/// The row that is in a place right now, and the cells there.
struct Place {
    line: RefCell<Line>,
    cells: RefCell<Vec<Rc<RowCell>>>,
    /// The cells still show an older row, or older values.
    is_behind: Cell<bool>,
}

/// A place as GTK knows it.
type Object = BoxedAnyObject;

/// Every cell there is, with the place it is in. By GTK's slot for it, because a slot is the same from
/// its setup to its teardown: a ListView has already taken the widget out by then.
type Cells = HashMap<glib::Object, (Rc<RowCell>, Option<Object>)>;

/// What a table and a list share: the rows, and the GTK list that follows them.
struct Lines {
    tree: RefCell<Tree>,
    store: gio::ListStore,
    /// What is in the store: asking GTK for each one is slow.
    places: RefCell<Vec<Object>>,
    /// Only this many rows go into the store.
    limit: Cell<usize>,
    cells: RefCell<Cells>,
    /// Follows the main mouse button.
    click: gtk::GestureClick,
}

impl Lines {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            tree: RefCell::default(),
            store: gio::ListStore::new::<Object>(),
            places: RefCell::default(),
            limit: Cell::new(usize::MAX),
            cells: RefCell::default(),
            click: gtk::GestureClick::builder()
                .button(gdk::BUTTON_PRIMARY)
                .propagation_phase(gtk::PropagationPhase::Capture)
                .build(),
        })
    }

    /// Put the rows in their places. The cells touch only what changed.
    fn sync(&self) {
        let mut lines = self.tree.borrow().lines();
        lines.truncate(self.limit.get());
        let (old, new) = (self.places.borrow().len(), lines.len());
        let mut lines = lines.into_iter();
        for (place, line) in self.places.borrow().iter().zip(lines.by_ref()) {
            place.borrow::<Place>().put(line);
        }
        let added: Vec<Object> = lines.map(|line| Object::new(Place::new(line))).collect();
        if old == new {
            return;
        }
        // GTK asks for rows while it takes over the change, so they have to be in place before.
        let kept = old.min(new);
        let mut places = self.places.borrow_mut();
        places.truncate(kept);
        places.extend_from_slice(&added);
        drop(places);
        self.store.splice(index(kept), index(old - kept), &added);
    }

    fn position(&self, key: &Key) -> Option<u32> {
        self.places
            .borrow()
            .iter()
            .position(|place| *key == key_of(place))
            .map(index)
    }

    /// The first row that is in view as a whole.
    fn first_in_view(&self) -> Option<u32> {
        let places = self.places.borrow();
        let mut places = places.iter();
        places
            .position(|place| place.borrow::<Place>().is_all_in_view())
            .map(index)
    }

    fn key_at(&self, position: u32) -> Option<Key> {
        self.places
            .borrow()
            .get(usize::try_from(position).ok()?)
            .map(key_of)
    }

    fn toggle(&self, key: &Key) {
        let mut tree = self.tree.borrow_mut();
        let changed = tree.set_open(key, true) || tree.set_open(key, false);
        drop(tree);
        if changed {
            self.sync();
        }
    }

    /// The cell at this point of the view, and the row in it.
    fn pick(&self, view: &impl IsA<gtk::Widget>, x: f64, y: f64) -> Option<(Key, bool)> {
        let cells = self.cells.borrow();
        let mut widget = view.pick(x, y, gtk::PickFlags::DEFAULT);
        let picked = widget.clone();
        while let Some(current) = widget {
            if let Some((cell, object)) = cells.values().find(|(cell, _)| *cell.widget() == current)
            {
                return Some((key_of(object.as_ref()?), cell.is_arrow(picked.as_ref()?)));
            }
            widget = current.parent();
        }
        None
    }

    /// A click on an arrow calls `toggle` with its row, and does nothing else.
    fn follow_arrows(
        self: &Rc<Self>,
        view: &impl IsA<gtk::Widget>,
        toggle: impl Fn(&Key) + 'static,
    ) {
        self.click.connect_pressed(clone!(
            #[strong(rename_to = lines)]
            self,
            move |click, _, x, y| {
                let picked = click.widget().and_then(|view| lines.pick(&view, x, y));
                if let Some((key, true)) = picked {
                    click.set_state(gtk::EventSequenceState::Claimed);
                    toggle(&key);
                }
            }
        ));
        view.add_controller(self.click.clone());
    }

    /// GTK selects a row when the button is released, so no other row may take its place before.
    fn is_pressed(&self) -> bool {
        self.click.is_active()
    }

    /// Cells made by `make`, that follow the row they are in.
    fn factory(
        self: &Rc<Self>,
        make: impl Fn() -> RowCell + 'static,
    ) -> gtk::SignalListItemFactory {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(clone!(
            #[strong(rename_to = lines)]
            self,
            move |_, slot| {
                let cell = Rc::new(make());
                let widget = cell.widget().clone();
                widget.connect_scale_factor_notify(clone!(
                    #[weak]
                    cell,
                    move |_| cell.renew_icon()
                ));
                // Somebody scrolled here.
                widget.connect_map(clone!(
                    #[weak]
                    lines,
                    #[weak]
                    slot,
                    move |_| {
                        let place = lines
                            .cells
                            .borrow()
                            .get(&slot)
                            .and_then(|(_, place)| place.clone());
                        if let Some(place) = place {
                            place.borrow::<Place>().catch_up();
                        }
                    }
                ));
                if let Some(slot) = slot.downcast_ref::<gtk::ListItem>() {
                    slot.set_child(Some(&widget));
                }
                lines.cells.borrow_mut().insert(slot.clone(), (cell, None));
            }
        ));
        factory.connect_bind(clone!(
            #[strong(rename_to = lines)]
            self,
            move |_, slot| {
                let item = slot
                    .downcast_ref::<gtk::ListItem>()
                    .and_then(gtk::ListItem::item);
                if let Some((cell, shown)) = lines.cells.borrow_mut().get_mut(slot)
                    && let Some(object) = item.and_downcast::<Object>()
                {
                    let item = object.borrow::<Place>();
                    cell.show(&item.line.borrow());
                    item.cells.borrow_mut().push(cell.clone());
                    *shown = Some(object.clone());
                }
            }
        ));
        factory.connect_unbind(clone!(
            #[strong(rename_to = lines)]
            self,
            move |_, slot| {
                if let Some((cell, shown)) = lines.cells.borrow_mut().get_mut(slot)
                    && let Some(object) = shown.take()
                {
                    let item = object.borrow::<Place>();
                    item.cells
                        .borrow_mut()
                        .retain(|other| !Rc::ptr_eq(other, cell));
                }
            }
        ));
        factory.connect_teardown(clone!(
            #[strong(rename_to = lines)]
            self,
            move |_, slot| {
                let cell = lines.cells.borrow_mut().remove(slot);
                drop(cell); // its widgets go too, and the map is free again by now
            }
        ));
        factory
    }
}

impl Place {
    fn new(line: Line) -> Self {
        Self {
            line: line.into(),
            cells: RefCell::default(),
            is_behind: Cell::default(),
        }
    }

    /// Another row for this place, or new values.
    fn put(&self, line: Line) {
        if *self.line.borrow() == line {
            return;
        }
        let old = self.line.replace(line);
        self.is_behind.set(true);
        // Headings are taller, and GTK has to know that before somebody scrolls there.
        let is_as_tall = old.key.is_heading() == self.line.borrow().key.is_heading();
        if !is_as_tall
            || self
                .cells
                .borrow()
                .first()
                .is_some_and(|cell| cell.widget().is_mapped())
        {
            self.catch_up();
        }
    }

    /// Make the cells show what is in this place now.
    fn catch_up(&self) {
        if self.is_behind.replace(false) {
            let line = self.line.borrow();
            self.cells.borrow().iter().for_each(|cell| cell.show(&line));
        }
    }

    fn is_all_in_view(&self) -> bool {
        let cells = self.cells.borrow();
        let bounds = cells
            .first()
            .filter(|cell| cell.widget().is_mapped())
            .and_then(|cell| {
                let list = cell.widget().ancestor(gtk::ListView::static_type())?;
                #[expect(clippy::cast_precision_loss, reason = "a few thousand pixels")]
                Some((cell.widget().compute_bounds(&list)?, list.height() as f32))
            });
        bounds.is_some_and(|(cell, height)| cell.y() >= 0.0 && cell.y() + cell.height() <= height)
    }
}

fn key_of(place: &Object) -> Key {
    place.borrow::<Place>().line.borrow().key.clone()
}

/// A number the way GTK wants it.
fn index(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

/// A list without headers: name and detail on the left, a text on the right.
pub struct List {
    pub view: gtk::ListView,
    lines: Rc<Lines>,
}

impl List {
    /// `on_click` gets the row, after it opened or closed.
    pub fn new(on_click: impl Fn(&Key) + 'static) -> Self {
        let lines = Lines::new();
        let factory = lines.factory(|| RowCell::Name(NameCell::new(true)));
        let model = gtk::NoSelection::new(Some(lines.store.clone()));
        let view = gtk::ListView::new(Some(model), Some(factory));
        view.set_single_click_activate(true);
        view.set_tab_behavior(gtk::ListTabBehavior::Item);
        view.add_css_class("tree");
        lines.follow_arrows(
            &view,
            clone!(
                #[strong]
                lines,
                move |key| lines.toggle(key)
            ),
        );
        view.connect_activate(clone!(
            #[strong]
            lines,
            move |_, position| {
                if let Some(key) = lines.key_at(position) {
                    lines.toggle(&key);
                    on_click(&key);
                }
            }
        ));
        Self { view, lines }
    }

    pub fn update(&self, rows: Vec<Row>) {
        if self.lines.is_pressed() {
            return; // the next refresh is soon enough
        }
        self.lines.tree.borrow_mut().update(rows, false);
        self.lines.sync();
    }

    /// Open or close every heading, and the ones that show up later.
    pub fn fold(&self, is_folded: bool) {
        self.lines.tree.borrow_mut().fold(is_folded);
        self.lines.sync();
    }
}

/// A table with headers to sort it by.
pub struct Table {
    pub view: gtk::ColumnView,
    lines: Rc<Lines>,
    selection: gtk::SingleSelection,
    columns: [gtk::ColumnViewColumn; COLUMNS.len()],
    /// The selected row, kept while a filter hides it.
    kept: RefCell<Option<Key>>,
    /// Rows that swap places under the mouse get clicked by mistake, so while the pointer is over
    /// the table or a menu is open the order holds still. The numbers go on.
    has_pointer: Cell<bool>,
    has_menu: Cell<bool>,
}

impl Table {
    /// `on_activate` is Enter or a double click. If it returns false, the row opens or closes.
    pub fn new(on_activate: impl Fn(&Key) -> bool + 'static, menu: gio::MenuModel) -> Rc<Self> {
        let lines = Lines::new();
        let selection = gtk::SingleSelection::builder()
            .model(&lines.store)
            .autoselect(false)
            .can_unselect(true)
            .build();
        let view = gtk::ColumnView::builder()
            .model(&selection)
            .reorderable(false)
            .tab_behavior(gtk::ListTabBehavior::Item) // or Tab goes through all the rows first
            .hexpand(true)
            .vexpand(true)
            .css_classes(["table"])
            .build();
        let columns = COLUMNS.map(|(column, title, _)| {
            let factory = lines.factory(move || match column {
                Column::Name => RowCell::Name(NameCell::new(false)),
                column => RowCell::Number(NumberCell::new(column)),
            });
            // Only there so that a click on the header counts: `Tree` does the sorting.
            let sorter = gtk::CustomSorter::new(|_, _| gtk::Ordering::Equal);
            let column = gtk::ColumnViewColumn::builder()
                .title(title)
                .factory(&factory)
                .expand(column == Column::Name)
                .sorter(&sorter)
                .build();
            view.append_column(&column);
            column
        });
        let table = Rc::new(Self {
            view,
            lines,
            selection,
            columns,
            kept: RefCell::default(),
            has_pointer: Cell::default(),
            has_menu: Cell::default(),
        });
        table.connect(on_activate, menu);
        table
    }

    fn connect(
        self: &Rc<Self>,
        on_activate: impl Fn(&Key) -> bool + 'static,
        menu: gio::MenuModel,
    ) {
        self.lines.follow_arrows(
            &self.view,
            clone!(
                #[strong(rename_to = table)]
                self,
                move |key| table.change(|lines| lines.toggle(key))
            ),
        );
        self.view.connect_activate(clone!(
            #[strong(rename_to = table)]
            self,
            move |_, position| {
                if let Some(key) = table.lines.key_at(position)
                    && !on_activate(&key)
                {
                    table.change(|lines| lines.toggle(&key));
                }
            }
        ));
        if let Some(sorter) = self.view.sorter() {
            sorter.connect_changed(clone!(
                #[strong(rename_to = table)]
                self,
                move |_, _| {
                    if let Some((column, order)) = table.clicked_order() {
                        table.lines.tree.borrow_mut().sort_by(column, order);
                        table.change(Lines::sync);
                    }
                }
            ));
        }
        let motion = gtk::EventControllerMotion::new();
        motion.connect_enter(clone!(
            #[strong(rename_to = table)]
            self,
            move |_, _, _| table.has_pointer.set(true)
        ));
        motion.connect_leave(clone!(
            #[strong(rename_to = table)]
            self,
            move |_| {
                table.has_pointer.set(false);
                table.resort();
            }
        ));
        self.view.add_controller(motion);

        let keys = gtk::ShortcutController::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        for (trigger, open) in [("Right", true), ("Left", false)] {
            let table = self.clone();
            keys.add_shortcut(shortcut(trigger, move || table.open_selected(open)));
        }
        self.view.add_controller(keys);

        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        click.connect_pressed(clone!(
            #[strong(rename_to = table)]
            self,
            move |_, _, x, y| table.open_menu(&menu, x, y)
        ));
        self.view.add_controller(click);
    }

    pub fn update(&self, rows: Vec<Row>) {
        if self.lines.is_pressed() {
            return; // the next refresh is soon enough
        }
        let hold = self.is_held();
        self.change(|lines| {
            lines.tree.borrow_mut().update(rows, hold);
            lines.sync();
        });
    }

    /// Do something that moves rows around, and keep the same one selected.
    fn change(&self, change: impl FnOnce(&Lines)) {
        self.remember_selection();
        change(&self.lines);
        self.select_kept();
    }

    fn is_held(&self) -> bool {
        self.has_pointer.get() || self.has_menu.get()
    }

    fn resort(&self) {
        if !self.is_held() {
            self.lines.tree.borrow_mut().resort();
            self.change(Lines::sync);
        }
    }

    /// Show just the first rows: GTK makes the widgets of the others too, in view or not.
    pub fn show_only(&self, count: usize) {
        self.lines.limit.set(count);
    }

    /// Show some of the rows that `show_only()` left out. Break: that was all of them.
    pub fn show_more_rows(&self) -> ControlFlow {
        let count = self.lines.limit.get() + MORE_ROWS;
        let all = self.lines.tree.borrow().lines().len();
        self.lines
            .limit
            .set(if count >= all { usize::MAX } else { count });
        self.change(Lines::sync);
        if count >= all {
            ControlFlow::Break
        } else {
            ControlFlow::Continue
        }
    }

    // --- order ---

    pub fn sort_by(&self, column: Column, order: Order) {
        let index = COLUMNS.iter().position(|(known, ..)| *known == column);
        let order = match order {
            Order::Ascending => gtk::SortType::Ascending,
            Order::Descending => gtk::SortType::Descending,
        };
        self.view
            .sort_by_column(index.map(|index| &self.columns[index]), order);
    }

    /// `sorted` gets every order that the user picks.
    pub fn connect_sorted(self: &Rc<Self>, sorted: impl Fn((Column, Order)) + 'static) {
        if let Some(sorter) = self.view.sorter() {
            let table = self.clone();
            sorter.connect_changed(move |_, _| {
                table.clicked_order().into_iter().for_each(&sorted);
            });
        }
    }

    /// Make the columns as wide as their numbers need in the font that is in use.
    ///
    /// Without a fixed width GTK would do that itself, but by measuring every cell there is.
    pub fn fit_columns(&self) {
        for (column, (_, _, longest)) in self.columns.iter().zip(COLUMNS).skip(1) {
            let text = self.view.create_pango_layout(Some(longest));
            column.set_fixed_width(text.pixel_size().0 + CELL_PADDING);
        }
    }

    /// From these widths on the names have enough room: without the pids, and with them.
    pub fn roomy_widths(&self) -> (i32, i32) {
        let name = self
            .view
            .create_pango_layout(Some(&"0".repeat(NAME_ROOM)))
            .pixel_size()
            .0;
        let [_, cpu, memory, pid] = &self.columns;
        let without_pids = name + cpu.fixed_width() + memory.fixed_width();
        (without_pids, without_pids + pid.fixed_width())
    }

    pub fn pid_column(&self) -> &gtk::ColumnViewColumn {
        &self.columns[3]
    }

    /// What the headers say.
    fn clicked_order(&self) -> Option<(Column, Order)> {
        let sorter = self.view.sorter().and_downcast::<gtk::ColumnViewSorter>()?;
        let clicked = sorter.primary_sort_column()?;
        let index = self.columns.iter().position(|column| *column == clicked)?;
        let order = match sorter.primary_sort_order() {
            gtk::SortType::Descending => Order::Descending,
            _ => Order::Ascending,
        };
        Some((COLUMNS[index].0, order))
    }

    // --- selection ---

    pub fn connect_selected(&self, changed: impl Fn() + 'static) {
        self.selection.connect_selected_notify(move |_| changed());
    }

    /// The selected row.
    pub fn selected(&self) -> Option<Line> {
        let object = self.selection.selected_item().and_downcast::<Object>()?;
        let item = object.borrow::<Place>();
        let line = item.line.borrow().clone();
        Some(line)
    }

    fn remember_selection(&self) {
        let selected = self.selected().map(|line| line.key);
        let mut kept = self.kept.borrow_mut();
        // A row that is in view but not selected was unselected on purpose.
        let is_hidden = kept
            .as_ref()
            .is_some_and(|key| self.lines.position(key).is_none());
        if selected.is_some() || !is_hidden {
            *kept = selected;
        }
    }

    /// The focus goes along, because the arrow keys go on from there. But the view stays where it is.
    fn select_kept(&self) {
        let kept = self.kept.borrow().clone();
        let position = kept.and_then(|key| self.lines.position(&key));
        if self.selection.selected() == position.unwrap_or(gtk::INVALID_LIST_POSITION) {
            return;
        }
        let Some(position) = position else {
            self.selection.set_selected(gtk::INVALID_LIST_POSITION);
            return;
        };
        let in_view = self.lines.first_in_view();
        self.focus(position);
        // GTK has not scrolled yet. Asked for a row that is in view, it has no reason to.
        if let Some(in_view) = in_view {
            self.view
                .scroll_to(in_view, None, gtk::ListScrollFlags::NONE, None);
        }
    }

    /// Select this row, give it the focus and scroll to it.
    fn focus(&self, position: u32) {
        let flags = gtk::ListScrollFlags::SELECT | gtk::ListScrollFlags::FOCUS;
        self.view.scroll_to(position, None, flags, None);
    }

    fn go_to(&self, key: Key) {
        if let Some(position) = self.lines.position(&key) {
            self.kept.replace(Some(key));
            self.focus(position);
        }
    }

    /// Right opens the selected row. Left closes it, or goes up to the row it is in.
    fn open_selected(&self, open: bool) {
        let Some(line) = self.selected() else {
            return;
        };
        if line.open == Some(!open) {
            self.change(|lines| lines.toggle(&line.key));
        } else if !open {
            let parent = self.lines.tree.borrow().parent(&line.key);
            parent.into_iter().for_each(|key| self.go_to(key));
        }
    }

    /// Open the rows that lead to the first one that matches, then go there. False: there is none.
    pub fn reveal(&self, matches: impl Fn(&Row) -> bool) -> bool {
        let found = self.lines.tree.borrow_mut().reveal(matches);
        let Some(key) = found else {
            return false;
        };
        self.lines.limit.set(usize::MAX);
        self.lines.sync();
        self.go_to(key);
        true
    }

    /// Select the row under the pointer and show the menu there.
    fn open_menu(self: &Rc<Self>, menu: &gio::MenuModel, x: f64, y: f64) {
        let picked = self.lines.pick(&self.view, x, y);
        let Some((key, _)) = picked.filter(|(key, _)| !key.is_heading()) else {
            return;
        };
        self.view.grab_focus(); // the arrow keys go on from here
        self.go_to(key);
        let popover = gtk::PopoverMenu::from_model(Some(menu));
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        popover.set_parent(&self.view);
        #[expect(clippy::cast_possible_truncation, reason = "whole pixels")]
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        self.has_menu.set(true);
        popover.connect_closed(clone!(
            #[strong(rename_to = table)]
            self,
            move |popover| {
                table.has_menu.set(false);
                table.resort();
                // One popover per click, gone once it closes, so none is left hanging on the view.
                // It waits a moment: the action of the entry runs after this.
                let popover = popover.clone();
                glib::idle_add_local_once(move || popover.unparent());
            }
        ));
        popover.popup();
    }
}

/// Run something when these keys are pressed, "Right" or "<Control>q" for example.
pub fn shortcut(keys: &str, run: impl Fn() + 'static) -> gtk::Shortcut {
    let action = gtk::CallbackAction::new(move |_, _| {
        run();
        glib::Propagation::Stop
    });
    gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string(keys), Some(action))
}
