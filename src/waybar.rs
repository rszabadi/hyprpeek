//! `hyprpeek --waybar`: a waybar custom module that shows what is recording right now.
//!
//! It prints one JSON line whenever the status changes, for a module with "return-type": "json".
//! Only the privacy part of the data runs here, so it stays cheap while it runs all day.

use std::env;
use std::io::{self, Write};
use std::thread::sleep;
use std::time::Duration;

use crate::data::files::list_pids;
use crate::data::json::Json;
use crate::data::privacy::{Media, MediaSampler, MediaUse, SETTLE};
use crate::data::processes::name_of;

/// How often to look for programs that open a device themselves. PipeWire tells by itself.
const INTERVAL: Duration = Duration::from_secs(2);

/// Runs until nobody reads the lines any more.
pub fn run() -> io::Result<()> {
    let mut sampler = MediaSampler::new(|name| env::var(name).ok());
    let mut last = String::new();
    loop {
        let line = status(&sampler.read(list_pids, name_of)).to_string();
        if line != last {
            writeln!(io::stdout(), "{line}")?;
            last = line;
        }
        sampler.wait(INTERVAL);
        sleep(SETTLE);
    }
}

/// What waybar shows: an empty `text` hides the module, `alt` picks the icon and the tooltip
/// names every app.
fn status(media: &Media) -> Json<'static> {
    let active: Vec<&MediaUse> = media.uses.iter().filter(|u| u.active).collect();
    // The most sensitive one picks the icon.
    let Some(kind) = active.iter().map(|u| u.kind).min() else {
        let note = if media.pipewire {
            ""
        } else {
            "\nPipeWire is not answering: only devices opened directly are seen"
        };
        return module("", "idle", "idle", format!("Nothing is recording{note}"));
    };
    let mut apps: Vec<&str> = Vec::new();
    for u in &active {
        if !apps.contains(&&*u.app) {
            apps.push(&u.app);
        }
    }
    let text = match apps.as_slice() {
        [app] => (*app).to_owned(),
        [app, more @ ..] => format!("{app} +{}", more.len()),
        [] => String::new(),
    };
    let lines = active
        .iter()
        .map(|u| format!("{}: {}", u.app, u.kind.label()));
    let tooltip = lines.collect::<Vec<_>>().join("\n");
    module(&text, &kind.label().replace(' ', "-"), "recording", tooltip)
}

fn module(text: &str, alt: &str, class: &str, tooltip: String) -> Json<'static> {
    let fields = [
        ("text", text.to_owned()),
        ("alt", alt.to_owned()),
        ("class", class.to_owned()),
        ("tooltip", tooltip),
    ];
    let fields = fields.map(|(key, value)| (key.into(), Json::Text(value.into())));
    Json::Object(fields.into())
}

#[cfg(test)]
mod tests;
