//! STL reading and writing.
//!
//! Two read paths share the same format detection:
//! - [`parse`] decodes an in-memory file in parallel (used by the app and CLI);
//! - [`visit`] streams triangles from any `Read + Seek` source without keeping
//!   them in memory (used by the Explorer thumbnail handler).

use std::io::{self, BufRead, BufReader, Cursor, Read, Seek, SeekFrom, Write};

use glam::Vec3;
use rayon::prelude::*;

pub type Triangle = [Vec3; 3];

const HEADER_LEN: usize = 84;
const RECORD_LEN: usize = 50;

#[derive(Debug, thiserror::Error)]
pub enum StlError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("not an STL file")]
    NotStl,
    #[error("malformed ASCII STL near byte {0}")]
    Ascii(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Binary { triangles: u32 },
    Ascii,
}

/// Detects the format from the total length and the first (up to) 84 bytes.
///
/// A binary file whose header happens to start with "solid" is still detected
/// as binary, because the record count must match the file length exactly.
pub fn detect(len: u64, head: &[u8]) -> Result<Format, StlError> {
    let binary_count = (head.len() >= HEADER_LEN).then(|| {
        let n = u32::from_le_bytes(head[80..84].try_into().unwrap());
        (n, HEADER_LEN as u64 + RECORD_LEN as u64 * n as u64)
    });
    if let Some((n, expected)) = binary_count
        && expected == len
    {
        return Ok(Format::Binary { triangles: n });
    }
    let text = head.trim_ascii_start();
    if text.len() >= 5 && text[..5].eq_ignore_ascii_case(b"solid") {
        return Ok(Format::Ascii);
    }
    // Some exporters append padding after the last record.
    if let Some((n, expected)) = binary_count
        && n > 0
        && expected < len
    {
        return Ok(Format::Binary { triangles: n });
    }
    Err(StlError::NotStl)
}

/// Decodes a whole STL file held in memory.
pub fn parse(bytes: &[u8]) -> Result<Vec<Triangle>, StlError> {
    match detect(bytes.len() as u64, &bytes[..bytes.len().min(HEADER_LEN)])? {
        Format::Binary { triangles } => {
            let body = &bytes[HEADER_LEN..HEADER_LEN + triangles as usize * RECORD_LEN];
            Ok(body.par_chunks_exact(RECORD_LEN).map(decode_record).collect())
        }
        Format::Ascii => {
            let mut out = Vec::new();
            visit_ascii(bytes, |t| out.push(*t))?;
            Ok(out)
        }
    }
}

pub fn read_file(path: impl AsRef<std::path::Path>) -> Result<Vec<Triangle>, StlError> {
    parse(&std::fs::read(path)?)
}

/// Streams every triangle to `f` and returns how many were visited.
pub fn visit<R: Read + Seek>(mut reader: R, mut f: impl FnMut(&Triangle)) -> Result<u64, StlError> {
    let len = reader.seek(SeekFrom::End(0))?;
    reader.seek(SeekFrom::Start(0))?;
    let mut reader = BufReader::with_capacity(1 << 20, reader);

    let mut head = Vec::with_capacity(HEADER_LEN);
    (&mut reader).take(HEADER_LEN as u64).read_to_end(&mut head)?;

    match detect(len, &head)? {
        Format::Binary { triangles } => {
            let mut record = [0u8; RECORD_LEN];
            for _ in 0..triangles {
                reader.read_exact(&mut record)?;
                f(&decode_record(&record));
            }
            Ok(triangles as u64)
        }
        Format::Ascii => visit_ascii(Cursor::new(head).chain(reader), f),
    }
}

fn decode_record(r: &[u8]) -> Triangle {
    let f = |o: usize| f32::from_le_bytes(r[o..o + 4].try_into().unwrap());
    let v = |o: usize| Vec3::new(f(o), f(o + 4), f(o + 8));
    // Bytes 0..12 hold the stored normal, which is often wrong; it is recomputed when needed.
    [v(12), v(24), v(36)]
}

/// Parses ASCII STL by scanning for `vertex x y z` tokens, so line layout
/// and the surrounding keywords do not matter.
fn visit_ascii<R: BufRead>(reader: R, mut f: impl FnMut(&Triangle)) -> Result<u64, StlError> {
    let mut tokens = Tokens { reader, token: Vec::new(), pos: 0 };
    let mut tri = [Vec3::ZERO; 3];
    let mut corner = 0;
    let mut count = 0;
    while let Some(tok) = tokens.next()? {
        if !tok.eq_ignore_ascii_case(b"vertex") {
            continue;
        }
        let mut xyz = [0f32; 3];
        for c in &mut xyz {
            let at = tokens.pos;
            *c = tokens
                .next()?
                .and_then(|tok| std::str::from_utf8(tok).ok()?.parse().ok())
                .ok_or(StlError::Ascii(at))?;
        }
        tri[corner] = Vec3::from_array(xyz);
        corner += 1;
        if corner == 3 {
            f(&tri);
            corner = 0;
            count += 1;
        }
    }
    Ok(count)
}

struct Tokens<R> {
    reader: R,
    token: Vec<u8>,
    pos: u64,
}

impl<R: BufRead> Tokens<R> {
    fn next(&mut self) -> io::Result<Option<&[u8]>> {
        self.token.clear();
        loop {
            let buf = self.reader.fill_buf()?;
            if buf.is_empty() {
                break;
            }
            let mut used = 0;
            let mut done = false;
            for &b in buf {
                used += 1;
                if !b.is_ascii_whitespace() {
                    self.token.push(b);
                } else if !self.token.is_empty() {
                    done = true;
                    break;
                }
            }
            self.reader.consume(used);
            self.pos += used as u64;
            if done {
                break;
            }
        }
        Ok((!self.token.is_empty()).then_some(self.token.as_slice()))
    }
}

/// Writes a binary STL. Facet normals are recomputed from the vertices.
pub fn write_binary<W: Write>(mut w: W, triangles: impl ExactSizeIterator<Item = Triangle>) -> io::Result<()> {
    let mut header = [0u8; 80];
    let tag = b"binary STL written by HoyluPP";
    header[..tag.len()].copy_from_slice(tag);
    w.write_all(&header)?;
    let count = u32::try_from(triangles.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "too many triangles for STL"))?;
    w.write_all(&count.to_le_bytes())?;
    for [a, b, c] in triangles {
        let n = (b - a).cross(c - a).normalize_or_zero();
        for v in [n, a, b, c] {
            for x in v.to_array() {
                w.write_all(&x.to_le_bytes())?;
            }
        }
        w.write_all(&[0, 0])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Triangle> {
        vec![[Vec3::ZERO, Vec3::X, Vec3::Y], [Vec3::X, Vec3::new(1.0, 1.0, 0.0), Vec3::Y]]
    }

    fn binary(tris: &[Triangle]) -> Vec<u8> {
        let mut out = Vec::new();
        write_binary(&mut out, tris.iter().copied()).unwrap();
        out
    }

    #[test]
    fn binary_round_trip() {
        let bytes = binary(&sample());
        assert_eq!(bytes.len(), 84 + 2 * 50);
        assert_eq!(parse(&bytes).unwrap(), sample());

        let mut streamed = Vec::new();
        let n = visit(Cursor::new(&bytes), |t| streamed.push(*t)).unwrap();
        assert_eq!(n, 2);
        assert_eq!(streamed, sample());
    }

    #[test]
    fn binary_header_starting_with_solid_is_binary() {
        let mut bytes = binary(&sample());
        bytes[..5].copy_from_slice(b"solid");
        assert_eq!(parse(&bytes).unwrap(), sample());
    }

    #[test]
    fn ascii_parses_regardless_of_layout() {
        let text = b"solid t\nfacet normal 0 0 1\n outer loop\n  vertex 0 0 0\n  vertex 1 0 0\n  vertex 0 1 0\n endloop\nendfacet\n\
            facet normal 0 0 1 outer loop vertex 1 0 0 vertex 1 1 0 vertex 0 1 0 endloop endfacet\nendsolid t\n";
        assert_eq!(parse(text).unwrap(), sample());
        let mut n = 0;
        visit(Cursor::new(&text[..]), |_| n += 1).unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn rejects_garbage() {
        assert!(matches!(parse(b"hello"), Err(StlError::NotStl)));
        assert!(matches!(parse(b"solid x vertex 1 2 nope"), Err(StlError::Ascii(_))));
    }
}
