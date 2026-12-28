use super::*;

fn microphone(pid: u32, app: &str, detail: &str) -> MediaUse {
    MediaUse {
        kind: Kind::Microphone,
        pid: Some(pid),
        app: app.into(),
        detail: detail.into(),
        active: true,
    }
}

fn name_of(pid: u32) -> Option<String> {
    let names = [(10, "pipewire"), (20, "vesktop"), (30, "arecord")];
    let found = names.iter().find(|(known, _)| *known == pid);
    found.map(|(_, name)| (*name).to_owned())
}

#[test]
fn the_device_that_pipewire_holds_for_its_clients_does_not_count() {
    let stream = || vec![microphone(20, "vesktop", "Headset")];
    let device = |pid, path: &str| (pid, path.to_owned());
    let devices = || {
        vec![
            device(10, "/dev/snd/pcmC0D0c"),
            device(30, "/dev/snd/pcmC1D0c"),
        ]
    };
    let direct = microphone(30, "arecord", "holds /dev/snd/pcmC1D0c open");

    let real = |pid| pid == 10;
    let uses = merge_media(Some(stream()), devices(), name_of, real);
    assert_eq!(uses, [stream(), vec![direct.clone()]].concat());
    // Without an answer from PipeWire, that it holds the device is all we know.
    let pipewire = microphone(10, "pipewire", "holds /dev/snd/pcmC0D0c open");
    let uses = merge_media(None, devices(), name_of, real);
    assert_eq!(uses, [pipewire.clone(), direct.clone()]);
    // Another program that calls itself "pipewire" doesn't get away with it.
    let uses = merge_media(Some(vec![]), devices(), name_of, |_| false);
    assert_eq!(uses, [pipewire, direct]);
}

#[test]
fn the_real_pipewire_is_a_file_of_the_system() {
    let is_real = |path: &str, owner| is_pipewire(Path::new(path), owner, 1000);
    assert!(is_real("/usr/bin/pipewire", 0));
    assert!(is_real("/usr/bin/pipewire (deleted)", 0)); // still running after an update
    assert!(!is_real("/home/me/pipewire", 1000));
    assert!(!is_real("/usr/bin/python3.13", 0)); // only its name was changed
    assert!(!is_real("/usr/bin/pipewire-fake", 0));
    assert!(!runs_pipewire(std::process::id()));
}

#[test]
fn a_pid_that_does_not_exist_is_unknown() {
    let uses = merge_media(
        Some(vec![microphone(99, "app", "")]),
        vec![],
        name_of,
        |_| false,
    );
    assert_eq!((uses[0].app.as_str(), uses[0].pid), ("app", None));

    let camera = &merge_media(None, vec![(99, "/dev/video99".into())], name_of, |_| false)[0];
    assert_eq!(
        (camera.kind, camera.app.as_str(), camera.pid),
        (Kind::Camera, "pid 99", Some(99))
    );
}

#[test]
fn the_most_sensitive_kind_comes_first() {
    let mut kinds = [
        Kind::DesktopAudio,
        Kind::Microphone,
        Kind::Screen,
        Kind::Camera,
    ];
    kinds.sort_unstable();
    let labels = kinds.map(Kind::label);

    assert_eq!(labels, ["camera", "screen", "microphone", "desktop audio"]);
}
