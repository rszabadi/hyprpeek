//! What a table or a list shows, as plain data: rows that can hold other rows, which of them are
//! open, and their order.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use crate::data::autostart::Source;
use crate::data::privacy::Kind;
use crate::data::privacy::network::Protocol;
use crate::data::state::{Column, Order};

/// Tells a row from the others, and stays the same from one refresh to the next.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Heading(Place),
    Process(u32),
    /// The windows of a program whose process is unknown.
    Window(u64),
    Capture(Kind, String, Option<u32>, String),
    /// A program that uses the network. None: those of other users.
    Program(Option<Arc<str>>),
    /// The other end of one of its connections.
    Peer(Option<Arc<str>>, SocketAddr),
    /// Where it can be reached.
    Port(Option<Arc<str>>, Protocol, u16),
    Autostart(Source, String, String),
}

/// Where a heading goes: these are compared from left to right, however the rest is sorted.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place(pub u8, pub i64, pub String);

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub key: Key,
    pub values: Arc<Values>,
    /// None: it can't be opened.
    pub children: Option<Vec<Row>>,
}

/// What a row says.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Values {
    pub name: String,
    /// Dim text after the name.
    pub detail: String,
    /// Empty: none.
    pub tooltip: String,
    pub icon: Option<Icon>,
    /// Text on the right, in lists.
    pub info: String,
    /// How the icon and the text on the right look.
    pub tone: Tone,
    /// None: the row has no numbers.
    pub numbers: Option<Numbers>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Icon {
    /// By its name in the icon theme.
    Named(String),
    File(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Plain,
    Dim,
    /// Someone is recording.
    Recording,
    Running,
}

/// The numbers in the columns of a table.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Numbers {
    /// Share of the whole processor. None: unknown.
    pub cpu: Option<f64>,
    /// None: unknown.
    pub memory: Option<u64>,
    pub pid: Option<u32>,
    /// How strongly to shade them, from 0 to 4.
    pub cpu_heat: u8,
    pub memory_heat: u8,
}

/// A row at its place in the view.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub key: Key,
    pub values: Arc<Values>,
    /// How many rows it is inside of.
    pub depth: usize,
    /// None: it can't be opened.
    pub open: Option<bool>,
}

impl Key {
    pub fn is_heading(&self) -> bool {
        matches!(self, Self::Heading(_))
    }
}

impl Row {
    pub fn new(key: Key, values: Values) -> Self {
        Self {
            key,
            values: values.into(),
            children: None,
        }
    }

    /// Without any children the row can't be opened, unless it is a heading.
    pub fn holding(self, children: Vec<Self>) -> Self {
        let can_open = self.key.is_heading() || !children.is_empty();
        Self {
            children: can_open.then_some(children),
            ..self
        }
    }

    /// Whether what the user typed is in it.
    fn matches(&self, text: &str) -> bool {
        let values = &self.values;
        let pid = values.numbers.as_ref().and_then(|numbers| numbers.pid);
        !self.key.is_heading()
            && (values.name.to_lowercase().contains(text)
                || values.detail.to_lowercase().contains(text)
                || pid.is_some_and(|pid| pid.to_string() == text))
    }
}

/// The rows whose name, detail or pid has `text` in it, with whatever leads to them.
///
/// A row that matches keeps all its children; a row that only leads to matches keeps just those.
/// Headings never match by themselves.
pub fn filter(rows: &[Row], text: &str) -> Vec<Row> {
    let text = text.trim().to_lowercase();
    if text.is_empty() {
        return rows.to_vec();
    }
    let kept = rows.iter().filter_map(|row| {
        if row.matches(&text) {
            return Some(row.clone());
        }
        let children = filter(row.children.as_ref()?, &text);
        (!children.is_empty()).then(|| Row {
            key: row.key.clone(),
            values: row.values.clone(),
            children: Some(children),
        })
    });
    kept.collect()
}

/// All rows of a table or a list, with what the user did to them.
#[derive(Debug, Default)]
pub struct Tree {
    rows: Vec<Row>,
    /// Those that are not as they started: headings start open, everything else closed.
    toggled: HashSet<Key>,
    /// Headings start closed too.
    is_folded: bool,
    sort: Option<(Column, Order)>,
    /// What the rows are ordered by, from when they were last sorted.
    ranks: HashMap<Key, Rank>,
}

/// Compared from left to right. Names only have a text, everything else only a number.
#[derive(Debug, Clone, PartialEq)]
struct Rank(f64, String);

impl Tree {
    /// Take over new rows. With `hold` the known ones stay in the order they are in.
    pub fn update(&mut self, rows: Vec<Row>, hold: bool) {
        self.rows = rows;
        if !hold {
            self.ranks.clear();
        }
        self.sort();
        let mut known = HashSet::new();
        visit(&self.rows, &mut |row| {
            known.insert(&row.key);
        });
        self.toggled.retain(|key| known.contains(key));
        self.ranks.retain(|key, _| known.contains(key));
    }

    /// Order the rows inside of each other row by this column. Headings keep their places.
    pub fn sort_by(&mut self, column: Column, order: Order) {
        self.sort = Some((column, order));
        self.ranks.clear();
        self.sort();
    }

    pub fn sorted_by(&self) -> Option<(Column, Order)> {
        self.sort
    }

    /// Sort again by what the rows say now.
    pub fn resort(&mut self) {
        self.ranks.clear();
        self.sort();
    }

    fn sort(&mut self) {
        if let Some((column, order)) = self.sort {
            sort(&mut self.rows, column, order, &mut self.ranks);
        }
    }

    /// The rows in view, from top to bottom.
    pub fn lines(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        self.add_lines(&self.rows, 0, &mut lines);
        lines
    }

    fn add_lines(&self, rows: &[Row], depth: usize, lines: &mut Vec<Line>) {
        for row in rows {
            let open = row.children.as_ref().map(|_| self.is_open(&row.key));
            lines.push(Line {
                key: row.key.clone(),
                values: row.values.clone(),
                depth,
                open,
            });
            if let Some(children) = row.children.as_ref().filter(|_| open == Some(true)) {
                self.add_lines(children, depth + 1, lines);
            }
        }
    }

    fn is_open(&self, key: &Key) -> bool {
        (key.is_heading() && !self.is_folded) != self.toggled.contains(key)
    }

    /// False: nothing changed.
    pub fn set_open(&mut self, key: &Key, open: bool) -> bool {
        let can_open = self
            .path_to(|row| row.key == *key)
            .is_some_and(|path| path.last().is_some_and(|row| row.children.is_some()));
        if !can_open || self.is_open(key) == open {
            return false;
        }
        if !self.toggled.remove(key) {
            self.toggled.insert(key.clone());
        }
        true
    }

    /// Open or close every heading, and the ones that show up later.
    pub fn fold(&mut self, is_folded: bool) {
        self.is_folded = is_folded;
        self.toggled.retain(|key| !key.is_heading());
    }

    /// Open whatever leads to the first row that matches, the least nested one. Returns its key.
    pub fn reveal(&mut self, matches: impl Fn(&Row) -> bool) -> Option<Key> {
        let path = self.path_to(matches)?;
        let mut path: Vec<Key> = path.into_iter().map(|row| row.key.clone()).collect();
        let found = path.pop();
        for key in &path {
            self.set_open(key, true);
        }
        found
    }

    /// The row that this one is in.
    pub fn parent(&self, key: &Key) -> Option<Key> {
        let path = self.path_to(|row| row.key == *key)?;
        path.iter().nth_back(1).map(|row| row.key.clone())
    }

    /// The first row that matches, the least nested one, after all those it is in.
    fn path_to(&self, matches: impl Fn(&Row) -> bool) -> Option<Vec<&Row>> {
        let mut level: Vec<Vec<&Row>> = self.rows.iter().map(|row| vec![row]).collect();
        while !level.is_empty() {
            if let Some(found) = level
                .iter()
                .position(|path| path.last().is_some_and(|row| matches(row)))
            {
                return Some(level.swap_remove(found));
            }
            let deeper = level.iter().flat_map(|path| {
                let children = path.last().and_then(|row| row.children.as_ref());
                let children = children.into_iter().flatten();
                children.map(move |row| path.iter().copied().chain([row]).collect())
            });
            level = deeper.collect();
        }
        None
    }
}

fn visit<'a>(rows: &'a [Row], look: &mut impl FnMut(&'a Row)) {
    for row in rows {
        look(row);
        visit(row.children.as_deref().unwrap_or_default(), look);
    }
}

fn sort(rows: &mut [Row], column: Column, order: Order, ranks: &mut HashMap<Key, Rank>) {
    for row in &mut *rows {
        if !ranks.contains_key(&row.key) {
            ranks.insert(row.key.clone(), Rank::new(&row.values, column));
        }
        if let Some(children) = &mut row.children {
            sort(children, column, order, ranks);
        }
    }
    // Rows with the same rank stay as they came, so they don't jump around.
    rows.sort_by(|a, b| match (&a.key, &b.key) {
        (Key::Heading(a), Key::Heading(b)) => a.cmp(b),
        (a, b) => {
            let result = ranks[a].compare(&ranks[b]);
            match order {
                Order::Ascending => result,
                Order::Descending => result.reverse(),
            }
        }
    });
}

impl Rank {
    /// The biggest number first, because that is what you look for in a task manager.
    fn new(values: &Values, column: Column) -> Self {
        let numbers = values.numbers.as_ref();
        #[expect(
            clippy::cast_precision_loss,
            reason = "sizes of memory are far below 2^53"
        )]
        let number = match column {
            Column::Name => return Self(0.0, values.name.to_lowercase()),
            Column::Cpu => -numbers.and_then(|numbers| numbers.cpu).unwrap_or(0.0),
            Column::Memory => -(numbers.and_then(|numbers| numbers.memory).unwrap_or(0) as f64),
            Column::Pid => numbers.and_then(|numbers| numbers.pid).unwrap_or(0).into(),
        };
        Self(number, String::new())
    }

    fn compare(&self, other: &Self) -> Ordering {
        // Adding zero makes one zero of the two there are, 0.0 and -0.0.
        let number = (self.0 + 0.0).total_cmp(&(other.0 + 0.0));
        number.then_with(|| self.1.cmp(&other.1))
    }
}

#[cfg(test)]
mod tests;
