use std::fmt::Display;

use serde::Deserialize;

use crate::theme::Style;

const LABEL_WIDTH: usize = 10;

#[derive(Deserialize)]
#[serde(untagged)]
enum GameMessage {
    Event(Event),
    Answer(Answer),
}

#[derive(Deserialize)]
struct Event {
    event: String,
    name: Option<String>,
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    ok: bool,
    error: Option<String>,
    screen: Option<String>,
    in_world: Option<bool>,
    position: Option<[f64; 3]>,
    yaw: Option<f64>,
    pitch: Option<f64>,
    health: Option<f64>,
    target_block: Option<[i64; 3]>,
}

/// `None` for chat, which the game's log already shows.
pub fn describe(line: &str, style: &Style<'_>) -> Option<String> {
    match serde_json::from_str(line) {
        Ok(GameMessage::Event(event)) => describe_event(&event, style),
        Ok(GameMessage::Answer(answer)) => Some(describe_answer(&answer, style)),
        Err(_) => Some(printable(line)),
    }
}

fn describe_event(event: &Event, style: &Style<'_>) -> Option<String> {
    let text = match (event.event.as_str(), &event.name, &event.reason) {
        ("chat", ..) => return None,
        ("title", ..) => "title screen reached".to_owned(),
        ("joined", ..) => "joined the world".to_owned(),
        ("screen", Some(name), _) => format!("screen {name} opened"),
        ("screen", None, _) => "screen closed".to_owned(),
        ("disconnected", _, Some(reason)) => format!("disconnected: {reason}"),
        (name, ..) => name.to_owned(),
    };
    Some(style.muted(&printable(&text)))
}

fn describe_answer(answer: &Answer, style: &Style<'_>) -> String {
    if !answer.ok {
        let error = answer.error.as_deref().unwrap_or("failed");
        return style.error(&printable(error));
    }

    let state = answer.in_world.map(|is_in_world| {
        [
            ("world", if is_in_world { "joined" } else { "none" }.into()),
            (
                "screen",
                answer.screen.clone().unwrap_or_else(|| "none".to_owned()),
            ),
        ]
    });
    let details = [
        answer.position.map(|at| ("position", spaced(at.map(tidy)))),
        answer.yaw.zip(answer.pitch).map(|view| {
            (
                "view",
                format!("yaw {}, pitch {}", tidy(view.0), tidy(view.1)),
            )
        }),
        answer.health.map(|health| ("health", tidy(health))),
        answer.target_block.map(|at| ("target", spaced(at))),
    ];
    let lines: Vec<String> = state
        .into_iter()
        .flatten()
        .chain(details.into_iter().flatten())
        .map(|(label, value)| {
            format!(
                "{}{}",
                style.muted(&format!("{label:<LABEL_WIDTH$}")),
                style.text(&printable(&value))
            )
        })
        .collect();
    if lines.is_empty() {
        style.muted("ok")
    } else {
        lines.join("\n")
    }
}

fn spaced(coordinates: [impl Display; 3]) -> String {
    coordinates.map(|value| value.to_string()).join(" ")
}

fn tidy(number: f64) -> String {
    let rounded = (number * 100.0).round() / 100.0;
    format!("{}", rounded + 0.0)
}

fn printable(text: &str) -> String {
    text.replace(char::is_control, " ")
}
