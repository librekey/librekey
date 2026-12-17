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
        *rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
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
