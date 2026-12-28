use super::*;
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use unicode_width::UnicodeWidthStr;

use crossterm::cursor::MoveUp;
#[cfg(windows)]
use crossterm::event::KeyEvent;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::queue;
use crossterm::style::{Attribute, Color, Print, ResetColor, SetAttribute, SetForegroundColor};
use crossterm::terminal::{self, Clear, ClearType};

pub fn command_guide_if_first() -> Result<()> {
    let path = killi_home().join("command-guide.json");
    if path.exists() || !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Ok(());
    }
    let invoked = std::env::args().next().and_then(|arg| {
        PathBuf::from(arg)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    });
    if invoked
        .as_deref()
        .is_none_or(|name| name != "killi" && name != "killi.exe")
    {
        return Ok(());
    }
    let exe = fs::canonicalize(std::env::current_exe()?)?;
    if exe
        .file_name()
        .is_none_or(|name| name != "killi" && name != "killi.exe")
    {
        return Ok(());
    }
    let chosen = choose_command(&exe)?;
    fs::create_dir_all(killi_home())?;
    fs::write(
        &path,
        format!("{}\n", serde_json::json!({ "command": chosen })),
    )
    .with_context(|| format!("could not write {}", path.display()))?;
    Ok(())
}

fn choose_command(exe: &Path) -> Result<String> {
    eprintln!(
        "Welcome to killi. You can start it as `killi`, or pick a shorter command such as `dw`."
    );
    loop {
        eprint!("Start command [killi]: ");
        std::io::stderr().flush()?;
        let mut answer = String::new();
        if std::io::stdin().read_line(&mut answer)? == 0 {
            return Ok("killi".to_string());
        }
        let name = answer.trim();
        if name.is_empty() || name == "killi" {
            return Ok("killi".to_string());
        }
        if !valid_command_name(name) {
            eprintln!(
                "`{name}` can't be a command: use 1-32 letters, digits, `-` or `_`, starting with a letter, digit or `_`. Try another, or press Enter to keep `killi`."
            );
            continue;
        }
        match create_command_link(exe, name) {
            Ok(link) => {
                eprintln!(
                    "Created {} -> killi. Start with `{name}` or `killi`.",
                    link.display()
                );
                return Ok(name.to_string());
            }
            Err(reason) => eprintln!("{reason} Try another name, or press Enter to keep `killi`."),
        }
    }
}

pub(super) fn valid_command_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric() || first == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

pub(super) fn create_command_link(exe: &Path, name: &str) -> std::result::Result<PathBuf, String> {
    let dir = exe
        .parent()
        .ok_or_else(|| format!("{} has no folder", exe.display()))?;
    #[cfg(unix)]
    let target = exe
        .file_name()
        .ok_or_else(|| format!("{} has no file name", exe.display()))?;
    let link = dir.join(if cfg!(windows) {
        format!("{name}.cmd")
    } else {
        name.to_string()
    });
    match fs::symlink_metadata(&link) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink()
                && let Ok(existing) = fs::read_link(&link)
            {
                let resolved = if existing.is_absolute() {
                    existing
                } else {
                    dir.join(existing)
                };
                if fs::canonicalize(&resolved).is_ok_and(|path| path == exe) {
                    return Ok(link);
                }
            }
            return Err(format!(
                "{} already exists and was not changed.",
                link.display()
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("could not check {}: {error}.", link.display())),
    }
    if let Some(existing) = command_on_path(name, dir) {
        return Err(format!(
            "`{name}` already runs {}; it was not changed.",
            existing.display()
        ));
    }
    #[cfg(windows)]
    {
        let path = exe.to_string_lossy().replace('%', "%%");
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&link)
            .map_err(|error| format!("could not create {}: {error}.", link.display()))?;
        file.write_all(format!("@echo off\r\n\"{path}\" %*\r\n").as_bytes())
            .map_err(|error| format!("could not create {}: {error}.", link.display()))?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, &link)
        .map_err(|error| format!("could not create {}: {error}.", link.display()))?;
    Ok(link)
}

fn command_on_path(name: &str, except: &Path) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .filter(|dir| dir != except)
                .map(|dir| dir.join(name))
                .find(|candidate| {
                    fs::metadata(candidate).is_ok_and(|metadata| {
                        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
                    })
                })
        })
    }
    #[cfg(windows)]
    {
        let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        let mut names = vec![name.to_string()];
        for extension in extensions.split(';').filter(|e| !e.is_empty()) {
            names.push(format!("{name}{extension}"));
        }
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .filter(|dir| dir != except)
                .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
                .find(|candidate| fs::metadata(candidate).is_ok_and(|meta| meta.is_file()))
        })
    }
}

pub(crate) fn confirm(question: &str) -> Result<bool> {
    Ok(agree(&read_line_opt(&format!("{question} [Y/n] "))?))
}

pub(super) fn agree(answer: &Option<String>) -> bool {
    matches!(
        answer.as_deref().map(str::to_ascii_lowercase).as_deref(),
        Some("" | "y" | "yes")
    )
}

pub(crate) fn read_line(prompt: &str) -> Result<String> {
    Ok(read_line_opt(prompt)?.unwrap_or_default())
}

fn read_line_opt(prompt: &str) -> Result<Option<String>> {
    eprint!("{prompt}");
    std::io::stderr().flush()?;
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer)? == 0 {
        return Ok(None);
    }
    Ok(Some(answer.trim().to_string()))
}

pub(crate) fn select(question: &str, options: &[String], selected: usize) -> Result<usize> {
    if options.is_empty() {
        bail!("nothing to pick from");
    }
    terminal::enable_raw_mode()?;
    let _raw = RawMode;
    let mut out = std::io::stderr();
    let mut selected = selected.min(options.len() - 1);
    let mut lines = 0;
    let chosen = loop {
        lines = draw_options(&mut out, options, question, selected, lines)?;
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        match key.code {
            KeyCode::Up => selected = selected.saturating_sub(1),
            KeyCode::Down => selected = (selected + 1).min(options.len() - 1),
            KeyCode::Enter => break selected,
            KeyCode::Esc => bail!("cancelled"),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                bail!("cancelled")
            }
            _ => {}
        }
    };
    queue!(out, MoveUp(lines as u16), Clear(ClearType::FromCursorDown))?;
    out.flush()?;
    Ok(chosen)
}

struct RawMode;

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

fn draw_options(
    out: &mut impl Write,
    options: &[String],
    question: &str,
    selected: usize,
    previous_lines: usize,
) -> Result<usize> {
    let columns = terminal::size().map_or(80, |(columns, _)| usize::from(columns));
    let columns = if columns == 0 { 80 } else { columns };
    if previous_lines > 0 {
        queue!(out, MoveUp(previous_lines as u16))?;
    }
    queue!(out, Clear(ClearType::FromCursorDown))?;
    let mut lines = 1;
    queue!(
        out,
        Print("\r\n  "),
        SetForegroundColor(Color::Cyan),
        SetAttribute(Attribute::Bold),
        Print("◆ killi"),
        SetAttribute(Attribute::Reset),
        ResetColor,
        Print(format!("  {question}\r\n")),
        SetForegroundColor(Color::DarkGrey),
        Print("  Choose an option\r\n\r\n"),
        ResetColor,
    )?;
    lines += rows(&format!("  ◆ killi  {question}"), columns);
    lines += rows("  Choose an option", columns) + 1;
    for (index, option) in options.iter().enumerate() {
        if index == selected {
            queue!(
                out,
                SetForegroundColor(Color::Cyan),
                Print("  ❯ "),
                SetAttribute(Attribute::Bold),
                Print(option),
                SetAttribute(Attribute::Reset),
                ResetColor,
            )?;
        } else {
            queue!(out, Print(format!("    {option}")))?;
        }
        queue!(out, Print("\r\n"))?;
        lines += rows(&format!("    {option}"), columns);
    }
    queue!(
        out,
        SetForegroundColor(Color::DarkGrey),
        Print("\r\n  ↑ ↓ choose  ·  Enter confirm  ·  Esc cancel\r\n\r\n"),
        ResetColor,
    )?;
    lines += 1 + rows("  ↑ ↓ choose  ·  Enter confirm  ·  Esc cancel", columns) + 1;
    out.flush()?;
    Ok(lines)
}

pub(super) fn rows(text: &str, columns: usize) -> usize {
    text.width().div_ceil(columns).max(1)
}

#[cfg(windows)]
pub(crate) fn read_secret(prompt: &str) -> Result<String> {
    if !std::io::stdin().is_terminal() {
        return read_line(prompt);
    }
    terminal::enable_raw_mode()?;
    let _raw = RawMode;
    let mut out = std::io::stderr();
    eprint!("{prompt}");
    out.flush()?;
    let mut answer = String::new();
    let mut cancelled = false;
    let result: Result<()> = loop {
        match event::read()? {
            Event::Key(KeyEvent {
                kind: KeyEventKind::Press,
                code: KeyCode::Enter,
                ..
            }) => break Ok(()),
            Event::Key(KeyEvent {
                kind: KeyEventKind::Press,
                code: KeyCode::Char('c'),
                modifiers: KeyModifiers::CONTROL,
                state: _,
            }) => {
                cancelled = true;
                break Ok(());
            }
            Event::Key(KeyEvent {
                kind: KeyEventKind::Press,
                code: KeyCode::Char(c),
                modifiers,
                state: _,
            }) if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                answer.push(c);
            }
            Event::Key(KeyEvent {
                kind: KeyEventKind::Press,
                code: KeyCode::Backspace,
                ..
            }) => {
                answer.pop();
            }
            Event::Key(KeyEvent {
                kind: KeyEventKind::Press,
                code: KeyCode::Esc,
                ..
            }) => break Ok(()),
            _ => {}
        }
        queue!(
            out,
            Print(format!(
                "\r\x1b[K{prompt}{}\r",
                "*".repeat(answer.chars().count())
            ))
        )?;
        out.flush()?;
    };
    result?;
    drop(_raw);
    eprintln!();
    Ok(if cancelled || answer.contains('\u{3}') {
        String::new()
    } else {
        answer
    })
}

#[cfg(unix)]
pub(crate) fn read_secret(prompt: &str) -> Result<String> {
    let mut settings = unsafe { std::mem::zeroed::<libc::termios>() };
    // SAFETY: stdin is a terminal here and `settings` is initialized before it is read into.
    let terminal = unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut settings) } == 0;
    let saved = settings;
    if terminal {
        settings.c_lflag &= !(libc::ECHO | libc::ISIG);
        // SAFETY: the settings were just read from this terminal.
        unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &settings) };
    }
    let answer = read_line(prompt);
    if terminal {
        // SAFETY: `saved` is this terminal's own settings, read before the change.
        unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &saved) };
        eprintln!();
    }
    let answer = answer?;
    Ok(if answer.contains('\u{3}') {
        String::new()
    } else {
        answer
    })
}
