use super::*;

fn process(pid: u32, name: &str, cpu: f64) -> Row {
    let numbers = Numbers {
        cpu: Some(cpu),
        memory: Some(u64::from(pid) * 1000),
        pid: Some(pid),
        ..Numbers::default()
    };
    let values = Values {
        name: name.into(),
        detail: format!("--name {name}"),
        numbers: Some(numbers),
        ..Values::default()
    };
    Row::new(Key::Process(pid), values)
}

fn heading(place: i64, name: &str, children: Vec<Row>) -> Row {
    let values = Values {
        name: name.into(),
        ..Values::default()
    };
    Row::new(Key::Heading(Place(0, place, String::new())), values).holding(children)
}

fn key(place: i64) -> Key {
    Key::Heading(Place(0, place, String::new()))
}

/// The names in view, each with a dash for every row that it is inside of.
fn names(tree: &Tree) -> Vec<String> {
    let lines = tree.lines().into_iter();
    lines
        .map(|line| "-".repeat(line.depth) + &line.values.name)
        .collect()
}

/// Two workspaces and a program that started two others.
fn desktop() -> Vec<Row> {
    let children = vec![process(11, "helper", 1.0), process(12, "Tab", 9.0)];
    vec![
        heading(2, "two", vec![process(20, "kitty", 3.0)]),
        heading(
            1,
            "one",
            vec![
                process(5, "mpv", 1.0),
                process(10, "browser", 5.0).holding(children),
            ],
        ),
    ]
}

fn tree() -> Tree {
    let mut tree = Tree::default();
    tree.sort_by(Column::Cpu, Order::Ascending);
    tree.update(desktop(), false);
    tree
}

#[test]
fn headings_are_open_and_everything_else_is_closed() {
    let tree = tree();
    assert_eq!(names(&tree), ["one", "-browser", "-mpv", "two", "-kitty"]);
    let open: Vec<_> = tree.lines().iter().map(|line| line.open).collect();
    assert_eq!(open, [Some(true), Some(false), None, Some(true), None]);
}

#[test]
fn a_row_stays_open_until_it_is_gone() {
    let mut tree = tree();
    assert!(tree.set_open(&Key::Process(10), true));
    assert!(
        !tree.set_open(&Key::Process(10), true),
        "it is open already"
    );
    assert!(
        !tree.set_open(&Key::Process(5), true),
        "there is nothing in it"
    );
    assert!(
        !tree.set_open(&Key::Process(99), true),
        "there is no such row"
    );
    assert!(tree.set_open(&key(2), false));
    let expected = ["one", "-browser", "--Tab", "--helper", "-mpv", "two"];
    assert_eq!(names(&tree), expected);
    tree.update(desktop(), false);
    assert_eq!(names(&tree), expected);

    tree.update(vec![], false);
    tree.update(desktop(), false);
    assert_eq!(names(&tree), ["one", "-browser", "-mpv", "two", "-kitty"]);
}

#[test]
fn folding_closes_the_headings_and_those_to_come() {
    let mut tree = tree();
    tree.set_open(&key(1), false);
    tree.fold(true);
    assert_eq!(names(&tree), ["one", "two"]);
    tree.set_open(&key(1), true);
    let more = desktop()
        .into_iter()
        .chain([heading(3, "three", vec![process(30, "new", 0.0)])]);
    tree.update(more.collect(), false);
    assert_eq!(names(&tree), ["one", "-browser", "-mpv", "two", "three"]);
    tree.fold(false);
    let all = ["one", "-browser", "-mpv", "two", "-kitty", "three", "-new"];
    assert_eq!(names(&tree), all);
}

#[test]
fn every_column_sorts_but_headings_stay() {
    let order = |column, order| {
        let mut tree = tree();
        tree.sort_by(column, order);
        assert_eq!(tree.sorted_by(), Some((column, order)));
        names(&tree)[1..3].join(" ")
    };
    // The biggest numbers come first, and a name's case doesn't matter.
    assert_eq!(order(Column::Name, Order::Ascending), "-browser -mpv");
    assert_eq!(order(Column::Name, Order::Descending), "-mpv -browser");
    assert_eq!(order(Column::Cpu, Order::Ascending), "-browser -mpv");
    assert_eq!(order(Column::Cpu, Order::Descending), "-mpv -browser");
    assert_eq!(order(Column::Memory, Order::Ascending), "-browser -mpv");
    assert_eq!(order(Column::Memory, Order::Descending), "-mpv -browser");
    assert_eq!(order(Column::Pid, Order::Ascending), "-mpv -browser");
    assert_eq!(order(Column::Pid, Order::Descending), "-browser -mpv");

    let mut names = vec![
        process(1, "b", 0.0),
        process(2, "A", 0.0),
        process(3, "c", 0.0),
    ];
    sort(
        &mut names,
        Column::Name,
        Order::Ascending,
        &mut HashMap::new(),
    );
    let names: Vec<_> = names.iter().map(|row| row.values.name.as_str()).collect();
    assert_eq!(names, ["A", "b", "c"]);
}

#[test]
fn equal_rows_stay_as_they_came() {
    let rows = || (1..=9).map(|pid| process(pid, "idle", if pid % 2 == 0 { 0.0 } else { -0.0 }));
    for order in [Order::Ascending, Order::Descending] {
        let mut tree = Tree::default();
        tree.sort_by(Column::Cpu, order);
        tree.update(rows().collect(), false);
        let pids: Vec<Key> = tree.lines().into_iter().map(|line| line.key).collect();
        assert_eq!(pids, (1..=9).map(Key::Process).collect::<Vec<_>>());
    }
}

#[test]
fn held_rows_keep_their_order_and_new_ones_find_their_place() {
    let mut tree = Tree::default();
    tree.sort_by(Column::Cpu, Order::Ascending);
    tree.update(
        vec![
            process(1, "a", 9.0),
            process(2, "b", 5.0),
            process(3, "c", 1.0),
        ],
        false,
    );
    // They changed places, and one more came.
    let now = || {
        vec![
            process(1, "a", 0.0),
            process(2, "b", 5.0),
            process(3, "c", 9.0),
            process(4, "d", 7.0),
        ]
    };
    tree.update(now(), true);
    assert_eq!(names(&tree), ["a", "d", "b", "c"]);
    assert_eq!(
        tree.lines()[0].values.numbers.as_ref().unwrap().cpu,
        Some(0.0),
        "the numbers go on"
    );
    tree.resort();
    assert_eq!(names(&tree), ["c", "d", "b", "a"]);
    // A click on a column counts, with the pointer over the table or not.
    tree.update(now(), true);
    tree.sort_by(Column::Name, Order::Descending);
    assert_eq!(names(&tree), ["d", "c", "b", "a"]);
}

#[test]
fn the_filter_keeps_what_leads_to_a_match() {
    let found = |text| {
        let mut tree = tree();
        tree.update(filter(&desktop(), text), false);
        tree.set_open(&Key::Process(10), true);
        names(&tree)
    };
    assert_eq!(found("  TAB "), ["one", "-browser", "--Tab"]);
    assert_eq!(found("browser"), ["one", "-browser", "--Tab", "--helper"]);
    assert_eq!(found("--name kit"), ["two", "-kitty"]);
    assert_eq!(found("20"), ["two", "-kitty"]);
    assert!(found("2").is_empty(), "a part of a pid is no match");
    assert!(found("one").is_empty(), "headings are no match");
    assert_eq!(found(" ").len(), 7);
}

#[test]
fn reveal_opens_what_leads_there() {
    let mut tree = tree();
    tree.set_open(&key(1), false);
    let is_tab = |row: &Row| row.values.name == "Tab";
    assert_eq!(tree.reveal(is_tab), Some(Key::Process(12)));
    let all = [
        "one", "-browser", "--Tab", "--helper", "-mpv", "two", "-kitty",
    ];
    assert_eq!(names(&tree), all);
    assert_eq!(tree.parent(&Key::Process(12)), Some(Key::Process(10)));
    assert_eq!(tree.parent(&Key::Process(10)), Some(key(1)));
    assert_eq!(tree.parent(&key(1)), None);
    assert_eq!(tree.reveal(|row| row.values.name == "nobody"), None);
    // The least nested one, even if it comes later.
    let found = tree.reveal(|row| matches!(row.key, Key::Process(pid) if pid != 5 && pid != 10));
    assert_eq!(found, Some(Key::Process(20)));
}
