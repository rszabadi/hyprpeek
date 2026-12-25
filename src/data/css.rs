//! The colours that a stylesheet gives names to, and its variables. GTK keeps them to itself, and the
//! theme menu shows themes that aren't in use.

use std::collections::HashMap;

/// By name, as they are written: "#0d0a0a", or "@app_fg" for the same as another one.
pub type Colors = HashMap<String, String>;

/// Every `@define-color name value;`. Of two with the same name the last one counts, as in GTK.
pub fn colors(css: &str) -> Colors {
    let css = without_comments(css);
    let definitions = css.split("@define-color").skip(1);
    let definitions = definitions.filter_map(|text| {
        let (name, value) = text
            .split_once(';')?
            .0
            .trim()
            .split_once(char::is_whitespace)?;
        Some((name.to_owned(), value.trim().to_owned()))
    });
    definitions.collect()
}

/// The value of a variable, "--app-radius" for example. The last one counts, wherever it is set.
pub fn variable(css: &str, name: &str) -> Option<String> {
    let css = without_comments(css);
    css.rmatch_indices(name).find_map(|(start, _)| {
        let value = css[start + name.len()..].trim_start().strip_prefix(':')?;
        Some(value.split([';', '}']).next()?.trim().to_owned())
    })
}

fn without_comments(css: &str) -> String {
    let mut parts = css.split("/*");
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |text, part| {
        text + part.split_once("*/").map_or("", |(_, rest)| rest)
    })
}

/// What a colour is in the end. `find` knows the value of each name.
pub fn resolve<'a>(name: &str, find: impl Fn(&str) -> Option<&'a str>) -> Option<&'a str> {
    /// More than any theme needs. One that goes in circles never ends.
    const MOST_STEPS: usize = 10;
    let mut value = find(name)?;
    for _ in 0..MOST_STEPS {
        let Some(other) = value.strip_prefix('@') else {
            return Some(value);
        };
        value = find(other)?;
    }
    None
}

#[cfg(test)]
mod tests;
