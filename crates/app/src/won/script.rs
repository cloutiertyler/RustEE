//! The WON lobby's resource scripts (`Data\WONLobby Resources\*.cfg`,
//! `notes/neoee_host.md` 9
//! 1) read into statements, as the lobby's config parser reads them (`WONAPI::ConfigParser`):
//!
//! - `Key: arguments` runs to the end of the line, a `;` or a `}` outside quotes; a line ending
//!   in `\` goes on to the next.
//! - Anything else is a block header (`Type Name : Group, Group`, `Modify Name`, `IfDefined
//!   Name : "Value"`, `else`, `Resource Name`, `WONSkin`) running to its `{`, whose statements
//!   end at the matching `}`.
//! - `//` comments run to the end of the line and `/* */` comments to their close, outside
//!   quotes.
//!
//! Nothing is substituted here: `$Define$`, `IfDefined` and `IncludeFile` are the
//! interpreter's (`won::build`), since a group's body is run again at each use with the defines
//! of that moment (`PlayerOptionsCtrl.cfg` redefines `PlayerNum` between its eight rows).
//!
//! Files are UTF-16 with a byte-order mark (NeoEE's theme) or single bytes (the install's).

/// One statement of a script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Statement {
    /// `Key: arguments`, the key as written and the arguments trimmed.
    Instruction { key: String, arguments: String, line: u32 },
    /// A header and its statements.
    Block { header: String, body: Vec<Statement>, line: u32 },
}

/// The deepest blocks nest, and the longest script, in characters.
const DEPTH_MAX: usize = 64;
const CHARACTERS_MAX: usize = 1 << 22;

/// The text of a script file: UTF-16 little-endian after its byte-order mark, else one
/// character a byte.
pub fn text(bytes: &[u8]) -> String {
    let text = if bytes.len() >= 2 && bytes[0] == 0xff && bytes[1] == 0xfe {
        let units: Vec<u16> =
            bytes[2..].chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
        String::from_utf16_lossy(&units)
    } else if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        String::from_utf8_lossy(&bytes[3..]).into_owned()
    } else {
        bytes.iter().map(|&b| char::from(b)).collect()
    };
    assert!(text.len() >= bytes.len().min(1) / 2 || bytes.len() < 2, "characters from bytes");
    assert!(!text.starts_with('\u{feff}'), "the mark is not text");
    text
}

/// A cursor over a script's characters.
struct Scanner {
    characters: Vec<char>,
    at: usize,
    line: u32,
}

impl Scanner {
    fn peek(&self) -> Option<char> {
        self.characters.get(self.at).copied()
    }

    fn peek_at(&self, ahead: usize) -> Option<char> {
        self.characters.get(self.at + ahead).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    /// Skips a comment at the cursor, if one starts there; true when it did.
    fn skip_comment(&mut self) -> bool {
        let start = self.at;
        let skipped = match (self.peek(), self.peek_at(1)) {
            (Some('/'), Some('/')) => {
                while self.peek().is_some_and(|c| c != '\n') {
                    self.bump();
                }
                true
            }
            (Some('/'), Some('*')) => {
                self.bump();
                self.bump();
                while self.peek().is_some()
                    && !(self.peek() == Some('*') && self.peek_at(1) == Some('/'))
                {
                    self.bump();
                }
                self.bump();
                self.bump();
                true
            }
            _ => false,
        };
        assert_eq!(skipped, self.at > start, "only a comment is passed");
        skipped
    }

    /// Skips white space, comments and empty statements.
    fn skip_space(&mut self) {
        let start = self.at;
        while self.at <= self.characters.len() {
            if self.skip_comment() {
                continue;
            }
            match self.peek() {
                Some(c) if c.is_whitespace() || c == ';' => {
                    self.bump();
                }
                _ => break,
            }
        }
        assert!(self.at >= start, "forward only");
    }

    /// An identifier at the cursor (letters, digits, `_`, `$`), consumed.
    fn word(&mut self) -> String {
        let mut word = String::new();
        while let Some(c) = self.peek().filter(|&c| c.is_alphanumeric() || c == '_' || c == '$') {
            word.push(c);
            self.bump();
        }
        word
    }

    /// An instruction's arguments: to the end of the line, a `;` or a `}`, outside quotes and
    /// parentheses; a `\` before the line's end continues it.
    fn arguments(&mut self) -> String {
        let mut text = String::new();
        let mut quoted = false;
        while let Some(c) = self.peek() {
            if !quoted && self.skip_comment_on_line() {
                continue;
            }
            // `\"` inside quotes is a quote of the text's own.
            if quoted && c == '\\' && self.peek_at(1) == Some('"') {
                text.push_str("\\\"");
                self.bump();
                self.bump();
                continue;
            }
            if c == '"' {
                quoted = !quoted;
            }
            if !quoted && (c == '\n' || c == ';' || c == '}') {
                break;
            }
            if !quoted && c == '\\' && self.rest_of_line_blank() {
                self.bump();
                while self.peek().is_some_and(|c| c != '\n') {
                    self.bump();
                }
                self.bump();
                text.push(' ');
                continue;
            }
            text.push(c);
            self.bump();
        }
        text.trim().to_owned()
    }

    /// Skips a `//` comment (to the line's end, which stays) or a `/* */` comment.
    fn skip_comment_on_line(&mut self) -> bool {
        if self.peek() == Some('/') && self.peek_at(1) == Some('/') {
            while self.peek().is_some_and(|c| c != '\n') {
                self.bump();
            }
            return true;
        }
        if self.peek() == Some('/') && self.peek_at(1) == Some('*') {
            return self.skip_comment();
        }
        false
    }

    /// True when only blanks (or a comment) follow the cursor's next character on its line.
    fn rest_of_line_blank(&self) -> bool {
        let mut at = self.at + 1;
        while let Some(&c) = self.characters.get(at) {
            if c == '\n' {
                return true;
            }
            if c == '/' && self.characters.get(at + 1) == Some(&'/') {
                return true;
            }
            if !c.is_whitespace() {
                return false;
            }
            at += 1;
        }
        true
    }

    /// A block header: everything to the next `{` outside quotes, comments dropped.
    fn header(&mut self) -> Result<String, String> {
        let mut text = String::new();
        let mut quoted = false;
        while let Some(c) = self.peek() {
            if !quoted && self.skip_comment() {
                continue;
            }
            if c == '"' {
                quoted = !quoted;
            }
            if !quoted && c == '{' {
                self.bump();
                return Ok(text.split_whitespace().collect::<Vec<_>>().join(" "));
            }
            if !quoted && (c == '}' || c == ';') {
                break;
            }
            text.push(c);
            self.bump();
        }
        Err(format!("line {}: `{}` has no block", self.line, text.trim()))
    }
}

/// Reads a script's statements.
pub fn parse(text: &str) -> Result<Vec<Statement>, String> {
    let characters: Vec<char> = text.chars().collect();
    if characters.len() > CHARACTERS_MAX {
        return Err("a script too long".to_owned());
    }
    let mut scanner = Scanner { characters, at: 0, line: 1 };
    // The blocks open, each its header, line and statements so far; the file's own last.
    let mut open: Vec<(String, u32, Vec<Statement>)> = vec![(String::new(), 0, Vec::new())];
    for _ in 0..=scanner.characters.len() {
        scanner.skip_space();
        let Some(c) = scanner.peek() else { break };
        if c == '}' {
            scanner.bump();
            if open.len() == 1 {
                return Err(format!("line {}: a `}}` closes nothing", scanner.line));
            }
            let (header, line, body) = open.pop().expect("a block open");
            open.last_mut().expect("the file").2.push(Statement::Block { header, body, line });
            continue;
        }
        // A `#` opens a comment line (`CreateAccountCtrl.cfg`'s `###### Layout #######`).
        if c == '#' {
            while scanner.peek().is_some_and(|c| c != '\n') {
                scanner.bump();
            }
            continue;
        }
        let start = scanner.at;
        let line = scanner.line;
        let word = scanner.word();
        if !word.is_empty() && scanner.peek() == Some(':') {
            scanner.bump();
            let arguments = scanner.arguments();
            open.last_mut().expect("the file").2.push(Statement::Instruction {
                key: word,
                arguments,
                line,
            });
            continue;
        }
        scanner.at = start;
        let header = scanner.header()?;
        if header.is_empty() && scanner.at == start {
            return Err(format!("line {line}: unexpected `{c}`"));
        }
        if open.len() >= DEPTH_MAX {
            return Err(format!("line {line}: blocks nested too deep"));
        }
        open.push((header, line, Vec::new()));
    }
    if open.len() != 1 {
        return Err(format!("`{}` is not closed", open.last().map_or("", |o| o.0.as_str())));
    }
    let (_, _, statements) = open.pop().expect("the file");
    assert!(open.is_empty(), "every block closed");
    Ok(statements)
}

/// Splits arguments at the commas outside quotes and parentheses, each piece trimmed.
pub fn split(arguments: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut piece = String::new();
    let (mut quoted, mut depth) = (false, 0u32);
    let mut before = ' ';
    for c in arguments.chars() {
        match c {
            '"' if quoted && before == '\\' => {}
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth = depth.saturating_sub(1),
            ',' if !quoted && depth == 0 => {
                pieces.push(piece.trim().to_owned());
                piece.clear();
                before = c;
                continue;
            }
            _ => {}
        }
        before = c;
        piece.push(c);
    }
    if !piece.trim().is_empty() || !pieces.is_empty() {
        pieces.push(piece.trim().to_owned());
    }
    assert!(pieces.len() <= arguments.len() + 1, "a piece per comma at most");
    assert!(pieces.iter().all(|p| p.trim().len() == p.len()), "no blanks round a piece");
    pieces
}

/// A quoted string's text, the quotes dropped, with pieces joined by `+` (`"a"+"b"`); text
/// without quotes as it is. A `\"` inside them is a quote of the text's own.
pub fn unquote(argument: &str) -> String {
    let argument = argument.trim();
    if !argument.starts_with('"') {
        return argument.to_owned();
    }
    let mut text = String::new();
    let mut quoted = false;
    for c in argument.chars() {
        if c == '"' && quoted && text.ends_with('\\') {
            text.pop();
            text.push(c);
        } else if c == '"' {
            quoted = !quoted;
        } else if quoted {
            text.push(c);
        }
    }
    assert!(text.len() <= argument.len(), "quotes dropped");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instruction(key: &str, arguments: &str) -> Statement {
        let (key, arguments) = (key.to_owned(), arguments.to_owned());
        Statement::Instruction { key, arguments, line: 0 }
    }

    fn strip(statements: Vec<Statement>) -> Vec<Statement> {
        statements
            .into_iter()
            .map(|s| match s {
                Statement::Instruction { key, arguments, .. } => instruction(&key, &arguments),
                Statement::Block { header, body, .. } => {
                    Statement::Block { header, body: strip(body), line: 0 }
                }
            })
            .collect()
    }

    #[test]
    fn instructions_blocks_and_comments_read() {
        // Checks the shapes the lobby's scripts use: a one-line block with `;`, a header on its
        // own line, quotes holding `//` and `;`, both comment kinds, and a continued line.
        let script = "SetResource: X // the scope\n\
            WONTabButton t1 { Text: @Lan; Font: @LargeFont }\n\
            /* gone\n Text: no */\n\
            Container Skill : HeaderContainer\n{\n\tBrowse: \"http://a;b\"\n}\n\
            Define: List 1, \\\n\t2\n";
        let statements = strip(parse(script).unwrap());
        let tab = Statement::Block {
            header: "WONTabButton t1".to_owned(),
            body: vec![instruction("Text", "@Lan"), instruction("Font", "@LargeFont")],
            line: 0,
        };
        let skill = Statement::Block {
            header: "Container Skill : HeaderContainer".to_owned(),
            body: vec![instruction("Browse", "\"http://a;b\"")],
            line: 0,
        };
        let expected = vec![
            instruction("SetResource", "X"),
            tab,
            skill,
            instruction("Define", "List 1,  \t2"),
        ];
        assert_eq!(statements, expected);
    }

    #[test]
    fn empty_comments_close_at_once() {
        // `_GameResource.cfg` toggles font sets with `/**/`: an empty comment, then text.
        let script = "/**/\nFont: A 1\n/*\nFont: B 2\n/**/\nFont: C 3\n";
        let statements = strip(parse(script).unwrap());
        assert_eq!(statements, vec![instruction("Font", "A 1"), instruction("Font", "C 3")]);
    }

    #[test]
    fn splitting_keeps_quotes_and_parentheses_whole() {
        // Checks the argument splitter on a sound's parenthesized pair and a quoted comma.
        assert_eq!(split("(\"a.wav\",Preload)"), vec!["(\"a.wav\",Preload)"]);
        assert_eq!(split("\"x,y\", 2 ,z"), vec!["\"x,y\"", "2", "z"]);
        assert_eq!(unquote("\"Welcome \"+ \"there\""), "Welcome there");
        assert!(split("").is_empty());
        // `ServerListCtrl`'s `Add`, whose text ends in a quote, leaves the next line alone.
        assert_eq!(split("\"(Add \\\"\", 2"), vec!["\"(Add \\\"\"", "2"]);
        assert_eq!(unquote("\"(Add \\\"\""), "(Add \"");
        let two = parse("CodeString: Add \"(Add \\\"\"\nCodeString: Remove \"x\"\n");
        assert_eq!(two.map(|s| s.len()), Ok(2));
    }

    #[test]
    fn unbalanced_blocks_are_refused() {
        // A stray `}` and an unclosed block are errors, not panics.
        assert!(parse("}").is_err());
        assert!(parse("Container A {").is_err());
        assert!(parse("Container A").is_err());
    }

    #[test]
    fn utf16_text_reads() {
        // NeoEE's theme file is UTF-16 with a byte-order mark.
        let bytes = [0xff, 0xfe, b'A', 0, b':', 0, b' ', 0, b'1', 0];
        assert_eq!(text(&bytes), "A: 1");
        assert_eq!(text(b"B: 2"), "B: 2");
    }
}
