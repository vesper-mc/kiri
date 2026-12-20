use kiri_command::{Completion, Suggestion};

use crate::{ansi::RESET, cells, theme::Theme};

pub const MAX_ROWS: usize = 8;
const MAX_COLUMNS: usize = 4;
const MIN_COLUMN_WIDTH: usize = 20;
const COLUMN_PADDING: usize = 2;
const MIN_DESCRIPTION_WIDTH: usize = 4;

pub struct Menu {
    items: Vec<Suggestion>,
    start: usize,
    selected: usize,
    skipped_rows: usize,
    columns: usize,
}

impl Menu {
    pub fn new(completion: Completion) -> Self {
        Self {
            items: completion.items,
            start: completion.start,
            selected: 0,
            skipped_rows: 0,
            columns: 1,
        }
    }

    pub fn start(&self) -> usize {
        self.start
    }

    pub fn selected_text(&self) -> &str {
        &self.items[self.selected].text
    }

    /// What every item starts with, ignoring case.
    pub fn common_prefix(&self) -> &str {
        let first = self.items[0].text.as_str();
        let length = self.items[1..].iter().fold(first.len(), |length, item| {
            first[..length]
                .chars()
                .zip(item.text.chars())
                .take_while(|(own, other)| own.to_lowercase().eq(other.to_lowercase()))
                .map(|(own, _)| own.len_utf8())
                .sum()
        });
        &first[..length]
    }

    pub fn next(&mut self) {
        self.selected = (self.selected + 1) % self.items.len();
    }

    pub fn previous(&mut self) {
        self.selected = (self.selected + self.items.len() - 1) % self.items.len();
    }

    pub fn down(&mut self) {
        let below = self.selected + self.columns;
        self.selected = if below < self.items.len() {
            below
        } else {
            self.selected % self.columns
        };
    }

    pub fn up(&mut self) {
        self.selected = if self.selected >= self.columns {
            self.selected - self.columns
        } else {
            let last_row_start = (self.items.len() - 1) / self.columns * self.columns;
            let same_column = last_row_start + self.selected;
            if same_column < self.items.len() {
                same_column
            } else {
                same_column - self.columns
            }
        };
    }

    /// Lays the items out for `width` and keeps the selected row inside the `max_rows` shown.
    pub fn lines(&mut self, width: usize, max_rows: usize, theme: &Theme) -> Vec<String> {
        let room = width.saturating_sub(1);
        let longest = self
            .items
            .iter()
            .map(|item| cells::width(&item.text))
            .max()
            .unwrap_or(0);
        let described = self.items.iter().any(|item| item.description.is_some());
        let column_width = if described {
            room
        } else {
            (longest + COLUMN_PADDING).max(MIN_COLUMN_WIDTH).min(room)
        };
        self.columns = if described {
            1
        } else {
            (room / column_width.max(1)).clamp(1, MAX_COLUMNS)
        };

        let rows = self.items.len().div_ceil(self.columns);
        let shown_rows = rows.min(max_rows.max(1));
        let selected_row = self.selected / self.columns;
        self.skipped_rows = self.skipped_rows.min(rows - shown_rows);
        if selected_row < self.skipped_rows {
            self.skipped_rows = selected_row;
        } else if selected_row >= self.skipped_rows + shown_rows {
            self.skipped_rows = selected_row + 1 - shown_rows;
        }

        let name_width = (longest + COLUMN_PADDING).min(room);
        (self.skipped_rows..self.skipped_rows + shown_rows)
            .map(|row| {
                (row * self.columns..((row + 1) * self.columns).min(self.items.len()))
                    .map(|index| self.cell(index, described, name_width, column_width, theme))
                    .collect()
            })
            .collect()
    }

    fn cell(
        &self,
        index: usize,
        described: bool,
        name_width: usize,
        column_width: usize,
        theme: &Theme,
    ) -> String {
        let item = &self.items[index];
        let name = cells::truncate(&item.text, column_width);
        let mut plain = format!("{name}{}", cells::padding(&name, name_width));
        let mut description = String::new();
        if let Some(text) = &item.description
            && described
            && column_width.saturating_sub(name_width) >= MIN_DESCRIPTION_WIDTH
        {
            description =
                cells::truncate(&text.replace('\n', " "), column_width - name_width).into_owned();
        }

        if index == self.selected {
            plain.push_str(&description);
            let padding = cells::padding(&plain, column_width);
            return format!("{}{plain}{padding}{RESET}", theme.selection_style());
        }

        let padding = cells::padding(&format!("{plain}{description}"), column_width);
        if description.is_empty() {
            plain.push_str(&padding);
            return theme.text.wrap(&plain);
        }

        format!(
            "{}{}{padding}",
            theme.text.wrap(&plain),
            theme.muted.wrap(&description)
        )
    }
}
