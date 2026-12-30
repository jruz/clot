use std::io::{self, IsTerminal, Write};

const ON: &[u8] = b"\x1b[?1000h\x1b[?1006h\x1b[?1004h";
const OFF: &[u8] = b"\x1b[?1004l\x1b[?1006l\x1b[?1000l";
const INPUT: i32 = libc::STDIN_FILENO;

type Event = Result<String, &'static str>;

pub(super) fn event() -> Event {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err("terminal_event requires terminal stdin and stdout");
    }
    let _input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let initial = size()?;
    let mut original = unsafe { std::mem::zeroed() };
    if unsafe { libc::tcgetattr(INPUT, &mut original) } != 0 {
        return Err("cannot enter raw terminal mode");
    }
    let mut raw = original;
    unsafe { libc::cfmakeraw(&mut raw) };
    if unsafe { libc::tcsetattr(INPUT, libc::TCSANOW, &raw) } != 0 {
        return Err("cannot enter raw terminal mode");
    }
    let result = send(&mut output, ON)
        .map_err(|_| "cannot enable terminal events")
        .and_then(|()| wait(initial));
    let off = send(&mut output, OFF);
    if unsafe { libc::tcsetattr(INPUT, libc::TCSANOW, &original) } != 0 || off.is_err() {
        return Err("cannot restore terminal");
    }
    result
}

fn send(output: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    output.write_all(bytes)?;
    output.flush()
}

fn size() -> Result<[u16; 4], &'static str> {
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    if unsafe { libc::ioctl(INPUT, libc::TIOCGWINSZ, &mut size) } != 0 {
        return Err("cannot read terminal size");
    }
    Ok([size.ws_row, size.ws_col, size.ws_xpixel, size.ws_ypixel])
}

fn read(timeout: i32) -> Result<Option<u8>, &'static str> {
    let mut input = libc::pollfd {
        fd: INPUT,
        events: libc::POLLIN,
        revents: 0,
    };
    match unsafe { libc::poll(&mut input, 1, timeout) } {
        0 => Ok(None),
        -1 if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => Ok(None),
        -1 => Err("cannot poll terminal"),
        _ => {
            let mut byte = 0u8;
            if unsafe { libc::read(INPUT, (&raw mut byte).cast(), 1) } != 1 {
                return Err("cannot read terminal");
            }
            Ok(Some(byte))
        }
    }
}

fn wait(initial: [u16; 4]) -> Event {
    loop {
        if let Some(first) = read(100)? {
            return key(first);
        }
        if size()? != initial {
            return Ok("resize".into());
        }
    }
}

fn key(first: u8) -> Event {
    let extra = match first {
        27 => return escape(),
        194..=223 => 1,
        224..=239 => 2,
        240..=244 => 3,
        _ => {
            return Ok(match first {
                3 | 4 | b'q' => "quit",
                b'\r' | b'\n' => "enter",
                b'j' => "j",
                b'k' => "k",
                _ => "other",
            }
            .into());
        }
    };
    for _ in 0..extra {
        if !matches!(read(50)?, Some(128..=191)) {
            break;
        }
    }
    Ok("other".into())
}

fn escape() -> Event {
    let mut sequence = String::new();
    for _ in 0..64 {
        let Some(b @ 32..=126) = read(50)? else { break };
        sequence.push(char::from(b));
        if sequence.len() == 1 {
            if !matches!(b, b'[' | b'O') {
                break;
            }
        } else if b >= 64 {
            return Ok(match sequence.as_str() {
                "[A" | "OA" => "up",
                "[B" | "OB" => "down",
                "[15~" => "F5",
                "[17~" => "F6",
                "[18~" => "F7",
                "[I" => "focus",
                "[O" => "blur",
                _ => return Ok(mouse(&sequence).unwrap_or_else(|| "other".into())),
            }
            .into());
        }
    }
    Ok("other".into())
}

fn mouse(sequence: &str) -> Option<String> {
    let mut fields = sequence.strip_prefix("[<")?.strip_suffix('M')?.split(';');
    let button = fields.next()?;
    let col = fields.next()?.parse::<u64>().ok()?;
    let row = fields.next()?.parse::<u64>().ok()?;
    if fields.next().is_some() || col == 0 || row == 0 {
        return None;
    }
    match button {
        "0" => Some(format!("click:{}", row - 1)),
        "64" => Some("scroll_up".into()),
        "65" => Some("scroll_down".into()),
        _ => None,
    }
}
