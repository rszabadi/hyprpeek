use super::super::super::testing::Folder;
use super::*;

/// The files the kernel shows for one webcam and one microphone.
fn a_laptop(camera_users: &str, microphone: &str, driver: &str) -> Folder {
    let root = Folder::new();
    root.write(
        &format!("sys/module/{driver}/refcnt"),
        &format!("{camera_users}\n"),
    );
    let module = root.path(&format!("sys/module/{driver}"));
    root.link("sys/class/video4linux/video0/device/driver/module", module);
    root.write("dev/snd/pcmC1D0c", "");
    root.write("dev/snd/pcmC1D0p", ""); // the speakers don't matter
    root.write(
        "proc/asound/card1/pcm0c/sub0/status",
        &format!("{microphone}\n"),
    );
    root.write("proc/asound/card1/pcm0p/sub0/status", "state: RUNNING\n");
    root
}

fn is_idle(root: &Folder) -> bool {
    capture_devices_idle(&root.path(""))
}

#[test]
fn devices_are_idle_when_nobody_has_one_open() {
    assert!(is_idle(&a_laptop("0", "closed", "uvcvideo")));
    assert!(is_idle(&Folder::new())); // no devices
}

#[test]
fn devices_are_not_idle_when_it_can_not_tell() {
    let running = "state: RUNNING\nowner_pid   : 4711";
    assert!(!is_idle(&a_laptop("1", "closed", "uvcvideo")));
    assert!(!is_idle(&a_laptop("0", running, "uvcvideo")));
    // Not checked whether its number says the same.
    assert!(!is_idle(&a_laptop("0", "closed", "v4l2loopback")));

    // Another stream of the same microphone.
    let laptop = a_laptop("0", "closed", "uvcvideo");
    laptop.write("proc/asound/card1/pcm0c/sub1/status", running);
    assert!(!is_idle(&laptop));

    for missing in [
        "sys/module/uvcvideo/refcnt",
        "proc/asound/card1/pcm0c/sub0/status",
    ] {
        let laptop = a_laptop("0", "closed", "uvcvideo");
        fs::remove_file(laptop.path(missing)).unwrap();
        assert!(!is_idle(&laptop), "{missing}");
    }
}

#[test]
fn device_users_come_from_their_open_files() {
    let proc = Folder::new();
    let devices = ["/dev/video0", "/dev/snd/pcmC1D0c", "/dev/video0"];
    let others = [
        "/dev/null",
        "/dev/video",
        "/dev/snd/pcmC1D0p",
        "/home/me/dev/video0",
        "socket:[4711]",
        "/dev/video000000000000000000000000000000000000000000000000000000000000000000000000",
    ];
    for (number, target) in devices.iter().chain(&others).enumerate() {
        proc.link(&format!("123/fd/{number}"), target);
    }
    fs::create_dir_all(proc.path("124/fd")).unwrap(); // a process with nothing open
    fs::create_dir_all(proc.path("125")).unwrap(); // one that exited while we were looking

    let found = device_users(&proc.path(""), &[125, 124, 123]);
    let expected = ["/dev/snd/pcmC1D0c", "/dev/video0"].map(|path| (123, path.to_owned()));
    assert_eq!(found, expected);
}

#[test]
fn each_open_file_shows_what_this_process_has_open() {
    let folder = Folder::new();
    let path = folder.write("x", "");
    let _open = fs::File::open(&path).unwrap();
    let mut files = Vec::new();
    each_open_file(Path::new("/proc"), std::process::id(), |file| {
        files.push(file.to_vec())
    });

    assert!(files.contains(&path.to_str().unwrap().as_bytes().to_vec()));
}

#[test]
fn describe_adds_the_name_of_a_camera() {
    assert_eq!(describe("/dev/snd/pcmC1D0c"), "/dev/snd/pcmC1D0c");
    if let Ok(name) = fs::read_to_string("/sys/class/video4linux/video0/name") {
        assert_eq!(
            describe("/dev/video0"),
            format!("/dev/video0 ({})", name.trim())
        );
    }
}
