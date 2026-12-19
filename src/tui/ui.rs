//! Drawing the interactive interface.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, ListItem, ListState, Paragraph, Wrap};

use super::app::{App, Entry, Group, Phase, Row};
use crate::clean::Status;
use crate::fsutil::{display, human};

const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
/// The column of an entry's category or status.
const STATUS_WIDTH: usize = 22;

pub fn draw(frame: &mut Frame, app: &App, tick: usize) {
    let [header, body, footer] =
        Layout::vertical([Constraint::Length(1), Constraint::Fill(1), Constraint::Length(2)]).areas(frame.area());
    frame.render_widget(header_line(app), header);
    let spinner = SPINNER[tick % SPINNER.len()];

    match app.phase {
        Phase::Loading => {
            let what = if app.groups.is_empty() { "Scanning" } else { "Planning" };
            centered_text(frame, body, &format!("{spinner} {what} {}…", roots_label(app)));
        }
        _ if app.groups.is_empty() => {
            centered_text(frame, body, &format!("Nothing to clean at level '{}'.", app.level.name()));
        }
        _ => list(frame, body, app),
    }
    frame.render_widget(footer_lines(app, spinner), footer);
    if app.phase == Phase::Confirm {
        confirm(frame, body, app);
    }
}

fn roots_label(app: &App) -> String {
    app.roots.iter().map(|r| display(r, None)).collect::<Vec<_>>().join(", ")
}

fn header_line(app: &App) -> Paragraph<'static> {
    let mut spans = vec![
        Span::styled(" devclean ", Style::new().add_modifier(Modifier::BOLD | Modifier::REVERSED)),
        Span::raw(format!(" {}   level: ", roots_label(app))),
        Span::styled(app.level.name().to_string(), Style::new().bold()),
    ];
    if app.dry {
        spans.push(Span::raw("   "));
        spans.push(Span::styled(" DRY RUN ", Style::new().fg(Color::Black).bg(Color::Yellow)));
    }
    Paragraph::new(Line::from(spans))
}

fn footer_lines(app: &App, spinner: &str) -> Paragraph<'static> {
    let status = match app.phase {
        Phase::Loading => String::new(),
        Phase::Deleting => {
            let (done, total) = app.progress;
            format!("{spinner} Deleting {done}/{total}…  {} so far (esc stops)", human(app.freed))
        }
        _ => {
            let selection = app.selection();
            let mut line = format!(
                "Selected {} path{}, {} of {} reclaimable",
                selection.len(),
                if selection.len() == 1 { "" } else { "s" },
                human(app.selected_size()),
                human(app.reclaimable()),
            );
            if let Some(message) = &app.message {
                line.push_str(&format!("   ·   {message}"));
            }
            line
        }
    };
    let keys = match app.phase {
        Phase::Deleting => "esc stop after the current path",
        Phase::Loading => "q quit",
        _ => "↑↓ move  space select  a all  n none  ←→ fold  1 2 3 level  d delete  q quit",
    };
    Paragraph::new(vec![Line::from(status), Line::from(keys).dim()])
}

fn centered_text(frame: &mut Frame, area: Rect, text: &str) {
    let [_, middle, _] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1), Constraint::Fill(1)]).areas(area);
    frame.render_widget(Paragraph::new(text.to_string()).centered(), middle);
}

/// `text` in at most `width` columns, keeping its end (paths end in what
/// matters).
fn fit(text: &str, width: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= width {
        return format!("{text:<width$}");
    }
    if width == 0 {
        return String::new();
    }
    let tail: String = chars[chars.len() - (width - 1)..].iter().collect();
    format!("…{tail}")
}

fn group_line(app: &App, group: &Group, width: usize) -> Line<'static> {
    let check = match group.checked() {
        Some(true) => "[x]",
        Some(false) => "[ ]",
        None if group.has_selectable() => "[-]",
        None => " · ",
    };
    let arrow = if group.open { "▾" } else { "▸" };
    let base = match app.roots.as_slice() {
        [root] => Some(root.as_path()),
        _ => None,
    };
    let (name, size) = match &group.repo {
        Some(repo) if base == Some(repo.as_path()) => {
            (repo.file_name().map_or_else(|| display(repo, None), |n| n.to_string_lossy().into_owned()), group.reclaimable())
        }
        Some(repo) => (display(repo, base), group.reclaimable()),
        None => ("outside git (never cleaned)".to_string(), group.total()),
    };
    let text = format!("{check} {arrow} {} {:>8}", fit(&name, width.saturating_sub(15)), human(size));
    let style = if group.repo.is_none() { Style::new().dim() } else { Style::new().bold() };
    Line::styled(text, style)
}

fn entry_line(app: &App, group: &Group, entry: &Entry, width: usize) -> Line<'static> {
    let base = group.repo.as_deref().or(match app.roots.as_slice() {
        [root] => Some(root.as_path()),
        _ => None,
    });
    let rel = display(&entry.item.path, base);
    let (check, status, style) = match (&entry.outcome, entry.item.safe, &group.repo) {
        (Some(outcome), _, _) => match outcome.status {
            Status::Freed => (" ✓ ", "freed".to_string(), Style::new().fg(Color::Green)),
            Status::WouldFree => (" ✓ ", "would free".to_string(), Style::new().fg(Color::Green)),
            Status::Failed => (
                " ✗ ",
                format!("failed: {}", outcome.reason.as_deref().unwrap_or_default()),
                Style::new().fg(Color::Red),
            ),
            _ => (
                " · ",
                format!("kept: {}", outcome.reason.as_deref().unwrap_or_default()),
                Style::new().fg(Color::Yellow),
            ),
        },
        (None, false, None) => (" · ", "outside git".to_string(), Style::new().dim()),
        (None, false, Some(_)) => (" · ", "kept: not gitignored".to_string(), Style::new().dim()),
        (None, true, _) => (if entry.selected { "[x]" } else { "[ ]" }, entry.item.category.clone(), Style::new()),
    };
    let rel_width = width.saturating_sub(4 + 3 + 1 + 1 + STATUS_WIDTH + 1 + 8);
    let text = format!(
        "    {check} {} {} {:>8}",
        fit(&rel, rel_width),
        fit(&status, STATUS_WIDTH),
        human(entry.item.size)
    );
    Line::styled(text, style)
}

fn list(frame: &mut Frame, area: Rect, app: &App) {
    let width = area.width as usize;
    let items: Vec<ListItem> = app
        .rows()
        .into_iter()
        .map(|row| match row {
            Row::Group(g) => ListItem::new(group_line(app, &app.groups[g], width)),
            Row::Entry(g, e) => {
                let group = &app.groups[g];
                ListItem::new(entry_line(app, group, &group.entries[e], width))
            }
        })
        .collect();
    let list = List::new(items).highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    let mut state = ListState::default().with_selected(Some(app.cursor));
    frame.render_stateful_widget(list, area, &mut state);
}

fn confirm(frame: &mut Frame, area: Rect, app: &App) {
    let selection = app.selection();
    let size = human(app.selected_size());
    let paths = format!("{} path{}", selection.len(), if selection.len() == 1 { "" } else { "s" });
    let question = if app.dry {
        format!("Dry run: list {paths} ({size}); nothing is deleted.")
    } else {
        format!("Delete {paths} ({size})?")
    };
    let text = vec![
        Line::from(question).bold(),
        Line::from(""),
        Line::from("Each path is checked again right before: only what git ignores and tracks nothing in is deleted."),
        Line::from(""),
        Line::from("y / enter  go ahead     any other key  cancel").dim(),
    ];
    let width = area.width.min(64);
    let height = 8.min(area.height);
    let popup = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    };
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: true }).block(Block::bordered().title(" Delete ")),
        popup,
    );
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::*;
    use crate::level::Level;
    use crate::projects::{Item, RepoPlan};

    fn screen(app: &App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(90, 12)).unwrap();
        terminal.draw(|f| draw(f, app, 0)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn draws_repositories_entries_and_the_confirmation() {
        let mut app = App::new(vec![PathBuf::from("/p")], Level::Build, true);
        assert!(screen(&app).contains("Scanning /p"));
        app.set_plans(vec![
            RepoPlan {
                repo: Some(PathBuf::from("/p/app")),
                items: vec![
                    Item { category: "rust".into(), path: "/p/app/target".into(), size: 2048, safe: true },
                    Item { category: "node".into(), path: "/p/app/build".into(), size: 1024, safe: false },
                ],
            },
            RepoPlan {
                repo: None,
                items: vec![Item { category: "rust".into(), path: "/p/x/target".into(), size: 1024, safe: false }],
            },
        ]);
        app.on_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        let out = screen(&app);
        assert!(out.contains("DRY RUN"), "{out}");
        assert!(out.contains("[x] ▾ app"), "{out}");
        assert!(out.contains("[x] target"), "{out}");
        assert!(out.contains(" ·  build"), "{out}");
        assert!(out.contains("kept: not gitignored"), "{out}");
        assert!(out.contains("outside git (never cleaned)"), "{out}");
        assert!(out.contains("Selected 1 path, 2K of 2K reclaimable"), "{out}");

        app.on_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert!(screen(&app).contains("Dry run: list 1 path (2K)"));
    }

    #[test]
    fn long_paths_keep_their_end() {
        assert_eq!(fit("abc", 5), "abc  ");
        assert_eq!(fit("/a/very/long/path", 8), "…ng/path");
    }
}
