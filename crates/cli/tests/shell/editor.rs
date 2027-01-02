use kiri_cli::shell::editor::Editor;

fn editor(text: &str) -> Editor {
    let mut editor = Editor::default();
    editor.insert_str(text);
    editor
}

#[test]
fn inserting_moves_the_cursor_behind_the_text() {
    let mut editor = editor("ab");
    editor.insert_char('ñ');

    assert_eq!(editor.text(), "abñ");
    assert_eq!(editor.cursor(), 4);
}

#[test]
fn inserting_in_the_middle_keeps_the_rest() {
    let mut editor = editor("ad");
    editor.move_left();
    editor.insert_str("bc");

    assert_eq!(editor.text(), "abcd");
    assert_eq!(editor.cursor(), 3);
}

#[test]
fn backspace_removes_a_whole_multibyte_character() {
    let mut editor = editor("añ");
    editor.backspace();

    assert_eq!(editor.text(), "a");
    assert_eq!(editor.cursor(), 1);
}

#[test]
fn backspace_at_the_start_changes_nothing_and_keeps_the_revision() {
    let mut editor = editor("a");
    editor.move_home();
    let revision = editor.revision();
    editor.backspace();

    assert_eq!(editor.text(), "a");
    assert_eq!(editor.revision(), revision);
}

#[test]
fn delete_removes_the_character_under_the_cursor() {
    let mut editor = editor("abc");
    editor.move_home();
    editor.delete();

    assert_eq!(editor.text(), "bc");
    assert_eq!(editor.cursor(), 0);
}

#[test]
fn delete_at_the_end_changes_nothing() {
    let mut editor = editor("abc");
    editor.delete();

    assert_eq!(editor.text(), "abc");
}

#[test]
fn deleting_a_word_backward_takes_the_spaces_before_the_cursor_with_it() {
    let mut editor = editor("instance add  ");
    editor.delete_word_backward();

    assert_eq!(editor.text(), "instance ");
}

#[test]
fn deleting_a_word_forward_takes_the_spaces_before_the_word_with_it() {
    let mut editor = editor("instance add main");
    editor.move_home();
    editor.move_word_right();
    editor.delete_word_forward();

    assert_eq!(editor.text(), "instance main");
}

#[test]
fn kill_to_start_and_end_split_at_the_cursor() {
    let mut editor = editor("abcdef");
    editor.move_left();
    editor.move_left();
    editor.kill_to_end();
    assert_eq!(editor.text(), "abcd");

    editor.move_left();
    editor.kill_to_start();
    assert_eq!(editor.text(), "d");
    assert_eq!(editor.cursor(), 0);
}

#[test]
fn word_moves_jump_over_whitespace_separated_words() {
    let mut editor = editor("one  two three");
    editor.move_word_left();
    assert_eq!(editor.cursor(), 9);

    editor.move_word_left();
    assert_eq!(editor.cursor(), 5);

    editor.move_word_right();
    assert_eq!(editor.cursor(), 8);

    editor.move_word_right();
    editor.move_word_right();
    assert_eq!(editor.cursor(), 14);
}

#[test]
fn moving_does_not_change_the_revision() {
    let mut editor = editor("abc");
    let revision = editor.revision();
    editor.move_home();
    editor.move_right();
    editor.move_end();

    assert_eq!(editor.revision(), revision);
}

#[test]
fn replacing_until_the_cursor_keeps_the_text_after_it() {
    let mut editor = editor("run 1.2 --yes");
    editor.move_home();
    for _ in 0..7 {
        editor.move_right();
    }

    editor.replace_until_cursor(4, "1.20.1");

    assert_eq!(editor.text(), "run 1.20.1 --yes");
    assert_eq!(editor.cursor(), 10);
}

#[test]
fn set_text_puts_the_cursor_at_the_end() {
    let mut editor = editor("abc");
    editor.set_text("xy");

    assert_eq!(editor.text(), "xy");
    assert!(editor.is_at_end());
}

#[test]
fn clear_empties_the_text() {
    let mut editor = editor("abc");
    editor.clear();

    assert_eq!(editor.text(), "");
    assert_eq!(editor.cursor(), 0);
}
