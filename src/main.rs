//! Aarambh Edit: a VS Code-style code editor that runs in your terminal.
//!
//! The pieces, from the bottom up:
//! - `editor`: text buffer, cursor, undo, highlighting, search (no terminal code)
//! - `explorer`, `terminal`, `tabs`, `overlay`, `picker`: the building blocks
//! - `app`: all state, changed only by events
//! - `ui`: draws the state

mod action;
mod app;
mod cli;
mod clipboard;
mod config;
mod editor;
mod event;
mod explorer;
mod input;
mod keymap;
mod overlay;
mod picker;
mod tabs;
mod terminal;
mod theme;
mod tui;
mod ui;
mod watch;

use std::sync::mpsc;

use anyhow::Result;
use clap::Parser;
use ratatui::DefaultTerminal;
use tracing_appender::non_blocking::WorkerGuard;

use crate::app::{App, Setup};
use crate::cli::{Cli, resolve_launch};
use crate::clipboard::Clipboard;
use crate::config::{Config, Paths, Recent};
use crate::theme::truecolor_supported;

/// Log to a file: the screen belongs to the UI, so printing is out of the question.
fn init_logging(paths: &Paths) -> Option<WorkerGuard> {
    std::fs::create_dir_all(&paths.log_dir).ok()?;
    let appender = tracing_appender::rolling::never(&paths.log_dir, "aedit.log");
    let (writer, guard) = tracing_appender::non_blocking(appender);
    tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .try_init()
        .ok()?;
    Some(guard)
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let paths = Paths::discover();
    let _log_guard = init_logging(&paths);

    // Everything that can fail with a normal error message happens *before*
    // the terminal is taken over.
    let (config, warning) = match Config::load_from(&paths.config) {
        Ok(c) => (c, None),
        Err(e) => (Config::default(), Some(format!("{e:#}"))),
    };
    let recent = Recent::load_from(&paths.recent);
    let launch = resolve_launch(cli.path.as_deref());

    let (tx, rx) = mpsc::channel();
    let setup = Setup {
        config,
        recent,
        paths,
        theme_override: cli.theme,
        truecolor: truecolor_supported(),
        clipboard: Clipboard::new(),
        warning,
    };
    let mut app = App::new(launch, setup, tx.clone());

    let mut terminal = tui::init()?;
    event::spawn_input(tx);
    let result = run(&mut terminal, &mut app, &rx);
    tui::restore();
    result
}

fn run(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    rx: &mpsc::Receiver<event::Event>,
) -> Result<()> {
    while !app.should_quit {
        // Draw only when something changed; an idle editor uses almost no CPU.
        if app.take_redraw() {
            terminal.draw(|frame| ui::draw(frame, app))?;
        }
        // Block for one event, then drain what else is queued, so a burst of
        // shell output or typing costs one redraw, not hundreds.
        let Ok(first) = rx.recv() else { break };
        app.handle_event(first);
        while let Ok(next) = rx.try_recv() {
            app.handle_event(next);
            if app.should_quit {
                break;
            }
        }
    }
    Ok(())
}
