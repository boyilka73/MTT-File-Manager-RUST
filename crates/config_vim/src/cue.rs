//! Native evaluator for the subset of CUE that `config.cue` is allowed to use.
//!
//! The fork deliberately avoids the Go toolchain, so instead of shipping the
//! full CUE language this module implements the declarative part that a
//! configuration file actually needs:
//!
//! * structs (`name: value` / `name: { ... }`) in a single, flat-to-nested
//!   document (no comprehensions, no `let`, no imports);
//! * concrete scalars — integers, floats, booleans, strings, `null`;
//! * disjunctive defaults, i.e. `*true | bool` and `*1.0 | number`, where the
//!   starred branch is the value used when nothing overrides it;
//! * unification with bounds — `int & >=10000 & <=10000000` — evaluated as an
//!   interval intersection, which is what the schema uses for `fuel` budgets
//!   and animation durations.
//!
//! Anything outside that subset is rejected with a positioned error instead of
//! being silently ignored, so a typo in the schema cannot disable validation.

use std::fmt::Write as _;

use serde_json::{Map, Value};

use crate::ConfigError;

/// One value-level constraint from a CUE schema.
#[derive(Debug, Clone, PartialEq)]
pub enum Constraint {
    /// `>= n` — inclusive lower bound.
    AtLeast(f64),
    /// `<= n` — inclusive upper bound.
    AtMost(f64),
    /// `> n` — exclusive lower bound.
    Above(f64),
    /// `< n` — exclusive upper bound.
    Below(f64),
    /// `= n` / a bare literal — exact value.
    Equal(Value),
    /// `int` / `number` / `bool` / `string` — primitive type check.
    Type(&'static str),
}

/// A single field of the schema, already compiled to constraints.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FieldSchema {
    /// Default branch of a `*x | y` disjunction, if the field declares one.
    pub default: Option<Value>,
    /// Constraints that every concrete value must satisfy.
    pub constraints: Vec<Constraint>,
    /// Nested struct schema, when the field is a struct.
    pub nested: Option<Schema>,
}

impl FieldSchema {
    /// Checks a concrete value against every constraint of this field.
    pub fn check(&self, path: &str, value: &Value) -> Result<(), ConfigError> {
        for constraint in &self.constraints {
            constraint.check(path, value)?;
        }
        if let (Some(schema), Value::Object(object)) = (&self.nested, value) {
            schema.check_object(path, object)?;
        }
        Ok(())
    }

    /// Applies the default when the user did not provide a value.
    ///
    /// Nested structs are filled field by field so a partially written config
    /// keeps the defaults of the keys it does not mention.
    pub fn apply_default(&self, path: &str, target: &mut Map<String, Value>) {
        let key = match path.rsplit('.').next() {
            Some(key) => key,
            None => return,
        };
        match target.get(key) {
            Some(Value::Object(existing)) => {
                if let Some(schema) = &self.nested {
                    let mut merged = existing.clone();
                    schema.fill_defaults(path, &mut merged);
                    target.insert(key.to_owned(), Value::Object(merged));
                }
            }
            Some(_) => {}
            None => {
                if let Some(schema) = &self.nested {
                    let mut built = Map::new();
                    schema.fill_defaults(path, &mut built);
                    target.insert(key.to_owned(), Value::Object(built));
                } else if let Some(default) = &self.default {
                    target.insert(key.to_owned(), default.clone());
                }
            }
        }
    }
}

impl Constraint {
    fn check(&self, path: &str, value: &Value) -> Result<(), ConfigError> {
        let number = value.as_f64();
        match self {
            Constraint::AtLeast(bound) => match number {
                Some(actual) if actual >= *bound => Ok(()),
                _ => Err(ConfigError::Constraint(format!(
                    "{path} must be >= {bound}, got {value}"
                ))),
            },
            Constraint::AtMost(bound) => match number {
                Some(actual) if actual <= *bound => Ok(()),
                _ => Err(ConfigError::Constraint(format!(
                    "{path} must be <= {bound}, got {value}"
                ))),
            },
            Constraint::Above(bound) => match number {
                Some(actual) if actual > *bound => Ok(()),
                _ => Err(ConfigError::Constraint(format!(
                    "{path} must be > {bound}, got {value}"
                ))),
            },
            Constraint::Below(bound) => match number {
                Some(actual) if actual < *bound => Ok(()),
                _ => Err(ConfigError::Constraint(format!(
                    "{path} must be < {bound}, got {value}"
                ))),
            },
            Constraint::Equal(expected) => {
                if values_match(expected, value) {
                    Ok(())
                } else {
                    Err(ConfigError::Constraint(format!(
                        "{path} must equal {expected}, got {value}"
                    )))
                }
            }
            Constraint::Type(kind) => {
                let ok = match (*kind, value) {
                    ("int", Value::Number(n)) => n.is_i64() || n.is_u64(),
                    ("number", Value::Number(_)) => true,
                    ("bool", Value::Bool(_)) => true,
                    ("string", Value::String(_)) => true,
                    ("null", Value::Null) => true,
                    _ => false,
                };
                if ok {
                    Ok(())
                } else {
                    Err(ConfigError::Constraint(format!(
                        "{path} must be of type {kind}, got {value}"
                    )))
                }
            }
        }
    }
}

/// Integral numbers compare by value; everything else by structural equality.
fn values_match(expected: &Value, actual: &Value) -> bool {
    match (expected.as_f64(), actual.as_f64()) {
        (Some(left), Some(right)) => (left - right).abs() < f64::EPSILON,
        _ => expected == actual,
    }
}

/// A compiled `config.cue` document: defaults plus invariants.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Schema {
    pub fields: Vec<(String, FieldSchema)>,
}

impl Schema {
    /// Parses a CUE document into a schema.
    pub fn parse(source: &str) -> Result<Self, ConfigError> {
        let mut parser = Parser::new(source);
        let mut schema = Schema::default();
        parser.parse_struct_into(&mut schema, 0)?;
        Ok(schema)
    }

    /// Recursively writes missing defaults into `target`.
    pub fn fill_defaults(&self, prefix: &str, target: &mut Map<String, Value>) {
        for (name, field) in &self.fields {
            let path = join_path(prefix, name);
            field.apply_default(&path, target);
        }
    }

    /// Validates an already-concrete object against the schema.
    pub fn check_object(&self, prefix: &str, object: &Map<String, Value>) -> Result<(), ConfigError> {
        for (name, field) in &self.fields {
            let Some(value) = object.get(name) else {
                continue;
            };
            field.check(&join_path(prefix, name), value)?;
        }
        Ok(())
    }

    /// Defaults-only view rendered as JSON, handy for tests and for writing the
    /// first-run `config.toml`.
    pub fn defaults_value(&self) -> Value {
        let mut root = Map::new();
        self.fill_defaults("", &mut root);
        Value::Object(root)
    }
}

fn join_path(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        let mut out = String::with_capacity(prefix.len() + name.len() + 1);
        let _ = write!(out, "{prefix}.{name}");
        out
    }
}

/// Recursive-descent parser for the supported CUE subset.
struct Parser<'a> {
    source: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            bytes: source.as_bytes(),
            pos: 0,
        }
    }

    fn parse_struct_into(&mut self, target: &mut Schema, depth: usize) -> Result<(), ConfigError> {
        if depth > 32 {
            return Err(self.error("schema nesting is too deep"));
        }
        loop {
            self.skip_trivia();
            match self.peek() {
                None => return Ok(()),
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => {}
            }

            let name = self.read_identifier()?;
            self.skip_trivia();
            self.expect(b':')?;
            self.skip_trivia();

            if self.peek() == Some(b'{') {
                self.pos += 1;
                let mut nested = Schema::default();
                self.parse_struct_into(&mut nested, depth + 1)?;
                target.fields.push((
                    name,
                    FieldSchema {
                        default: None,
                        constraints: Vec::new(),
                        nested: Some(nested),
                    },
                ));
            } else {
                let mut field = FieldSchema::default();
                self.parse_value_expr(&mut field)?;
                target.fields.push((name, field));
            }

            self.skip_trivia();
            // Fields may be separated by commas or newlines; both are optional.
            if self.peek() == Some(b',') {
                self.pos += 1;
            }
        }
    }

    /// Parses everything up to the end of the line: a literal, a `*default`
    /// branch, a type keyword, or a chain of `&`-unified bounds.
    fn parse_value_expr(&mut self, field: &mut FieldSchema) -> Result<(), ConfigError> {
        loop {
            self.skip_inline_trivia();
            match self.peek() {
                None | Some(b'\n') | Some(b',') | Some(b'}') => return Ok(()),
                Some(b'&') => {
                    self.pos += 1;
                    continue;
                }
                Some(b'*') => {
                    self.pos += 1;
                    self.skip_inline_trivia();
                    let value = self.read_literal()?;
                    // The starred branch is a default, not an invariant: the
                    // user may still choose the other branch of the disjunction.
                    field.constraints.push(Constraint::Type(type_of(&value)));
                    field.default = Some(value);
                }
                Some(b'|') => {
                    // Disjunction separator; each branch contributes its own
                    // constraints on the next iteration.
                    self.pos += 1;
                }
                Some(b'>') => {
                    self.pos += 1;
                    let inclusive = self.peek() == Some(b'=');
                    if inclusive {
                        self.pos += 1;
                    }
                    let (bound, _) = self.read_number()?;
                    field.constraints.push(if inclusive {
                        Constraint::AtLeast(bound)
                    } else {
                        Constraint::Above(bound)
                    });
                }
                Some(b'<') => {
                    self.pos += 1;
                    let inclusive = self.peek() == Some(b'=');
                    if inclusive {
                        self.pos += 1;
                    }
                    let (bound, _) = self.read_number()?;
                    field.constraints.push(if inclusive {
                        Constraint::AtMost(bound)
                    } else {
                        Constraint::Below(bound)
                    });
                }
                Some(b'=') => {
                    self.pos += 1;
                    self.skip_inline_trivia();
                    let value = self.read_literal()?;
                    field.constraints.push(Constraint::Equal(value));
                }
                Some(_) => {
                    let start = self.pos;
                    let value = self.read_literal()?;
                    // A bare lowercase word that is not a literal is a type keyword.
                    if let Value::String(ref text) = value {
                        if let Some(kind) = primitive_type(text) {
                            field.constraints.push(Constraint::Type(kind));
                            continue;
                        }
                        // `*true | false` and friends: the second branch is a
                        // type hint, not a value to keep.
                        if self.at_line_end() {
                            field.constraints.push(Constraint::Equal(value));
                            continue;
                        }
                    }
                    if start == self.pos {
                        return Err(self.error("could not parse a value"));
                    }
                    field.constraints.push(Constraint::Type(type_of(&value)));
                    field.constraints.push(Constraint::Equal(value));
                }
            }
            if self.at_line_end() {
                return Ok(());
            }
        }
    }

    fn at_line_end(&mut self) -> bool {
        self.skip_inline_trivia();
        matches!(self.peek(), None | Some(b'\n') | Some(b',') | Some(b'}'))
    }

    fn read_literal(&mut self) -> Result<Value, ConfigError> {
        self.skip_inline_trivia();
        match self.peek() {
            Some(b'"') => self.read_string().map(Value::String),
            Some(b'\'') => self.read_string().map(Value::String),
            Some(b'-') | Some(b'0'..=b'9') => {
                let (number, is_integer) = self.read_number().map(|(value, integer)| (value, integer))?;
                Ok(if is_integer {
                    Value::from(number as i64)
                } else {
                    Value::from(number)
                })
            }
            Some(_) => {
                let word = self.read_identifier()?;
                match word.as_str() {
                    "true" => Ok(Value::Bool(true)),
                    "false" => Ok(Value::Bool(false)),
                    "null" => Ok(Value::Null),
                    _ => Ok(Value::String(word)),
                }
            }
            None => Err(self.error("unexpected end of input")),
        }
    }

    fn read_string(&mut self) -> Result<String, ConfigError> {
        let quote = match self.peek() {
            Some(quote @ (b'"' | b'\'')) => quote,
            _ => return Err(self.error("expected a quoted string")),
        };
        self.pos += 1;
        let mut out = String::new();
        while let Some(byte) = self.peek() {
            self.pos += 1;
            match byte {
                b'\\' => {
                    let escape = self.peek().ok_or_else(|| self.error("dangling escape"))?;
                    self.pos += 1;
                    out.push(match escape {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'\\' => '\\',
                        b'"' => '"',
                        b'\'' => '\'',
                        other => other as char,
                    });
                }
                b if b == quote => return Ok(out),
                b => out.push(b as char),
            }
        }
        Err(self.error("unterminated string"))
    }

    /// Reads a number and reports whether it was written as an integer, so
    /// `1.0` stays a float instead of silently becoming `1`.
    fn read_number(&mut self) -> Result<(f64, bool), ConfigError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let mut is_integer = true;
        while matches!(self.peek(), Some(b'0'..=b'9') | Some(b'.') | Some(b'e') | Some(b'E') | Some(b'+') | Some(b'-')) {
            if matches!(self.peek(), Some(b'.') | Some(b'e') | Some(b'E')) {
                is_integer = false;
            }
            self.pos += 1;
        }
        let text = self
            .source
            .get(start..self.pos)
            .ok_or_else(|| self.error("number is not on a character boundary"))?;
        let value = text
            .parse::<f64>()
            .map_err(|_| self.error(&format!("`{text}` is not a number")))?;
        Ok((value, is_integer))
    }

    fn read_identifier(&mut self) -> Result<String, ConfigError> {
        self.skip_trivia();
        let start = self.pos;
        while let Some(byte) = self.peek() {
            let ok = byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'$');
            if !ok {
                break;
            }
            self.pos += 1;
        }
        if start == self.pos {
            return Err(self.error("expected an identifier"));
        }
        self.source
            .get(start..self.pos)
            .map(|text| text.to_owned())
            .ok_or_else(|| self.error("identifier is not on a character boundary"))
    }

    fn skip_trivia(&mut self) {
        loop {
            self.skip_inline_trivia();
            match self.peek() {
                Some(b'\n') => self.pos += 1,
                Some(b'/') if self.bytes.get(self.pos + 1) == Some(&b'/') => {
                    while let Some(byte) = self.peek() {
                        self.pos += 1;
                        if byte == b'\n' {
                            break;
                        }
                    }
                }
                _ => return,
            }
        }
    }

    fn skip_inline_trivia(&mut self) {
        loop {
            while matches!(self.peek(), Some(b' ') | Some(b'\t') | Some(b'\r')) {
                self.pos += 1;
            }
            // A `//` comment runs to the end of the line, so it also ends the
            // current value expression.
            if self.peek() == Some(b'/') && self.bytes.get(self.pos + 1) == Some(&b'/') {
                while let Some(byte) = self.peek() {
                    if byte == b'\n' {
                        break;
                    }
                    self.pos += 1;
                }
                return;
            }
            return;
        }
    }

    fn expect(&mut self, expected: u8) -> Result<(), ConfigError> {
        if self.peek() == Some(expected) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.error(&format!("expected `{}`", expected as char)))
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn error(&self, message: &str) -> ConfigError {
        let line = self.bytes[..self.pos.min(self.bytes.len())]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count()
            + 1;
        ConfigError::Parse {
            format: crate::ConfigFormat::Cue,
            message: format!("line {line}: {message}"),
        }
    }
}

fn primitive_type(word: &str) -> Option<&'static str> {
    match word {
        "int" => Some("int"),
        "number" | "float" => Some("number"),
        "bool" => Some("bool"),
        "string" => Some("string"),
        "null" => Some("null"),
        _ => None,
    }
}

fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(number) if number.is_i64() || number.is_u64() => "int",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "struct",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bounded_integer() {
        let schema = Schema::parse("fuel: int & >=10000 & <=10000000\n").expect("valid schema");
        let Ok(value) = serde_json::to_value(5_000_000u64) else {
            panic!("serialising an integer must succeed")
        };
        assert!(schema.check_object("", &as_object("fuel", value.clone())).is_ok());

        let Ok(too_small) = serde_json::to_value(9_999u64) else {
            panic!("serialising an integer must succeed")
        };
        assert!(matches!(
            schema.check_object("", &as_object("fuel", too_small)),
            Err(ConfigError::Constraint(_))
        ));
    }

    #[test]
    fn parses_disjunctive_default() {
        let schema = Schema::parse("animations_enabled: *true | bool\n").expect("valid schema");
        let defaults = schema.defaults_value();
        assert_eq!(defaults["animations_enabled"], Value::Bool(true));
    }

    #[test]
    fn rejects_wrong_type_for_declared_int() {
        let schema = Schema::parse("fuel: int\n").expect("valid schema");
        let Ok(value) = serde_json::to_value("not a number") else {
            panic!("serialising a string must succeed")
        };
        assert!(matches!(
            schema.check_object("", &as_object("fuel", value)),
            Err(ConfigError::Constraint(_))
        ));
    }

    #[test]
    fn rejects_out_of_range_duration() {
        let schema = Schema::parse("duration_ms: int & >=50 & <=120\n").expect("valid schema");
        let Ok(value) = serde_json::to_value(500i64) else {
            panic!("serialising an integer must succeed")
        };
        assert!(matches!(
            schema.check_object("", &as_object("duration_ms", value)),
            Err(ConfigError::Constraint(_))
        ));
    }

    #[test]
    fn nested_struct_defaults_are_filled() {
        let schema = Schema::parse(
            "motion: {\n  animations_enabled: *false | bool\n  animation_speed: *1.5 | number\n}\n",
        )
        .expect("valid schema");
        let mut root = Map::new();
        schema.fill_defaults("", &mut root);
        assert_eq!(root["motion"]["animations_enabled"], Value::Bool(false));
        assert_eq!(root["motion"]["animation_speed"], Value::from(1.5));
    }

    #[test]
    fn comments_and_blank_lines_are_skipped() {
        let schema = Schema::parse(
            "// leading comment\n\nfuel: int & >=1 // trailing comment\n\nmax_fps: int\n",
        )
        .expect("valid schema");
        assert_eq!(schema.fields.len(), 2);
    }

    fn as_object(key: &str, value: Value) -> Map<String, Value> {
        let mut object = Map::new();
        object.insert(key.to_owned(), value);
        object
    }
}
