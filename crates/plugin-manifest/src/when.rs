//! The `when` clause of a contributed action: the parse and type check
//! [`crate::parse`] makes on it.
//!
//! The grammar, and the cases every implementation answers the same way,
//! are `tests/golden/when-cases.json`. This accepts exactly the clauses
//! that grammar and its typing rules allow. Nothing here evaluates a
//! clause: the app does that (`app/src/plugins/when.ts`).

use crate::MAX_WHEN_BYTES;

/// The static type of an operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Type {
    Number,
    String,
    Boolean,
    /// A set of strings: usable only on the right of `in`.
    Set,
}

impl Type {
    fn name(self) -> &'static str {
        match self {
            Type::Number => "a number",
            Type::String => "a string",
            Type::Boolean => "true or false",
            Type::Set => "a set",
        }
    }
}

/// The names a clause may read, each with its type. Identifiers may be
/// added later; none is ever removed.
const IDENTIFIERS: &[(&str, Type)] = &[
    ("selection.count", Type::Number),
    ("selection.kind", Type::String),
    ("selection.kinds", Type::Set),
    ("context.depth", Type::Number),
    ("context.kind", Type::String),
    ("tool.active", Type::String),
    ("document.saved", Type::Boolean),
    ("platform", Type::String),
];

/// Operators and brackets, each longer one ahead of its prefix.
const SYMBOLS: &[(&str, Token)] = &[
    ("||", Token::Or),
    ("&&", Token::And),
    ("==", Token::Compare),
    ("!=", Token::Compare),
    ("!", Token::Not),
    ("(", Token::Open),
    (")", Token::Close),
    ("[", Token::ListOpen),
    ("]", Token::ListClose),
    (",", Token::Comma),
];

/// The most digits a number may have.
const MAX_DIGITS: usize = 9;

/// One token. Only what the check needs is kept: no values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    Or,
    And,
    /// `==` or `!=`, which are typed alike.
    Compare,
    Not,
    Open,
    Close,
    ListOpen,
    ListClose,
    Comma,
    In,
    /// A string literal: the only thing a list may hold.
    Text,
    /// A number, `true`, `false` or an identifier.
    Operand(Type),
}

/// Checks a clause; the error says what is wrong with it.
pub(crate) fn check(source: &str) -> Result<(), String> {
    if source.len() > MAX_WHEN_BYTES {
        return Err(format!("it is longer than {MAX_WHEN_BYTES} bytes"));
    }
    let tokens = lex(source)?;
    if tokens.is_empty() {
        return Err("it is empty".to_string());
    }
    let mut parser = Parser {
        tokens: &tokens,
        at: 0,
    };
    parser.expr()?;
    match parser.peek() {
        None => Ok(()),
        Some(Token::Compare | Token::In) => {
            Err("a comparison cannot follow another comparison or a bracket".to_string())
        }
        Some(Token::Close) => Err("a \")\" has no \"(\" before it".to_string()),
        Some(_) => Err("an operator is missing".to_string()),
    }
}

/// The tokens of a clause. Space and tab separate them.
fn lex(source: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut rest = source.trim_start_matches([' ', '\t']);
    while !rest.is_empty() {
        let (token, after) = next_token(rest)?;
        tokens.push(token);
        rest = after.trim_start_matches([' ', '\t']);
    }
    Ok(tokens)
}

/// The token at the start of `rest`, which is not empty, and what follows.
fn next_token(rest: &str) -> Result<(Token, &str), String> {
    if let Some(found) = SYMBOLS
        .iter()
        .find_map(|&(symbol, token)| Some((token, rest.strip_prefix(symbol)?)))
    {
        return Ok(found);
    }
    let mut chars = rest.chars();
    let first = chars.next().unwrap_or_default();
    match first {
        '\'' | '"' => Ok((Token::Text, string(chars.as_str(), first)?)),
        '-' | '0'..='9' => {
            let digits = if first == '-' { chars.as_str() } else { rest };
            let count = digits.bytes().take_while(u8::is_ascii_digit).count();
            if !(1..=MAX_DIGITS).contains(&count) {
                return Err(format!("a number has 1 to {MAX_DIGITS} digits"));
            }
            Ok((Token::Operand(Type::Number), &digits[count..]))
        }
        c if c.is_ascii_alphabetic() || c == '_' => {
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
                .unwrap_or(rest.len());
            let (word, after) = rest.split_at(end);
            let token = match word {
                "true" | "false" => Token::Operand(Type::Boolean),
                "in" => Token::In,
                _ => IDENTIFIERS
                    .iter()
                    .find(|(name, _)| *name == word)
                    .map(|&(_, kind)| Token::Operand(kind))
                    .ok_or_else(|| format!("\"{word}\" is not a name it can use"))?,
            };
            Ok((token, after))
        }
        other => Err(format!("{other:?} is not part of its language")),
    }
}

/// What follows the string whose opening `quote` came before `body`.
fn string(body: &str, quote: char) -> Result<&str, String> {
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c == quote {
            return Ok(chars.as_str());
        }
        if c == '\\' && !matches!(chars.next(), Some('\\' | '\'' | '"')) {
            return Err("a string holds an escape other than \\\\, \\' and \\\"".to_string());
        }
    }
    Err("a string is not closed".to_string())
}

/// Recursive descent over the grammar. It recurses only through brackets,
/// so [`MAX_WHEN_BYTES`] bounds its depth.
struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<Token> {
        self.tokens.get(self.at).copied()
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.peek();
        self.at += usize::from(token.is_some());
        token
    }

    fn eat(&mut self, token: Token) -> bool {
        let found = self.peek() == Some(token);
        self.at += usize::from(found);
        found
    }

    /// `expr := and ( '||' and )*`
    fn expr(&mut self) -> Result<(), String> {
        loop {
            self.and()?;
            if !self.eat(Token::Or) {
                return Ok(());
            }
        }
    }

    /// `and := unary ( '&&' unary )*`
    fn and(&mut self) -> Result<(), String> {
        loop {
            self.unary()?;
            if !self.eat(Token::And) {
                return Ok(());
            }
        }
    }

    /// `unary := '!' unary | '(' expr ')' | compare`
    fn unary(&mut self) -> Result<(), String> {
        while self.eat(Token::Not) {}
        if !self.eat(Token::Open) {
            return self.compare();
        }
        self.expr()?;
        if !self.eat(Token::Close) {
            return Err("a \"(\" is not closed".to_string());
        }
        Ok(())
    }

    /// `compare := operand ( ( '==' | '!=' ) operand | 'in' set )?`
    fn compare(&mut self) -> Result<(), String> {
        let left = self.operand()?;
        if self.eat(Token::Compare) {
            let right = self.operand()?;
            if left == Type::Set || right == Type::Set {
                return Err("a set cannot be compared; use \"in\"".to_string());
            }
            if left != right {
                return Err(format!("it compares {} with {}", left.name(), right.name()));
            }
        } else if self.eat(Token::In) {
            if left != Type::String {
                return Err(format!(
                    "\"in\" needs a string on its left, not {}",
                    left.name()
                ));
            }
            self.set()?;
        } else if left == Type::Set {
            return Err("a set can only be on the right of \"in\"".to_string());
        }
        Ok(())
    }

    fn operand(&mut self) -> Result<Type, String> {
        match self.next() {
            Some(Token::Text) => Ok(Type::String),
            Some(Token::Operand(kind)) => Ok(kind),
            _ => Err("a value is missing".to_string()),
        }
    }

    /// The right of `in`: a list of string literals, or a set's name.
    fn set(&mut self) -> Result<(), String> {
        match self.next() {
            Some(Token::Operand(Type::Set)) => Ok(()),
            Some(Token::ListOpen) => self.list(),
            _ => Err("\"in\" needs a list or a set on its right".to_string()),
        }
    }

    /// `list := '[' ( string ( ',' string )* )? ']'`, after the `[`.
    fn list(&mut self) -> Result<(), String> {
        if self.eat(Token::ListClose) {
            return Ok(());
        }
        loop {
            if !self.eat(Token::Text) {
                return Err("a list holds quoted strings only".to_string());
            }
            if self.eat(Token::ListClose) {
                return Ok(());
            }
            if !self.eat(Token::Comma) {
                return Err("a list needs \",\" or \"]\" after each string".to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The identifiers and their types are the ones the shared cases list.
    #[test]
    fn identifiers_match_the_shared_list() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../tests/golden/when-cases.json")).unwrap();
        let listed = cases["_about"]["identifiers"].as_object().unwrap();
        assert_eq!(listed.len(), IDENTIFIERS.len());
        for (name, kind) in IDENTIFIERS {
            let prefix = match kind {
                Type::Number => "number:",
                Type::String => "string:",
                Type::Boolean => "boolean:",
                Type::Set => "set of strings:",
            };
            let about = listed[*name].as_str().unwrap();
            assert!(about.starts_with(prefix), "{name}: {about}");
        }
    }

    #[test]
    fn bad_tokens_are_refused() {
        for bad in [
            "",
            " \t ",
            "selection.size == 1",
            "selection.count > 0",
            "selection.count = 1",
            "true & false",
            "selection.count == 1.5",
            "selection.count == - 1",
            "selection.count == 1000000000",
            "tool.active == 'open",
            "tool.active == 'a\\nb'",
            "tool.active == 'a\\",
            "true\nfalse",
            "TRUE",
        ] {
            assert!(check(bad).is_err(), "{bad:?}");
        }
        assert!(check(&format!("'{}'", "a".repeat(MAX_WHEN_BYTES - 1))).is_err());
    }
}
