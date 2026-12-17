//! Minimal CBOR (RFC 8949) codec sized for CTAP2.
//!
//! Only what FIDO2 needs is implemented:
//! * definite-length unsigned/negative integers, byte strings, text strings,
//!   arrays and maps (indefinite arrays/maps/strings are accepted by the
//!   skipper and by array/map readers);
//! * simple values false/true/null/undefined;
//! * tags (decoded transparently by [`Reader::read_type`], skipped otherwise).
//!
//! The writer never allocates: callers pass a `&mut [u8]` that is large enough
//! for the response being built.

use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Input ended in the middle of an item.
    Eof,
    /// Structurally invalid CBOR (bad additional info, bad UTF-8, ...).
    Invalid,
    /// The item has the wrong major type / value for this position.
    TypeMismatch,
    /// Nesting exceeded [`MAX_DEPTH`].
    Depth,
    /// Output buffer is too small.
    BufferFull,
    /// Trailing bytes after a complete item.
    Trailing,
    /// Indefinite-length byte/text string: valid CBOR, but not produced by
    /// CTAP2 clients and cannot be returned as a borrowed slice without alloc.
    IndefiniteString,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

pub const MAX_DEPTH: u8 = 8;

/// Length prefix of an array/map: definite count, or `Indef` (terminated by 0xff).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Len {
    Def(usize),
    Indef,
}

/// Decoded initial byte of a CBOR item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Type {
    /// CBOR major type 0..=7.
    pub major: u8,
    /// Value of the additional-information field (argument). For simple values
    /// this is the simple value itself (20 = false, 21 = true, 22 = null).
    pub arg: u64,
    /// True for indefinite-length items (additional info 31). `arg` is 0 then.
    pub indef: bool,
}

impl Type {
    pub fn is_uint(&self) -> bool {
        self.major == 0
    }
    pub fn is_int(&self) -> bool {
        (self.major == 0 || self.major == 1) && !self.indef
    }
    pub fn is_bytes(&self) -> bool {
        self.major == 2
    }
    pub fn is_text(&self) -> bool {
        self.major == 3
    }
    pub fn is_array(&self) -> bool {
        self.major == 4
    }
    pub fn is_map(&self) -> bool {
        self.major == 5
    }
    pub fn is_simple(&self) -> bool {
        self.major == 7
    }
}

// ---------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------

/// Allocation-free CBOR writer writing into a caller-provided buffer.
pub struct Writer<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl<'a> Writer<'a> {
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, len: 0 }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    pub fn finish(self) -> &'a [u8] {
        let n = self.len;
        // Re-borrow with the original lifetime.
        &self.buf[..n]
    }

    fn push(&mut self, b: u8) -> Result<(), Error> {
        if self.len >= self.buf.len() {
            return Err(Error::BufferFull);
        }
        self.buf[self.len] = b;
        self.len += 1;
        Ok(())
    }

    fn push_slice(&mut self, s: &[u8]) -> Result<(), Error> {
        let end = self.len.checked_add(s.len()).ok_or(Error::BufferFull)?;
        if end > self.buf.len() {
            return Err(Error::BufferFull);
        }
        self.buf[self.len..end].copy_from_slice(s);
        self.len = end;
        Ok(())
    }

    fn header(&mut self, major: u8, arg: u64) -> Result<(), Error> {
        let mt = major << 5;
        if arg < 24 {
            self.push(mt | arg as u8)
        } else if arg <= u8::MAX as u64 {
            self.push(mt | 24)?;
            self.push(arg as u8)
        } else if arg <= u16::MAX as u64 {
            self.push(mt | 25)?;
            self.push_slice(&(arg as u16).to_be_bytes())
        } else if arg <= u32::MAX as u64 {
            self.push(mt | 26)?;
            self.push_slice(&(arg as u32).to_be_bytes())
        } else {
            self.push(mt | 27)?;
            self.push_slice(&arg.to_be_bytes())
        }
    }

    pub fn uint(&mut self, v: u64) -> Result<(), Error> {
        self.header(0, v)
    }

    pub fn int(&mut self, v: i64) -> Result<(), Error> {
        if v >= 0 {
            self.uint(v as u64)
        } else {
            // Major type 1 encodes -1 - n.
            self.header(1, (-1 - v) as u64)
        }
    }

    pub fn bytes(&mut self, b: &[u8]) -> Result<(), Error> {
        self.header(2, b.len() as u64)?;
        self.push_slice(b)
    }

    pub fn text(&mut self, s: &str) -> Result<(), Error> {
        self.header(3, s.len() as u64)?;
        self.push_slice(s.as_bytes())
    }

    pub fn array(&mut self, len: usize) -> Result<(), Error> {
        self.header(4, len as u64)
    }

    pub fn map(&mut self, len: usize) -> Result<(), Error> {
        self.header(5, len as u64)
    }

    pub fn bool(&mut self, v: bool) -> Result<(), Error> {
        self.push(0xf4 | u8::from(v))
    }

    pub fn null(&mut self) -> Result<(), Error> {
        self.push(0xf6)
    }

    /// Append pre-encoded CBOR bytes verbatim.
    pub fn raw(&mut self, encoded: &[u8]) -> Result<(), Error> {
        self.push_slice(encoded)
    }
}

// ---------------------------------------------------------------------------
// Reader
// ---------------------------------------------------------------------------

/// Borrowing CBOR reader.
#[derive(Debug, Clone, Copy)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn offset(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    pub fn is_empty(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.pos.checked_add(n).ok_or(Error::Eof)?;
        if end > self.data.len() {
            return Err(Error::Eof);
        }
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn take_byte(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    fn take_array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let s = self.take(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(s);
        Ok(out)
    }

    /// True if the next byte is the "break" stop code (0xff).
    pub fn is_break(&self) -> bool {
        self.data.get(self.pos) == Some(&0xff)
    }

    /// Consume a break stop code. Returns an error if the next byte is not 0xff.
    pub fn read_break(&mut self) -> Result<(), Error> {
        if self.is_break() {
            self.pos += 1;
            Ok(())
        } else {
            Err(Error::TypeMismatch)
        }
    }

    /// Inspect the next item's header without consuming it.
    pub fn peek_type(&self) -> Result<Type, Error> {
        let mut copy = *self;
        copy.read_type()
    }

    /// Read the header of the next item without descending into it.
    pub fn read_type(&mut self) -> Result<Type, Error> {
        let ib = self.take_byte()?;
        let major = ib >> 5;
        let ai = ib & 0x1f;
        let (arg, indef) = match ai {
            0..=23 => (ai as u64, false),
            24 => (self.take_byte()? as u64, false),
            25 => (u16::from_be_bytes(self.take_array::<2>()?) as u64, false),
            26 => (u32::from_be_bytes(self.take_array::<4>()?) as u64, false),
            27 => (u64::from_be_bytes(self.take_array::<8>()?), false),
            31 => (0, true),
            _ => return Err(Error::Invalid),
        };
        // Indefinite length is only legal for majors 2..=5.
        if indef && !(2..=5).contains(&major) {
            return Err(Error::Invalid);
        }
        // Reserved simple values (28..=30 as ai) handled above.
        Ok(Type { major, arg, indef })
    }

    pub fn read_uint(&mut self) -> Result<u64, Error> {
        let t = self.read_type()?;
        if t.major == 0 && !t.indef {
            Ok(t.arg)
        } else {
            Err(Error::TypeMismatch)
        }
    }

    pub fn read_int(&mut self) -> Result<i64, Error> {
        let t = self.read_type()?;
        match (t.major, t.indef) {
            (0, false) if t.arg <= i64::MAX as u64 => Ok(t.arg as i64),
            (1, false) if t.arg <= i64::MAX as u64 => Ok(-1 - t.arg as i64),
            _ => Err(Error::TypeMismatch),
        }
    }

    pub fn read_bytes(&mut self) -> Result<&'a [u8], Error> {
        let t = self.read_type()?;
        if t.major != 2 {
            return Err(Error::TypeMismatch);
        }
        if t.indef {
            return Err(Error::IndefiniteString);
        }
        let n = usize::try_from(t.arg).map_err(|_| Error::Eof)?;
        self.take(n)
    }

    pub fn read_text(&mut self) -> Result<&'a str, Error> {
        let b = self.read_bytes_major3()?;
        core::str::from_utf8(b).map_err(|_| Error::Invalid)
    }

    fn read_bytes_major3(&mut self) -> Result<&'a [u8], Error> {
        let t = self.read_type()?;
        if t.major != 3 {
            return Err(Error::TypeMismatch);
        }
        if t.indef {
            return Err(Error::IndefiniteString);
        }
        let n = usize::try_from(t.arg).map_err(|_| Error::Eof)?;
        self.take(n)
    }

    pub fn read_bool(&mut self) -> Result<bool, Error> {
        let t = self.read_type()?;
        match (t.major, t.arg) {
            (7, 20) => Ok(false),
            (7, 21) => Ok(true),
            _ => Err(Error::TypeMismatch),
        }
    }

    pub fn read_null(&mut self) -> Result<(), Error> {
        let t = self.read_type()?;
        if t.major == 7 && t.arg == 22 {
            Ok(())
        } else {
            Err(Error::TypeMismatch)
        }
    }

    /// Read the length prefix of an array. The caller then reads `n` items
    /// (or wants `Indef` and loops until [`Reader::is_break`]).
    pub fn read_array_len(&mut self) -> Result<Len, Error> {
        let t = self.read_type()?;
        if t.major != 4 {
            return Err(Error::TypeMismatch);
        }
        if t.indef {
            Ok(Len::Indef)
        } else {
            Ok(Len::Def(usize::try_from(t.arg).map_err(|_| Error::Eof)?))
        }
    }

    pub fn read_map_len(&mut self) -> Result<Len, Error> {
        let t = self.read_type()?;
        if t.major != 5 {
            return Err(Error::TypeMismatch);
        }
        if t.indef {
            Ok(Len::Indef)
        } else {
            Ok(Len::Def(usize::try_from(t.arg).map_err(|_| Error::Eof)?))
        }
    }

    /// Skip one complete item (including nested containers and tags).
    pub fn skip(&mut self) -> Result<(), Error> {
        self.skip_depth(0)
    }

    fn skip_depth(&mut self, depth: u8) -> Result<(), Error> {
        if depth > MAX_DEPTH {
            return Err(Error::Depth);
        }
        let t = self.read_type()?;
        match t.major {
            0 | 1 => Ok(()),
            2 | 3 => {
                if t.indef {
                    loop {
                        if self.is_break() {
                            self.pos += 1;
                            return Ok(());
                        }
                        let chunk = self.read_type()?;
                        if chunk.major != t.major || chunk.indef {
                            return Err(Error::Invalid);
                        }
                        let n = usize::try_from(chunk.arg).map_err(|_| Error::Eof)?;
                        self.take(n)?;
                    }
                } else {
                    let n = usize::try_from(t.arg).map_err(|_| Error::Eof)?;
                    self.take(n)?;
                    Ok(())
                }
            }
            4 => {
                if t.indef {
                    loop {
                        if self.is_break() {
                            self.pos += 1;
                            return Ok(());
                        }
                        self.skip_depth(depth + 1)?;
                    }
                } else {
                    let n = usize::try_from(t.arg).map_err(|_| Error::Eof)?;
                    for _ in 0..n {
                        self.skip_depth(depth + 1)?;
                    }
                    Ok(())
                }
            }
            5 => {
                if t.indef {
                    loop {
                        if self.is_break() {
                            self.pos += 1;
                            return Ok(());
                        }
                        self.skip_depth(depth + 1)?; // key
                        self.skip_depth(depth + 1)?; // value
                    }
                } else {
                    let n = usize::try_from(t.arg).map_err(|_| Error::Eof)?;
                    for _ in 0..n {
                        self.skip_depth(depth + 1)?;
                        self.skip_depth(depth + 1)?;
                    }
                    Ok(())
                }
            }
            6 => {
                // Tag: skip the tagged item.
                self.skip_depth(depth + 1)
            }
            7 => {
                if t.indef {
                    Err(Error::Invalid)
                } else {
                    Ok(())
                }
            }
            _ => Err(Error::Invalid),
        }
    }

    /// Ensure the whole input was consumed.
    pub fn finish(&self) -> Result<(), Error> {
        if self.pos == self.data.len() {
            Ok(())
        } else {
            Err(Error::Trailing)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ints_roundtrip() {
        let mut buf = [0u8; 64];
        let mut w = Writer::new(&mut buf);
        w.uint(0).unwrap();
        w.uint(23).unwrap();
        w.uint(24).unwrap();
        w.uint(256).unwrap();
        w.uint(65536).unwrap();
        w.int(-1).unwrap();
        w.int(-24).unwrap();
        w.int(-1000).unwrap();
        w.int(i64::MIN).unwrap();
        let enc = w.finish();

        let mut r = Reader::new(enc);
        assert_eq!(r.read_uint().unwrap(), 0);
        assert_eq!(r.read_uint().unwrap(), 23);
        assert_eq!(r.read_uint().unwrap(), 24);
        assert_eq!(r.read_uint().unwrap(), 256);
        assert_eq!(r.read_uint().unwrap(), 65536);
        assert_eq!(r.read_int().unwrap(), -1);
        assert_eq!(r.read_int().unwrap(), -24);
        assert_eq!(r.read_int().unwrap(), -1000);
        assert_eq!(r.read_int().unwrap(), i64::MIN);
        r.finish().unwrap();
    }

    #[test]
    fn strings_and_containers() {
        let mut buf = [0u8; 128];
        let mut w = Writer::new(&mut buf);
        w.map(2).unwrap();
        w.uint(1).unwrap();
        w.bytes(&[1, 2, 3]).unwrap();
        w.text("hello").unwrap();
        w.array(2).unwrap();
        w.bool(true).unwrap();
        w.null().unwrap();
        let enc = w.finish();

        let mut r = Reader::new(enc);
        assert_eq!(r.read_map_len().unwrap(), Len::Def(2));
        assert_eq!(r.read_uint().unwrap(), 1);
        assert_eq!(r.read_bytes().unwrap(), &[1, 2, 3]);
        assert_eq!(r.read_text().unwrap(), "hello");
        assert_eq!(r.read_array_len().unwrap(), Len::Def(2));
        assert!(r.read_bool().unwrap());
        r.read_null().unwrap();
        r.finish().unwrap();
    }

    #[test]
    fn skip_unknown_nested_item() {
        // {"a": [1, {"b": h'0102'}, true], 5: 6}
        let data = [
            0xa2, 0x61, b'a', 0x83, 0x01, 0xa1, 0x61, b'b', 0x42, 0x01, 0x02, 0xf5, 0x05, 0x06,
        ];
        let mut r = Reader::new(&data);
        assert_eq!(r.read_map_len().unwrap(), Len::Def(2));
        r.skip().unwrap(); // key "a"
        r.skip().unwrap(); // nested array
        assert_eq!(r.read_uint().unwrap(), 5);
        assert_eq!(r.read_uint().unwrap(), 6);
        r.finish().unwrap();
    }

    #[test]
    fn indefinite_map_and_array() {
        // {_ 1: [_ 2, 3], 4: 5}
        let data = [0xbf, 0x01, 0x9f, 0x02, 0x03, 0xff, 0x04, 0x05, 0xff];
        let mut r = Reader::new(&data);
        assert_eq!(r.read_map_len().unwrap(), Len::Indef);
        assert_eq!(r.read_uint().unwrap(), 1);
        assert_eq!(r.read_array_len().unwrap(), Len::Indef);
        assert_eq!(r.read_uint().unwrap(), 2);
        assert_eq!(r.read_uint().unwrap(), 3);
        r.read_break().unwrap();
        assert_eq!(r.read_uint().unwrap(), 4);
        assert_eq!(r.read_uint().unwrap(), 5);
        r.read_break().unwrap();
        r.finish().unwrap();
    }

    #[test]
    fn rejects_bad_utf8_and_depth() {
        let bad = [0x62, 0xff, 0xfe];
        assert_eq!(Reader::new(&bad).read_text(), Err(Error::Invalid));

        let mut deep = [0x81u8; 16];
        deep[15] = 0;
        let mut r = Reader::new(&deep);
        assert_eq!(r.skip(), Err(Error::Depth));
    }

    #[test]
    fn writer_overflow() {
        let mut buf = [0u8; 2];
        let mut w = Writer::new(&mut buf);
        assert_eq!(w.bytes(&[1, 2, 3]), Err(Error::BufferFull));
    }

    #[test]
    fn randomized_scalar_sequences_roundtrip() {
        use alloc::string::String;
        use alloc::vec::Vec;

        enum Model {
            Uint(u64),
            Int(i64),
            Bytes(Vec<u8>),
            Text(String),
            Bool(bool),
            Null,
        }

        let mut rng = 0x0BAD_F00D_CAFE_BEEFu64;
        let next = |rng: &mut u64| -> u32 {
            *rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (*rng >> 33) as u32
        };
        for _ in 0..128 {
            let n = 1 + (next(&mut rng) % 12) as usize;
            let mut buf = [0u8; 1024];
            let mut w = Writer::new(&mut buf);
            let mut model: Vec<Model> = Vec::new();
            for _ in 0..n {
                match next(&mut rng) % 6 {
                    0 => {
                        let v = ((next(&mut rng) as u64) << 16) | next(&mut rng) as u64;
                        w.uint(v).unwrap();
                        model.push(Model::Uint(v));
                    }
                    1 => {
                        let v = -((next(&mut rng) % 1_000_000) as i64) - 1;
                        w.int(v).unwrap();
                        model.push(Model::Int(v));
                    }
                    2 => {
                        let len = (next(&mut rng) % 24) as usize;
                        let bytes: Vec<u8> = (0..len).map(|_| next(&mut rng) as u8).collect();
                        w.bytes(&bytes).unwrap();
                        model.push(Model::Bytes(bytes));
                    }
                    3 => {
                        let len = (next(&mut rng) % 24) as usize;
                        let text: String = (0..len)
                            .map(|_| (b'a' + (next(&mut rng) % 26) as u8) as char)
                            .collect();
                        w.text(&text).unwrap();
                        model.push(Model::Text(text));
                    }
                    4 => {
                        let b = next(&mut rng) & 1 != 0;
                        w.bool(b).unwrap();
                        model.push(Model::Bool(b));
                    }
                    _ => {
                        w.null().unwrap();
                        model.push(Model::Null);
                    }
                }
            }
            let enc = w.finish();
            let mut r = Reader::new(enc);
            for expected in &model {
                match expected {
                    Model::Uint(v) => assert_eq!(r.read_uint().unwrap(), *v),
                    Model::Int(v) => assert_eq!(r.read_int().unwrap(), *v),
                    Model::Bytes(b) => assert_eq!(r.read_bytes().unwrap(), &b[..]),
                    Model::Text(t) => assert_eq!(r.read_text().unwrap(), t.as_str()),
                    Model::Bool(b) => assert_eq!(r.read_bool().unwrap(), *b),
                    Model::Null => r.read_null().unwrap(),
                }
            }
            r.finish().unwrap();
        }
    }
}
