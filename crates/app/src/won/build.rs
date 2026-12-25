//! Running the lobby's resource scripts into components (`notes/neoee_host.md` 9), as the
//! lobby's config objects do (`WONAPI::ComponentConfig::HandleInstruction` 00772980,
//! `ContainerConfig::HandleInstruction` 007750d0, `ResourceConfig`): statements run in order,
//! each component's block in its own context, layouts run as they are read and again when
//! their container is sized.
//!
//! - **Defines.** `Define:` and `Redefine:` set a name; `$Name$` in a statement is replaced by
//!   its value when the statement runs, so a group run twice sees the defines of each moment.
//!   `IfDefined Name [: Value]` and `IfNotDefined` run their block when the define exists (and
//!   has that value); an `else` block after one runs otherwise.
//! - **Resources.** `Resource Scope { String: Key "text"; Image: ...; Font: ... }` fills a
//!   scope; `@Key` looks in the scope `SetResource` named for the component or its containers,
//!   then in `LobbyGlobal`. The first definition of a key wins (`AddResource_0077d800` skips a
//!   key another file defined), which is how the game's `_GameResource.cfg`, read first,
//!   overrides the lobby's defaults.
//! - **Groups.** `GroupDefine Name { }` keeps statements that `IncludeGroup: Name` and a
//!   declaration's `: Name` run in place.
//! - **Expressions** (`ParseIntExpression_0076e9c0`): numbers and `path.measure` terms with
//!   `+ - * /` and parentheses, multiplication first, evaluated when read.
//!
//! Nothing here reads a clock or the file system: files come through [`Files`] and text
//! sizes through [`Measure`].

use super::script::{self, Statement, split, unquote};
use super::skin::{Piece, Skins, State, cut};
use super::tree::{self, Align, Colour, Id, Layout, Tree};
use std::collections::BTreeMap;

/// Where the scripts and images come from: a path under the lobby's resource folder, as the
/// scripts write it (any case, either slash).
pub trait Files {
    fn read(&self, path: &str) -> Option<Vec<u8>>;

    /// The TrueType file of `face` that comes with the scripts (a dreXmod theme's `fonts`
    /// folder), if one does.
    fn font(&self, _face: &str, _bold: bool) -> Option<Vec<u8>> {
        None
    }
}

/// A font as a resource names it: face, bold, italic and size in points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontSpec {
    pub face: String,
    pub bold: bool,
    pub italic: bool,
    pub points: i32,
}

impl FontSpec {
    /// The em height in pixels: `MulDiv(points, 96, 72)` (`FUN_007ba0d0`, which hands it
    /// negated to `CreateFontA`).
    pub fn pixels(&self) -> i32 {
        let scaled = i64::from(self.points) * 96;
        // MulDiv rounds half away from zero.
        let pixels = i32::try_from((scaled + 36) / 72).unwrap_or(i32::MAX);
        assert!(self.points <= 0 || pixels > 0, "a visible font");
        pixels
    }
}

/// Text sizes, for components sized by their text.
pub trait Measure {
    fn width(&self, font: &FontSpec, text: &str) -> i32;
    fn height(&self, font: &FontSpec) -> i32;
    /// An image's width and height, for expressions such as `Bitmap.width`.
    fn image_size(&self, path: &str) -> Option<(i32, i32)>;
}

/// A resource's value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Image(String),
    Font(FontSpec),
    Sound(String),
    ControlId,
}

/// What the statements of a block set.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Context {
    Component(Id),
    Resource(String),
    Scheme,
    SkinRoot,
    Skin(String),
    Image(String),
    DefaultFont,
}

/// A block being run: its statements, the next one, its context, and the last `IfDefined`'s
/// outcome for an `else` after it.
struct Frame {
    statements: Vec<Statement>,
    at: usize,
    context: Context,
    last_if: Option<bool>,
    /// The component to finish when the block ends.
    finish: Option<Id>,
}

/// The most statements a build runs, and the deepest it nests.
const STEPS_MAX: u32 = 1 << 22;
const FRAMES_MAX: usize = 256;

/// The interpreter's state: the components built and the tables the scripts fill.
pub struct Build<'a> {
    files: &'a dyn Files,
    measure: &'a dyn Measure,
    pub tree: Tree,
    /// The hidden container top-level declarations live in.
    pub root: Id,
    pub defines: BTreeMap<String, String>,
    groups: BTreeMap<String, Vec<Statement>>,
    pub resources: BTreeMap<String, BTreeMap<String, Value>>,
    scope_of: BTreeMap<Id, String>,
    pub skins: Skins,
    pub scheme: BTreeMap<String, u32>,
    pub default_font: String,
    /// Each image block's settings while it runs: source, borders, skip-centre.
    image: Piece,
    /// Each container's last `Layout:`'s target, flags and offsets, for its `ChainLayout:`. A
    /// container's own chain is not broken by the layouts inside a child declared between
    /// (dreXmod's `PlayerOptionsCtrl.cfg` chains row 9 after the base's row 8 with row 9's own
    /// layouts run in between, and NeoEE draws it below row 8) **[likely]**.
    chain: BTreeMap<Id, (Option<Id>, u32, [i32; 4])>,
    /// Problems met, for the person running it.
    pub notes: Vec<String>,
    files_read: u32,
}

/// The most files a build reads.
const FILES_MAX: u32 = 512;

impl<'a> Build<'a> {
    pub fn new(files: &'a dyn Files, measure: &'a dyn Measure) -> Build<'a> {
        let mut tree = Tree::default();
        let root = tree.add("Container", "", None).expect("an empty tree has room");
        let build = Build {
            files,
            measure,
            tree,
            root,
            defines: BTreeMap::new(),
            groups: BTreeMap::new(),
            resources: BTreeMap::new(),
            scope_of: BTreeMap::new(),
            skins: Skins::default(),
            scheme: BTreeMap::new(),
            default_font: "DefaultFont".to_owned(),
            image: Piece::default(),
            chain: BTreeMap::new(),
            notes: Vec::new(),
            files_read: 0,
        };
        assert_eq!(build.root, 0, "the root first");
        assert!(build.tree.nodes.len() == 1, "only the root");
        build
    }

    fn statements_of(&mut self, path: &str) -> Option<Vec<Statement>> {
        if self.files_read >= FILES_MAX {
            self.notes.push(format!("{path}: too many files"));
            return None;
        }
        let bytes = self.files.read(path)?;
        self.files_read += 1;
        match script::parse(&script::text(&bytes)) {
            Ok(statements) => Some(statements),
            Err(error) => {
                self.notes.push(format!("{path}: {error}"));
                None
            }
        }
    }

    pub fn measure(&self) -> &dyn Measure {
        self.measure
    }

    pub fn measure_width(&self, font: &FontSpec, text: &str) -> i32 {
        self.measure.width(font, text)
    }

    pub fn measure_height(&self, font: &FontSpec) -> i32 {
        self.measure.height(font)
    }

    /// Runs a script file at the top level.
    pub fn run_file(&mut self, path: &str) -> Result<(), String> {
        let statements = self.statements_of(path).ok_or_else(|| format!("no {path}"))?;
        let root = self.root;
        self.run(statements, Context::Component(root), None);
        self.tree.settle();
        assert!(self.tree.nodes.len() <= tree::NODES_MAX, "a bounded tree");
        Ok(())
    }

    /// Runs statements in a context to the end, nested blocks included, with an explicit
    /// stack of blocks rather than recursion.
    fn run(&mut self, statements: Vec<Statement>, context: Context, finish: Option<Id>) {
        let mut stack = vec![Frame { statements, at: 0, context, last_if: None, finish }];
        for _ in 0..STEPS_MAX {
            let Some(frame) = stack.last_mut() else { return };
            if frame.at >= frame.statements.len() {
                let done = stack.pop().expect("a frame");
                if let Some(id) = done.finish {
                    self.finish(id);
                }
                continue;
            }
            let statement = frame.statements[frame.at].clone();
            frame.at += 1;
            let context = frame.context.clone();
            let pushed = match statement {
                Statement::Instruction { key, arguments, .. } => {
                    let arguments = self.substitute(&arguments);
                    self.instruction(&context, &key, &arguments)
                }
                Statement::Block { header, body, .. } => {
                    let header = self.substitute(&header);
                    self.block(&mut stack, &context, &header, body)
                }
            };
            for frame in pushed.into_iter().rev() {
                if stack.len() >= FRAMES_MAX {
                    self.notes.push("scripts nested too deep".to_owned());
                    break;
                }
                stack.push(frame);
            }
        }
        self.notes.push("scripts too long".to_owned());
    }

    /// Replaces each `$Name$` whose name is defined by its value.
    fn substitute(&self, text: &str) -> String {
        if !text.contains('$') {
            return text.to_owned();
        }
        let mut out = String::new();
        let mut rest = text;
        for _ in 0..text.len() {
            let Some(start) = rest.find('$') else { break };
            let Some(length) = rest[start + 1..].find('$') else { break };
            let name = &rest[start + 1..start + 1 + length];
            match self.defines.get(&name.to_ascii_lowercase()) {
                Some(value) => {
                    out.push_str(&rest[..start]);
                    out.push_str(value);
                    rest = &rest[start + length + 2..];
                }
                None => {
                    out.push_str(&rest[..=start]);
                    rest = &rest[start + 1..];
                }
            }
        }
        out.push_str(rest);
        out
    }

    /// The frames an instruction opens (an included file or group), after doing what it says.
    fn instruction(&mut self, context: &Context, key: &str, arguments: &str) -> Vec<Frame> {
        let lowered = key.to_ascii_lowercase();
        match lowered.as_str() {
            "includefile" => {
                let pieces = split(arguments);
                let path = unquote(pieces.first().map_or("", String::as_str));
                let optional = pieces.iter().skip(1).any(|p| p.eq_ignore_ascii_case("optional"));
                return match self.statements_of(&path) {
                    Some(statements) => vec![frame(statements, context.clone())],
                    None => {
                        if !optional {
                            self.notes.push(format!("missing {path}"));
                        }
                        Vec::new()
                    }
                };
            }
            "includegroup" => {
                let pieces = split(arguments);
                let name = pieces.first().map(|p| p.to_ascii_lowercase()).unwrap_or_default();
                return self
                    .groups
                    .get(&name)
                    .map_or_else(Vec::new, |body| vec![frame(body.clone(), context.clone())]);
            }
            "define" | "redefine" => {
                let (name, value) =
                    arguments.split_once(char::is_whitespace).unwrap_or((arguments, ""));
                self.defines.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
                return Vec::new();
            }
            "setresource" => {
                let scope = arguments.trim().to_ascii_lowercase();
                if let Context::Component(id) = context {
                    self.scope_of.insert(*id, scope);
                }
                return Vec::new();
            }
            _ => {}
        }
        match context {
            Context::Component(id) => self.component_instruction(*id, &lowered, arguments),
            Context::Resource(scope) => self.resource_instruction(scope, &lowered, arguments),
            Context::Scheme => {
                if let Some(colour) = hex(arguments) {
                    self.scheme.insert(lowered, colour);
                }
            }
            Context::SkinRoot => self.skin_root_instruction(&lowered, arguments),
            Context::Skin(name) => self.skin_instruction(name, &lowered, arguments),
            Context::Image(name) => self.image_instruction(name, &lowered, arguments),
            Context::DefaultFont => {
                if lowered == "setdefaultfont" {
                    self.default_font = arguments.trim().trim_start_matches('@').to_owned();
                }
            }
        }
        Vec::new()
    }

    /// The frames a block opens.
    fn block(
        &mut self,
        stack: &mut [Frame],
        context: &Context,
        header: &str,
        body: Vec<Statement>,
    ) -> Vec<Frame> {
        let (words, groups) = match header.split_once(':') {
            Some((words, groups)) => (words, split(groups)),
            None => (header, Vec::new()),
        };
        let words: Vec<&str> = words.split_whitespace().collect();
        let first = words.first().map(|w| w.to_ascii_lowercase()).unwrap_or_default();
        let name = words.get(1).copied().unwrap_or("");
        let current = stack.last_mut().expect("the block's frame");
        match first.as_str() {
            "ifdefined" | "ifnotdefined" => {
                let defined = self.defines.get(&unquote(name).to_ascii_lowercase());
                let wanted = groups.first().map(|v| unquote(v));
                let holds = match (defined, wanted) {
                    (Some(value), Some(wanted)) => unquote(value).eq_ignore_ascii_case(&wanted),
                    (Some(_), None) => true,
                    (None, _) => false,
                };
                let run = holds == (first == "ifdefined");
                current.last_if = Some(run);
                return if run { vec![frame(body, context.clone())] } else { Vec::new() };
            }
            "else" => {
                let run = current.last_if == Some(false);
                current.last_if = None;
                return if run { vec![frame(body, context.clone())] } else { Vec::new() };
            }
            _ => current.last_if = None,
        }
        match first.as_str() {
            "groupdefine" => {
                self.groups.insert(name.to_ascii_lowercase(), body);
                Vec::new()
            }
            "resource" => vec![frame(body, Context::Resource(name.to_ascii_lowercase()))],
            "colorscheme" => vec![frame(body, Context::Scheme)],
            "wonskin" => vec![frame(body, Context::SkinRoot)],
            "font" => vec![frame(body, Context::DefaultFont)],
            "modify" => self.modify_block(context, name, body),
            "stretchimage" | "imagefilter" | "stretchcenterimage" => {
                self.image = Piece::default();
                vec![frame(body, Context::Image(name.to_owned()))]
            }
            _ => self.declaration(context, &words, &groups, body),
        }
    }

    fn modify_block(&mut self, context: &Context, path: &str, body: Vec<Statement>) -> Vec<Frame> {
        let Context::Component(this) = context else { return Vec::new() };
        match self.find_or_make(*this, path) {
            Some(target) => vec![frame(body, Context::Component(target))],
            None => {
                self.notes.push(format!("Modify: no {path}"));
                Vec::new()
            }
        }
    }

    /// A component declared, or a skin when inside the skin block.
    fn declaration(
        &mut self,
        context: &Context,
        words: &[&str],
        groups: &[String],
        body: Vec<Statement>,
    ) -> Vec<Frame> {
        let kind = words.first().copied().unwrap_or("");
        let name = words.get(1).copied().unwrap_or("");
        if matches!(context, Context::SkinRoot) {
            let skin = name.to_ascii_lowercase();
            let entry = self.skins.buttons.entry(skin.clone()).or_default();
            // A header button's skin is a `WONHeaderButton`, whose paddings start at 4 each
            // side (its constructor 007043e0) rather than a `WONButton`'s.
            if kind.eq_ignore_ascii_case("WONHeaderButtonSkin") {
                entry.text_padding = super::skin::HEADER_PADDING;
                entry.left_aligned = true;
            }
            return vec![frame(body, Context::Skin(skin))];
        }
        let Context::Component(parent) = context else { return Vec::new() };
        let Ok(id) = self.tree.add(kind, name, Some(*parent)) else {
            self.notes.push("too many components".to_owned());
            return Vec::new();
        };
        self.predefined(id);
        let mut frames = Vec::new();
        for group in groups {
            if let Some(statements) = self.groups.get(&group.to_ascii_lowercase()) {
                frames.push(frame(statements.clone(), Context::Component(id)));
            }
        }
        let mut own = frame(body, Context::Component(id));
        own.finish = Some(id);
        // The groups run first, then the body, which finishes the component.
        frames.push(own);
        frames
    }

    /// The parts some types make for themselves, which scripts reach by name.
    fn predefined(&mut self, id: Id) {
        let kind = self.tree.node(id).kind.to_ascii_lowercase();
        let parts: &[&str] = match kind.as_str() {
            "wontabctrl" => &["_ContainerLayout"],
            "woncombobox" => &["_InputBox", "_ListBox"],
            "wonlistctrl" => &["_Header", "_MultiListArea"],
            _ => &[],
        };
        for part in parts {
            // The list control's rows are drawn as any list's: by their kind.
            let kind = if *part == "_MultiListArea" { "MultiListArea" } else { "Component" };
            let _ = self.tree.add(kind, part, Some(id));
        }
    }

    /// A component by path from `this`, a missing last part made as a plain component (the
    /// lobby's types make parts the export does not show).
    fn find_or_make(&mut self, this: Id, path: &str) -> Option<Id> {
        if let Some(found) = self.tree.find(this, path) {
            return Some(found);
        }
        let (head, last) = path.rsplit_once('.').unwrap_or(("this", path));
        let holder = self.tree.find(this, head)?;
        last.starts_with('_').then(|| self.tree.add("Component", last, Some(holder)).ok())?
    }

    /// A component's block has ended: a control sizes itself by its text and skin each way
    /// no script sized it (a `Size`, `SetDesiredSize` or `SizeAtLeast`); containers keep the
    /// size their scripts and layouts give them.
    fn finish(&mut self, id: Id) {
        let kind = self.tree.node(id).kind.to_ascii_lowercase();
        let special = SPECIAL.contains(&kind.as_str()) || kind.ends_with("listctrl");
        let container = !self.tree.node(id).added.is_empty() && !special;
        let sizing = SELF_SIZING.contains(&kind.as_str()) || container;
        let (width, height) = if sizing { self.desired(id) } else { (0, 0) };
        let node = self.tree.node(id);
        let (fixed_width, fixed_height) = node.props.fixed;
        let (at_least_width, at_least_height) = node.props.at_least;
        let mut rect = node.rect;
        match fixed_width {
            Some(fixed) => rect.width = fixed,
            None if sizing && at_least_width == 0 => rect.width = width,
            None => {}
        }
        match fixed_height {
            Some(fixed) => rect.height = fixed,
            None if sizing && at_least_height == 0 => rect.height = height,
            None => {}
        }
        self.tree.resize(id, rect);
        self.finish_kind(id);
        self.tree.settle();
    }
}

/// The containers whose own finishing places their parts, which do not take the size of what
/// they hold.
const SPECIAL: [&str; 3] = ["wontabctrl", "splitter", "wonscrollcontainer"];

/// The types that size themselves when their block ends; a container holding components takes
/// their extent (`Container::GetDesiredSize` 006e13d0) **[likely: the player panel has no other
/// size]**.
const SELF_SIZING: [&str; 14] = [
    "label",
    "wonbutton",
    "wontabbutton",
    "wonheaderbuttonskin",
    "wonheaderbutton",
    "woncheckbox",
    "wonradiobutton",
    "woncombobox",
    "inputbox",
    "imagecomponent",
    "imagetextbutton",
    "crosspromotionbutton",
    "wonclosebutton",
    "roomlabelctrl",
];

/// A frame running statements in a context.
fn frame(statements: Vec<Statement>, context: Context) -> Frame {
    Frame { statements, at: 0, context, last_if: None, finish: None }
}

/// A colour written as six hex digits.
pub fn hex(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches("0x");
    let digits = digits.split_whitespace().next()?;
    if digits.is_empty() || digits.len() > 6 {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

/// A colour argument: hex digits or `(STD, Name)`, the colour scheme's entry.
pub fn colour(text: &str) -> Option<Colour> {
    let text = text.trim();
    if let Some(inner) = text.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        let pieces = split(inner);
        let name = pieces.get(1)?.to_ascii_lowercase();
        return Some(Colour::Scheme(name));
    }
    hex(text).map(Colour::Value)
}

pub fn boolean(text: &str) -> bool {
    matches!(text.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on")
}

pub fn align(text: &str) -> Align {
    match text.trim().to_ascii_lowercase().as_str() {
        "center" | "centre" => Align::Center,
        "right" | "bottom" => Align::End,
        _ => Align::Start,
    }
}

impl Build<'_> {
    /// A text argument: `@Key` through the resources, a quoted string, or the word itself.
    pub fn text(&self, this: Id, argument: &str) -> String {
        let argument = argument.trim();
        if let Some(key) = argument.strip_prefix('@') {
            return match self.lookup(this, key) {
                Some(Value::Text(text)) => text,
                _ => String::new(),
            };
        }
        unquote(argument)
    }

    /// A resource by key, from the scopes set for `this` and its containers, then the
    /// lobby's global scope.
    pub fn lookup(&self, this: Id, key: &str) -> Option<Value> {
        let key = key.trim().to_ascii_lowercase();
        let mut at = Some(this);
        for _ in 0..=self.tree.nodes.len() {
            let Some(id) = at else { break };
            if let Some(scope) = self.scope_of.get(&id)
                && let Some(value) = self.resources.get(scope).and_then(|s| s.get(&key))
            {
                return Some(value.clone());
            }
            at = self.tree.node(id).parent;
        }
        self.resources.get("lobbyglobal").and_then(|s| s.get(&key)).cloned()
    }

    /// A font resource by name, or the default font.
    pub fn font(&self, this: Id, name: &str) -> FontSpec {
        let name = if name.is_empty() { self.default_font.as_str() } else { name };
        match self.lookup(this, name.trim_start_matches('@')) {
            Some(Value::Font(font)) => font,
            _ => FontSpec { face: "Tahoma".to_owned(), bold: false, italic: false, points: 10 },
        }
    }

    /// Evaluates an integer expression from `this`, as `ParseIntExpression_0076e9c0` does:
    /// `+` and `-` bind loosest, `*` and `/` tighter, both left to right, and a parenthesised
    /// expression is a term (dreXmod's `0 - (Option9.Position.Width / 2)`). Quotients truncate
    /// toward zero, as `idiv` does. A division by zero, an unknown term or a value past an
    /// `i32` is no value (the original throws on the first two).
    pub fn expression(&self, this: Id, text: &str) -> Option<i32> {
        let tokens = tokens(text)?;
        // Operands and pending operators: an explicit stack rather than the original's
        // recursion. `n` is a leading minus.
        let mut values: Vec<i32> = Vec::new();
        let mut operators: Vec<char> = Vec::new();
        let mut operand = true;
        for token in &tokens {
            match token {
                Token::Open if operand => operators.push('('),
                Token::Close if !operand => {
                    for _ in 0..=operators.len() {
                        match operators.pop()? {
                            '(' => break,
                            operator => apply(&mut values, operator)?,
                        }
                    }
                }
                Token::Operator('-') if operand => operators.push('n'),
                Token::Operator(operator) if !operand => {
                    for _ in 0..=operators.len() {
                        match operators.last() {
                            Some(&top) if top != '(' && rank(top) >= rank(*operator) => {
                                operators.pop();
                                apply(&mut values, top)?;
                            }
                            _ => break,
                        }
                    }
                    operators.push(*operator);
                    operand = true;
                }
                Token::Term(term) if operand => {
                    values.push(self.term(this, term)?);
                    operand = false;
                }
                _ => return None,
            }
        }
        if operand {
            return None;
        }
        for _ in 0..=operators.len() {
            let Some(operator) = operators.pop() else { break };
            if operator == '(' {
                return None;
            }
            apply(&mut values, operator)?;
        }
        assert!(operators.is_empty(), "every operator applied");
        (values.len() == 1).then(|| values[0])
    }

    fn term(&self, this: Id, term: &str) -> Option<i32> {
        if let Ok(number) = term.parse::<i32>() {
            return Some(number);
        }
        let (path, measure) = term.rsplit_once('.')?;
        if let Some(id) = self.tree.find(this, path) {
            return self.tree.measure(id, measure);
        }
        let piece = self.skins.exports.get(&path.to_ascii_lowercase())?;
        let (width, height) = self.measure.image_size(&piece.path)?;
        let size =
            if piece.region[2] > 0 { (piece.region[2], piece.region[3]) } else { (width, height) };
        match measure.to_ascii_lowercase().as_str() {
            "width" => Some(size.0),
            "height" => Some(size.1),
            _ => None,
        }
    }
}

/// A piece of an expression.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    /// A number or a `path.measure` (`FUN_0076e3a0` reads letters, digits, `@`, `_` and `.`).
    Term(String),
    Operator(char),
    Open,
    Close,
}

/// An expression's tokens, or none for an empty one.
fn tokens(text: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        let token = match c {
            '+' | '-' | '*' | '/' => Some(Token::Operator(c)),
            '(' => Some(Token::Open),
            ')' => Some(Token::Close),
            _ => None,
        };
        if token.is_some() || c.is_whitespace() {
            if !current.is_empty() {
                tokens.push(Token::Term(core::mem::take(&mut current)));
            }
            tokens.extend(token);
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        tokens.push(Token::Term(current));
    }
    assert!(tokens.len() <= text.len(), "a token takes a character at least");
    (!tokens.is_empty()).then_some(tokens)
}

/// How tightly an operator binds: sums, then products, then a leading minus.
fn rank(operator: char) -> u8 {
    match operator {
        '+' | '-' => 1,
        '*' | '/' => 2,
        _ => 3,
    }
}

/// Applies an operator to the operands on top of the stack.
fn apply(values: &mut Vec<i32>, operator: char) -> Option<()> {
    let right = values.pop()?;
    let value = if operator == 'n' {
        right.checked_neg()?
    } else {
        let left = values.pop()?;
        match operator {
            '+' => left.checked_add(right)?,
            '-' => left.checked_sub(right)?,
            '*' => left.checked_mul(right)?,
            // `checked_div` is none for a zero divisor, and truncates toward zero.
            _ => left.checked_div(right)?,
        }
    };
    values.push(value);
    Some(())
}

impl Build<'_> {
    fn resource_instruction(&mut self, scope: &str, key: &str, arguments: &str) {
        let (name, value) = arguments.split_once(char::is_whitespace).unwrap_or((arguments, ""));
        let value = value.trim().trim_end_matches(',');
        let entry = match key {
            "string" | "codestring" => Value::Text(unquote(value)),
            "image" | "codeimage" => Value::Image(unquote(value)),
            "sound" | "codesound" => Value::Sound(unquote(value)),
            "controlid" => Value::ControlId,
            "font" => {
                let pieces = split(value);
                let style = pieces.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
                Value::Font(FontSpec {
                    face: pieces.first().cloned().unwrap_or_default(),
                    bold: style.contains("bold"),
                    italic: style.contains("italic"),
                    points: pieces.get(2).and_then(|s| s.trim().parse().ok()).unwrap_or(10),
                })
            }
            _ => return,
        };
        let key = match entry {
            Value::ControlId => format!("id_{}", name.trim().to_ascii_lowercase()),
            _ => name.trim().to_ascii_lowercase(),
        };
        let table = self.resources.entry(scope.to_owned()).or_default();
        // An image shares its key with a string (`PingFailed`): it is kept under its own too.
        if matches!(entry, Value::Image(_)) {
            table.entry(format!("image:{key}")).or_insert_with(|| entry.clone());
        }
        // The first definition wins (AddResource_0077d800).
        table.entry(key).or_insert(entry);
    }

    fn skin_root_instruction(&mut self, key: &str, arguments: &str) {
        let pieces = split(arguments);
        let first = pieces.first().map(|p| unquote(p).to_ascii_lowercase()).unwrap_or_default();
        let second = pieces.get(1).map(|p| p.to_ascii_lowercase()).unwrap_or_default();
        match key {
            "addbuttontype" => {
                self.skins.roles.insert(first, second);
            }
            "setpushbutton" | "setheaderbutton" | "setcheckbox" | "setradiobutton"
            | "settabbutton" | "setclosebutton" | "setcombobutton" => {
                self.skins.roles.insert(key.trim_start_matches("set").to_owned(), first);
            }
            _ => {}
        }
    }

    fn skin_instruction(&mut self, skin: &str, key: &str, arguments: &str) {
        let pieces = split(arguments);
        let root = self.root;
        let number =
            |i: usize| pieces.get(i).and_then(|p| p.trim().parse::<i32>().ok()).unwrap_or(0);
        let export = |build: &Build<'_>, text: &str| {
            let name = text.trim().trim_start_matches('@').to_ascii_lowercase();
            build.skins.exports.get(name.trim_start_matches("cfg_")).cloned()
        };
        match key {
            "buttonstate" => {
                let (Some(state), Some(piece)) = (
                    pieces.first().and_then(|p| State::parse(p)),
                    pieces.get(1).and_then(|p| export(self, p)),
                ) else {
                    return;
                };
                let colour = pieces.get(2).and_then(|p| hex(p));
                let entry = self.skins.buttons.entry(skin.to_owned()).or_default();
                entry.states.insert(state, (piece, colour));
            }
            "buttonstates" => {
                let states = [State::Normal, State::Over, State::Pressed, State::Disabled];
                for (state, piece) in states.iter().zip(&pieces) {
                    if let Some(piece) = export(self, piece) {
                        let entry = self.skins.buttons.entry(skin.to_owned()).or_default();
                        entry.states.insert(*state, (piece, None));
                    }
                }
            }
            "componentflags" => {
                let entry = self.skins.buttons.entry(skin.to_owned()).or_default();
                entry.translucent = super::skin::translucent(arguments, entry.translucent);
            }
            "textpadding" => {
                let padding = [number(0), number(1), number(2), number(3)];
                self.skins.buttons.entry(skin.to_owned()).or_default().text_padding = padding;
            }
            "horztextpad" => {
                // The left padding, and the right one when a second value is given (the
                // skin config at 0078328b) [sure].
                let left = pieces.first().and_then(|p| self.expression(root, p)).unwrap_or(0);
                let right = pieces.get(1).and_then(|p| self.expression(root, p));
                let entry = self.skins.buttons.entry(skin.to_owned()).or_default();
                entry.text_padding[0] = left;
                entry.text_padding[2] = right.unwrap_or(entry.text_padding[2]);
            }
            "scaleimage" => {
                self.skins.buttons.entry(skin.to_owned()).or_default().scale_image =
                    boolean(arguments);
            }
            "font" => {
                let font = arguments.trim().trim_start_matches('@').to_owned();
                self.skins.buttons.entry(skin.to_owned()).or_default().font = font;
            }
            "frame" if skin == "tabctrl" => self.skins.tab_frame = export(self, arguments),
            "image" if skin == "dialogback" => self.skins.dialog_back = export(self, arguments),
            "borders" if skin == "dialogback" => {
                self.skins.dialog_pads = [number(0), number(1), number(2), number(3)];
            }
            _ => {}
        }
    }

    fn image_instruction(&mut self, name: &str, key: &str, arguments: &str) {
        let pieces = split(arguments);
        let number =
            |i: usize| pieces.get(i).and_then(|p| p.trim().parse::<i32>().ok()).unwrap_or(0);
        match key {
            "src" => self.image.path = unquote(arguments),
            "borders" => {
                self.image.borders = Some([number(0), number(1), number(2), number(3)]);
            }
            "size" => {
                let size = (number(0), number(1));
                self.image.size = (size.0 > 0 && size.1 > 0).then_some(size);
            }
            "skipcenter" => self.image.skip_center = boolean(arguments),
            "multicropexport" | "multihorzcrop" => {
                let count = number(0).max(1);
                let (path, prefix) = if key == "multicropexport" {
                    (unquote(pieces.get(1).map_or("", String::as_str)), pieces.get(2))
                } else {
                    (self.image.path.clone(), pieces.get(1))
                };
                let prefix = prefix.map(|p| p.to_ascii_lowercase()).unwrap_or_default();
                let size = self.measure.image_size(&path).unwrap_or((0, 0));
                for index in 0..count.min(256) {
                    let region = cut([0, 0, size.0, size.1], count, index);
                    let piece = Piece { path: path.clone(), region, ..self.image.clone() };
                    self.skins.exports.insert(format!("{prefix}{}", index + 1), piece);
                }
            }
            "multiexport" => {
                let base = pieces.get(1).map(|p| p.trim_start_matches('@').to_ascii_lowercase());
                let base = base.unwrap_or_default();
                let base = base.trim_start_matches("cfg_");
                let prefix = pieces.get(2).map(|p| p.to_ascii_lowercase()).unwrap_or_default();
                for index in 0..number(0).clamp(0, 256) {
                    let source = format!("{base}{}", number(3) + index);
                    if let Some(piece) = self.skins.exports.get(&source).cloned() {
                        let piece = Piece { borders: self.image.borders, ..piece };
                        self.skins.exports.insert(format!("{prefix}{}", index + 1), piece);
                    }
                }
            }
            _ => {}
        }
        // A named image block exports itself as it stands.
        if !name.is_empty() && !self.image.path.is_empty() {
            self.skins.exports.insert(name.to_ascii_lowercase(), self.image.clone());
        }
    }
}

impl Build<'_> {
    /// A layout target or reference by path, with `this` for the container.
    fn component(&self, this: Id, path: &str) -> Option<Id> {
        self.tree.find(this, path.trim())
    }

    fn add_layout(&mut self, this: Id, layout: Layout) {
        self.tree.run(&layout);
        self.tree.node_mut(this).layouts.push(layout);
        self.tree.settle();
    }

    /// `Layout:`, `ChainLayout:` and `RepeatLayout:` (`ParseLayoutInstruction_00773d00`): a
    /// chain lays its target against the last one with the last flags, and keeps the last
    /// offsets when it gives none; a repeat lays another target against the same reference.
    fn child_layout(&mut self, this: Id, key: &str, arguments: &str) {
        let pieces = split(arguments);
        let Some(target) = pieces.first().and_then(|p| self.component(this, p)) else {
            self.notes.push(format!("{key}: no {}", pieces.first().map_or("", String::as_str)));
            return;
        };
        let (flags, reference, offsets_from) = if key == "layout" {
            let flags = pieces.get(1).map_or(0, |p| {
                p.split_whitespace().filter_map(tree::layout_flag).fold(0, |a, f| a | f)
            });
            let reference = pieces.get(2).and_then(|p| self.component(this, p));
            (flags, reference, 3)
        } else {
            let chain = self.chain.get(&this).copied().unwrap_or((None, 0, [0; 4]));
            (chain.1, chain.0, 1)
        };
        let Some(reference) = reference else {
            self.notes.push(format!("{key}: no reference in `{arguments}`"));
            return;
        };
        let last = self.chain.get(&this).map_or([0; 4], |c| c.2);
        let mut offsets = if key == "layout" { [0; 4] } else { last };
        let given: Vec<&String> = pieces.iter().skip(offsets_from).collect();
        if !given.is_empty() {
            offsets = [0; 4];
            for (slot, text) in offsets.iter_mut().zip(given) {
                *slot = self.expression(this, text).unwrap_or(0);
            }
        }
        let layout = Layout::Child { target, reference, flags, offsets };
        self.add_layout(this, layout);
        let next = if key == "repeatlayout" { reference } else { target };
        self.chain.insert(this, (Some(next), flags, offsets));
    }
}

impl Build<'_> {
    /// The instructions a component's block may hold.
    fn component_instruction(&mut self, this: Id, key: &str, arguments: &str) {
        match key {
            "layout" | "chainlayout" | "repeatlayout" => self.child_layout(this, key, arguments),
            "samesizelayout" | "samewidthlayout" | "sameheightlayout" => {
                let targets: Vec<Id> =
                    split(arguments).iter().filter_map(|p| self.component(this, p)).collect();
                let (width, height) = match key {
                    "samesizelayout" => (true, true),
                    "samewidthlayout" => (true, false),
                    _ => (false, true),
                };
                self.add_layout(this, Layout::SameSize { targets, width, height });
            }
            "centerlayout" | "horzcenterlayout" | "vertcenterlayout" => {
                let pieces = split(arguments);
                let Some(reference) = pieces.first().and_then(|p| self.component(this, p)) else {
                    return;
                };
                let targets = pieces[1..].iter().filter_map(|p| self.component(this, p)).collect();
                let horizontal = key != "vertcenterlayout";
                let vertical = key != "horzcenterlayout";
                let layout = Layout::Center { reference, targets, horizontal, vertical };
                self.add_layout(this, layout);
            }
            "clearrightlayout" => {
                let pieces = split(arguments);
                let target = pieces.first().and_then(|p| self.component(this, p));
                let dx = pieces.get(1).and_then(|p| self.expression(this, p)).unwrap_or(0);
                let others = pieces.iter().skip(2).filter_map(|p| self.component(this, p));
                let others: Vec<Id> = others.collect();
                match target {
                    Some(target) => {
                        self.add_layout(this, Layout::ClearRight { target, dx, others })
                    }
                    None => {
                        self.notes.push(format!("ClearRightLayout: no target in `{arguments}`"))
                    }
                }
            }
            "nooverlaplayout" => {
                let pieces = split(arguments);
                let target = pieces.first().and_then(|p| self.component(this, p));
                let reference = pieces.get(2).and_then(|p| self.component(this, p));
                let dx = pieces.get(3).and_then(|p| self.expression(this, p)).unwrap_or(0);
                if let (Some(target), Some(reference)) = (target, reference) {
                    self.add_layout(this, Layout::NoOverlap { target, reference, dx });
                }
            }
            "newlayoutpoint" => {
                // A bare component at 0, 0 sized 0 by 0, added to the container
                // (`NewLayoutPoint` 00774ec0: `Component::SetPosSize(0, 0, 0, 0)` and
                // `Container::AddChild` 006e1200). Only a layout or the screen's own code
                // moves it (`won::tree::Layout::RootScreen`).
                for name in split(arguments) {
                    if let Ok(point) = self.tree.add("LayoutPoint", &name, Some(this)) {
                        self.tree.node_mut(this).added.push(point);
                        self.tree.node_mut(point).shown_in = Some(this);
                        assert_eq!(self.tree.node(point).rect, tree::Rect::default(), "at 0, 0");
                    }
                }
            }
            "add" => {
                for path in split(arguments) {
                    match self.component(this, &path) {
                        Some(child) => {
                            self.tree.node_mut(this).added.retain(|&c| c != child);
                            self.tree.node_mut(this).added.push(child);
                            self.tree.node_mut(child).shown_in = Some(this);
                        }
                        None => self.notes.push(format!("Add: no {path}")),
                    }
                }
            }
            "mapcomponent" => self.map_component(this, arguments),
            "modify" => {
                let pieces = split(arguments);
                if let (Some(path), Some(property)) = (pieces.first(), pieces.get(1)) {
                    let value = pieces[2..].join(",");
                    if let Some(target) = self.find_or_make(this, path) {
                        self.component_instruction(target, &property.to_ascii_lowercase(), &value);
                    }
                }
            }
            _ => self.property(this, key, arguments),
        }
    }

    /// `MapComponent: Container` puts this component in that container under its own name;
    /// `MapComponent: Path, Name` puts the component at the path in this one under the name.
    fn map_component(&mut self, this: Id, arguments: &str) {
        let pieces = split(arguments);
        match pieces.as_slice() {
            [container] => {
                if let Some(container) = self.component(this, container) {
                    let name = self.tree.node(this).name.to_ascii_lowercase();
                    self.tree.node_mut(container).names.insert(name, this);
                }
            }
            [path, name] => {
                let (path, name) = (path.clone(), name.clone());
                let (holder, name) = match name.rsplit_once('.') {
                    Some((head, last)) => (self.component(this, head), last.to_owned()),
                    None => (Some(this), name),
                };
                if let (Some(source), Some(holder)) = (self.component(this, &path), holder) {
                    self.tree.node_mut(holder).names.insert(name.to_ascii_lowercase(), source);
                }
            }
            _ => {}
        }
    }
}
