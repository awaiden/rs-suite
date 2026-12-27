//! Non-interactive output: the `xxd`-style dump and JSON.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};

use crate::model::{WIDTH, fill, format_line};

/// Most input bytes `--json` puts in one document.
pub const JSON_MAX: u64 = 1 << 20;

/// Advances `input` by `offset` bytes: seeking where possible, else reading them away.
pub fn skip(input: &mut File, offset: u64) -> io::Result<()> {
    if offset > 0 && input.seek(SeekFrom::Current(offset as i64)).is_err() {
        io::copy(&mut input.take(offset), &mut io::sink())?;
    }
    Ok(())
}

/// Why a dump stopped early: the two sides are reported differently.
#[derive(Debug)]
pub enum DumpError {
    Read(io::Error),
    Write(io::Error),
}

/// Streams the dump of `input`, labelling its first byte `offset`.
pub fn dump(
    input: impl Read,
    offset: u64,
    length: Option<u64>,
    out: &mut dyn Write,
) -> Result<(), DumpError> {
    // `take` sits below the buffer so nothing past `length` is read.
    let mut input = BufReader::new(input.take(length.unwrap_or(u64::MAX)));
    let mut line = [0; WIDTH];
    let mut at = offset;
    loop {
        let (got, result) = fill(&mut input, &mut line);
        if got > 0 {
            writeln!(out, "{}", format_line(at, &line[..got])).map_err(DumpError::Write)?;
            at += got as u64;
        }
        if result.is_err() || got < WIDTH {
            out.flush().map_err(DumpError::Write)?;
            return result.map_err(DumpError::Read);
        }
    }
}

/// `{"offset", "length", "bytes" (hex), "truncated"}` for at most [`JSON_MAX`] bytes.
///
/// `truncated` means the cap cut off data that was asked for.
pub fn render_json(mut input: impl Read, offset: u64, length: Option<u64>) -> io::Result<String> {
    let wanted = length.unwrap_or(u64::MAX);
    let mut bytes = Vec::new();
    (&mut input)
        .take(wanted.min(JSON_MAX))
        .read_to_end(&mut bytes)?;
    let truncated =
        wanted > JSON_MAX && bytes.len() as u64 == JSON_MAX && fill(&mut input, &mut [0]).0 > 0;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(serde_json::json!({
        "offset": offset,
        "length": bytes.len(),
        "bytes": hex,
        "truncated": truncated,
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dumped(data: &[u8], offset: u64, length: Option<u64>) -> String {
        let mut out = Vec::new();
        dump(data, offset, length, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn dumps_lines_and_honours_length() {
        assert_eq!(dumped(b"", 0, None), "");
        assert_eq!(dumped(b"abc", 0, Some(0)), "");
        let text = dumped(&[0x41; 40], 5, Some(20));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("00000005: 4141"));
        assert!(lines[1].starts_with("00000015: 4141 4141 "));
        assert!(lines[1].ends_with("  AAAA"));
    }

    #[test]
    fn json_is_bounded() {
        let parse = |s: String| serde_json::from_str::<serde_json::Value>(&s).unwrap();
        let small = parse(render_json(&b"\x00\xff"[..], 7, None).unwrap());
        assert_eq!(small["offset"], 7);
        assert_eq!(small["length"], 2);
        assert_eq!(small["bytes"], "00ff");
        assert_eq!(small["truncated"], false);

        let endless = parse(render_json(io::repeat(0), 0, None).unwrap());
        assert_eq!(endless["length"], JSON_MAX);
        assert_eq!(endless["truncated"], true);

        let exact = parse(render_json(io::repeat(0).take(JSON_MAX), 0, None).unwrap());
        assert_eq!(exact["truncated"], false);
    }
}
