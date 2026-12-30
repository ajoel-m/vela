use std::env;
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::process::{Command, Stdio};

const LIMIT: usize = 4096;
const ROWS: usize = 11;

pub(super) fn interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

pub(super) fn safe(text: &str, limit: usize) -> String {
    let mut output: String = text
        .chars()
        .take(limit)
        .map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '?' })
        .collect();
    if text.chars().nth(limit).is_some() {
        output.push_str("...");
    }
    output
}

fn stty() -> Command {
    let mut cmd = Command::new("/usr/bin/stty");
    cmd.env_clear().stdin(Stdio::inherit()).stderr(Stdio::null());
    cmd
}

struct Mode(String);

impl Mode {
    fn open() -> io::Result<Self> {
        let saved = stty().arg("-g").output()?;
        let state = std::str::from_utf8(&saved.stdout)
            .ok()
            .map(str::trim)
            .filter(|value| !value.is_empty() && value.len() <= 256
                && value.bytes().all(|b| b.is_ascii_hexdigit() || b == b':'));
        if !saved.status.success() || state.is_none() {
            return Err(io::Error::other("cannot read terminal settings"));
        }
        let guard = Self(state.unwrap().into());
        // Keep normal output processing. A short input timeout distinguishes
        // Escape by itself from a navigation key; Ctrl-C is handled as a key.
        if !stty()
            .args(["-icanon", "-echo", "-isig", "-iexten", "-ixon", "min", "0", "time", "1"])
            .status()?.success()
        {
            return Err(io::Error::other("cannot enable keyboard navigation"));
        }
        write!(io::stdout(), "\x1b[?1049h\x1b[?25l\x1b[?2004h")?;
        io::stdout().flush()?;
        Ok(guard)
    }
}

impl Drop for Mode {
    fn drop(&mut self) {
        let _ = stty().arg(&self.0).status();
        let _ = write!(io::stdout(), "\x1b[0m\x1b[?2004l\x1b[?25h\x1b[?1049l");
        let _ = io::stdout().flush();
    }
}

enum Key {
    Byte(u8),
    Enter,
    Back,
    Up,
    Down,
    Paste(Vec<u8>),
    Invalid,
    Exit,
}

enum Line {
    Input(String),
    Invalid,
    Exit,
}

pub(super) enum Navigation {
    Previous,
    Next,
    Open,
    Shortcut(u8),
    Back,
}

pub(super) struct Terminal {
    _mode: Option<Mode>,
    input: io::Stdin,
    pub color: bool,
    pub closed: bool,
}

impl Terminal {
    pub fn open() -> io::Result<Self> {
        let keys = interactive()
            && env::var("TERM").is_ok_and(|term| !term.is_empty() && term != "dumb");
        let mode = keys.then(Mode::open).transpose()?;
        Ok(Self {
            color: keys && super::art::supports_color(),
            _mode: mode,
            input: io::stdin(),
            closed: false,
        })
    }

    pub fn raw(&self) -> bool {
        self._mode.is_some()
    }

    pub fn columns(&self) -> usize {
        let columns = || {
            let output = stty().arg("size").output().ok()?;
            if !output.status.success() {
                return None;
            }
            std::str::from_utf8(&output.stdout).ok()?
                .split_whitespace().nth(1)?.parse::<usize>().ok().filter(|n| *n > 0)
        };
        columns().unwrap_or(80)
    }

    pub fn screen(&self, content: &str) -> io::Result<()> {
        let mut output = io::stdout().lock();
        write!(output, "\x1b[H\x1b[J{content}")?;
        output.flush()
    }

    pub fn navigation(&mut self) -> io::Result<Navigation> {
        loop {
            match self.key()? {
                Key::Up => return Ok(Navigation::Previous),
                Key::Down => return Ok(Navigation::Next),
                Key::Back | Key::Byte(b'q') => return Ok(Navigation::Back),
                Key::Exit => self.closed = true,
                Key::Enter if self.isolated_key()? => return Ok(Navigation::Open),
                Key::Byte(key) if self.isolated_key()? => return Ok(match key.to_ascii_lowercase() {
                    b'k' => Navigation::Previous,
                    b'j' => Navigation::Next,
                    key => Navigation::Shortcut(key),
                }),
                Key::Invalid => { self.isolated_key()?; }
                _ => {}
            }
            if self.closed {
                return Ok(Navigation::Back);
            }
        }
    }

    // Reject multi-byte bursts on the dashboard (including unframed paste)
    // instead of treating their letters as independent action shortcuts.
    fn isolated_key(&mut self) -> io::Result<bool> {
        let mut isolated = true;
        for _ in 0..=LIMIT {
            match self.byte()? {
                None => return Ok(isolated),
                Some(3 | 4) => break,
                Some(_) => isolated = false,
            }
        }
        self.closed = true;
        Ok(false)
    }

    fn byte(&self) -> io::Result<Option<u8>> {
        let mut buffer = [0];
        let count = self.input.lock().read(&mut buffer)?;
        Ok((count == 1).then_some(buffer[0]))
    }

    fn key(&self) -> io::Result<Key> {
        loop {
            let Some(byte) = self.byte()? else { continue };
            return match byte {
                3 | 4 => Ok(Key::Exit),
                b'\r' | b'\n' => Ok(Key::Enter),
                27 => self.escape(),
                b => Ok(Key::Byte(b)),
            };
        }
    }

    fn escape(&self) -> io::Result<Key> {
        match self.byte()? {
            None => Ok(Key::Back),
            Some(b'[' | b'O') => {
                let mut seq = Vec::new();
                while let Some(b) = self.byte()? {
                    if b == 3 || b == 4 {
                        return Ok(Key::Exit);
                    }
                    if seq.len() < 24 {
                        seq.push(b);
                    }
                    if (0x40..=0x7e).contains(&b) {
                        return match seq.as_slice() {
                            b"A" => Ok(Key::Up),
                            b"B" => Ok(Key::Down),
                            b"200~" => self.paste(),
                            _ => Ok(Key::Invalid),
                        };
                    }
                }
                Ok(Key::Invalid)
            }
            Some(3 | 4) => Ok(Key::Exit),
            Some(_) => Ok(Key::Invalid),
        }
    }

    fn paste(&self) -> io::Result<Key> {
        const END: &[u8] = b"\x1b[201~";
        let mut output = Vec::new();
        let mut matched = 0;
        loop {
            let Some(b) = self.byte()? else { continue };
            if b == 3 || b == 4 {
                return Ok(Key::Exit);
            }
            if output.len() < LIMIT + END.len() + 1 {
                output.push(b);
            }
            matched = if b == END[matched] { matched + 1 } else { usize::from(b == 27) };
            if matched == END.len() {
                return if output.len() <= LIMIT + END.len() {
                    output.truncate(output.len() - END.len());
                    Ok(Key::Paste(output))
                } else {
                    Ok(Key::Invalid)
                };
            }
        }
    }

    fn line(&self) -> io::Result<Line> {
        let mut input = self.input.lock();
        let mut bytes = Vec::new();
        loop {
            let buffer = input.fill_buf()?;
            if buffer.is_empty() {
                return Ok(Line::Exit); // never accept an unterminated confirmation
            }
            let end = buffer.iter().position(|&b| b == b'\n');
            let count = end.map_or(buffer.len(), |i| i + 1);
            let chunk = &buffer[..count];
            if chunk.contains(&3) || chunk.contains(&4) {
                return Ok(Line::Exit);
            }
            let space = (LIMIT + 3).saturating_sub(bytes.len());
            bytes.extend_from_slice(&chunk[..count.min(space)]);
            input.consume(count);
            if end.is_some() {
                if bytes.last() == Some(&b'\n') {
                    bytes.pop();
                    if bytes.last() == Some(&b'\r') {
                        bytes.pop();
                    }
                }
                return Ok(match input_text(bytes) {
                    Some(text) => Line::Input(text),
                    None => Line::Invalid,
                });
            }
        }
    }

    pub fn frame(&self, title: &str, details: &str) -> io::Result<()> {
        if self.raw() {
            write!(io::stdout(), "\x1b[H\x1b[J")?;
        } else {
            println!();
        }
        if self.color {
            println!("  \x1b[1;38;2;166;213;250m{title}\x1b[0m");
        } else {
            println!("  {title}");
        }
        if !details.is_empty() {
            println!("{}", details.trim_end_matches('\n'));
        }
        Ok(())
    }

    pub fn choose(
        &mut self,
        title: &str,
        details: &str,
        rows: &[String],
        cursor: &mut usize,
        notice: &str,
    ) -> io::Result<Option<usize>> {
        if rows.is_empty() || self.closed {
            return Ok(None);
        }
        *cursor = (*cursor).min(rows.len() - 1);
        let mut hint = notice;
        loop {
            self.frame(title, details)?;
            let start = if self.raw() { (*cursor / ROWS) * ROWS } else { 0 };
            let limit = if self.raw() { ROWS } else { rows.len() };
            println!();
            for (i, row) in rows.iter().enumerate().skip(start).take(limit) {
                let label = safe(row, 70);
                if self.raw() && i == *cursor {
                    if self.color {
                        println!("  \x1b[1;38;2;242;246;251;48;2;38;65;85m > {label} \x1b[0m");
                    } else {
                        println!("  > {label}");
                    }
                } else {
                    println!("  {:>2}. {label}", i + 1);
                }
            }
            if self.raw() && rows.len() > ROWS {
                println!("  {}/{}", *cursor + 1, rows.len());
            }
            if !hint.is_empty() {
                println!("  {}", safe(hint, 140));
            }
            if self.raw() {
                println!("  Up/Down or j/k  Enter select  Esc back  Ctrl-C close");
                io::stdout().flush()?;
                match self.key()? {
                    Key::Up | Key::Byte(b'k') => *cursor = (*cursor + rows.len() - 1) % rows.len(),
                    Key::Down | Key::Byte(b'j') => *cursor = (*cursor + 1) % rows.len(),
                    Key::Enter => return Ok(Some(*cursor)),
                    Key::Back | Key::Byte(b'q') => return Ok(None),
                    Key::Exit => {
                        self.closed = true;
                        return Ok(None);
                    }
                    _ => continue,
                }
                hint = "";
            } else {
                print!("  Number or back: ");
                io::stdout().flush()?;
                match self.line()? {
                    Line::Exit => {
                        self.closed = true;
                        return Ok(None);
                    }
                    Line::Input(value) if matches!(value.trim(), "back" | "esc" | "0") => return Ok(None),
                    Line::Input(value) => {
                        if let Some(n) = value.trim().parse::<usize>().ok()
                            .filter(|n| (1..=rows.len()).contains(n))
                        {
                            *cursor = n - 1;
                            return Ok(Some(*cursor));
                        }
                    }
                    Line::Invalid => {}
                }
                hint = "Choose a listed number or back.";
            }
        }
    }

    pub fn prompt(
        &mut self,
        title: &str,
        details: &str,
        label: &str,
        confirmation: bool,
    ) -> io::Result<Option<String>> {
        if self.raw() && confirmation {
            // A rapid key burst from the selection screen cannot confirm an
            // action; wait for a new deliberate input after showing the prompt.
            let mut idle = false;
            for _ in 0..=LIMIT {
                match self.byte()? {
                    None => {
                        idle = true;
                        break;
                    }
                    Some(3 | 4) => {
                        self.closed = true;
                        return Ok(None);
                    }
                    Some(27) if matches!(self.escape()?, Key::Exit) => {
                        self.closed = true;
                        return Ok(None);
                    }
                    Some(_) => {}
                }
            }
            if !idle {
                self.closed = true;
                return Ok(None);
            }
        }
        self.frame(title, details)?;
        println!("  {label}");
        if !self.raw() {
            print!("  > ");
            io::stdout().flush()?;
            return Ok(match self.line()? {
                Line::Input(value) if !value.is_empty() => Some(value),
                Line::Exit => { self.closed = true; None }
                _ => None,
            });
        }
        let mut bytes = Vec::new();
        let mut invalid = false;
        loop {
            let shown = String::from_utf8_lossy(&bytes);
            let tail = shown.chars().rev().take(64).collect::<Vec<_>>();
            let shown = tail.into_iter().rev().collect::<String>();
            write!(io::stdout(), "\r\x1b[2K  > {}", safe(&shown, 64))?;
            io::stdout().flush()?;
            match self.key()? {
                Key::Enter => {
                    println!();
                    return Ok((!invalid).then(|| input_text(bytes)).flatten().filter(|s| !s.is_empty()));
                }
                Key::Exit => { self.closed = true; return Ok(None); }
                Key::Back => return Ok(None),
                Key::Byte(8 | 127) => {
                    if bytes.pop().is_some_and(|b| b & 0xc0 == 0x80) {
                        while bytes.last().is_some_and(|b| b & 0xc0 == 0x80) {
                            bytes.pop();
                        }
                        bytes.pop();
                    }
                }
                Key::Byte(b) if b >= 32 && bytes.len() < LIMIT => bytes.push(b),
                Key::Paste(paste) if !confirmation && bytes.len() + paste.len() <= LIMIT
                    && !paste.iter().any(|b| b.is_ascii_control()) => bytes.extend(paste),
                _ => invalid = true,
            }
        }
    }

    pub fn pause(&mut self) -> io::Result<()> {
        println!("  Enter or Esc to return.");
        io::stdout().flush()?;
        if self.raw() {
            loop {
                match self.key()? {
                    Key::Enter | Key::Back => break,
                    Key::Exit => { self.closed = true; break; }
                    _ => {}
                }
            }
        } else if matches!(self.line()?, Line::Exit) {
            self.closed = true;
        }
        Ok(())
    }
}

fn input_text(bytes: Vec<u8>) -> Option<String> {
    if bytes.len() > LIMIT || bytes.iter().any(|b| b.is_ascii_control()) {
        return None;
    }
    String::from_utf8(bytes).ok().filter(|text| !text.chars().any(char::is_control))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_input_keeps_spaced_paths_and_refuses_control_data() {
        assert_eq!(input_text(b"/tmp/my image.jpg".to_vec()).as_deref(), Some("/tmp/my image.jpg"));
        for bytes in [b"app\x1bly".to_vec(), b"apply\n".to_vec(), vec![b'a'; LIMIT + 1]] {
            assert!(input_text(bytes).is_none());
        }
        assert_eq!(safe("photo\x1b[31m\u{202e}", 50), "photo?[31m?");
    }
}
