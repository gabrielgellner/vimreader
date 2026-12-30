//! The terminal: checking it's one the program runs in, then reading keys and drawing until quit.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use ratatui::crossterm::cursor::SetCursorStyle;
use ratatui::crossterm::event::{
    self, Event, KeyEventKind, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::{execute, terminal};
use ratatui::layout::Rect;
use vr_core::store::{Store, StoreError};
use vr_core::subs::FeedsFile;

use crate::app::App;
use crate::jobs::Jobs;

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(
        "vimreader needs a terminal with the kitty keyboard protocol, such as kitty or Ghostty, \
         and not inside tmux"
    )]
    Terminal,
    #[error("terminal: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// How long the loop waits for a key before looking for finished fetches.
const TICK: Duration = Duration::from_millis(100);

/// A character's size in pixels, when the terminal says.
fn cell_size() -> Option<(u32, u32)> {
    let size = terminal::window_size().ok()?;
    (size.columns > 0 && size.rows > 0 && size.width > 0 && size.height > 0).then(|| {
        (
            u32::from(size.width / size.columns),
            u32::from(size.height / size.rows),
        )
    })
}

pub fn run(store: Store, feeds_file: FeedsFile, cache: PathBuf) -> Result<(), RunError> {
    if !terminal::supports_keyboard_enhancement().unwrap_or(false) {
        return Err(RunError::Terminal);
    }
    let mut app = App::new(store, Jobs::new().with_cache(cache))?.with_feeds_file(feeds_file);
    app.refresh();
    app.sync()?;

    let mut terminal = ratatui::init();
    app.set_cell(cell_size().unwrap_or_default());
    // The cursor in a post is a block that keeps still: one that blinks draws the eye from
    // the words.
    execute!(
        std::io::stdout(),
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES),
        SetCursorStyle::SteadyBlock
    )?;
    let result = (|| -> Result<(), RunError> {
        let mut dirty = true;
        while !app.quit {
            if dirty {
                // A picture has to be with the terminal before the placeholders that show it.
                let size = terminal.size()?;
                app.prepare(Rect::new(0, 0, size.width, size.height));
                // What was copied goes to the terminal, which has the clipboard.
                if let Some(copied) = app.take_copied() {
                    let mut out = std::io::stdout().lock();
                    write!(out, "\x1b]52;c;{}\x07", STANDARD.encode(copied))?;
                    out.flush()?;
                }
                let graphics = app.take_graphics();
                if !graphics.is_empty() {
                    let mut out = std::io::stdout().lock();
                    out.write_all(&graphics)?;
                    out.flush()?;
                }
                terminal.draw(|frame| app.draw(frame))?;
                dirty = false;
            }
            if event::poll(TICK)? {
                while event::poll(Duration::ZERO)? {
                    match event::read()? {
                        Event::Key(key) if key.kind != KeyEventKind::Release => app.key(key)?,
                        Event::Resize(..) => app.set_cell(cell_size().unwrap_or_default()),
                        _ => {}
                    }
                    dirty = true;
                }
            }
            dirty |= app.tick()?;
        }
        app.leave()?;
        Ok(())
    })();
    let _ = execute!(
        std::io::stdout(),
        PopKeyboardEnhancementFlags,
        SetCursorStyle::DefaultUserShape
    );
    ratatui::restore();
    result
}
