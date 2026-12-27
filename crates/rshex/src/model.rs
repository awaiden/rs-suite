//! Pure parsing, formatting and search logic.

use std::io::{self, Read, Seek, SeekFrom};

/// Bytes per dump line.
pub const WIDTH: usize = 16;
/// Largest offset the OS can seek to.
pub const MAX_OFFSET: u64 = i64::MAX as u64;
/// Bytes examined by one search step.
pub const CHUNK: usize = 64 * 1024;

/// Parses a decimal or `0x` hexadecimal number up to [`MAX_OFFSET`].
pub fn parse_offset(text: &str) -> Result<u64, String> {
    let text = text.trim();
    let (digits, radix) = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => (hex, 16),
        None => (text, 10),
    };
    // from_str_radix alone would accept a leading "+".
    u64::from_str_radix(digits, radix)
        .ok()
        .filter(|&n| n <= MAX_OFFSET && !digits.starts_with('+'))
        .ok_or_else(|| "expected a decimal or 0x hex number".to_string())
}

/// Parses `de ad be ef` (spaces optional) into bytes.
pub fn parse_hex_pattern(text: &str) -> Result<Vec<u8>, String> {
    let error = || "expected pairs of hex digits, e.g. de ad be ef".to_string();
    let mut bytes = Vec::new();
    for word in text.split_whitespace() {
        if word.len() % 2 != 0 || !word.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(error());
        }
        for i in (0..word.len()).step_by(2) {
            bytes.push(u8::from_str_radix(&word[i..i + 2], 16).map_err(|_| error())?);
        }
    }
    if bytes.is_empty() {
        return Err(error());
    }
    Ok(bytes)
}

/// The character shown for `byte` in the text column.
pub fn printable(byte: u8) -> char {
    if (0x20..0x7f).contains(&byte) {
        byte as char
    } else {
        '.'
    }
}

/// One line of at most [`WIDTH`] bytes, in the default `xxd` layout.
pub fn format_line(offset: u64, bytes: &[u8]) -> String {
    use std::fmt::Write;

    let mut line = format!("{offset:08x}:");
    for i in 0..WIDTH {
        if i % 2 == 0 {
            line.push(' ');
        }
        match bytes.get(i) {
            Some(byte) => {
                let _ = write!(line, "{byte:02x}");
            }
            None => line.push_str("  "),
        }
    }
    line.push_str("  ");
    line.extend(bytes.iter().map(|&b| printable(b)));
    line
}

/// Reads until `buf` is full or the input ends. Returns the bytes read even on error.
pub fn fill(reader: &mut (impl Read + ?Sized), buf: &mut [u8]) -> (usize, io::Result<()>) {
    let mut got = 0;
    while got < buf.len() {
        match reader.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return (got, Err(err)),
        }
    }
    (got, Ok(()))
}

/// Up to `len` bytes starting at `offset`. Fewer without an error means end of input.
pub fn read_at(src: &mut (impl Read + Seek), offset: u64, len: usize) -> (Vec<u8>, io::Result<()>) {
    if let Err(err) = src.seek(SeekFrom::Start(offset)) {
        return (Vec::new(), Err(err));
    }
    let mut buf = vec![0; len];
    let (got, result) = fill(src, &mut buf);
    buf.truncate(got);
    (buf, result)
}

/// A search in progress, advanced one [`CHUNK`] at a time so it can be cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Search {
    /// The first match starting at or after this offset.
    Forward(u64),
    /// The last match starting before this offset.
    Backward(u64),
}

/// Outcome of one [`Search::step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Found(u64),
    Continue(Search),
    NotFound,
}

impl Search {
    /// Where the search currently is.
    pub fn position(self) -> u64 {
        match self {
            Self::Forward(at) | Self::Backward(at) => at,
        }
    }

    /// Examines one chunk. `pattern` must not be empty.
    pub fn step(self, src: &mut (impl Read + Seek), pattern: &[u8]) -> io::Result<Step> {
        // Each window overlaps the next by this much, so no match is split.
        let overlap = pattern.len() - 1;
        let matches = |window: &[u8]| window == pattern;
        match self {
            Self::Forward(from) => {
                let (buf, result) = read_at(src, from, CHUNK + overlap);
                if let Some(i) = buf.windows(pattern.len()).position(matches) {
                    return Ok(Step::Found(from + i as u64));
                }
                result?;
                Ok(if buf.len() < CHUNK + overlap {
                    Step::NotFound
                } else {
                    Step::Continue(Self::Forward(from + CHUNK as u64))
                })
            }
            Self::Backward(before) => {
                let start = before.saturating_sub(CHUNK as u64);
                if start == before {
                    return Ok(Step::NotFound);
                }
                let (buf, result) = read_at(src, start, (before - start) as usize + overlap);
                if let Some(i) = buf.windows(pattern.len()).rposition(matches) {
                    return Ok(Step::Found(start + i as u64));
                }
                result?;
                Ok(if start == 0 {
                    Step::NotFound
                } else {
                    Step::Continue(Self::Backward(start))
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn run(data: &[u8], pattern: &[u8], mut search: Search) -> Option<u64> {
        let mut src = Cursor::new(data);
        loop {
            match search.step(&mut src, pattern).unwrap() {
                Step::Found(at) => return Some(at),
                Step::Continue(next) => search = next,
                Step::NotFound => return None,
            }
        }
    }

    #[test]
    fn offsets() {
        assert_eq!(parse_offset("42"), Ok(42));
        assert_eq!(parse_offset(" 0x2A "), Ok(42));
        assert_eq!(parse_offset("0X10"), Ok(16));
        for bad in ["", "0x", "-1", "+1", "0x+1", "12a", "0xffffffffffffffff"] {
            assert!(parse_offset(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn hex_patterns() {
        assert_eq!(
            parse_hex_pattern("de AD beef"),
            Ok(vec![0xde, 0xad, 0xbe, 0xef])
        );
        for bad in ["", "  ", "f", "0x10", "+f", "gg", "é0"] {
            assert!(parse_hex_pattern(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn lines_match_xxd_layout() {
        assert_eq!(
            format_line(0, b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0 "),
            "00000000: 7f45 4c46 0201 0100 0000 0000 0000 0020  .ELF........... "
        );
        assert_eq!(
            format_line(0x10, b"abc"),
            "00000010: 6162 63                                  abc"
        );
        assert!(format_line(0x1_0000_0000, b"a").starts_with("100000000: 61"));
    }

    #[test]
    fn search_finds_matches_across_chunk_boundaries() {
        let mut data = vec![0u8; CHUNK * 3];
        let at = CHUNK - 2;
        data[at..at + 4].copy_from_slice(b"abcd");
        let late = CHUNK * 2 - 1;
        data[late..late + 4].copy_from_slice(b"abcd");
        let (at, late) = (at as u64, late as u64);
        assert_eq!(run(&data, b"abcd", Search::Forward(0)), Some(at));
        assert_eq!(run(&data, b"abcd", Search::Forward(at + 1)), Some(late));
        assert_eq!(run(&data, b"abcd", Search::Forward(late + 1)), None);
        let end = data.len() as u64;
        assert_eq!(run(&data, b"abcd", Search::Backward(end)), Some(late));
        assert_eq!(run(&data, b"abcd", Search::Backward(late)), Some(at));
        assert_eq!(run(&data, b"abcd", Search::Backward(at)), None);
        // A backward window boundary inside the match.
        let before = at + 1 + CHUNK as u64;
        assert_eq!(
            run(&data[..before as usize], b"abcd", Search::Backward(before)),
            Some(at)
        );
    }

    #[test]
    fn search_edge_cases() {
        assert_eq!(run(b"", b"a", Search::Forward(0)), None);
        assert_eq!(run(b"", b"a", Search::Backward(0)), None);
        assert_eq!(run(b"ab", b"abc", Search::Forward(0)), None);
        assert_eq!(run(b"aaaa", b"aa", Search::Forward(1)), Some(1));
        assert_eq!(run(b"aaaa", b"aa", Search::Backward(2)), Some(1));
    }
}
