//! Graphs and meters, drawn with Cairo in the theme's colours.
//!
//! Load is coloured on a scale from @graph_low through @graph_mid to @graph_high, so a busy core
//! or a full memory bar changes colour as well as size.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use gtk::cairo::{self, Context, LinearGradient};
use gtk::gdk::RGBA;
use gtk::prelude::*;

/// Pixels between bars.
const GAP: f64 = 2.0;

/// What a graph looks like: bars, or a filled area for things that change slowly.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Bars,
    Area,
}

/// The last few values from 0 to 1, the newest on the right.
pub struct Graph {
    pub widget: gtk::DrawingArea,
    values: Rc<RefCell<Values>>,
}

#[derive(Default)]
struct Values {
    list: VecDeque<f64>,
    /// How many fit.
    room: usize,
}

impl Graph {
    pub fn new(shape: Shape, height: i32) -> Self {
        let values = Rc::new(RefCell::new(Values::default()));
        let widget = gtk::DrawingArea::builder()
            .hexpand(true)
            .content_height(height)
            .css_classes(["graph"])
            .build();
        let shown = values.clone();
        widget.set_draw_func(move |widget, cr, width, height| {
            let size = (f64::from(width), f64::from(height));
            // Drawing can only fail for lack of memory, and the next refresh draws again.
            let _ = draw_graph(widget, cr, size, shape, &shown.borrow());
        });
        Self { widget, values }
    }

    /// How many values the graph holds: 30 are two minutes at one every 4 s. It keeps the newest.
    pub fn set_room(&self, room: usize) {
        self.values.borrow_mut().room = room;
        self.values.borrow_mut().forget_old();
        self.widget.queue_draw();
    }

    pub fn push(&self, value: f64) {
        self.values
            .borrow_mut()
            .list
            .push_back(value.clamp(0.0, 1.0));
        self.values.borrow_mut().forget_old();
        self.widget.queue_draw();
    }
}

impl Values {
    fn forget_old(&mut self) {
        let old = self.list.len().saturating_sub(self.room);
        self.list.drain(..old);
    }
}

fn draw_graph(
    widget: &gtk::DrawingArea,
    cr: &Context,
    (width, height): (f64, f64),
    shape: Shape,
    values: &Values,
) -> Result<(), cairo::Error> {
    #[expect(clippy::cast_precision_loss, reason = "there are at most 120")]
    let (room, count) = (values.room.max(1) as f64, values.list.len() as f64);
    let slot = width / room;
    set_track_color(widget, cr);
    cr.rectangle(0.0, height - 1.0, width, 1.0); // the base line
    // Faint guides, so a quiet graph still reads as a graph.
    for quarter in [0.25, 0.5, 0.75] {
        let mut x = 0.0;
        while x < width {
            cr.rectangle(x, (height * (1.0 - quarter)).round(), 2.0, 1.0);
            x += 6.0;
        }
    }
    cr.fill()?;
    // One gradient for the whole height: a tall bar reaches the "high" colour.
    let scale = LinearGradient::new(0.0, height, 0.0, 0.0);
    set_load_colors(widget, cr, &scale)?;
    let mut x = width - slot * count;
    match (shape, values.list.back()) {
        (_, None) => return Ok(()),
        (Shape::Area, Some(newest)) => {
            cr.move_to(x, height);
            for value in &values.list {
                cr.line_to(x + slot / 2.0, height - value * height);
                x += slot;
            }
            cr.line_to(width, height - newest * height);
            cr.line_to(width, height);
            cr.close_path();
        }
        (Shape::Bars, Some(_)) => {
            for value in &values.list {
                let bar = if *value > 0.0 {
                    (value * height).max(1.0)
                } else {
                    0.0
                };
                cr.rectangle(x, height - bar, (slot - GAP).max(1.0), bar);
                x += slot;
            }
        }
    }
    cr.fill()
}

/// A flat bar.
pub struct Meter {
    pub widget: gtk::DrawingArea,
    fraction: Rc<Cell<f64>>,
}

impl Meter {
    /// Its colour tells how full it is, from low to high.
    pub fn new(height: i32) -> Self {
        Self::build(height, true)
    }

    /// It has the colour that CSS gives it.
    pub fn plain(height: i32) -> Self {
        Self::build(height, false)
    }

    fn build(height: i32, has_scale: bool) -> Self {
        let fraction = Rc::new(Cell::new(0.0));
        let widget = gtk::DrawingArea::builder()
            .hexpand(true)
            .content_height(height)
            .valign(gtk::Align::Center)
            .css_classes(["meter"])
            .build();
        let shown = fraction.clone();
        widget.set_draw_func(move |widget, cr, width, height| {
            let size = (f64::from(width), f64::from(height));
            let _ = draw_meter(widget, cr, size, shown.get(), has_scale); // see Graph
        });
        Self { widget, fraction }
    }

    /// Only draws it again when that makes a difference of a pixel. Whatever is drawn again counts as
    /// changed, and with too many changes GTK draws everything around them as well.
    pub fn set(&self, fraction: f64) {
        let old = self.fraction.replace(fraction.clamp(0.0, 1.0));
        let width = f64::from(self.widget.width());
        if (filled(width, old) - filled(width, self.fraction.get())).abs() > 0.0 {
            self.widget.queue_draw();
        }
    }
}

/// How many pixels of a meter are full.
fn filled(width: f64, fraction: f64) -> f64 {
    (width * fraction).round()
}

fn draw_meter(
    widget: &gtk::DrawingArea,
    cr: &Context,
    (width, height): (f64, f64),
    fraction: f64,
    has_scale: bool,
) -> Result<(), cairo::Error> {
    set_track_color(widget, cr);
    cr.rectangle(0.0, 0.0, width, height);
    cr.fill()?;
    if has_scale {
        // Spread the scale over the whole width, so the end colour tells how full it is.
        set_load_colors(widget, cr, &LinearGradient::new(0.0, 0.0, width, 0.0))?;
    } else {
        set_color(cr, widget.color());
    }
    cr.rectangle(0.0, 0.0, filled(width, fraction), height);
    cr.fill()
}

fn set_track_color(widget: &gtk::DrawingArea, cr: &Context) {
    set_color(cr, widget.color().with_alpha(0.07));
}

pub fn set_color(cr: &Context, color: RGBA) {
    cr.set_source_rgba(
        color.red().into(),
        color.green().into(),
        color.blue().into(),
        color.alpha().into(),
    );
}

fn set_load_colors(
    widget: &gtk::DrawingArea,
    cr: &Context,
    scale: &LinearGradient,
) -> Result<(), cairo::Error> {
    let steps = [(0.0, "graph_low"), (0.5, "graph_mid"), (1.0, "graph_high")];
    for (offset, name) in steps {
        let color = named_color(widget, name).unwrap_or_else(|| widget.color());
        scale.add_color_stop_rgba(
            offset,
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            color.alpha().into(),
        );
    }
    cr.set_source(scale)
}

/// A colour that the theme defines.
//
// limitation: this is deprecated since GTK 4.10 and has no replacement yet. It is the only way to
// read a theme's @define-color from code.
#[expect(deprecated, reason = "see above")]
fn named_color(widget: &gtk::DrawingArea, name: &str) -> Option<RGBA> {
    widget.style_context().lookup_color(name)
}
