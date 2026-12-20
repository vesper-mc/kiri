use std::ops::Range;

#[derive(Default)]
pub struct Editor {
    text: String,
    cursor: usize,
    revision: u32,
}

impl Editor {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn revision(&self) -> u32 {
        self.revision
    }

    pub fn is_at_end(&self) -> bool {
        self.cursor == self.text.len()
    }

    pub fn insert_char(&mut self, character: char) {
        self.insert_str(character.encode_utf8(&mut [0; 4]));
    }

    pub fn insert_str(&mut self, inserted: &str) {
        self.text.insert_str(self.cursor, inserted);
        self.cursor += inserted.len();
        self.revision = self.revision.wrapping_add(1);
    }

    /// Replaces everything from `start` up to the cursor and leaves the cursor behind the replacement.
    pub fn replace_until_cursor(&mut self, start: usize, replacement: &str) {
        self.text.replace_range(start..self.cursor, replacement);
        self.cursor = start + replacement.len();
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.text.push_str(text);
        self.cursor = self.text.len();
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn clear(&mut self) {
        self.set_text("");
    }

    pub fn backspace(&mut self) {
        self.remove(self.previous_character()..self.cursor);
    }

    pub fn delete(&mut self) {
        self.remove(self.cursor..self.next_character());
    }

    pub fn delete_word_backward(&mut self) {
        self.remove(self.previous_word_start()..self.cursor);
    }

    pub fn delete_word_forward(&mut self) {
        self.remove(self.cursor..self.next_word_end());
    }

    pub fn kill_to_start(&mut self) {
        self.remove(0..self.cursor);
    }

    pub fn kill_to_end(&mut self) {
        self.remove(self.cursor..self.text.len());
    }

    pub fn move_left(&mut self) {
        self.cursor = self.previous_character();
    }

    pub fn move_right(&mut self) {
        self.cursor = self.next_character();
    }

    pub fn move_word_left(&mut self) {
        self.cursor = self.previous_word_start();
    }

    pub fn move_word_right(&mut self) {
        self.cursor = self.next_word_end();
    }

    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.text.len();
    }

    fn remove(&mut self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }

        self.cursor = range.start;
        self.text.drain(range);
        self.revision = self.revision.wrapping_add(1);
    }

    fn previous_character(&self) -> usize {
        self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    }

    fn next_character(&self) -> usize {
        self.text[self.cursor..]
            .chars()
            .next()
            .map_or(self.cursor, |character| self.cursor + character.len_utf8())
    }

    fn previous_word_start(&self) -> usize {
        self.text[..self.cursor]
            .trim_end()
            .trim_end_matches(|character: char| !character.is_whitespace())
            .len()
    }

    fn next_word_end(&self) -> usize {
        let tail = &self.text[self.cursor..];
        let word = tail.trim_start();
        let word_length = word.find(char::is_whitespace).unwrap_or(word.len());
        self.cursor + (tail.len() - word.len()) + word_length
    }
}
