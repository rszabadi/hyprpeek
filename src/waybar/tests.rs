use super::super::data::privacy::Kind;
use super::*;

fn using(kind: Kind, app: &str) -> MediaUse {
    MediaUse {
        kind,
        pid: Some(5),
        app: app.into(),
        detail: String::new(),
        active: true,
    }
}

#[test]
fn status_is_empty_when_nothing_records() {
    let paused = MediaUse {
        active: false,
        ..using(Kind::Microphone, "Discord")
    };
    let mut media = Media {
        uses: vec![paused],
        pipewire: true,
    };
    let expected =
        r#"{"text": "", "alt": "idle", "class": "idle", "tooltip": "Nothing is recording"}"#;
    assert_eq!(status(&media).to_string(), expected);

    media.pipewire = false;
    assert!(
        status(&media)
            .get("tooltip")
            .text()
            .unwrap()
            .contains("PipeWire")
    );
}

#[test]
fn status_names_the_app_and_picks_the_most_sensitive_icon() {
    let media = Media {
        uses: vec![
            using(Kind::Microphone, "Discord"),
            using(Kind::Camera, "OBS"),
            using(Kind::Microphone, "OBS"),
        ],
        pipewire: true,
    };
    let status = status(&media);
    let expected = [
        ("text", "Discord +1"),
        ("alt", "camera"),
        ("class", "recording"),
        (
            "tooltip",
            "Discord: microphone\nOBS: camera\nOBS: microphone",
        ),
    ];
    for (key, value) in expected {
        assert_eq!(status.get(key).text(), Some(value));
    }
}

#[test]
fn one_app_stands_alone() {
    let media = Media {
        uses: vec![
            using(Kind::DesktopAudio, "OBS"),
            using(Kind::DesktopAudio, "OBS"),
        ],
        pipewire: true,
    };
    let status = status(&media);
    assert_eq!(status.get("text").text(), Some("OBS"));
    assert_eq!(status.get("alt").text(), Some("desktop-audio"));
}
