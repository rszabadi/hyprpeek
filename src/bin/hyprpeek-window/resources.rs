//! What goes inside the cpu, memory and gpu panels.

use std::cell::RefCell;

use gtk::prelude::*;
use hyprpeek::data::gpu::Gpu;
use hyprpeek::data::load::Load;
use hyprpeek::view::text::{duration, size};

use crate::figures::Figures;
use crate::graph::{Graph, Meter, Shape};

/// Cores are listed in columns of this many.
const CORE_ROWS: usize = 8;
/// With more cores than this only their bars are shown, or they would need too much width.
const CORES_WITH_NUMBERS: usize = 16;
const VERTICAL: gtk::Orientation = gtk::Orientation::Vertical;

/// The total over the last two minutes on the left, every core right now on the right.
pub struct CpuView {
    pub widget: gtk::Box,
    pub graph: Graph,
    pub cores: gtk::Grid,
    stats: Figures,
    core_rows: RefCell<Vec<(Meter, gtk::Inscription)>>,
}

impl CpuView {
    pub fn new() -> Self {
        let graph = Graph::new(Shape::Bars, 72);
        graph.widget.set_vexpand(true); // the memory and gpu panels next to it may be taller
        let stats = stats();
        let left = gtk::Box::new(VERTICAL, 8);
        left.set_hexpand(true);
        left.append(&graph.widget);
        left.append(&stats.widget);
        let cores = grid(3, 8);
        cores.set_valign(gtk::Align::Center);
        cores.add_css_class("cores");
        let widget = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        widget.add_css_class("resource");
        widget.append(&left);
        widget.append(&cores);
        Self {
            widget,
            graph,
            cores,
            stats,
            core_rows: RefCell::default(),
        }
    }

    pub fn update(&self, load: &Load) {
        self.graph.push(load.cpu / 100.0);
        self.stats.show(&in_one_line(&load_figures(load)));
        if self.core_rows.borrow().len() != load.cores.len() {
            self.build_cores(load.cores.len());
        }
        for ((meter, value), core) in self.core_rows.borrow().iter().zip(&load.cores) {
            meter.set(core / 100.0);
            value.set_text(Some(&format!("{core:.0}%")));
        }
    }

    fn build_cores(&self, count: usize) {
        while let Some(old) = self.cores.first_child() {
            self.cores.remove(&old);
        }
        let rows = (0..count).map(|core| {
            let meter = Meter::new(5);
            meter.widget.set_size_request(56, -1);
            let value = value_text(5);
            let name = name_label(&format!("C{core}"));
            name.set_width_chars(3);
            let (column, row) = (core / CORE_ROWS * 3, core % CORE_ROWS);
            attach(&self.cores, column, row, &name);
            attach(&self.cores, column + 1, row, &meter.widget);
            if count <= CORES_WITH_NUMBERS {
                attach(&self.cores, column + 2, row, &value);
            }
            (meter, value)
        });
        *self.core_rows.borrow_mut() = rows.collect();
    }
}

fn load_figures(load: &Load) -> Vec<String> {
    let [one, five, fifteen] = load.load_average;
    let frequency = load.frequency_mhz.filter(|mhz| *mhz > 0.0);
    let figures = [
        Some(format!("load {one:.2} {five:.2} {fifteen:.2}")),
        Some(format!("up {}", duration(load.uptime))),
        frequency.map(|mhz| format!("{:.1} GHz", mhz / 1000.0)),
        load.temperature.map(|degrees| format!("{degrees:.0}°C")),
    ];
    figures.into_iter().flatten().collect()
}

/// Used memory over the last two minutes, then used, cache and swap as bars.
pub struct MemoryView {
    pub widget: gtk::Box,
    pub graph: Graph,
    used: Bar,
    cache: Bar,
    swap: Bar,
}

impl MemoryView {
    pub fn new() -> Self {
        // Memory moves slowly: bars would all be the same height.
        let graph = Graph::new(Shape::Area, 40);
        let bars = grid(6, 10);
        let used = Bar::new(&bars, 0, "used", Meter::new(8));
        let cache = Bar::new(&bars, 1, "cache", Meter::plain(8));
        let swap = Bar::new(&bars, 2, "swap", Meter::new(8));
        let widget = gtk::Box::new(VERTICAL, 10);
        widget.add_css_class("resource");
        widget.append(&graph.widget);
        widget.append(&bars);
        Self {
            widget,
            graph,
            used,
            cache,
            swap,
        }
    }

    pub fn update(&self, load: &Load) {
        self.graph.push(share(load.memory_used, load.memory_total));
        let show = |bar: &Bar, amount, total| bar.show(share(amount, total), &size(amount));
        show(&self.used, load.memory_used, load.memory_total);
        show(&self.cache, load.memory_cached, load.memory_total);
        show(&self.swap, load.swap_used, load.swap_total);
        self.swap.set_visible(load.swap_total > 0);
    }
}

/// Load and video memory as bars, like in the memory panel, then name, temperature and power.
///
/// No graph on purpose: under the memory panel it would make the whole top row taller.
pub struct GpuView {
    pub widget: gtk::Box,
    pub stats: Figures,
    load: Bar,
    memory: Bar,
}

impl GpuView {
    pub fn new() -> Self {
        let bars = grid(6, 10);
        let load = Bar::new(&bars, 0, "load", Meter::new(8));
        let memory = Bar::new(&bars, 1, "vram", Meter::new(8));
        let stats = stats();
        let widget = gtk::Box::new(VERTICAL, 8);
        widget.add_css_class("resource");
        widget.append(&bars);
        widget.append(&stats.widget);
        Self {
            widget,
            stats,
            load,
            memory,
        }
    }

    pub fn update(&self, gpu: &Gpu) {
        self.load
            .show(gpu.busy / 100.0, &format!("{:.0}%", gpu.busy));
        let used = size(gpu.vram_used);
        self.memory
            .show(share(gpu.vram_used, gpu.vram_total), &used);
        let note = format!("{used} of {}", size(gpu.vram_total));
        self.memory.meter.widget.set_tooltip_text(Some(&note));
        let figures = [
            Some(gpu.name.clone()),
            gpu.temperature.map(|degrees| format!("{degrees:.0}°C")),
            gpu.power.map(|watts| format!("{watts:.0} W")),
        ];
        self.stats.show(&in_one_line(
            &figures.into_iter().flatten().collect::<Vec<_>>(),
        ));
    }
}

/// A name, a meter and an amount next to each other in a grid.
struct Bar {
    name: gtk::Label,
    meter: Meter,
    value: gtk::Inscription,
}

impl Bar {
    fn new(grid: &gtk::Grid, row: usize, name: &str, meter: Meter) -> Self {
        meter.widget.add_css_class(name);
        let (name, value) = (name_label(name), value_text(10)); // "1023.9 MiB"
        attach(grid, 0, row, &name);
        attach(grid, 1, row, &meter.widget);
        attach(grid, 2, row, &value);
        Self { name, meter, value }
    }

    fn show(&self, fraction: f64, amount: &str) {
        self.meter.set(fraction);
        self.value.set_text(Some(amount));
    }

    fn set_visible(&self, is_visible: bool) {
        self.name.set_visible(is_visible);
        self.meter.widget.set_visible(is_visible);
        self.value.set_visible(is_visible);
    }
}

/// A dim line of figures, that wraps on a narrow tile.
fn stats() -> Figures {
    Figures::wrapping(&["dim", "stats"])
}

/// No-break spaces inside each figure: the line wraps between them.
fn in_one_line(figures: &[String]) -> String {
    let figures = figures.iter().map(|figure| figure.replace(' ', "\u{a0}"));
    figures.collect::<Vec<_>>().join("  ")
}

fn grid(row_spacing: i32, column_spacing: i32) -> gtk::Grid {
    gtk::Grid::builder()
        .row_spacing(row_spacing)
        .column_spacing(column_spacing)
        .build()
}

fn attach(grid: &gtk::Grid, column: usize, row: usize, widget: &impl IsA<gtk::Widget>) {
    let place = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    grid.attach(widget, place(column), place(row), 1, 1);
}

fn name_label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(["dim"])
        .build()
}

/// Always as wide as this many characters, so a new text doesn't change the layout.
fn value_text(width: u32) -> gtk::Inscription {
    gtk::Inscription::builder()
        .xalign(1.0)
        .min_chars(width)
        .css_classes(["value"])
        .build()
}

/// A part of something, from 0 to 1. Nothing of nothing is 0.
#[expect(clippy::cast_precision_loss, reason = "memory is far below 2^53 bytes")]
fn share(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64
    }
}
