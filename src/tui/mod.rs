//! `devclean -i`: choose what to delete in the terminal. Scanning, planning
//! and deleting run in background threads; the state is in `app`, the
//! drawing in `ui`, and deleting goes through `clean` like the commands.

mod app;
mod ui;

use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use ratatui::crossterm::event::{self, Event, KeyEventKind};

use crate::clean::{self, Outcome};
use crate::level::Level;
use crate::projects::{self, RepoPlan};
use crate::scan::{self, Scan};
use crate::toolchains::Registry;
use app::{Action, App};

enum Msg {
    Planned { scan: Arc<Scan>, level: Level, plans: Vec<RepoPlan> },
    Deleted(usize, usize, Outcome),
    Done { cancelled: bool },
}

/// What happened, printed by `main` once the terminal is restored.
pub struct Summary {
    pub freed: u64,
    pub dry: bool,
    pub warnings: Vec<String>,
}

/// Restores the terminal however `run` returns.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

pub fn run(roots: Vec<PathBuf>, registry: Registry, level: Level, dry: bool) -> Result<Summary, String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("The interactive interface needs a terminal; use report or a level instead".into());
    }
    let (tx, rx) = mpsc::channel();
    {
        let (tx, roots) = (tx.clone(), roots.clone());
        thread::spawn(move || {
            let scan = Arc::new(scan::scan_all(&roots, &registry));
            let plans = projects::plan(&scan, level);
            let _ = tx.send(Msg::Planned { scan, level, plans });
        });
    }

    let mut terminal = ratatui::try_init().map_err(|e| format!("cannot start the interface: {e}"))?;
    let _restore = Restore;
    let mut app = App::new(roots, level, dry);
    let mut scan: Option<Arc<Scan>> = None;
    let cancel = Arc::new(AtomicBool::new(false));
    let mut tick = 0;

    loop {
        terminal.draw(|f| ui::draw(f, &app, tick)).map_err(|e| e.to_string())?;
        tick += 1;
        if event::poll(Duration::from_millis(100)).map_err(|e| e.to_string())? {
            if let Event::Key(key) = event::read().map_err(|e| e.to_string())? {
                if key.kind == KeyEventKind::Press {
                    match app.on_key(key) {
                        Action::None => {}
                        Action::Quit => break,
                        Action::Replan => {
                            if let Some(scan) = &scan {
                                replan(scan.clone(), app.level, tx.clone());
                            }
                        }
                        Action::Delete => {
                            cancel.store(false, Ordering::Relaxed);
                            delete(&app, cancel.clone(), tx.clone());
                        }
                        Action::Cancel => cancel.store(true, Ordering::Relaxed),
                    }
                }
            }
        }
        drain(&rx, &mut app, &mut scan);
    }
    Ok(Summary { freed: app.freed, dry, warnings: scan.map(|s| s.warnings.clone()).unwrap_or_default() })
}

fn drain(rx: &Receiver<Msg>, app: &mut App, scan: &mut Option<Arc<Scan>>) {
    while let Ok(msg) = rx.try_recv() {
        match msg {
            // a plan for a level that is no longer the chosen one is stale
            Msg::Planned { scan: s, level, plans } if level == app.level => {
                *scan = Some(s);
                app.set_plans(plans);
            }
            Msg::Planned { scan: s, .. } => *scan = Some(s),
            Msg::Deleted(g, e, outcome) => app.record(g, e, outcome),
            Msg::Done { cancelled } => app.finish(cancelled),
        }
    }
}

fn replan(scan: Arc<Scan>, level: Level, tx: Sender<Msg>) {
    thread::spawn(move || {
        let plans = projects::plan(&scan, level);
        let _ = tx.send(Msg::Planned { scan, level, plans });
    });
}

fn delete(app: &App, cancel: Arc<AtomicBool>, tx: Sender<Msg>) {
    let items: Vec<(usize, usize, projects::Item)> =
        app.selection().into_iter().map(|(g, e)| (g, e, app.groups[g].entries[e].item.clone())).collect();
    let dry = app.dry;
    thread::spawn(move || {
        let mut cancelled = false;
        for (g, e, item) in items {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            let _ = tx.send(Msg::Deleted(g, e, clean::project_item(&item, dry)));
        }
        let _ = tx.send(Msg::Done { cancelled });
    });
}
