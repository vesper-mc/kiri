use kiri_cli::{console::answer::describe, theme::Theme};

fn plain(line: &str) -> Option<String> {
    describe(line, &Theme::default().style(false))
}

fn shown(line: &str) -> String {
    plain(line).unwrap()
}

#[test]
fn a_command_without_a_result_is_ok() {
    assert_eq!(shown(r#"{"id":1,"ok":true,"tick":12}"#), "ok");
}

#[test]
fn a_failed_command_shows_its_error_in_the_error_color() {
    let line = r#"{"id":2,"ok":false,"tick":12,"error":"no key named jmp"}"#;
    let theme = Theme::default();

    assert_eq!(shown(line), "no key named jmp");
    assert_eq!(
        describe(line, &theme.style(true)).unwrap(),
        theme.error.wrap("no key named jmp")
    );
}

#[test]
fn the_state_in_a_world_has_a_line_for_each_part() {
    let line = r#"{"id":3,"ok":true,"tick":40,"screen":null,"inWorld":true,
        "position":[1.23456,64.0,-0.001],"yaw":90.0,"pitch":-12.345,"health":20.0,
        "targetBlock":[1,63,-2]}"#;

    assert_eq!(
        shown(line),
        "world     joined\n\
         screen    none\n\
         position  1.23 64 0\n\
         view      yaw 90, pitch -12.35\n\
         health    20\n\
         target    1 63 -2"
    );
}

#[test]
fn the_state_outside_a_world_leaves_out_the_player() {
    let line = r#"{"id":1,"ok":true,"tick":1,"screen":"TitleScreen","inWorld":false}"#;

    assert_eq!(shown(line), "world     none\nscreen    TitleScreen");
}

#[test]
fn turning_shows_the_view_it_reached() {
    let line = r#"{"id":1,"ok":true,"tick":1,"yaw":45.0,"pitch":0.0}"#;

    assert_eq!(shown(line), "view      yaw 45, pitch 0");
}

#[test]
fn events_are_described() {
    let event =
        |name: &str, details: &str| shown(&format!(r#"{{"event":"{name}","tick":5{details}}}"#));

    assert_eq!(event("title", ""), "title screen reached");
    assert_eq!(event("joined", ""), "joined the world");
    assert_eq!(event("died", ""), "died");
    assert_eq!(
        event("screen", r#","name":"PauseScreen""#),
        "screen PauseScreen opened"
    );
    assert_eq!(event("screen", r#","name":null"#), "screen closed");
    assert_eq!(event("disconnected", ""), "disconnected");
    assert_eq!(
        event("disconnected", r#","reason":"Server closed""#),
        "disconnected: Server closed"
    );
}

#[test]
fn chat_is_left_to_the_log() {
    assert_eq!(plain(r#"{"event":"chat","tick":5,"text":"hi"}"#), None);
}

#[test]
fn text_from_a_server_cannot_control_the_terminal() {
    let line = r#"{"event":"disconnected","tick":5,"reason":"bye\u001b[2J\nnow"}"#;

    assert_eq!(shown(line), "disconnected: bye [2J now");
}

#[test]
fn anything_else_is_shown_as_it_is() {
    assert_eq!(shown("not json\n"), "not json ");
}
