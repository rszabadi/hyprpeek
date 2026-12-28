use super::*;

#[test]
fn sizes_are_written_like_glib_does() {
    // What GLib.format_size_full(n, IEC_UNITS) says, but with B.
    let cases = [
        (0, "0 B"),
        (1, "1 B"),
        (1023, "1023 B"),
        (1024, "1.0 KiB"),
        (1_048_575, "1024.0 KiB"),
        (1_288_490_189, "1.2 GiB"),
        (5 << 40, "5.0 TiB"),
        (u64::MAX, "16.0 EiB"),
    ];
    for (bytes, text) in cases {
        assert_eq!(size(bytes), text.replace(' ', "\u{a0}"));
    }
}

#[test]
fn only_one_thing_is_singular() {
    assert_eq!(plural(0, "window", "s"), "0 windows");
    assert_eq!(plural(1, "process", "es"), "1 process");
    assert_eq!(plural(2, "process", "es"), "2 processes");
}

#[test]
fn a_duration_has_its_two_biggest_parts() {
    assert_eq!(duration(59.0), "0m");
    assert_eq!(duration(12.0 * 60.0), "12m");
    assert_eq!(duration(4.0 * 3600.0 + 12.0 * 60.0 + 59.0), "4h 12m");
    assert_eq!(duration(3.0 * 86400.0 + 4.0 * 3600.0 + 1800.0), "3d 4h");
    assert_eq!(duration(86400.0), "1d 0h");
}

#[test]
fn names_come_once_and_not_too_many() {
    let shown = |names: &str| some_names(names.split(' '));
    assert_eq!(shown("kitty"), "kitty");
    assert_eq!(shown("kitty bash bash my-backup"), "kitty, bash, my-backup");
    assert_eq!(shown("a b c d e f"), "a, b, c, d, e, f");
    assert_eq!(shown("a b a c d e f g h g"), "a, b, c, d, e, f and 2 more");
}
