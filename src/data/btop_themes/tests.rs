use super::super::testing::Folder;
use super::*;

const NORD: &str = r##"#Bashtop theme with nord palette
# Main background
theme[main_bg]="#2E3440"
theme[main_fg]="#D8DEE9"
theme[title]="#8FBCBB"
theme[hi_fg]="#5E81AC"
theme[inactive_fg]="#4C566A"
theme[temp_end]="#ECEFF4"
theme[cpu_box]="#4C566A"
"##;

fn color(text: &str) -> Color {
    Color::parse(text).unwrap()
}

fn colors(text: &str) -> HashMap<&'static str, String> {
    Palette::new(text).colors.into_iter().collect()
}

#[test]
fn colors_have_three_formats() {
    assert_eq!(color("#2E3440").to_string(), "#2e3440");
    assert_eq!(color("#90").to_string(), "#909090"); // btop's short form for greys
    assert_eq!(color(" 46  52 064 ").to_string(), "#2e3440");
    for broken in [
        "", "#", "#12345", "#+12345", "#ñ1", "300 0 0", "+1 2 3", "1 2", "1 2 3 4", "red",
    ] {
        assert_eq!(Color::parse(broken), None, "{broken}");
    }
}

#[test]
fn parse_keeps_set_colors_and_skips_comments_and_blanks() {
    let text = format!("{NORD}theme[proc_misc]=\"\"\n");
    let colors = parse(&text);

    assert_eq!(colors["main_bg"], color("#2e3440"));
    assert_eq!(colors["title"], color("#8fbcbb"));
    assert_eq!(colors.len(), 7);
}

#[test]
fn quotes_and_spaces_are_optional() {
    let black = Some(("a", BLACK));
    for line in [
        r##"theme[a]="#000000""##,
        "  theme[a] = #000000 ",
        "theme[a]=\" 0 0 0 \"",
        "theme[a]=\"#00",
    ] {
        assert_eq!(parse_line(line), black, "{line}");
    }
    for line in [
        r##"theme[a]="#000000" # black"##,
        "# theme[a]=#00",
        "theme[a] #00",
        "theme a=#00",
    ] {
        assert_eq!(parse_line(line), None, "{line}");
    }
}

#[test]
fn palette_maps_btop_names() {
    let colors = colors(NORD);

    assert!(Palette::new(NORD).is_dark);
    assert_eq!(colors["app_bg"], "#2e3440");
    assert_eq!(colors["app_fg"], "#d8dee9");
    assert_eq!(colors["app_accent"], "#5e81ac");
    assert_eq!(colors["app_on_accent"], "#000000");
    assert_eq!(colors["app_accent2"], "#8fbcbb"); // from the title: cached_mid isn't set
    assert_eq!(colors["panel_title"], "#8fbcbb");
    assert_eq!(colors["box_cpu"], "#4c566a");
    assert_eq!(colors["box_mem"], "@app_border"); // not set in the file
    assert!(!colors.contains_key("row_selected_bg"));
}

#[test]
fn palette_danger_falls_back_when_the_theme_has_no_red() {
    assert_eq!(colors(NORD)["app_danger"], "#e5484d"); // Nord's temp_end is near white
    let red = "theme[main_bg]=#000000\ntheme[temp_end]=#ff0040";
    assert_eq!(colors(red)["app_danger"], "#ff0040");
    for color in ["#990000", "#c04040", "#ff6666", "#606cd0"] {
        assert!(self::color(color).is_colorful(), "{color}");
    }
    for grey in ["#000000", "#ffffff", "#808080", "#8a7575", "#6b3434"] {
        assert!(!color(grey).is_colorful(), "{grey}");
    }
    for nearly_black_or_white in ["#7f0000", "#ffb3b3"] {
        let color = color(nearly_black_or_white);
        assert!(!color.is_colorful(), "{color}");
    }
}

#[test]
fn palette_never_hides_text_in_the_background() {
    // Everforest sets the dim text to the background colour itself.
    let everforest = "theme[main_bg]=#272e33\ntheme[main_fg]=#d3c6aa\ntheme[inactive_fg]=#272e33";
    assert_eq!(colors(everforest)["app_dim"], "mix(@app_fg, @app_bg, 0.45)");
    // Nor a selected row.
    let row = "theme[selected_bg]=#ffffff\ntheme[selected_fg]=";
    assert!(!colors(&format!("{row}#f0f0f0")).contains_key("row_selected_fg"));
    assert_eq!(
        colors(&format!("{row}#101010"))["row_selected_fg"],
        "#101010"
    );

    // An empty background means the terminal's: pick one that suits the text.
    assert_eq!(colors("theme[main_fg]=#ffa500")["app_bg"], "#121212");
    assert_eq!(colors("theme[main_fg]=#303030")["app_bg"], "#fafafa");
    // And text that suits the background.
    assert_eq!(colors("theme[main_bg]=#ffffff")["app_fg"], "#202020");
    assert_eq!(colors("")["app_fg"], "#e0e0e0");
}

#[test]
fn dark_and_light() {
    assert!(color("#2e3440").is_dark() && BLACK.is_dark());
    assert!(!color("#fdf6e3").is_dark() && !WHITE.is_dark());
    assert_eq!(Color::new([1.0, 0.5, 0.0]), color("#ff8000"));
    assert_eq!(BLACK.contrast(WHITE).round(), 21.0);
    assert_eq!(WHITE.contrast(BLACK).round(), 21.0);
}

#[test]
fn title_reads_like_a_name() {
    assert_eq!(title("gruvbox_dark_v2"), "Gruvbox dark v2");
    assert_eq!(title("kanagawa-wave"), "Kanagawa wave");
    assert_eq!(title(""), "");
}

#[test]
fn find_prefers_the_first_folder() {
    let folder = Folder::new();
    let mine = folder.write("mine/nord.theme", NORD);
    folder.write("mine/readme.txt", "");
    folder.write("system/nord.theme", NORD);
    let dracula = folder.write("system/Dracula.theme", NORD);

    let found = find(
        &["mine", "system", "missing"].map(|name| folder.path(name)),
        ".theme",
    );

    assert_eq!(
        found,
        [("Dracula".to_owned(), dracula), ("nord".to_owned(), mine)]
    );
}

#[test]
fn plain_name_matches_a_btop_theme_to_ours() {
    assert_eq!(plain_name("Tokyo night"), plain_name("Tokyo Night"));
    assert_eq!(plain_name("Gruvbox_dark"), plain_name("Gruvbox"));
    assert_ne!(plain_name("Gruvbox light"), plain_name("Gruvbox"));
    assert_ne!(plain_name("Gruvbox dark v2"), plain_name("Gruvbox"));
    assert_eq!(plain_name("dark"), "dark");
}
