//! Field schemas for fixed-record tables, as read from the code that uses them.
//!
//! A schema is `schemas/<table>.tsv` with columns `offset`, `type`, `name`, `evidence`, one row
//! per field. Offsets are hex (`0x1c`), within the record, as the game's code reads them.
//! Bytes no row claims are unknown, and are never interpreted.
//!
//! Types:
//!
//! | Type | Meaning | Checked against every record |
//! | --- | --- | --- |
//! | `u8` `i8` `u16` `i16` `u32` `i32` | integers | aligned to their width |
//! | `f32` | a float | finite |
//! | `f32:inf` | a float the game lets be infinite | not NaN |
//! | `bool8` `bool32` | a flag | 0 or 1 |
//! | `text:N` | a NUL-terminated string in an N-byte buffer | NUL within N, printable before it |
//! | `id` | the record's own `i32` key | unique within the table |
//! | `id:0` | the same, where 0 marks an empty record whose other fields go unchecked | unique, or 0 |
//! | `slot:0` | the same, where 0 marks an empty slot (the first record is then always empty) | 0 or the position |
//! | `slot` | the record's position as an `i32`, or -1 for an empty slot | equals the position; an empty slot's other fields are garbage and go unchecked |
//! | `ref:TABLE` | an `i32` naming a record of TABLE by its `id` or `slot`, or by position if TABLE has neither | -1 or a record that exists |
//! | `ref:TABLE:0` | the same, where 0 also means none | -1, 0 or a record that exists |
//! | `pad:N` | N bytes (1 to 3) that no code reads, left after a narrower field to align the next (`notes/databases.md` 4) | that they end on a word or at the record's end; never their values, which may be stack residue |
//!
//! Per-record checks live here; `id` uniqueness and `ref` resolution span tables and are done by
//! the caller.

use crate::Record;

/// No schema describes more fields than this; `dbobjects` records are 1,948 bytes.
pub const FIELD_COUNT_MAX: u32 = 1024;
/// Text buffers are at most this long.
pub const TEXT_BYTES_MAX: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind<'a> {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    F32,
    Bool8,
    Bool32,
    Text(u32),
    F32Infinite,
    /// The record's unique key; with `true`, 0 marks an empty record instead.
    Id(bool),
    /// Whether 0, rather than -1, marks an empty slot.
    Slot(bool),
    /// The target table, and whether 0 also means none (as well as -1).
    Ref(&'a str, bool),
    /// This many bytes of alignment padding, which nothing reads.
    Padding(u32),
}

impl<'a> Kind<'a> {
    pub fn parse(text: &'a str) -> Option<Kind<'a>> {
        assert!(!text.contains('\t'));
        let kind = match text {
            "u8" => Kind::U8,
            "i8" => Kind::I8,
            "u16" => Kind::U16,
            "i16" => Kind::I16,
            "u32" => Kind::U32,
            "i32" => Kind::I32,
            "f32" => Kind::F32,
            "bool8" => Kind::Bool8,
            "bool32" => Kind::Bool32,
            "id" => Kind::Id(false),
            "id:0" => Kind::Id(true),
            "slot" => Kind::Slot(false),
            "slot:0" => Kind::Slot(true),
            "f32:inf" => Kind::F32Infinite,
            _ => {
                if let Some(target) = text.strip_prefix("ref:") {
                    let (table, zero_is_none) = match target.strip_suffix(":0") {
                        Some(table) => (table, true),
                        None => (target, false),
                    };
                    let valid = !table.is_empty()
                        && table.bytes().all(|b| {
                            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'_'
                        });
                    return valid.then_some(Kind::Ref(table, zero_is_none));
                }
                if let Some(count) = text.strip_prefix("pad:") {
                    let bytes: u32 = count.parse().ok()?;
                    return (1..=3).contains(&bytes).then_some(Kind::Padding(bytes));
                }
                let bytes: u32 = text.strip_prefix("text:")?.parse().ok()?;
                if bytes == 0 || bytes > TEXT_BYTES_MAX {
                    return None;
                }
                assert!(bytes <= TEXT_BYTES_MAX);
                Kind::Text(bytes)
            }
        };
        assert!(kind.width_bytes() > 0);
        assert!(!matches!(kind, Kind::Ref(..)), "references return above");
        assert!(!matches!(kind, Kind::Padding(_)), "padding returns above");
        Some(kind)
    }

    pub fn width_bytes(&self) -> u32 {
        let width = match self {
            Kind::U8 | Kind::I8 | Kind::Bool8 => 1,
            Kind::U16 | Kind::I16 => 2,
            Kind::U32 | Kind::I32 | Kind::F32 | Kind::F32Infinite | Kind::Bool32 => 4,
            Kind::Id(_) | Kind::Slot(_) | Kind::Ref(..) => 4,
            Kind::Text(bytes) | Kind::Padding(bytes) => *bytes,
        };
        assert!(width > 0 && width <= TEXT_BYTES_MAX);
        assert!(matches!(self, Kind::Text(_) | Kind::Padding(_)) || width.is_power_of_two());
        width
    }

    /// Text can start anywhere; numbers are aligned to their width, as MSVC lays them out.
    pub fn alignment_bytes(&self) -> u32 {
        let alignment = match self {
            Kind::Text(_) | Kind::Padding(_) => 1,
            other => other.width_bytes(),
        };
        assert!(alignment.is_power_of_two());
        assert!(alignment <= 4, "MSVC aligns these types to at most four bytes");
        alignment
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field<'a> {
    pub offset: u32,
    pub kind: Kind<'a>,
    pub name: &'a str,
    pub evidence: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemaError {
    Columns,
    Offset,
    Kind,
    Name,
    NoEvidence,
    Misaligned,
    PastRecordEnd,
    Overlaps,
    /// Padding that stops short of a word boundary and of the record's end.
    PaddingShort,
}

/// One schema row: `offset`, `type`, `name`, `evidence`.
pub fn parse_row(row: &str) -> Result<Field<'_>, SchemaError> {
    assert!(!row.contains('\n'));
    let mut columns = row.split('\t');
    let (Some(offset), Some(kind), Some(name), Some(evidence), None) =
        (columns.next(), columns.next(), columns.next(), columns.next(), columns.next())
    else {
        return Err(SchemaError::Columns);
    };
    let offset = offset.strip_prefix("0x").ok_or(SchemaError::Offset)?;
    let offset = u32::from_str_radix(offset, 16).map_err(|_| SchemaError::Offset)?;
    let kind = Kind::parse(kind).ok_or(SchemaError::Kind)?;
    let identifier =
        name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if name.is_empty() || !identifier || !name.as_bytes()[0].is_ascii_lowercase() {
        return Err(SchemaError::Name);
    }
    if evidence.trim().is_empty() {
        return Err(SchemaError::NoEvidence);
    }
    if offset % kind.alignment_bytes() != 0 {
        return Err(SchemaError::Misaligned);
    }
    assert!(!name.is_empty());
    assert!(!evidence.contains('\t'), "split on tabs");
    assert_eq!(offset % kind.alignment_bytes(), 0);
    Ok(Field { offset, kind, name, evidence })
}

/// Checks fields given in order: inside the record and not overlapping.
pub fn check_layout(fields: &[Field<'_>], record_bytes: u32) -> Result<(), SchemaError> {
    assert!(record_bytes > 0);
    let mut end: u32 = 0;
    for field in fields {
        if field.offset < end {
            return Err(SchemaError::Overlaps);
        }
        end =
            field.offset.checked_add(field.kind.width_bytes()).ok_or(SchemaError::PastRecordEnd)?;
        if end > record_bytes {
            return Err(SchemaError::PastRecordEnd);
        }
        // Padding fills up to the next aligned field, so it ends on a word (or the record).
        if matches!(field.kind, Kind::Padding(_)) && end % 4 != 0 && end != record_bytes {
            return Err(SchemaError::PaddingShort);
        }
    }
    assert!(end <= record_bytes);
    assert!(fields.windows(2).all(|w| w[0].offset < w[1].offset), "sorted, as checked above");
    Ok(())
}

/// A field's value in one record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    Integer(i64),
    Float(f32),
    Text(&'a [u8]),
    /// Padding's bytes, whatever they hold.
    Bytes(&'a [u8]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    NotFinite,
    NotBoolean,
    Unterminated,
    Unprintable,
}

/// Reads `field` from `record` and checks what can be checked within one record.
pub fn read<'r>(record: &Record<'r>, field: &Field<'_>) -> Result<Value<'r>, Problem> {
    let at = crate::index(field.offset);
    let width = crate::index(field.kind.width_bytes());
    let bytes = record.bytes.get(at..at + width).expect("check_layout bounds every field");
    assert_eq!(bytes.len(), width);
    let word = |b: &[u8]| -> [u8; 4] { [b[0], b[1], b[2], b[3]] };
    let value = match field.kind {
        Kind::U8 => Value::Integer(i64::from(bytes[0])),
        Kind::I8 => Value::Integer(i64::from(i8::from_le_bytes([bytes[0]]))),
        Kind::U16 => Value::Integer(i64::from(u16::from_le_bytes([bytes[0], bytes[1]]))),
        Kind::I16 => Value::Integer(i64::from(i16::from_le_bytes([bytes[0], bytes[1]]))),
        Kind::U32 => Value::Integer(i64::from(u32::from_le_bytes(word(bytes)))),
        Kind::I32 | Kind::Id(_) | Kind::Slot(_) | Kind::Ref(..) => {
            Value::Integer(i64::from(i32::from_le_bytes(word(bytes))))
        }
        Kind::F32 => {
            let float = f32::from_le_bytes(word(bytes));
            if !float.is_finite() {
                return Err(Problem::NotFinite);
            }
            Value::Float(float)
        }
        Kind::F32Infinite => {
            let float = f32::from_le_bytes(word(bytes));
            if float.is_nan() {
                return Err(Problem::NotFinite);
            }
            assert!(!float.is_nan());
            Value::Float(float)
        }
        Kind::Bool8 | Kind::Bool32 => {
            assert!(width == 1 || width == 4);
            let flag =
                if width == 1 { u32::from(bytes[0]) } else { u32::from_le_bytes(word(bytes)) };
            if flag > 1 {
                return Err(Problem::NotBoolean);
            }
            Value::Integer(i64::from(flag))
        }
        Kind::Text(_) => {
            let length = bytes.iter().position(|b| *b == 0).ok_or(Problem::Unterminated)?;
            let text = &bytes[..length];
            if text.iter().any(|b| *b < 0x20 && *b != b'\t') {
                return Err(Problem::Unprintable);
            }
            Value::Text(text)
        }
        Kind::Padding(_) => Value::Bytes(bytes),
    };
    assert!(!matches!(value, Value::Float(f) if f.is_nan()));
    assert!(
        field.kind == Kind::F32Infinite || !matches!(value, Value::Float(f) if f.is_infinite())
    );
    assert!(!matches!(value, Value::Text(t) if t.len() >= width), "text ends at its NUL");
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rows_and_checks_layouts() {
        let name = parse_row("0x0\ttext:100\tname\tlogged by FUN_1").unwrap();
        let weapon = parse_row("0x64\tref:dbweapontohit\tweapon\tindexes the table").unwrap();
        assert_eq!(weapon.kind, Kind::Ref("dbweapontohit", false));
        assert_eq!(Kind::parse("ref:dbobjects:0"), Some(Kind::Ref("dbobjects", true)));
        assert_eq!(Kind::parse("ref:dbobjects:1"), None);
        assert_eq!(check_layout(&[name, weapon], 104), Ok(()));
        assert_eq!(check_layout(&[name, weapon], 100), Err(SchemaError::PastRecordEnd));
        assert_eq!(check_layout(&[weapon, name], 104), Err(SchemaError::Overlaps));
        assert_eq!(parse_row("0x2\ti32\tx\twhy"), Err(SchemaError::Misaligned));
        assert_eq!(parse_row("0x0\ti32\tBad\twhy"), Err(SchemaError::Name));
        assert_eq!(parse_row("0x0\ti32\tx\t "), Err(SchemaError::NoEvidence));
        assert_eq!(parse_row("0x0\tstring\tx\twhy"), Err(SchemaError::Kind));
    }

    /// Padding takes one to three bytes and must run to a word boundary or the record's end;
    /// its bytes are returned as they are, residue included.
    #[test]
    fn padding_runs_to_a_word() {
        let flag = parse_row("0x0\tbool8\tflag\twhy").unwrap();
        let padding = parse_row("0x1\tpad:3\tpadding_0x1\twhy").unwrap();
        assert_eq!(padding.kind, Kind::Padding(3));
        assert_eq!(Kind::parse("pad:0"), None);
        assert_eq!(Kind::parse("pad:4"), None);
        assert_eq!(check_layout(&[flag, padding], 8), Ok(()));
        let short = parse_row("0x1\tpad:2\tpadding_0x1\twhy").unwrap();
        assert_eq!(check_layout(&[flag, short], 8), Err(SchemaError::PaddingShort));
        assert_eq!(check_layout(&[flag, short], 3), Ok(()), "the record's end");
        let bytes = [1, 0xe8, 0x77, 0];
        let record = Record { bytes: &bytes };
        assert_eq!(read(&record, &padding), Ok(Value::Bytes(&[0xe8, 0x77, 0])));
    }

    #[test]
    fn infinite_floats_and_slots() {
        let bytes = [0, 0, 0x80, 0x7f, 0xff, 0xff, 0xc0, 0x7f];
        let record = Record { bytes: &bytes };
        let tile = parse_row("0x0\tf32:inf\ttile_percent\twhy").unwrap();
        assert_eq!(read(&record, &tile), Ok(Value::Float(f32::INFINITY)));
        let nan = parse_row("0x4\tf32:inf\tnan\twhy").unwrap();
        assert_eq!(read(&record, &nan), Err(Problem::NotFinite));
        assert_eq!(parse_row("0x0\tslot\tid\twhy").unwrap().kind, Kind::Slot(false));
        assert_eq!(parse_row("0x0\tslot:0\tid\twhy").unwrap().kind, Kind::Slot(true));
    }

    #[test]
    fn reads_and_checks_values() {
        let bytes = [b'h', b'i', 0, 0, 2, 0, 0, 0, 0, 0, 0x80, 0x7f];
        let record = Record { bytes: &bytes };
        let text = parse_row("0x0\ttext:4\tname\twhy").unwrap();
        assert_eq!(read(&record, &text), Ok(Value::Text(b"hi")));
        let flag = parse_row("0x4\tbool32\tflag\twhy").unwrap();
        assert_eq!(read(&record, &flag), Err(Problem::NotBoolean));
        let float = parse_row("0x8\tf32\tspeed\twhy").unwrap();
        assert_eq!(read(&record, &float), Err(Problem::NotFinite));
    }
}
