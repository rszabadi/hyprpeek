use super::super::testing::Folder;
use super::*;

fn parse(text: &str) -> State {
    State::parse(&Json::parse(text).unwrap())
}

#[test]
fn state_survives_a_round_trip() {
    let folder = Folder::new();
    let path = folder.path("hyprpeek/state.json");
    let state = State {
        hidden: vec![Panel::Cpu, Panel::Gpu],
        header: false,
        sort: Some((Column::Memory, Order::Ascending)),
        size: Some((1100, 760)),
        interval: 1,
    };
    state.save(&path).unwrap();

    let text = r#"{"hidden": ["cpu", "gpu"], "header": false, "sort": ["memory", "ascending"], "size": [1100, 760], "interval": 1}"#;
    assert_eq!(fs::read_to_string(&path).unwrap(), format!("{text}\n"));
    assert_eq!(State::load(&path), state);
    let files = fs::read_dir(path.parent().unwrap()).unwrap();
    assert_eq!(files.count(), 1); // no temporary file left

    State::default().save(&path).unwrap();
    assert_eq!(State::load(&path), State::default());
}

#[test]
fn a_missing_or_broken_file_means_defaults() {
    let folder = Folder::new();
    assert_eq!(State::load(&folder.path("missing.json")), State::default());
    let broken = folder.write("broken.json", "{not json");
    assert_eq!(State::load(&broken), State::default());
}

#[test]
fn unexpected_values_are_dropped() {
    let odd = r#"{"hidden": ["windows", "nonsense", 3, "windows", "cpu"],
        "header": 0, "sort": ["__class__", "ascending"], "size": [true, 99999]}"#;
    let expected = State {
        hidden: vec![Panel::Cpu, Panel::Windows],
        ..State::default()
    };
    assert_eq!(parse(odd), expected);
    for odd in [
        r#"["not", "a", "dict"]"#,
        r#"{"sort": ["cpu", "sideways"], "size": [200, 760]}"#,
        r#"{"sort": ["cpu"], "size": [800, 600, 1]}"#,
        r#"{"sort": "cpu", "size": [800, 1e300], "hidden": "cpu"}"#,
    ] {
        assert_eq!(parse(odd), State::default(), "{odd}");
    }
}

#[test]
fn refresh_interval_is_one_of_the_offered_ones() {
    assert_eq!(State::default().interval, 4);
    assert_eq!(parse(r#"{"interval": 2}"#).interval, 2);
    for odd in ["0", "3", "0.5", "-1", "true", "\"1\"", "null", "4294967298"] {
        assert_eq!(
            parse(&format!(r#"{{"interval": {odd}}}"#)).interval,
            4,
            "{odd}"
        );
    }
}

#[test]
fn config_folder_is_in_the_home_folder_unless_told_otherwise() {
    let env = |own: &'static str| {
        move |name: &str| match name {
            "HOME" => Some("/home/me".to_owned()),
            "XDG_CONFIG_HOME" => Some(own.to_owned()),
            _ => None,
        }
    };
    assert_eq!(config_folder(env("")), Path::new("/home/me/.config"));
    assert_eq!(config_folder(env("/etc/mine")), Path::new("/etc/mine"));
}
