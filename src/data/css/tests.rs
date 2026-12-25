use super::*;

const THEME: &str = "/* My theme. @define-color app_bg red; */
@define-color app_bg #0d0a0a; /* dark */
@define-color app_fg
    rgba(232, 213, 163, 0.9);
@define-color app_accent #111111;
@define-color app_accent @app_fg;
window { color: @app_fg; }
/* @define-color app_dim blue; ";

fn color<'a>(colors: &'a Colors, name: &str) -> Option<&'a str> {
    resolve(name, |name| colors.get(name).map(String::as_str))
}

#[test]
fn colors_are_what_a_stylesheet_defines() {
    let colors = colors(THEME);
    assert_eq!(color(&colors, "app_bg"), Some("#0d0a0a"));
    assert_eq!(color(&colors, "app_fg"), Some("rgba(232, 213, 163, 0.9)"));
    assert_eq!(
        color(&colors, "app_accent"),
        Some("rgba(232, 213, 163, 0.9)")
    );
    assert_eq!(color(&colors, "app_dim"), None);
    assert_eq!(colors.len(), 3);
}

#[test]
fn nonsense_defines_nothing() {
    for css in [
        "",
        "@define-color",
        "@define-color ;",
        "@define-color name;",
        "@define-color a b",
    ] {
        assert!(colors(css).is_empty(), "{css}");
    }
}

#[test]
fn a_variable_has_its_last_value() {
    let css = ":root { --app-radius: 8px; --app-radius-2: 9px } .a { --app-radius : 12px }
        .b { border-radius: var(--app-radius); } /* --app-radius: 1px; */";
    assert_eq!(variable(css, "--app-radius").as_deref(), Some("12px"));
    assert_eq!(variable(css, "--app-radius-2").as_deref(), Some("9px"));
    for css in ["", "a { b: var(--app-radius); }", "--app-radius"] {
        assert_eq!(variable(css, "--app-radius"), None, "{css}");
    }
}

#[test]
fn colors_that_name_each_other_have_no_value() {
    let colors = colors("@define-color a @b; @define-color b @a; @define-color c @nowhere;");
    assert_eq!(color(&colors, "a"), None);
    assert_eq!(color(&colors, "c"), None);
}
