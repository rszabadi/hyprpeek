#![cfg(target_endian = "little")] // like the values in here

use super::*;

#[test]
fn skip_steps_over_every_kind_of_value() {
    // Each of them is followed by a number that has to be found again.
    let cases: [(&str, &[u8]); 15] = [
        ("", b""),
        ("y", b"\x07"),
        ("n", b"\x07\0"),
        ("b", b"\x01\0\0\0"),
        ("d", b"\0\0\0\0\0\0\xf0\x3f"),
        ("s", b"\x02\0\0\0hi\0"),
        ("g", b"\x02as\0"),
        ("v", b"\x01i\0\0\x07\0\0\0"),
        ("v", b"\x02ay\0\x03\0\0\0abc"),
        ("as", b"\x07\0\0\0\x02\0\0\0hi\0"),
        ("at", b"\0\0\0\0\0\0\0\0"), // the gap is there even without an item
        ("(yx)", b"\x07\0\0\0\0\0\0\0\x07\0\0\0\0\0\0\0"),
        ("a{sv}", b"\x0c\0\0\0\0\0\0\0\x01\0\0\0a\0\x01b\0\0\0\0"),
        ("aa(ii)y", b"\0\0\0\0\x07"),
        // A picture of one pixel, like KWin sends them.
        (
            "(iiibiiay)",
            b"\x01\0\0\0\x01\0\0\0\x04\0\0\0\x01\0\0\0\x08\0\0\0\x04\0\0\0\x04\0\0\0rgba",
        ),
    ];
    for (kinds, value) in cases {
        let mut bytes = value.to_vec();
        put_number(&mut bytes, 1234);
        let mut reader = Reader::new(&bytes);
        assert_eq!(reader.skip(kinds), Some(()), "{kinds}");
        assert_eq!(reader.number(), Some(1234), "{kinds}");
    }
}

#[test]
fn skip_gives_up_when_something_is_missing() {
    for (kinds, value) in [
        ("i", &b"\0\0"[..]),
        ("s", b"\xff\0\0\0hi\0"),
        ("v", b"\x05i"),
        ("a", b"\0\0\0\0"),
    ] {
        assert_eq!(Reader::new(value).skip(kinds), None, "{kinds}");
    }
}
