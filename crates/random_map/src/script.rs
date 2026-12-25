//! The `.rmv` script reader (`Default.dll`: `FUN_1000c268` reads, `FUN_1000c6d0` holds the
//! keywords, `FUN_1000fb67` evaluates conditions; `notes/random_maps.md` 5.1).
//!
//! A script is lines of `Keyword arguments`, with `//` comments and directives: `#define (NAME,
//! value)`, `#include "relative\path"`, and `#if` / `#elif` / `#else` / `#endif` over
//! conditions. Conditions combine `DEFINED(x)`, `NOTDEFINED(x)`, `PERCENT(n)`, `OR`, `AND`,
//! `NOT` and the comparisons `EQ` `NE` `LT` `LE` `GT` `GE` over numbers, defines, the inputs
//! `$PlayerCount`, `$MapSize` and `$StartEpoch`, and the size and epoch names.
//!
//! Draws happen while reading, in source order: `PERCENT(n)` draws one integer when its
//! condition is evaluated, and a condition is evaluated only when its branch could still be
//! taken. A keyword's `Between(a, b)` is drawn by whoever consumes the statement, because the
//! draw depends on whether the attribute is an integer or a float; the visitor sees statements
//! in source order, so that order is kept too.

use crate::keywords;
use crate::random::Random;

/// The largest script or include, in bytes.
pub const TEXT_BYTES_MAX: usize = 1 << 20;
/// Lines read over all files, a bound on the reading loop.
const LINES_MAX: u32 = 1 << 20;
/// How deep includes nest.
pub const INCLUDE_DEPTH_MAX: usize = 8;
/// How deep `#if` blocks nest.
pub const NESTING_MAX: usize = 16;
/// How many arguments one statement takes.
pub const ARGUMENTS_MAX: usize = 16;
/// How deep a define may expand into further defines.
const EXPANSION_DEPTH_MAX: usize = 8;
/// Values and operators on a condition's evaluation stacks.
const STACK_MAX: usize = 32;

/// Size class names, 0 to 5, as `$MapSize` holds them.
const SIZES: [&[u8]; 6] =
    [b"TinyMap", b"SmallMap", b"MediumMap", b"LargeMap", b"HugeMap", b"GiganticMap"];
/// Epoch names, 0 to 13, as `$StartEpoch` holds them (the game's own epoch numbering).
const EPOCHS: [&[u8]; 14] = [
    b"PaleoEpoch",
    b"StoneEpoch",
    b"CopperEpoch",
    b"BronzeEpoch",
    b"DarkEpoch",
    b"MiddleEpoch",
    b"RenaissanceEpoch",
    b"ImperialEpoch",
    b"IndustrialEpoch",
    b"WW1Epoch",
    b"WW2Epoch",
    b"ModernEpoch",
    b"InformationEpoch",
    b"NanoEpoch",
];

/// What the script is read for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inputs {
    /// Players, the world not counted.
    pub player_count: u8,
    /// The size class, 0 (tiny) to 5 (gigantic).
    pub size: u8,
    /// The starting epoch, 0 to 13, or 14 for a random one, which none of the names is: the
    /// game draws it only after the map stands (`EEGameState::CreateGame` 0052599b).
    pub epoch: u8,
}

/// One `#define`: its name and its value's text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Define<'s> {
    pub name: &'s [u8],
    pub value: &'s [u8],
}

/// One argument of a statement, defines resolved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'s> {
    Number(f64),
    /// A name or a quoted string, quotes removed.
    Name(&'s [u8]),
    /// A value drawn when the statement is consumed.
    Between(f64, f64),
}

/// A keyword line in a taken branch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Statement<'s> {
    pub keyword: &'s [u8],
    pub arguments: [Value<'s>; ARGUMENTS_MAX],
    pub count: u8,
}

impl<'s> Statement<'s> {
    /// The arguments given.
    pub fn arguments(&self) -> &[Value<'s>] {
        assert!(usize::from(self.count) <= ARGUMENTS_MAX);
        assert!(!self.keyword.is_empty(), "statements have keywords");
        &self.arguments[..usize::from(self.count)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A script or include over [`TEXT_BYTES_MAX`], or more lines than the reader reads.
    TooLarge,
    IncludesTooDeep,
    TooManyDefines,
    NestingTooDeep,
    /// An `#elif`, `#else` or `#endif` with no `#if`.
    Unbalanced,
    UnknownDirective,
    /// A condition that does not parse or names something unknown.
    BadCondition,
    BadStatement,
    TooManyArguments,
    ExpansionTooDeep,
    /// The visitor rejected a statement.
    Rejected,
}

/// One open `#if` block.
#[derive(Clone, Copy, Debug, Default)]
struct Block {
    /// Lines here are read.
    active: bool,
    /// A branch of this block was taken (or none can be: its parent is inactive).
    taken: bool,
    /// The enclosing block is active.
    parent: bool,
}

/// Reads `root` and its includes, calling `visit` with every statement in a taken branch, in
/// order, lending it the generator `PERCENT` draws from (R1), which statements draw from too.
/// `defines` is the table's storage. Returns the number of statements visited.
pub fn read<'s>(
    root: &'s [u8],
    include: &mut dyn FnMut(&[u8]) -> Option<&'s [u8]>,
    inputs: Inputs,
    random: &mut Random,
    defines: &mut [Define<'s>],
    visit: &mut dyn FnMut(&Statement<'s>, &mut Random) -> Result<(), Error>,
) -> Result<u32, Error> {
    assert!(inputs.size < 6 && inputs.epoch <= 14, "the caller checks its inputs");
    let mut reader = Reader {
        inputs,
        random,
        defines,
        define_count: 0,
        blocks: [Block::default(); NESTING_MAX],
    };
    let mut files: [(&'s [u8], usize); INCLUDE_DEPTH_MAX] = [(&[], 0); INCLUDE_DEPTH_MAX];
    let (mut depth, mut statements, mut block_count) = (1usize, 0u32, 0usize);
    files[0] = (checked(root)?, 0);
    for _ in 0..LINES_MAX {
        let Some(line) = next_line(&mut files, &mut depth) else {
            // A block still open ends with the text, as the original's reader just stops
            // (`FUN_1000de77`): NeoEE's `_zRandom Islands` lacks two `#endif`s.
            assert!(block_count <= NESTING_MAX);
            assert_eq!(depth, 0);
            return Ok(statements);
        };
        let line = trim(strip_comment(line));
        let active = block_count == 0 || reader.blocks[block_count - 1].active;
        if let Some(directive) = line.strip_prefix(b"#") {
            let opened = reader.directive(directive, active, &mut block_count)?;
            if let Some(path) = opened {
                if depth == INCLUDE_DEPTH_MAX {
                    return Err(Error::IncludesTooDeep);
                }
                // An include that isn't there is left out: the original reads on when its
                // `fopen` fails (`FUN_1000de77`), as NeoEE's `_Dryterranean` asks at Tiny.
                if let Some(text) = include(path) {
                    files[depth] = (checked(text)?, 0);
                    depth += 1;
                }
            }
        } else if active && keywords::find(word(line).0).is_some() {
            // The plug-in finds no reader for any other line and goes on (`FUN_1000dfb6`):
            // NeoEE's `_Neo 1v1 Map Pool` opens with a list of its maps.
            let statement = reader.statement(line)?;
            visit(&statement, reader.random)?;
            statements += 1;
        }
        assert!(block_count <= NESTING_MAX);
        assert!(depth <= INCLUDE_DEPTH_MAX);
    }
    Err(Error::TooLarge)
}

fn checked(text: &[u8]) -> Result<&[u8], Error> {
    if text.len() > TEXT_BYTES_MAX {
        return Err(Error::TooLarge);
    }
    assert!(text.len() <= TEXT_BYTES_MAX);
    assert!(u32::try_from(text.len()).is_ok(), "positions fit in u32");
    Ok(text)
}

/// The next line of the innermost open file, closing files as they end.
fn next_line<'s>(files: &mut [(&'s [u8], usize)], depth: &mut usize) -> Option<&'s [u8]> {
    assert!(*depth <= files.len());
    while *depth > 0 {
        let (text, at) = files[*depth - 1];
        if at >= text.len() {
            *depth -= 1;
            continue;
        }
        let end = text[at..].iter().position(|b| *b == b'\n').map_or(text.len(), |p| at + p);
        files[*depth - 1].1 = end + 1;
        assert!(end >= at);
        return Some(&text[at..end]);
    }
    None
}

fn strip_comment(line: &[u8]) -> &[u8] {
    let end = line.windows(2).position(|w| w == b"//").unwrap_or(line.len());
    assert!(end <= line.len());
    assert!(!line[..end].windows(2).any(|w| w == b"//"), "the first comment marker");
    &line[..end]
}

fn is_space(byte: u8) -> bool {
    let space = matches!(byte, b' ' | b'\t' | b'\r');
    assert!(!space || !byte.is_ascii_graphic(), "printable bytes are never space");
    space
}

fn trim(text: &[u8]) -> &[u8] {
    let start = text.iter().position(|b| !is_space(*b)).unwrap_or(text.len());
    let end = text.iter().rposition(|b| !is_space(*b)).map_or(start, |p| p + 1);
    assert!(start <= end);
    assert!(start == end || !is_space(text[end - 1]), "nothing trails");
    &text[start..end]
}

/// The leading identifier of `text` and what follows it.
fn word(text: &[u8]) -> (&[u8], &[u8]) {
    let end = text
        .iter()
        .position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'.' | b'-')))
        .unwrap_or(text.len());
    assert!(end <= text.len());
    assert!(!text[..end].iter().any(|b| is_space(*b)), "a word has no spaces");
    (&text[..end], &text[end..])
}

/// `text` without its outer parentheses, if it has them.
fn parenthesized(text: &[u8]) -> Option<&[u8]> {
    let inner = text.strip_prefix(b"(")?.strip_suffix(b")")?;
    assert!(inner.len() + 2 == text.len());
    assert_eq!(text[0], b'(');
    Some(inner)
}

/// Splits `text` at its first separator outside parentheses: a comma, or whitespace not followed
/// by an opening parenthesis (so `Between (a, b)` stays whole). The scripts separate arguments
/// either way: `#define (kName, 1)` and `#define (kName 1)` both appear.
fn split_comma(text: &[u8]) -> Option<(&[u8], &[u8])> {
    assert!(text.len() <= TEXT_BYTES_MAX);
    let mut depth = 0i32;
    for (at, byte) in text.iter().enumerate() {
        let rest = &text[at..];
        let opens_next = rest.iter().find(|b| !is_space(**b)) == Some(&b'(');
        match byte {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b',' if depth == 0 => return Some((&text[..at], skip_separator(&text[at + 1..]))),
            _ if depth == 0 && is_space(*byte) && !opens_next && !trim(&text[..at]).is_empty() => {
                return Some((&text[..at], skip_separator(rest)));
            }
            _ => {}
        }
    }
    assert!(depth >= -i32::try_from(text.len()).unwrap_or(i32::MAX));
    None
}

/// `text` past leading whitespace and at most one comma.
fn skip_separator(text: &[u8]) -> &[u8] {
    let text = trim(text);
    let skipped = text.strip_prefix(b",").map_or(text, trim);
    assert!(skipped.len() <= text.len());
    assert!(skipped.first().is_none_or(|b| !is_space(*b)));
    skipped
}

/// A decimal number: an optional sign, digits, and an optional fraction. Division by a power of
/// ten is correctly rounded in `f64`, as the C runtime's `atof` is for such short numbers.
pub fn number(text: &[u8]) -> Option<f64> {
    let (negative, digits) = match text.strip_prefix(b"-") {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (whole, fraction) = match digits.iter().position(|b| *b == b'.') {
        Some(at) => (&digits[..at], &digits[at + 1..]),
        None => (digits, &[][..]),
    };
    let all_digits = |part: &[u8]| part.iter().all(u8::is_ascii_digit);
    if whole.len() + fraction.len() == 0 || whole.len() + fraction.len() > 15 {
        return None;
    }
    if !all_digits(whole) || !all_digits(fraction) {
        return None;
    }
    let mantissa = whole.iter().chain(fraction).fold(0u64, |m, d| m * 10 + u64::from(d - b'0'));
    assert!(mantissa < 1_000_000_000_000_000, "at most 15 digits");
    #[allow(clippy::cast_precision_loss, reason = "15 digits are exact in f64")]
    let mut value = mantissa as f64;
    let scale = (0..fraction.len()).fold(1.0f64, |s, _| s * 10.0);
    value /= scale;
    assert!(value.is_finite() && value >= 0.0);
    Some(if negative { -value } else { value })
}

struct Reader<'s, 'r> {
    inputs: Inputs,
    random: &'r mut Random,
    defines: &'r mut [Define<'s>],
    define_count: usize,
    blocks: [Block; NESTING_MAX],
}

impl<'s> Reader<'s, '_> {
    fn lookup(&self, name: &[u8]) -> Option<&'s [u8]> {
        let found = self.defines[..self.define_count].iter().find(|d| d.name == name);
        assert!(self.define_count <= self.defines.len());
        assert!(found.is_none_or(|d| !d.name.is_empty()), "defines are named");
        found.map(|d| d.value)
    }

    /// Handles a directive; returns an include's path when one opens.
    fn directive(
        &mut self,
        text: &'s [u8],
        active: bool,
        block_count: &mut usize,
    ) -> Result<Option<&'s [u8]>, Error> {
        let (name, rest) = word(text);
        let rest = trim(rest);
        let top = block_count.checked_sub(1);
        match name {
            b"if" => {
                if *block_count == NESTING_MAX {
                    return Err(Error::NestingTooDeep);
                }
                let taken = !active || self.condition(rest)?;
                self.blocks[*block_count] =
                    Block { active: active && taken, taken, parent: active };
                *block_count += 1;
                assert!(!self.blocks[*block_count - 1].active || active, "inner follows outer");
            }
            b"elif" => {
                let at = top.ok_or(Error::Unbalanced)?;
                let block = self.blocks[at];
                let taken = !block.taken && block.parent && self.condition(rest)?;
                self.blocks[at] = Block { active: taken, taken: block.taken || taken, ..block };
            }
            b"else" => {
                let at = top.ok_or(Error::Unbalanced)?;
                let block = self.blocks[at];
                self.blocks[at] =
                    Block { active: block.parent && !block.taken, taken: true, ..block };
            }
            b"endif" => *block_count = top.ok_or(Error::Unbalanced)?,
            b"define" if active => self.define(rest)?,
            b"include" if active => {
                let path = rest.strip_prefix(b"\"").and_then(|p| p.strip_suffix(b"\""));
                return path.map(Some).ok_or(Error::BadStatement);
            }
            b"define" | b"include" => {}
            _ => return Err(Error::UnknownDirective),
        }
        assert!(*block_count <= NESTING_MAX);
        Ok(None)
    }

    /// `#define (NAME, value)`: the first definition of a name stands and a later one is
    /// ignored, since the plug-in puts it in a `std::map` with `insert` (`FUN_1000dbb8`).
    fn define(&mut self, text: &'s [u8]) -> Result<(), Error> {
        let (name, value) = parenthesized(text).and_then(split_comma).ok_or(Error::BadStatement)?;
        let define = Define { name: trim(name), value: trim(value) };
        if define.name.is_empty() {
            return Err(Error::BadStatement);
        }
        assert!(!define.name.is_empty());
        if self.defines[..self.define_count].iter().any(|d| d.name == define.name) {
            return Ok(());
        }
        if self.define_count == self.defines.len() {
            return Err(Error::TooManyDefines);
        }
        self.defines[self.define_count] = define;
        self.define_count += 1;
        assert!(self.define_count <= self.defines.len());
        Ok(())
    }

    /// A keyword line: `Keyword (a, b, ...)` or `Keyword a b ...`.
    fn statement(&self, line: &'s [u8]) -> Result<Statement<'s>, Error> {
        let (keyword, rest) = word(line);
        if keyword.is_empty() {
            return Err(Error::BadStatement);
        }
        assert!(!keyword.is_empty());
        // A comma may follow the keyword (`ConvergentSampleSize, 32`, NeoEE's `_zBG_Death Gulch`):
        // the original's tokens are what stands between separators, spaces and commas alike.
        let rest = skip_separator(rest);
        let mut statement =
            Statement { keyword, arguments: [Value::Number(0.0); ARGUMENTS_MAX], count: 0 };
        let mut remaining = parenthesized(rest).map_or(rest, trim);
        for _ in 0..=ARGUMENTS_MAX {
            if remaining.is_empty() {
                return Ok(statement);
            }
            // Both forms separate at commas or spaces outside parentheses, so a `Between(a, b)`
            // stays whole.
            let (argument, after) = split_comma(remaining).unwrap_or((remaining, &[]));
            if usize::from(statement.count) == ARGUMENTS_MAX {
                return Err(Error::TooManyArguments);
            }
            statement.arguments[usize::from(statement.count)] = self.value(trim(argument))?;
            statement.count += 1;
            assert!(usize::from(statement.count) <= ARGUMENTS_MAX);
            assert!(after.len() < remaining.len(), "each argument consumes text");
            remaining = trim(after);
        }
        Err(Error::TooManyArguments)
    }

    /// An argument with defines resolved.
    fn value(&self, text: &'s [u8]) -> Result<Value<'s>, Error> {
        assert!(text.len() <= TEXT_BYTES_MAX);
        let mut text = text;
        for _ in 0..EXPANSION_DEPTH_MAX {
            if let Some(quoted) = text.strip_prefix(b"\"").and_then(|t| t.strip_suffix(b"\"")) {
                return Ok(Value::Name(quoted));
            }
            if let Some(value) = self.lookup(text) {
                text = trim(value);
                continue;
            }
            if let Some(inner) = text.strip_prefix(b"Between").map(trim).and_then(parenthesized) {
                let (low, high) = split_comma(inner).ok_or(Error::BadStatement)?;
                let (low, high) = (self.numeric(trim(low))?, self.numeric(trim(high))?);
                assert!(low.is_finite() && high.is_finite());
                return Ok(Value::Between(low, high));
            }
            return Ok(number(text).map_or(Value::Name(text), Value::Number));
        }
        Err(Error::ExpansionTooDeep)
    }

    /// A number, through defines.
    fn numeric(&self, text: &'s [u8]) -> Result<f64, Error> {
        assert!(text.len() <= TEXT_BYTES_MAX);
        let mut text = text;
        for _ in 0..EXPANSION_DEPTH_MAX {
            if let Some(value) = number(text) {
                assert!(value.is_finite());
                return Ok(value);
            }
            text = trim(self.lookup(text).ok_or(Error::BadStatement)?);
        }
        Err(Error::ExpansionTooDeep)
    }
}

/// An operator of a condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operator {
    /// Bare parentheses: their one value.
    Group,
    Percent,
    Or,
    And,
    Not,
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

impl Operator {
    fn named(name: &[u8]) -> Option<Operator> {
        assert!(!name.is_empty(), "operators are words");
        let operator = match name {
            b"PERCENT" => Operator::Percent,
            b"OR" => Operator::Or,
            b"AND" => Operator::And,
            b"NOT" => Operator::Not,
            b"EQ" => Operator::Equal,
            b"NE" => Operator::NotEqual,
            b"LT" => Operator::Less,
            b"LE" => Operator::LessOrEqual,
            b"GT" => Operator::Greater,
            b"GE" => Operator::GreaterOrEqual,
            _ => return None,
        };
        assert_ne!(operator, Operator::Group, "grouping has no name");
        Some(operator)
    }
}

impl Reader<'_, '_> {
    /// A symbol's value: a number, an input, a size or epoch name, or a truth value.
    fn symbol(&self, name: &[u8]) -> Option<i32> {
        assert!(!name.is_empty(), "symbols are words");
        let index = |names: &[&[u8]]| {
            names.iter().position(|n| *n == name).and_then(|p| i32::try_from(p).ok())
        };
        #[allow(clippy::cast_possible_truncation, reason = "conditions compare small integers")]
        let value = match name {
            b"$PlayerCount" => Some(i32::from(self.inputs.player_count)),
            b"$MapSize" => Some(i32::from(self.inputs.size)),
            b"$StartEpoch" => Some(i32::from(self.inputs.epoch)),
            b"true" => Some(1),
            b"false" => Some(0),
            _ => {
                // A number past what a comparison could hold is not a symbol (the reader's
                // values are small integers).
                let small = number(name).filter(|n| n.abs() < f64::from(1u32 << 30));
                index(&SIZES).or_else(|| index(&EPOCHS)).or_else(|| small.map(|n| n as i32))
            }
        };
        assert!(value.is_none_or(|v| v.unsigned_abs() < 1 << 30));
        value
    }

    /// One operator applied to its arguments. `PERCENT` draws here, so only when evaluated.
    fn apply(&mut self, operator: Operator, arguments: &[i32]) -> Result<i32, Error> {
        let pair = |args: &[i32]| match args {
            [a, b] => Ok((*a, *b)),
            _ => Err(Error::BadCondition),
        };
        let truth = match operator {
            Operator::Percent => match arguments {
                [n] if *n <= 0 => false,
                [n] if *n >= 100 => true,
                [n] => self.random.integer(0, 99) < *n,
                _ => return Err(Error::BadCondition),
            },
            Operator::Group => match arguments {
                [a] => return Ok(*a),
                _ => return Err(Error::BadCondition),
            },
            Operator::Or => arguments.iter().any(|a| *a != 0),
            Operator::And => arguments.iter().all(|a| *a != 0),
            Operator::Not => match arguments {
                [a] => *a == 0,
                _ => return Err(Error::BadCondition),
            },
            Operator::Equal => pair(arguments).map(|(a, b)| a == b)?,
            Operator::NotEqual => pair(arguments).map(|(a, b)| a != b)?,
            Operator::Less => pair(arguments).map(|(a, b)| a < b)?,
            Operator::LessOrEqual => pair(arguments).map(|(a, b)| a <= b)?,
            Operator::Greater => pair(arguments).map(|(a, b)| a > b)?,
            Operator::GreaterOrEqual => pair(arguments).map(|(a, b)| a >= b)?,
        };
        assert!(!arguments.is_empty() || matches!(operator, Operator::Or | Operator::And));
        assert_ne!(operator, Operator::Group, "returned above");
        Ok(i32::from(truth))
    }
}

/// A token of a condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token<'s> {
    Word(&'s [u8]),
    Open,
    Close,
    Comma,
}

/// The texts a condition is read from: the line, then defines expanded into it.
struct Sources<'s> {
    texts: [(&'s [u8], usize); EXPANSION_DEPTH_MAX],
    depth: usize,
}

impl<'s> Sources<'s> {
    fn push(&mut self, text: &'s [u8]) -> Result<(), Error> {
        if self.depth == EXPANSION_DEPTH_MAX {
            return Err(Error::ExpansionTooDeep);
        }
        assert!(text.len() <= TEXT_BYTES_MAX);
        self.texts[self.depth] = (text, 0);
        self.depth += 1;
        assert!(self.depth <= EXPANSION_DEPTH_MAX);
        Ok(())
    }

    /// The next token, closing exhausted texts.
    fn next(&mut self) -> Option<Token<'s>> {
        assert!(self.depth <= EXPANSION_DEPTH_MAX);
        while self.depth > 0 {
            let (text, at) = self.texts[self.depth - 1];
            let start =
                text[at..].iter().position(|b| !is_space(*b)).map_or(text.len(), |p| at + p);
            if start == text.len() {
                self.depth -= 1;
                continue;
            }
            let token = match text[start] {
                b'(' => Token::Open,
                b')' => Token::Close,
                b',' => Token::Comma,
                _ => Token::Word(word(&text[start..]).0),
            };
            let length = match token {
                Token::Word(w) => w.len().max(1),
                _ => 1,
            };
            self.texts[self.depth - 1].1 = start + length;
            assert!(start + length <= text.len());
            return Some(token);
        }
        None
    }

    /// Whether the current text continues with `(`.
    fn opens(&self) -> bool {
        let Some((text, at)) = self.depth.checked_sub(1).map(|d| self.texts[d]) else {
            return false;
        };
        assert!(at <= text.len());
        assert!(self.depth <= EXPANSION_DEPTH_MAX);
        let rest = &text[at..];
        rest.iter().find(|b| !is_space(**b)) == Some(&b'(')
    }
}

impl<'s> Reader<'s, '_> {
    /// Evaluates a condition with explicit stacks: values, and the operators still open with
    /// where their arguments start.
    fn condition(&mut self, text: &'s [u8]) -> Result<bool, Error> {
        let mut sources = Sources { texts: [(&[], 0); EXPANSION_DEPTH_MAX], depth: 0 };
        sources.push(text)?;
        let (mut values, mut value_count) = ([0i32; STACK_MAX], 0usize);
        let (mut operators, mut operator_count) = ([(Operator::Or, 0usize); STACK_MAX], 0usize);
        for _ in 0..TEXT_BYTES_MAX {
            let Some(token) = sources.next() else {
                if operator_count != 0 || value_count != 1 {
                    return Err(Error::BadCondition);
                }
                assert_eq!(sources.depth, 0, "every text read");
                return Ok(values[0] != 0);
            };
            // A character that starts no word (a quote, a slash) reads as an empty one.
            if matches!(token, Token::Word(name) if name.is_empty()) {
                return Err(Error::BadCondition);
            }
            let pushed = match token {
                Token::Word(name) if sources.opens() => {
                    sources.next();
                    if let Some(defined) = self.defined(name, &mut sources)? {
                        Some(defined)
                    } else {
                        let operator = Operator::named(name).ok_or(Error::BadCondition)?;
                        if operator_count == STACK_MAX {
                            return Err(Error::BadCondition);
                        }
                        operators[operator_count] = (operator, value_count);
                        operator_count += 1;
                        None
                    }
                }
                Token::Word(name) => {
                    if let Some(value) = self.lookup(name) {
                        sources.push(value)?;
                        None
                    } else {
                        Some(self.symbol(name).ok_or(Error::BadCondition)?)
                    }
                }
                Token::Comma if operator_count > 0 => None,
                Token::Close if operator_count > 0 => {
                    operator_count -= 1;
                    let (operator, start) = operators[operator_count];
                    let result = self.apply(operator, &values[start..value_count])?;
                    value_count = start;
                    Some(result)
                }
                Token::Open => {
                    if operator_count == STACK_MAX {
                        return Err(Error::BadCondition);
                    }
                    operators[operator_count] = (Operator::Group, value_count);
                    operator_count += 1;
                    None
                }
                Token::Comma | Token::Close => return Err(Error::BadCondition),
            };
            if let Some(value) = pushed {
                if value_count == STACK_MAX {
                    return Err(Error::BadCondition);
                }
                values[value_count] = value;
                value_count += 1;
            }
            assert!(operator_count <= STACK_MAX && value_count <= STACK_MAX);
        }
        Err(Error::BadCondition)
    }

    /// `DEFINED(x)` and `NOTDEFINED(x)` take the name itself, unexpanded; `None` for any other
    /// operator. The opening parenthesis is already read.
    fn defined(&self, name: &[u8], sources: &mut Sources<'s>) -> Result<Option<i32>, Error> {
        let negated = match name {
            b"DEFINED" => false,
            b"NOTDEFINED" => true,
            _ => return Ok(None),
        };
        let (Some(Token::Word(symbol)), Some(Token::Close)) = (sources.next(), sources.next())
        else {
            return Err(Error::BadCondition);
        };
        assert!(matches!(name, b"DEFINED" | b"NOTDEFINED"));
        let defined = self.lookup(symbol).is_some();
        assert!(!symbol.is_empty());
        Ok(Some(i32::from(defined != negated)))
    }
}

#[cfg(test)]
mod tests {
    use super::{Define, Error, Inputs, Random, Statement, Value, read};

    const INPUTS: Inputs = Inputs { player_count: 3, size: 2, epoch: 1 };

    /// Reads `root` with `includes` as `(path, text)` pairs; returns each statement's keyword and
    /// first argument, and the generator after reading.
    fn run<'s>(
        root: &'s [u8],
        includes: &[(&[u8], &'s [u8])],
        seed: u32,
    ) -> Result<(alloc_free::List<'s>, Random), Error> {
        let mut defines = [Define::default(); 64];
        let mut random = Random::new(seed);
        let mut list = alloc_free::List::default();
        let mut include = |path: &[u8]| includes.iter().find(|(p, _)| *p == path).map(|(_, t)| *t);
        let mut visit = |statement: &Statement<'s>, _: &mut Random| {
            list.push(*statement);
            Ok(())
        };
        read(root, &mut include, INPUTS, &mut random, &mut defines, &mut visit)?;
        Ok((list, random))
    }

    /// A fixed list of statements, so the tests need no allocation either.
    mod alloc_free {
        use super::Statement;

        #[derive(Default)]
        pub struct List<'s> {
            pub items: [Option<Statement<'s>>; 16],
            pub count: usize,
        }

        impl<'s> List<'s> {
            pub fn push(&mut self, statement: Statement<'s>) {
                self.items[self.count] = Some(statement);
                self.count += 1;
            }

            pub fn get(&self, at: usize) -> Statement<'s> {
                self.items[at].unwrap()
            }
        }
    }

    /// Defines resolve in arguments, the first define of a name stands (Plains Gigantic sets
    /// `kConvergentThreshold` to 8 and then to 1), both argument forms parse, and `Between`
    /// stays undrawn for the consumer.
    #[test]
    fn defines_and_arguments() {
        let root = b"#define (kA, 5)\n#define (kA, 4)   // ignored\n#define (kB, Between(1, kA))\n\
            PlayerInnerRadius (kA, 0.25, Name-Here)\nUseMapGenerator \"Default\"\n\
            PlayerLandClumps kB\n";
        let (list, _) = run(root, &[], 1).unwrap();
        assert_eq!(list.count, 3);
        let first = list.get(0);
        assert_eq!(first.keyword, b"PlayerInnerRadius");
        assert_eq!(
            first.arguments(),
            &[Value::Number(5.0), Value::Number(0.25), Value::Name(b"Name-Here")]
        );
        assert_eq!(list.get(1).arguments(), &[Value::Name(b"Default")]);
        assert_eq!(list.get(2).arguments(), &[Value::Between(1.0, 5.0)]);
    }

    /// Chains take the first true branch; nested blocks under an untaken branch are skipped;
    /// predicates expand through defines into comparisons on the inputs.
    #[test]
    fn conditions_choose_branches() {
        let root = b"#define (Is3Players, EQ($PlayerCount, 3))\n\
            #define (IsStone, EQ($StartEpoch, StoneEpoch))\n\
            #if Is2Players\n#endif\n";
        assert_eq!(run(root, &[], 1).err(), Some(Error::BadCondition), "Is2Players is undefined");
        let root = b"#define (Is3Players, EQ($PlayerCount, 3))\n\
            #define (IsStone, EQ($StartEpoch, StoneEpoch))\n\
            #if NOT(Is3Players)\nRiverWidth 1\n#elif AND(IsStone, GT($MapSize, SmallMap))\n\
            WaterBorder 2\n\
            #if OR(DEFINED(kNone), LT(1, 0))\nTeamGrowth 3\n#else\nMaxLoopCount 4\n#endif\n#else\n\
            ShallowsWidth 5\n#endif\nCliffTexture 6\n";
        let (list, _) = run(root, &[], 1).unwrap();
        let keywords: [&[u8]; 3] = [list.get(0).keyword, list.get(1).keyword, list.get(2).keyword];
        assert_eq!(list.count, 3);
        assert_eq!(keywords, [&b"WaterBorder"[..], b"MaxLoopCount", b"CliffTexture"]);
    }

    /// `PERCENT` draws only when its condition is evaluated: once a branch is taken, or under an
    /// untaken outer block, later ones do not draw. 0 and 100 never draw.
    #[test]
    fn percent_draws_only_when_evaluated() {
        let reference = |draws: u32| {
            let mut random = Random::new(7);
            (0..draws).for_each(|_| {
                random.integer(0, 99);
            });
            random
        };
        let always =
            b"#if PERCENT(100)\nRiverWidth 1\n#elif PERCENT(50)\n#endif\n#if PERCENT(0)\n#endif\n";
        assert_eq!(run(always, &[], 7).unwrap().1, reference(0));
        let skipped = b"#if PERCENT(0)\n#if PERCENT(50)\n#endif\n#elif PERCENT(50)\n#endif\n";
        assert_eq!(run(skipped, &[], 7).unwrap().1, reference(1));
    }

    /// Includes are read in place, conditions span them, and a missing one is an error.
    #[test]
    fn includes_read_in_place() {
        let root = b"RiverWidth 1\n#include \"Common\\Part\"\nTeamGrowth 3\n";
        let part: &[u8] = b"#if NOTDEFINED(PART)\n#define (PART, 1)\nWaterBorder 2\n#endif\n";
        let (list, _) = run(root, &[(b"Common\\Part", part)], 1).unwrap();
        assert_eq!(list.count, 3);
        assert_eq!(list.get(1).keyword, b"WaterBorder");
        assert_eq!(run(root, &[], 1).unwrap().0.count, 2, "a missing include is left out");
        let open = b"#if 0\nRiverWidth 1\n#else\nWaterBorder 2\n";
        assert_eq!(run(open, &[], 1).unwrap().0.count, 1, "the text's end closes a block");
        assert_eq!(run(b"#endif\n", &[], 1).err(), Some(Error::Unbalanced));
        assert_eq!(run(b"#pragma once\n", &[], 1).err(), Some(Error::UnknownDirective));
    }
}
