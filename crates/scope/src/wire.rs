//! One description of a message, two ways to write it: Protobuf for collectors,
//! JSON for files. Each field carries its number for one and its name for the other.

pub type Message = Vec<(u32, &'static str, Field)>;

#[derive(Clone, Debug)]
pub enum Field {
    /// int32, uint32 and enums, which JSON writes as numbers.
    Int(i64),
    /// int64 and uint64, which JSON writes as text, since its numbers are too coarse.
    Long(i64),
    Fixed(u64),
    Real(f64),
    Yes(bool),
    Text(String),
    /// Trace and span ids: raw bytes, or hexadecimal in JSON.
    Id(Vec<u8>),
    One(Message),
    Many(Vec<Message>),
    Texts(Vec<String>),
    Ints(Vec<i64>),
    Longs(Vec<i64>),
    Fixeds(Vec<u64>),
    Reals(Vec<f64>),
}
use Field::*;

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}
fn chunk(out: &mut Vec<u8>, number: u32, bytes: &[u8]) {
    varint(out, (number << 3 | 2) as u64);
    varint(out, bytes.len() as u64);
    out.extend(bytes);
}

pub fn protobuf(m: &Message) -> Vec<u8> {
    let mut out = Vec::new();
    for (number, _, field) in m {
        let n = *number;
        let mut packed = Vec::new();
        match field {
            Int(v) | Long(v) => {
                varint(&mut out, (n << 3) as u64);
                varint(&mut out, *v as u64);
            }
            Yes(v) => {
                varint(&mut out, (n << 3) as u64);
                out.push(*v as u8);
            }
            Fixed(v) => {
                varint(&mut out, (n << 3 | 1) as u64);
                out.extend(v.to_le_bytes());
            }
            Real(v) => {
                varint(&mut out, (n << 3 | 1) as u64);
                out.extend(v.to_le_bytes());
            }
            Text(v) => chunk(&mut out, n, v.as_bytes()),
            Id(v) => chunk(&mut out, n, v),
            One(v) => chunk(&mut out, n, &protobuf(v)),
            Many(v) => {
                for m in v {
                    chunk(&mut out, n, &protobuf(m));
                }
            }
            Texts(v) => {
                for t in v {
                    chunk(&mut out, n, t.as_bytes());
                }
            }
            Ints(v) | Longs(v) => {
                v.iter().for_each(|x| varint(&mut packed, *x as u64));
                chunk(&mut out, n, &packed);
            }
            Fixeds(v) => {
                v.iter().for_each(|x| packed.extend(x.to_le_bytes()));
                chunk(&mut out, n, &packed);
            }
            Reals(v) => {
                v.iter().for_each(|x| packed.extend(x.to_le_bytes()));
                chunk(&mut out, n, &packed);
            }
        }
    }
    out
}

pub fn quote(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 32 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn real(v: f64) -> String {
    if v.is_nan() {
        "\"NaN\"".into()
    } else if v.is_infinite() {
        if v > 0.0 {
            "\"Infinity\"".into()
        } else {
            "\"-Infinity\"".into()
        }
    } else {
        format!("{v:?}")
    }
}

fn list<T>(out: &mut String, items: &[T], mut each: impl FnMut(&mut String, &T)) {
    out.push('[');
    for (i, v) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        each(out, v);
    }
    out.push(']');
}

pub fn json(m: &Message) -> String {
    let mut out = String::new();
    write(&mut out, m);
    out
}

fn write(out: &mut String, m: &Message) {
    out.push('{');
    for (i, (_, name, field)) in m.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!("\"{name}\":"));
        match field {
            Int(v) => out.push_str(&v.to_string()),
            Long(v) => out.push_str(&format!("\"{v}\"")),
            Fixed(v) => out.push_str(&format!("\"{v}\"")),
            Real(v) => out.push_str(&real(*v)),
            Yes(v) => out.push_str(&v.to_string()),
            Text(v) => quote(out, v),
            Id(v) => {
                out.push('"');
                v.iter().for_each(|b| out.push_str(&format!("{b:02x}")));
                out.push('"');
            }
            One(v) => write(out, v),
            Many(v) => list(out, v, write),
            Texts(v) => list(out, v, |o, t| quote(o, t)),
            Ints(v) => list(out, v, |o, x| o.push_str(&x.to_string())),
            Longs(v) => list(out, v, |o, x| o.push_str(&format!("\"{x}\""))),
            Fixeds(v) => list(out, v, |o, x| o.push_str(&format!("\"{x}\""))),
            Reals(v) => list(out, v, |o, x| o.push_str(&real(*x))),
        }
    }
    out.push('}');
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_forms_match_the_protobuf_manual() {
        // The manual's own example: field 1 holding 150 is 08 96 01.
        assert_eq!(protobuf(&vec![(1, "a", Int(150))]), [0x08, 0x96, 0x01]);
        assert_eq!(protobuf(&vec![(2, "b", Text("testing".into()))]), b"\x12\x07testing");
        assert_eq!(
            protobuf(&vec![(6, "f", Ints(vec![3, 270, 86942]))]),
            [0x32, 6, 3, 0x8e, 2, 0x9e, 0xa7, 5]
        );
        assert_eq!(protobuf(&vec![(1, "n", Long(-1))]).len(), 11);
        let m = vec![
            (1, "id", Id(vec![0xab, 1])),
            (2, "big", Long(1 << 60)),
            (3, "t", Text("a\"\n".into())),
            (4, "x", Real(0.5)),
        ];
        assert_eq!(json(&m), r#"{"id":"ab01","big":"1152921504606846976","t":"a\"\n","x":0.5}"#);
    }
}
