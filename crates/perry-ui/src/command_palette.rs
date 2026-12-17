//! The commands of the palette and the ones its query matches. A backend draws one row for each
//! match, and draws them again after every change.

use crate::callback::Callback;
use std::cell::RefCell;

struct Command {
    id: String,
    label: String,
    subtitle: String,
    on_run: Callback,
}

#[derive(Default)]
struct Palette {
    commands: Vec<Command>,
    query: String,
    matches: Vec<usize>,
}

thread_local! {
    static PALETTE: RefCell<Palette> = RefCell::default();
}

fn change(edit: impl FnOnce(&mut Palette)) {
    PALETTE.with_borrow_mut(|palette| {
        edit(palette);
        let query = &palette.query;
        let matches = |text: &str| text.to_lowercase().contains(query);
        palette.matches = (0..palette.commands.len())
            .filter(|&i| {
                let command = &palette.commands[i];
                matches(&command.label) || matches(&command.subtitle)
            })
            .collect();
    });
}

/// Add a command, or replace the one with the same `id` in its place.
pub fn register(id: String, label: String, subtitle: String, on_run: f64) {
    let command = Command {
        id,
        label,
        subtitle,
        on_run: Callback::new(on_run),
    };
    change(|palette| {
        let same = palette.commands.iter_mut().find(|c| c.id == command.id);
        match same {
            Some(same) => *same = command,
            None => palette.commands.push(command),
        }
    });
}

pub fn unregister(id: &str) {
    change(|palette| palette.commands.retain(|command| command.id != id));
}

pub fn clear() {
    change(|palette| palette.commands.clear());
}

/// Match the commands whose label or subtitle contains `query`, in any case.
pub fn set_query(query: &str) {
    change(|palette| palette.query = query.to_lowercase());
}

impl Command {
    fn row(&self) -> String {
        if self.subtitle.is_empty() {
            self.label.clone()
        } else {
            format!("{}    {}", self.label, self.subtitle)
        }
    }
}

/// The text of each row.
pub fn rows() -> Vec<String> {
    PALETTE.with_borrow(|palette| {
        let row = |&i: &usize| palette.commands[i].row();
        palette.matches.iter().map(row).collect()
    })
}

pub fn row_count() -> usize {
    PALETTE.with_borrow(|palette| palette.matches.len())
}

pub fn row(at: usize) -> Option<String> {
    PALETTE.with_borrow(|palette| Some(palette.commands[*palette.matches.get(at)?].row()))
}

/// Close the palette with `hide` and run the command of `row`, which can open it again.
pub fn run(row: usize, hide: impl FnOnce()) {
    let on_run = PALETTE.with_borrow(|palette| {
        let command = &palette.commands[*palette.matches.get(row)?];
        Some(command.on_run.clone())
    });
    if let Some(on_run) = on_run {
        hide();
        on_run.run();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(id: &str, label: &str, subtitle: &str) {
        register(id.into(), label.into(), subtitle.into(), 0.0);
    }

    #[test]
    fn rows_follow_the_query_and_the_commands() {
        clear();
        set_query("");
        add("save", "Save", "⌘S");
        add("export", "Export PDF", "");
        assert_eq!(rows(), ["Save    ⌘S", "Export PDF"]);

        set_query("PDF");
        assert_eq!(rows(), ["Export PDF"]);
        add("save", "Save as PDF", "");
        assert_eq!(rows(), ["Save as PDF", "Export PDF"]);
        assert_eq!(
            (row_count(), row(1), row(2)),
            (2, Some("Export PDF".into()), None)
        );

        unregister("save");
        assert_eq!(rows(), ["Export PDF"]);
        let mut hidden = false;
        run(1, || hidden = true);
        assert!(!hidden, "there is no second row");
        run(0, || hidden = true);
        assert!(hidden);
        clear();
        assert!(rows().is_empty());
    }
}
