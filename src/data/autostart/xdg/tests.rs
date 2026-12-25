use super::super::super::testing::Folder;
use super::*;

fn entry(name: &str, command: &str, enabled: bool) -> Entry {
    Entry {
        enabled,
        ..Entry::new(Source::Xdg, name.into(), command.into())
    }
}

#[test]
fn follows_the_rules_of_the_specification() {
    let folder = Folder::new();
    let write = |name: &str, lines: &[&str]| {
        let text = ["[Desktop Entry]\n", &lines.join("\n")].concat();
        folder.write(&name.replace('/', "/autostart/"), &text)
    };
    write(
        "user/nextcloud.desktop",
        &["Name=Nextcloud", "Exec=nextcloud --background %U"],
    );
    write("user/tracker.desktop", &["Hidden=true"]); // masks the system entry below
    write(
        "user/gnome-only.desktop",
        &["Exec=gnome-thing", "OnlyShowIn=GNOME;Unity;"],
    );
    write("user/notes.txt", &["Exec=not-an-entry"]);
    write(
        "system/tracker.desktop",
        &["Name=Tracker", "Exec=tracker-miner-fs-3"],
    );
    write(
        "system/nextcloud.desktop",
        &["Name=System Nextcloud", "Exec=nextcloud-system"],
    );
    write(
        "system/at-spi.desktop",
        &[
            "Name=AT-SPI",
            "Exec=at-spi-bus-launcher",
            "NotShowIn=Hyprland;",
        ],
    );
    write("system/hidden.desktop", &["Exec=hidden", "Hidden=True"]);
    write(
        "system/off.desktop",
        &["Name=Off", "Exec=off", "X-GNOME-Autostart-enabled=false"],
    );
    let others = [
        "Name = Polkit agent ",
        "#Exec=old",
        "Exec=env A=b polkit-agent",
        "[Desktop Action Other]",
        "Exec=wrong",
    ];
    write("system/polkit.desktop", &others);
    let folders = ["user", "system", "missing"].map(|name| folder.path(name));

    let expected = [
        entry("gnome-only", "gnome-thing", false),
        entry("Nextcloud", "nextcloud --background", true),
        entry("AT-SPI", "at-spi-bus-launcher", false),
        entry("hidden", "hidden", false),
        entry("Off", "off", false),
        entry("Polkit agent", "env A=b polkit-agent", true),
    ];
    assert_eq!(autostart(&folders, &["Hyprland"]), expected);
    let gnome = &autostart(&folders, &["ubuntu", "GNOME"])[0];
    assert_eq!((gnome.name.as_str(), gnome.enabled), ("gnome-only", true));
    // A desktop without a name is in none of the lists.
    assert!(!autostart(&folders, &[""])[0].enabled);
}

#[test]
fn field_codes_are_left_out() {
    assert_eq!(without_field_codes("app  %U --x %f"), "app --x");
    assert_eq!(without_field_codes("%i a"), " a");
    assert_eq!(
        without_field_codes("date +%% 5% %1 %ñ %"),
        "date +%% 5% %1 %ñ %"
    );
}
