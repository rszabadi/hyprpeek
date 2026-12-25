//! The header button with the user's themes and ours, and the btop ones one level down.
//!
//! The menu opens at the theme in use. Picking one applies it right away.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::glib::{self, ControlFlow, clone};
use gtk::prelude::*;
use gtk::{cairo, gdk, graphene};

use crate::graph::set_color;
use crate::themes::{self, Styles, Theme};

const OURS: &str = "ours";
const BTOP: &str = "btop";

pub fn theme_button(styles: Rc<Styles>) -> gtk::MenuButton {
    let button = gtk::MenuButton::builder()
        .icon_name("applications-graphics-symbolic")
        .tooltip_text("Theme")
        .css_classes(["theme-button"])
        .build();
    // Built when it is first opened: there can be dozens of btop themes to read. And again when the
    // user's own have changed.
    let known = RefCell::new(None);
    button.set_create_popup_func(move |button| {
        let yours = Some(themes::yours());
        if *known.borrow() != yours {
            let popover = Menu::popover(styles.clone(), yours.as_deref().unwrap_or_default());
            button.set_popover(Some(&popover));
            known.replace(yours);
        }
    });
    button
}

struct Menu {
    styles: Rc<Styles>,
    pages: gtk::Stack,
    /// Every theme with its row and its check mark.
    choices: RefCell<Vec<(Theme, gtk::ListBoxRow, gtk::Image)>>,
    /// The rows that lead to another page, with the page they are on.
    links: RefCell<Vec<(&'static str, gtk::ListBoxRow)>>,
}

impl Menu {
    fn popover(styles: Rc<Styles>, yours: &[Theme]) -> gtk::Popover {
        let pages = gtk::Stack::builder()
            .vhomogeneous(false)
            .hhomogeneous(false)
            .interpolate_size(true)
            .build();
        let menu = Rc::new(Self {
            styles,
            pages,
            choices: RefCell::default(),
            links: RefCell::default(),
        });
        let main = menu.grouped(themes::ours(yours));
        if !yours.is_empty() {
            main.prepend(&menu.list(yours.to_owned()));
            main.prepend(&label("Yours", &["theme-group"]));
        }
        let btop = themes::from_btop();
        menu.pages.add_named(&scroller(&main), Some(OURS));
        if !btop.is_empty() {
            main.append(&menu.link(OURS, Some(btop.len())));
            let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
            page.append(&menu.link(BTOP, None));
            page.append(&label(
                "The themes that came with btop",
                &["dim", "theme-note"],
            ));
            page.append(&menu.grouped(btop));
            menu.pages.add_named(&scroller(&page), Some(BTOP));
        }
        let popover = gtk::Popover::builder().child(&menu.pages).build();
        popover.connect_show(move |_| {
            menu.show_check();
            let page = if menu.is_btop_in_use() { BTOP } else { OURS };
            menu.open(page, gtk::StackTransitionType::None);
        });
        popover
    }

    fn grouped(self: &Rc<Self>, themes: Vec<Theme>) -> gtk::Box {
        let groups = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let (dark, light): (Vec<_>, Vec<_>) = themes.into_iter().partition(|theme| theme.is_dark);
        for (title, group) in [("Dark", dark), ("Light", light)] {
            if !group.is_empty() {
                groups.append(&label(title, &["theme-group"]));
                groups.append(&self.list(group));
            }
        }
        groups
    }

    fn list(self: &Rc<Self>, themes: Vec<Theme>) -> gtk::ListBox {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["theme-list"])
            .build();
        for theme in &themes {
            let name = label(&theme.name, &[]);
            name.set_hexpand(true);
            let check = gtk::Image::from_icon_name("object-select-symbolic");
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            content.append(&preview(theme));
            content.append(&name);
            content.append(&check);
            let row = gtk::ListBoxRow::builder().child(&content).build();
            list.append(&row);
            self.choices.borrow_mut().push((theme.clone(), row, check));
        }
        list.connect_row_activated(clone!(
            #[weak(rename_to = menu)]
            self,
            move |_, row| {
                let index = usize::try_from(row.index()).unwrap_or_default();
                if let Some(theme) = themes.get(index) {
                    menu.pick(theme);
                }
            }
        ));
        list
    }

    /// A row that switches between the pages: "btop themes  38 >" or "< btop themes".
    fn link(self: &Rc<Self>, page: &'static str, count: Option<usize>) -> gtk::ListBox {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let title = label("btop themes", &[]);
        title.set_hexpand(true);
        if let Some(count) = count {
            content.append(&title);
            content.append(&label(&count.to_string(), &["dim"]));
            content.append(&gtk::Image::from_icon_name("go-next-symbolic"));
        } else {
            title.add_css_class("theme-link-title");
            content.append(&gtk::Image::from_icon_name("go-previous-symbolic"));
            content.append(&title);
        }
        let row = gtk::ListBoxRow::builder().child(&content).build();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["theme-list", "theme-link"])
            .build();
        list.append(&row);
        self.links.borrow_mut().push((page, row));
        list.connect_row_activated(clone!(
            #[weak(rename_to = menu)]
            self,
            move |_, _| {
                if page == OURS {
                    menu.open(BTOP, gtk::StackTransitionType::SlideLeft);
                } else {
                    menu.open(OURS, gtk::StackTransitionType::SlideRight);
                }
            }
        ));
        list
    }

    fn open(self: &Rc<Self>, page: &str, transition: gtk::StackTransitionType) {
        self.pages.set_transition_type(transition);
        self.pages.set_visible_child_name(page);
        glib::idle_add_local_once(clone!(
            #[weak(rename_to = menu)]
            self,
            move || menu.focus_current()
        ));
    }

    fn is_btop_in_use(&self) -> bool {
        let current = self.styles.current();
        let choices = self.choices.borrow();
        let mut choices = choices.iter().map(|(theme, ..)| theme);
        choices.any(|theme| theme.key == current && theme.is_from_btop())
    }

    /// Focus the theme in use if it is on this page, else the row that leads to it.
    fn focus_current(&self) {
        let page = self.pages.visible_child_name().unwrap_or_default();
        let row = if (page == BTOP) == self.is_btop_in_use() {
            let current = self.styles.current();
            let choices = self.choices.borrow();
            let found = choices.iter().find(|(theme, ..)| theme.key == current);
            found.map(|(_, row, _)| row.clone())
        } else {
            None
        };
        let row = row.or_else(|| {
            let links = self.links.borrow();
            let found = links.iter().find(|(known, _)| page == *known);
            found.map(|(_, row)| row.clone())
        });
        let Some(row) = row else {
            return;
        };
        row.grab_focus();
        let frames = Cell::new(0);
        // A page that just became visible is laid out a frame later.
        self.pages.add_tick_callback(move |pages, _| {
            frames.set(frames.get() + 1);
            if scroll_to_middle(pages, &row).is_some() || frames.get() > 10 {
                ControlFlow::Break
            } else {
                ControlFlow::Continue
            }
        });
    }

    fn pick(&self, theme: &Theme) {
        self.styles.pick(theme);
        self.show_check();
    }

    fn show_check(&self) {
        let current = self.styles.current();
        for (theme, _, check) in &*self.choices.borrow() {
            check.set_opacity(if theme.key == current { 1.0 } else { 0.0 });
        }
    }
}

/// Scroll the visible page so that `row` sits in the middle. None while it has no position yet.
fn scroll_to_middle(pages: &gtk::Stack, row: &gtk::ListBoxRow) -> Option<()> {
    let scroller = pages
        .visible_child()?
        .downcast::<gtk::ScrolledWindow>()
        .ok()?;
    let page = scroller.child()?.first_child()?; // inside of the scrolled window's viewport
    let point = row.compute_point(&page, &graphene::Point::zero())?;
    let height = Some(row.height()).filter(|height| *height > 0)?;
    let adjustment = scroller.vadjustment();
    let middle = f64::from(point.y()) + f64::from(height) / 2.0 - adjustment.page_size() / 2.0;
    let end = (adjustment.upper() - adjustment.page_size()).max(0.0);
    adjustment.set_value(middle.clamp(0.0, end));
    Some(())
}

fn scroller(child: &gtk::Box) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(child)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .propagate_natural_width(true)
        .max_content_height(560)
        .build()
}

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder().label(text).xalign(0.0).build();
    label.set_css_classes(classes);
    label
}

/// The colours that a preview needs, read from the theme without applying it.
struct Colors {
    background: Option<gdk::RGBA>,
    text: Option<gdk::RGBA>,
    border: Option<gdk::RGBA>,
    low: Option<gdk::RGBA>,
    high: Option<gdk::RGBA>,
}

/// A tiny panel in the theme's colours: background, border, two lines of text and a graph.
fn preview(theme: &Theme) -> gtk::DrawingArea {
    let text = theme.color(&["app_fg"]);
    let colors = Colors {
        background: theme.color(&["app_bg"]),
        text,
        border: theme.color(&["box_proc", "app_border"]).or(text),
        low: theme.color(&["graph_low", "app_accent"]),
        high: theme.color(&["graph_high", "app_danger", "app_accent"]),
    };
    let preview = gtk::DrawingArea::builder()
        .content_width(64)
        .content_height(34)
        .valign(gtk::Align::Center)
        .css_classes(["theme-preview"])
        .build();
    preview.set_draw_func(move |widget, cr, width, height| {
        let size = (f64::from(width), f64::from(height));
        let _ = draw_preview(cr, size, &colors, widget.color()); // see Graph
    });
    preview
}

fn draw_preview(
    cr: &cairo::Context,
    (width, height): (f64, f64),
    colors: &Colors,
    fallback: gdk::RGBA,
) -> Result<(), cairo::Error> {
    let fill = |color: Option<gdk::RGBA>, strength: f32, (x, y, width, height)| {
        let color = color.unwrap_or(fallback);
        set_color(cr, color.with_alpha(color.alpha() * strength));
        cr.rectangle(x, y, width, height);
    };
    fill(colors.background, 1.0, (0.0, 0.0, width, height));
    cr.fill()?;
    cr.set_line_width(1.0);
    fill(colors.border, 1.0, (4.5, 4.5, width - 9.0, height - 9.0));
    cr.stroke()?;
    fill(colors.text, 1.0, (9.0, 10.0, 22.0, 3.0));
    cr.fill()?;
    fill(colors.text, 0.45, (9.0, 17.0, 14.0, 3.0));
    cr.fill()?;
    for (i, level) in (0..).zip([0.35, 0.6, 0.45, 0.9, 0.7]) {
        let bar = level * (height - 18.0);
        let color = if level > 0.8 { colors.high } else { colors.low };
        fill(
            color,
            1.0,
            (36.0 + f64::from(i) * 4.5, height - 9.0 - bar, 3.0, bar),
        );
        cr.fill()?;
    }
    // An outline in the menu's text colour, so light ones show on light menus.
    fill(None, 0.25, (0.5, 0.5, width - 1.0, height - 1.0));
    cr.stroke()
}
