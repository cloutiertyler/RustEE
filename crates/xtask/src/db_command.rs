//! `cargo db`: the game databases, read through the schemas in `schemas/`.
//!
//! - `cargo db check [TABLE...]` checks every schema (or those named) against the user's extracted databases
//!   (`game/data/db`, made by `cargo ssa extract`): layouts, every value of every record, `id`
//!   uniqueness and `ref` resolution. It also prints how much of each table is described.
//! - Variable tables are framed into kinds of piece, each named `TABLE.KIND` like a table
//!   (`dbtechtree.tech`), with its own schema when its pieces are all one size.
//! - `cargo db show TABLE [FIRST [COUNT]]` prints records: described fields by name, and every
//!   nonzero undescribed word as `+0xNN`, so a reading can be tested against the data.
//! - `cargo db columns TABLE` summarizes every undescribed word across all records: distinct
//!   values, range, and whether it looks like a float, a flag or text. Then every undescribed
//!   byte inside a word a field partly covers, the room beside a narrower field. The reading
//!   worklist.

use db::schema::{self, Field, Kind, Value};
use std::{collections::BTreeMap, collections::BTreeSet, fs, path::Path};

pub(crate) const SCHEMAS: &str = "crates/db/schemas";
const DATA: &str = "game/data/db";
const USAGE: &str = "usage: cargo db check [TABLE...] | cargo db generate [--check] | cargo db show TABLE [FIRST [COUNT]] | cargo db columns TABLE";

pub fn run(arguments: &[String]) -> Result<Vec<String>, String> {
    assert!(arguments.iter().all(|a| !a.contains('\0')));
    let root = Path::new(".");
    let number = |position: usize, default: u32| -> Result<u32, String> {
        arguments.get(position).map_or(Ok(default), |t| t.parse().map_err(|_| USAGE.to_owned()))
    };
    match arguments {
        [command, rest @ ..] if command == "generate" => crate::db_generate::run(rest),
        [command, only @ ..] if command == "check" => check(root, only),
        [command, table, ..] if command == "show" && arguments.len() <= 4 => {
            show(root, table, number(2, 0)?, number(3, 5)?)
        }
        [command, table] if command == "columns" => columns(root, table),
        _ => Err(USAGE.to_owned()),
    }
}

/// A table's records and its schema text, both owned so fields can borrow from them. A fixed
/// table is named by its file (`dbobjects`); a kind of piece in a variable table by file and
/// kind (`dbtechtree.tech`). `record_bytes` is `None` when the records differ in size.
struct Loaded {
    records: Vec<Vec<u8>>,
    record_bytes: Option<u32>,
    schema: String,
}

fn load(root: &Path, key: &str) -> Result<Loaded, String> {
    let (table, kind) = key.split_once('.').map_or((key, None), |(t, k)| (t, Some(k)));
    let file = format!("{table}.dat");
    let path = root.join(DATA).join(&file);
    let bytes = fs::read(&path)
        .map_err(|e| format!("{}: {e} (run `cargo ssa extract`)", path.display()))?;
    let kinds = db::variable::kinds(&file);
    let records: Vec<Vec<u8>> = match (db::record_bytes(&file), kind) {
        (Some(size), None) => {
            let parsed = db::Table::parse(&bytes, size).map_err(|e| format!("{key}: {e:?}"))?;
            (0..parsed.count()).filter_map(|p| Some(parsed.record(p)?.bytes.to_vec())).collect()
        }
        (None, Some(kind)) if kinds.contains(&kind) => {
            let mut records = Vec::new();
            db::variable::frame(&file, &bytes, &mut |piece| {
                if piece.kind == kind {
                    records.push(piece.record.bytes.to_vec());
                }
            })
            .map_err(|e| format!("{key}: {e:?}"))?;
            records
        }
        _ => {
            return Err(format!("{key}: not a fixed table, nor TABLE.KIND with KIND in {kinds:?}"));
        }
    };
    assert!(kind.is_none_or(|kind| kinds.contains(&kind)), "only a known kind is loaded");
    let first = records.first().map(Vec::len);
    let uniform = first.filter(|f| *f > 0 && records.iter().all(|r| r.len() == *f));
    let record_bytes = uniform.map(|f| u32::try_from(f).expect("files are bounded"));
    let schema =
        fs::read_to_string(root.join(SCHEMAS).join(format!("{key}.tsv"))).unwrap_or_default();
    assert!(record_bytes.is_none_or(|size| size % 4 == 0));
    assert!(record_bytes.is_none() || !records.is_empty());
    Ok(Loaded { records, record_bytes, schema })
}

pub(crate) fn fields<'a>(
    table: &str,
    schema: &'a str,
    record_bytes: Option<u32>,
) -> Result<Vec<Field<'a>>, String> {
    let mut fields = Vec::new();
    for (number, row) in schema.lines().enumerate().skip(1) {
        if row.trim().is_empty() {
            continue;
        }
        let field =
            schema::parse_row(row).map_err(|e| format!("{table}.tsv:{}: {e:?}", number + 1))?;
        fields.push(field);
    }
    if fields.len() > schema::FIELD_COUNT_MAX as usize {
        return Err(format!("{table}: too many fields"));
    }
    let Some(record_bytes) = record_bytes else {
        if fields.is_empty() {
            return Ok(fields);
        }
        return Err(format!("{table}: records differ in size, so a schema cannot describe them"));
    };
    schema::check_layout(&fields, record_bytes).map_err(|e| format!("{table}.tsv: {e:?}"))?;
    let keys = fields.iter().filter(|f| matches!(f.kind, Kind::Id(_) | Kind::Slot(_))).count();
    if keys > 1 {
        return Err(format!("{table}.tsv: at most one id or slot field"));
    }
    assert!(keys <= 1);
    assert!(fields.windows(2).all(|w| w[0].offset < w[1].offset));
    Ok(fields)
}

pub(crate) fn schema_tables(root: &Path) -> Result<Vec<String>, String> {
    let mut tables = Vec::new();
    for entry in fs::read_dir(root.join(SCHEMAS)).map_err(|e| format!("{SCHEMAS}: {e}"))? {
        let name = entry.map_err(|e| e.to_string())?.file_name().to_string_lossy().into_owned();
        if let Some(table) = name.strip_suffix(".tsv") {
            tables.push(table.to_owned());
        }
    }
    tables.sort();
    assert!(tables.iter().all(|t| !t.is_empty()));
    assert!(tables.windows(2).all(|w| w[0] < w[1]), "file names are unique");
    Ok(tables)
}

/// Every table's `id` values (or positions, if it has none), for resolving `ref`s.
type Keys = BTreeMap<String, BTreeSet<i64>>;
/// A reference to resolve once every table's keys are known: where, field, target, value.
type Reference<'a> = (String, &'a str, &'a str, i64);

/// Checks every record of one table, collecting its references, and returns its keys: the
/// `id` values, the occupied positions of a `slot` table, or else every position. An empty
/// slot's other fields are garbage and are not checked.
fn check_records<'a>(
    table: &str,
    fields: &[Field<'a>],
    records: &[Vec<u8>],
    refs: &mut Vec<Reference<'a>>,
    problems: &mut Vec<String>,
) -> BTreeSet<i64> {
    let mut ids = BTreeSet::new();
    let slot = fields.iter().find(|f| matches!(f.kind, Kind::Slot(_)));
    let empty = match slot.map(|f| f.kind) {
        Some(Kind::Slot(true)) => 0,
        _ => -1,
    };
    // An `id:0` key marks empty records with 0; their other fields are garbage.
    let empty_id = fields.iter().find(|f| f.kind == Kind::Id(true));
    let count = u32::try_from(records.len()).expect("tables are bounded");
    for (position, bytes) in (0..count).zip(records) {
        let record = db::Record { bytes };
        let at = format!("{table}[{position}]");
        if let Some(key) = empty_id {
            if schema::read(&record, key) == Ok(Value::Integer(0)) {
                continue;
            }
        }
        if let Some(slot) = slot {
            match schema::read(&record, slot) {
                Ok(Value::Integer(value)) if value == empty => continue,
                Ok(Value::Integer(value)) if value == i64::from(position) => {
                    ids.insert(value);
                }
                other => problems
                    .push(format!("{at}.{}: {other:?} is not -1 or the position", slot.name)),
            }
        }
        for field in fields {
            match (schema::read(&record, field), field.kind) {
                (Err(problem), _) => problems.push(format!("{at}.{}: {problem:?}", field.name)),
                (Ok(Value::Integer(id)), Kind::Id(_)) if !ids.insert(id) => {
                    problems.push(format!("{at}.{}: duplicate id {id}", field.name));
                }
                // A reference that means "none" names no record and is not resolved.
                (Ok(Value::Integer(value)), Kind::Ref(target, zero_is_none))
                    if value != -1 && !(zero_is_none && value == 0) =>
                {
                    refs.push((at.clone(), field.name, target, value));
                }
                _ => {}
            }
        }
    }
    if !fields.iter().any(|f| matches!(f.kind, Kind::Id(_) | Kind::Slot(_))) {
        ids = (0..i64::from(count)).collect();
    }
    assert!(ids.len() <= records.len());
    assert!(slot.is_none() || ids.iter().all(|id| (0..i64::from(count)).contains(id)));
    ids
}

/// Checks the schemas named in `only`, or all of them. A `ref` must point into a checked table.
fn check(root: &Path, only: &[String]) -> Result<Vec<String>, String> {
    let mut tables = schema_tables(root)?;
    if let Some(missing) = only.iter().find(|t| !tables.contains(t)) {
        return Err(format!("no schema {SCHEMAS}/{missing}.tsv"));
    }
    if !only.is_empty() {
        tables.retain(|t| only.contains(t));
    }
    assert!(only.is_empty() || tables.len() == only.len());
    let loaded: Vec<(String, Loaded)> =
        tables.iter().map(|t| load(root, t).map(|l| (t.clone(), l))).collect::<Result<_, _>>()?;
    assert_eq!(loaded.len(), tables.len());
    assert!(loaded.iter().all(|(_, l)| !l.records.is_empty() || l.schema.is_empty()));
    let mut keys = Keys::new();
    let mut refs: Vec<Reference<'_>> = Vec::new();
    let mut problems: Vec<String> = Vec::new();
    let mut report = vec![String::from("table\tfields\tdescribed_bytes\trecord_bytes\trecords")];
    for (table, l) in &loaded {
        let fields = fields(table, &l.schema, l.record_bytes)?;
        let ids = check_records(table, &fields, &l.records, &mut refs, &mut problems);
        keys.insert(table.clone(), ids);
        let described: u32 = fields.iter().map(|f| f.kind.width_bytes()).sum();
        report.push(format!(
            "{table}\t{}\t{described}\t{}\t{}",
            fields.len(),
            l.record_bytes.unwrap_or(0),
            l.records.len()
        ));
    }
    for (at, name, target, value) in refs {
        match keys.get(target) {
            None => problems.push(format!("{at}.{name}: ref to {target}, which has no schema")),
            Some(ids) if !ids.contains(&value) => {
                problems.push(format!("{at}.{name}: {value} is not a record of {target}"));
            }
            Some(_) => {}
        }
    }
    if !problems.is_empty() {
        let shown: Vec<String> = problems.iter().take(40).cloned().collect();
        return Err(format!("{} problems:\n{}", problems.len(), shown.join("\n")));
    }
    assert!(problems.is_empty());
    assert_eq!(keys.len(), loaded.len());
    let (described, total) = coverage(&loaded)?;
    report.push(format!(
        "described {described} of {total} record bytes across {} tables",
        loaded.len()
    ));
    assert!(described <= total);
    Ok(report)
}

/// Described bytes over record bytes, summed over the tables with schemas.
fn coverage(loaded: &[(String, Loaded)]) -> Result<(u64, u64), String> {
    let (mut described, mut total) = (0u64, 0u64);
    for (table, l) in loaded {
        let fields = fields(table, &l.schema, l.record_bytes)?;
        described += fields.iter().map(|f| u64::from(f.kind.width_bytes())).sum::<u64>();
        total += u64::from(l.record_bytes.unwrap_or(0));
    }
    assert!(described <= total);
    assert!(loaded.is_empty() || total > 0);
    Ok((described, total))
}

fn display(value: Result<Value<'_>, schema::Problem>) -> String {
    let shown = match value {
        Ok(Value::Integer(v)) => v.to_string(),
        Ok(Value::Float(v)) => {
            // An `f32:inf` field may be infinite (`dbuiback`'s tile counts); none is NaN.
            assert!(!v.is_nan(), "schema::read rejects NaN");
            format!("{v}")
        }
        Ok(Value::Text(t)) => format!("{:?}", String::from_utf8_lossy(t)),
        Ok(Value::Bytes(b)) => b.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "),
        Err(problem) => format!("<{problem:?}>"),
    };
    assert!(!shown.is_empty());
    shown
}

/// Words no field covers, at aligned offsets.
fn undescribed_words(fields: &[Field<'_>], record_bytes: usize) -> Vec<u32> {
    let record_bytes = u32::try_from(record_bytes).expect("records are bounded");
    let covered = |offset: u32| {
        fields.iter().any(|f| f.offset < offset + 4 && offset < f.offset + f.kind.width_bytes())
    };
    let words: Vec<u32> = (0..record_bytes / 4).map(|w| w * 4).filter(|o| !covered(*o)).collect();
    assert!(words.len() <= (record_bytes / 4) as usize);
    assert!(words.iter().all(|w| w % 4 == 0));
    words
}

fn show(root: &Path, table: &str, first: u32, count: u32) -> Result<Vec<String>, String> {
    assert!(!table.is_empty());
    let l = load(root, table)?;
    let fields = fields(table, &l.schema, l.record_bytes)?;
    let size = l.record_bytes.map_or_else(|| String::from("varying"), |b| b.to_string());
    let mut lines = vec![format!("{table}: {} records of {size} bytes", l.records.len())];
    let total = u32::try_from(l.records.len()).expect("tables are bounded");
    for position in first..first.saturating_add(count).min(total) {
        let record = db::Record { bytes: &l.records[position as usize] };
        lines.push(format!("[{position}] {} bytes", record.bytes.len()));
        // String pieces (names, paths) are text of any length, not word-aligned structs: show
        // them as text rather than reading words from them.
        let printable = !record.bytes.is_empty()
            && record.bytes.iter().all(|b| b.is_ascii_graphic() || *b == b' ');
        if printable || record.bytes.len() % 4 != 0 {
            lines.push(format!("  text = {:?}", String::from_utf8_lossy(record.bytes)));
            if record.bytes.len() % 4 != 0 {
                assert!(!record.bytes.is_empty(), "an unaligned piece has bytes");
                continue;
            }
        }
        for field in &fields {
            lines.push(format!(
                "  0x{:x} {} = {}",
                field.offset,
                field.name,
                display(schema::read(&record, field))
            ));
        }
        for offset in undescribed_words(&fields, record.bytes.len()) {
            let Some(word) = record.u32_at(offset) else { continue };
            if word != 0 {
                let signed = i32::from_le_bytes(word.to_le_bytes());
                let float = f32::from_bits(word);
                lines.push(format!("  +0x{offset:x} = {signed} (f32 {float}, 0x{word:08x})"));
            }
        }
    }
    assert!(!lines.is_empty());
    Ok(lines)
}

fn columns(root: &Path, table: &str) -> Result<Vec<String>, String> {
    assert!(!table.is_empty());
    let l = load(root, table)?;
    let fields = fields(table, &l.schema, l.record_bytes)?;
    let Some(record_bytes) = l.record_bytes else {
        return Err(format!("{table}: records differ in size; use `cargo db show`"));
    };
    let mut lines = vec![String::from("offset\tdistinct\tzero\tmin_i32\tmax_i32\tlooks\tsamples")];
    let words_of = undescribed_words(&fields, record_bytes as usize);
    for offset in words_of.iter().copied() {
        let words: Vec<u32> =
            l.records.iter().filter_map(|r| db::Record { bytes: r }.u32_at(offset)).collect();
        let distinct: BTreeSet<u32> = words.iter().copied().collect();
        let signed: Vec<i32> = words.iter().map(|w| i32::from_le_bytes(w.to_le_bytes())).collect();
        let zero = words.iter().filter(|w| **w == 0).count();
        let samples: Vec<String> = distinct.iter().take(4).map(|w| format!("0x{w:x}")).collect();
        lines.push(format!(
            "0x{offset:x}\t{}\t{zero}\t{}\t{}\t{}\t{}",
            distinct.len(),
            signed.iter().min().copied().unwrap_or(0),
            signed.iter().max().copied().unwrap_or(0),
            looks(&words),
            samples.join(",")
        ));
    }
    let bytes_of = undescribed_bytes(&fields, record_bytes);
    for offset in bytes_of.iter().copied() {
        let at = offset as usize;
        let values: Vec<u8> = l.records.iter().filter_map(|r| r.get(at).copied()).collect();
        let distinct: BTreeSet<u8> = values.iter().copied().collect();
        let zero = values.iter().filter(|v| **v == 0).count();
        let samples: Vec<String> = distinct.iter().take(4).map(|v| format!("0x{v:x}")).collect();
        lines.push(format!(
            "0x{offset:x}\t{}\t{zero}\t{}\t{}\tbyte\t{}",
            distinct.len(),
            distinct.first().copied().unwrap_or(0),
            distinct.last().copied().unwrap_or(0),
            samples.join(",")
        ));
    }
    assert_eq!(lines.len(), words_of.len() + bytes_of.len() + 1);
    Ok(lines)
}

/// The bytes no field covers inside words some field partly covers: the room left beside a
/// narrower field, which is either a field of its own or the compiler's alignment padding.
fn undescribed_bytes(fields: &[Field<'_>], record_bytes: u32) -> Vec<u32> {
    let covered = |offset: u32| {
        fields.iter().any(|f| f.offset <= offset && offset < f.offset + f.kind.width_bytes())
    };
    let words = undescribed_words(fields, record_bytes as usize);
    let bytes: Vec<u32> =
        (0..record_bytes).filter(|o| !covered(*o) && !words.contains(&(o - o % 4))).collect();
    assert!(bytes.len() <= record_bytes as usize);
    assert!(bytes.iter().all(|o| *o < record_bytes));
    bytes
}

/// A guess at what a column of words holds.
fn looks(words: &[u32]) -> &'static str {
    let nonzero: Vec<u32> = words.iter().copied().filter(|w| *w != 0).collect();
    if nonzero.is_empty() {
        return "zero";
    }
    let all = |test: &dyn Fn(u32) -> bool| nonzero.iter().all(|w| test(*w));
    let guess = if all(&|w| w == 1) {
        "flag"
    } else if all(&|w| w.to_le_bytes().iter().all(|b| *b == 0 || (0x20..0x7f).contains(b)))
        && all(&|w| w > 0xffff)
    {
        "text"
    } else if all(&|w| i32::from_le_bytes(w.to_le_bytes()).unsigned_abs() < 1 << 20) {
        "int"
    } else if all(&|w| (1e-6..1e7).contains(&f32::from_bits(w).abs())) {
        "float"
    } else {
        "mixed"
    };
    assert!(!guess.is_empty());
    assert!(!nonzero.is_empty());
    guess
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every committed schema holds against the user's databases, when they are present.
    #[test]
    fn schemas_hold_against_the_users_databases() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join(DATA).is_dir() || !root.join(SCHEMAS).is_dir() {
            eprintln!("no game/data/db or schemas; skipping");
            return;
        }
        if let Err(error) = check(&root, &[]) {
            panic!("{error}");
        }
    }

    #[test]
    fn guesses_columns() {
        assert_eq!(looks(&[0, 1, 1]), "flag");
        assert_eq!(looks(&[5, 300, 0]), "int");
        assert_eq!(looks(&[1.5f32.to_bits(), 2.0f32.to_bits()]), "float");
        assert_eq!(looks(&[u32::from_le_bytes(*b"Arro")]), "text");
    }
}
