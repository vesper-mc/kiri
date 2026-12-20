use kiri_cli::command::confirm::is_yes;

#[test]
fn yes_in_either_form_and_any_case_confirms() {
    ["y", "Y", "yes", "YES", " yes \n", "y\r\n"]
        .iter()
        .for_each(|answer| assert!(is_yes(answer), "{answer:?}"));
}

#[test]
fn anything_else_declines() {
    ["", "\n", "n", "no", "yep", "ye", "1", "yes please"]
        .iter()
        .for_each(|answer| assert!(!is_yes(answer), "{answer:?}"));
}
