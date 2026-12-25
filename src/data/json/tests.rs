use super::*;

fn text(text: &str) -> Json<'_> {
    Json::Text(text.into())
}

#[test]
fn reads_every_kind_of_value() {
    let read = Json::parse(
        "\r\n { \"a\" : [ 1 , -2.5e1, true,false , null ] , \"b\":{}, \"c\": [], \"\": \"x\"}\t",
    );
    let items = vec![
        Json::Number(1.0),
        Json::Number(-25.0),
        Json::Bool(true),
        Json::Bool(false),
        Json::Null,
    ];

    assert_eq!(
        read,
        Some(Json::Object(vec![
            ("a".into(), Json::List(items)),
            ("b".into(), Json::Object(vec![])),
            ("c".into(), Json::List(vec![])),
            ("".into(), text("x")),
        ]))
    );
}

#[test]
fn reads_escapes_in_text() {
    let cases = [
        (r#""""#, ""),
        (r#""plain ñ 🎵""#, "plain ñ 🎵"),
        (r#""\"\\\/\b\f\n\r\t""#, "\"\\/\u{8}\u{c}\n\r\t"),
        (r#""a\u00f1o \u20AC \ud83c\udfb5!""#, "año € 🎵!"),
        (r#""\ud83c alone""#, "\u{fffd} alone"),
        (r#""\udfb5""#, "\u{fffd}"),
        (r#""\ud83c\u0041""#, "\u{fffd}"), // half a pair takes the next one with it
        ("\"line\nbreak\"", "line\nbreak"), // not allowed, but no reason to refuse everything
    ];
    for (json, expected) in cases {
        assert_eq!(Json::parse(json), Some(text(expected)), "{json}");
    }
}

#[test]
fn text_without_escapes_is_not_copied() {
    let Some(Json::Text(Cow::Borrowed(_))) = Json::parse("\"as it is\"") else {
        panic!("copied");
    };
}

#[test]
fn refuses_anything_else() {
    let broken = [
        "",
        " ",
        "nul",
        "nothing",
        "[1, 2",
        "[1 2]",
        "[1,]",
        "{\"a\"}",
        "{\"a\": 1,}",
        "{a: 1}",
        "\"open",
        "\"\\x\"",
        "\"\\u12\"",
        "\"\\u12ñ4\"",
        "\"\\",
        "1 2",
        "[] x",
        "-",
        "1.2.3",
        "ñ",
        "Couldn't connect",
    ];
    for json in broken {
        assert_eq!(Json::parse(json), None, "{json}");
    }
}

#[test]
fn too_many_levels_are_refused_and_not_a_crash() {
    let nested = |levels| format!("{}{}", "[".repeat(levels), "]".repeat(levels));

    assert!(Json::parse(&nested(DEEPEST)).is_some());
    assert!(Json::parse(&nested(1_000_000)).is_none());
}

#[test]
fn looking_things_up_never_fails() {
    let json = Json::parse(r#"{"a": {"b": "c", "n": 7, "half": 0.5, "e": ""}, "l": [1]}"#).unwrap();

    assert_eq!(json.get("a").get("b").text(), Some("c"));
    assert_eq!(json.get("a").get("e").text(), None);
    assert_eq!(json.get("a").get("n").whole_number(), Some(7));
    assert_eq!(json.get("a").get("half").whole_number(), None);
    assert_eq!(json.get("l").items().len(), 1);
    assert_eq!(json.get("x").get("y").get("z"), &Json::Null);
    assert_eq!((json.items(), json.text()), (&[][..], None));
}

#[test]
fn what_is_written_reads_the_same() {
    let json = Json::Object(vec![
        (
            "quote \" and \\".into(),
            text("tab\t line\n \u{1b} \u{7f} ñ 🎵"),
        ),
        (
            "list".into(),
            Json::List(vec![Json::Number(2.5), Json::Number(4.0), Json::Null]),
        ),
        ("yes".into(), Json::Bool(true)),
        ("empty".into(), Json::Object(vec![])),
    ]);
    let written = json.to_string();

    assert_eq!(Json::parse(&written), Some(json));
    assert_eq!(written.lines().count(), 1); // waybar reads line by line
    assert!(
        written.contains(r#""list": [2.5, 4, null], "yes": true"#),
        "{written}"
    );
}

#[test]
fn the_last_value_of_the_same_key_twice_counts() {
    let twice = Json::parse(r#"{"a": 1, "b": 2, "a": 3}"#).unwrap();
    assert_eq!(twice.get("a").whole_number(), Some(3));
}
