//! `CREATE TABLE` statements, parsed strictly (`SC2.2`).

use crate::Error;
use crate::lex::{Tok, Token, lex};

/// A table as written in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// The name as written.
    pub name: String,
    /// Columns in source order.
    pub columns: Vec<Column>,
    /// Keys in source order.
    pub keys: Vec<Key>,
    /// The table's `COMMENT`.
    pub comment: Option<String>,
    /// The line of `CREATE TABLE`.
    pub line: usize,
}

/// A column as written in the source.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate MySQL column attribute, read from a keyword of its own"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// The name as written.
    pub name: String,
    /// The type.
    pub ty: SqlType,
    /// `NOT NULL` was written.
    pub not_null: bool,
    /// The `DEFAULT`.
    pub default: Option<DefaultValue>,
    /// `AUTO_INCREMENT` was written.
    pub auto_increment: bool,
    /// The `COMMENT`.
    pub comment: Option<String>,
    /// `ON UPDATE CURRENT_TIMESTAMP` was written.
    pub on_update_now: bool,
    /// Inline `UNIQUE`.
    pub unique: bool,
    /// Inline `PRIMARY KEY`.
    pub primary: bool,
    /// The `BINARY` attribute: a binary collation on a character column.
    pub binary_collation: bool,
    /// The line the column starts on.
    pub line: usize,
}

/// A MySQL column type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlType {
    /// The type name, lower case.
    pub name: String,
    /// The arguments in parentheses.
    pub args: Vec<TypeArg>,
    /// `UNSIGNED` was written.
    pub unsigned: bool,
}

/// One argument of a type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeArg {
    /// A number, such as a width or precision.
    Num(u32),
    /// A string, such as an `enum` value.
    Str(String),
}

/// A `DEFAULT` value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefaultValue {
    /// `DEFAULT NULL`.
    Null,
    /// A string literal.
    Str(String),
    /// A number, with its sign.
    Num(String),
    /// `TRUE` or `FALSE`.
    Bool(bool),
    /// `CURRENT_TIMESTAMP`, with its precision if written.
    CurrentTimestamp(Option<u32>),
}

/// One `INSERT` statement (`SC2.18`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Insert {
    /// The table, as written.
    pub table: String,
    /// The column list, or `None` for every column in table order.
    pub columns: Option<Vec<String>>,
    /// The rows, each a value per column.
    pub rows: Vec<Vec<Value>>,
    /// The line of `INSERT`.
    pub line: usize,
}

/// A value in an `INSERT`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// `NULL`.
    Null,
    /// A string literal, unescaped.
    Str(String),
    /// A number, with its sign, as written.
    Num(String),
    /// A hexadecimal literal `0x…`, as bytes.
    Hex(Vec<u8>),
    /// `NOW()`.
    Now,
}

/// What kind of key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    /// `PRIMARY KEY`.
    Primary,
    /// `UNIQUE KEY`.
    Unique,
    /// `KEY` or `INDEX`.
    Index,
}

/// A key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    /// What kind.
    pub kind: KeyKind,
    /// The name, if written.
    pub name: Option<String>,
    /// The parts, in order.
    pub parts: Vec<KeyPart>,
    /// The line the key starts on.
    pub line: usize,
}

/// One part of a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPart {
    /// The column, as written.
    pub column: String,
    /// The prefix length of `col(n)`.
    pub prefix: Option<u32>,
}

/// Parse every `CREATE TABLE` in `source`, skipping other statements.
///
/// # Errors
///
/// When the source cannot be tokenized, a `CREATE TABLE` uses anything
/// `SC2` does not map, or one table is created twice.
pub fn parse_tables(source: &str) -> Result<Vec<Table>, Error> {
    let tokens = lex(source)?;
    let mut parser = Parser {
        tokens: &tokens,
        at: 0,
    };
    let mut tables: Vec<Table> = Vec::new();
    while !parser.done() {
        if parser.word_is("CREATE") && parser.peek_word_is(1, "TABLE") {
            let table = parser.create_table()?;
            if tables
                .iter()
                .any(|t| t.name.eq_ignore_ascii_case(&table.name))
            {
                return Err(Error {
                    line: table.line,
                    message: format!("table {} is created twice", table.name),
                });
            }
            tables.push(table);
        } else {
            parser.skip_statement();
        }
    }
    Ok(tables)
}

/// Parse every `INSERT` in `source`, strictly (`SC2.18`). Other statements
/// are skipped.
///
/// # Errors
///
/// When an `INSERT` uses a form or a value `SC2.18` does not map.
pub fn parse_inserts(source: &str) -> Result<Vec<Insert>, Error> {
    let tokens = lex(source)?;
    let mut parser = Parser {
        tokens: &tokens,
        at: 0,
    };
    let mut inserts = Vec::new();
    while !parser.done() {
        if parser.word_is("INSERT") {
            inserts.push(parser.insert()?);
        } else {
            parser.skip_statement();
        }
    }
    Ok(inserts)
}

fn hex_bytes(digits: &str) -> Option<Vec<u8>> {
    if digits.is_empty() || !digits.len().is_multiple_of(2) {
        return None;
    }
    (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(digits.get(i..i + 2)?, 16).ok())
        .collect()
}

struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
}

impl Parser<'_> {
    fn done(&self) -> bool {
        self.at >= self.tokens.len()
    }

    fn peek(&self, ahead: usize) -> Option<&Tok> {
        self.tokens.get(self.at + ahead).map(|token| &token.tok)
    }

    fn line(&self) -> usize {
        self.tokens
            .get(self.at)
            .or_else(|| self.tokens.last())
            .map_or(0, |token| token.line)
    }

    fn word_is(&self, word: &str) -> bool {
        self.peek_word_is(0, word)
    }

    fn peek_word_is(&self, ahead: usize, word: &str) -> bool {
        matches!(self.peek(ahead), Some(Tok::Word(w)) if w.eq_ignore_ascii_case(word))
    }

    fn punct_is(&self, c: char) -> bool {
        matches!(self.peek(0), Some(Tok::Punct(p)) if *p == c)
    }

    fn next(&mut self) -> Option<&Tok> {
        let tok = self.tokens.get(self.at).map(|token| &token.tok);
        self.at += 1;
        tok
    }

    fn fail<T>(&self, context: &str, message: &str) -> Result<T, Error> {
        Err(Error {
            line: self.line(),
            message: format!("{context}: {message}"),
        })
    }

    fn expect_punct(&mut self, c: char, context: &str) -> Result<(), Error> {
        if self.punct_is(c) {
            self.at += 1;
            Ok(())
        } else {
            self.fail(
                context,
                &format!("expected '{c}', found {:?}", self.peek(0)),
            )
        }
    }

    fn expect_word(&mut self, word: &str, context: &str) -> Result<(), Error> {
        if self.word_is(word) {
            self.at += 1;
            Ok(())
        } else {
            self.fail(
                context,
                &format!("expected {word}, found {:?}", self.peek(0)),
            )
        }
    }

    fn name(&mut self, context: &str) -> Result<String, Error> {
        match self.peek(0) {
            Some(Tok::Ident(name) | Tok::Word(name)) => {
                let name = name.clone();
                self.at += 1;
                Ok(name)
            }
            other => self.fail(context, &format!("expected a name, found {other:?}")),
        }
    }

    fn number(&mut self, context: &str) -> Result<u32, Error> {
        match self.peek(0) {
            Some(Tok::Num(text)) => match text.parse::<u32>() {
                Ok(n) => {
                    self.at += 1;
                    Ok(n)
                }
                Err(_) => self.fail(context, &format!("expected a whole number, found {text}")),
            },
            other => self.fail(context, &format!("expected a number, found {other:?}")),
        }
    }

    fn string(&mut self, context: &str) -> Result<String, Error> {
        match self.peek(0) {
            Some(Tok::Str(text)) => {
                let text = text.clone();
                self.at += 1;
                Ok(text)
            }
            other => self.fail(context, &format!("expected a string, found {other:?}")),
        }
    }

    fn skip_statement(&mut self) {
        while let Some(tok) = self.next() {
            if *tok == Tok::Punct(';') {
                break;
            }
        }
    }

    fn insert(&mut self) -> Result<Insert, Error> {
        let line = self.line();
        self.expect_word("INSERT", "INSERT")?;
        self.expect_word("INTO", "INSERT")?;
        let table = self.name("INSERT")?;
        let context = format!("INSERT INTO {table}");
        let columns = if self.punct_is('(') {
            self.at += 1;
            let mut columns = Vec::new();
            loop {
                columns.push(self.name(&context)?);
                if self.punct_is(',') {
                    self.at += 1;
                } else {
                    break;
                }
            }
            self.expect_punct(')', &context)?;
            Some(columns)
        } else {
            None
        };
        self.expect_word("VALUES", &context)?;
        let mut rows = Vec::new();
        loop {
            self.expect_punct('(', &context)?;
            let mut row = Vec::new();
            loop {
                row.push(self.value(&context)?);
                if self.punct_is(',') {
                    self.at += 1;
                } else {
                    break;
                }
            }
            self.expect_punct(')', &context)?;
            rows.push(row);
            if self.punct_is(',') {
                self.at += 1;
            } else {
                break;
            }
        }
        self.expect_punct(';', &context)?;
        Ok(Insert {
            table,
            columns,
            rows,
            line,
        })
    }

    fn value(&mut self, context: &str) -> Result<Value, Error> {
        let negative = if self.punct_is('-') {
            self.at += 1;
            true
        } else {
            false
        };
        let sign = if negative { "-" } else { "" };
        match self.peek(0).cloned() {
            Some(Tok::Num(n)) => {
                self.at += 1;
                Ok(Value::Num(format!("{sign}{n}")))
            }
            Some(Tok::Str(s)) if !negative => {
                self.at += 1;
                Ok(Value::Str(s))
            }
            Some(Tok::Word(w)) if !negative && w.eq_ignore_ascii_case("NULL") => {
                self.at += 1;
                Ok(Value::Null)
            }
            Some(Tok::Word(w)) if !negative && w.eq_ignore_ascii_case("NOW") => {
                self.at += 1;
                self.expect_punct('(', context)?;
                self.expect_punct(')', context)?;
                Ok(Value::Now)
            }
            Some(Tok::Word(w)) if !negative && (w.starts_with("0x") || w.starts_with("0X")) => {
                self.at += 1;
                match hex_bytes(&w[2..]) {
                    Some(bytes) => Ok(Value::Hex(bytes)),
                    None => self.fail(context, &format!("bad hexadecimal literal {w}")),
                }
            }
            other => self.fail(context, &format!("unsupported value {other:?} (SC2.18)")),
        }
    }

    fn create_table(&mut self) -> Result<Table, Error> {
        let line = self.line();
        self.at += 2; // CREATE TABLE
        if self.word_is("IF") {
            self.expect_word("IF", "CREATE TABLE")?;
            self.expect_word("NOT", "CREATE TABLE")?;
            self.expect_word("EXISTS", "CREATE TABLE")?;
        }
        let name = self.name("CREATE TABLE")?;
        let context = format!("table {name}");
        self.expect_punct('(', &context)?;
        let mut columns = Vec::new();
        let mut keys = Vec::new();
        loop {
            self.item(&name, &mut columns, &mut keys)?;
            if self.punct_is(',') {
                self.at += 1;
            } else {
                self.expect_punct(')', &context)?;
                break;
            }
        }
        let comment = self.table_options(&context)?;
        Ok(Table {
            name,
            columns,
            keys,
            comment,
            line,
        })
    }

    fn table_options(&mut self, context: &str) -> Result<Option<String>, Error> {
        let mut comment = None;
        loop {
            if self.punct_is(';') {
                self.at += 1;
                return Ok(comment);
            }
            if self.done() {
                return Ok(comment);
            }
            let option = self.name(context)?.to_ascii_uppercase();
            if self.punct_is('=') {
                self.at += 1;
            }
            match option.as_str() {
                "ENGINE" => {
                    self.name(context)?;
                }
                "AUTO_INCREMENT" => {
                    self.number(context)?;
                }
                "COMMENT" => comment = Some(self.string(context)?),
                other => {
                    return self.fail(
                        context,
                        &format!("table option {other} is not mapped (SC2)"),
                    );
                }
            }
        }
    }

    fn item(
        &mut self,
        table: &str,
        columns: &mut Vec<Column>,
        keys: &mut Vec<Key>,
    ) -> Result<(), Error> {
        let line = self.line();
        let keyword = match self.peek(0) {
            Some(Tok::Word(word)) => word.to_ascii_uppercase(),
            _ => String::new(),
        };
        let context = format!("table {table}");
        match keyword.as_str() {
            "PRIMARY" => {
                self.at += 1;
                self.expect_word("KEY", &context)?;
                // MySQL accepts and ignores a name here; so does this.
                if !self.punct_is('(') {
                    self.name(&context)?;
                }
                let parts = self.key_parts(&context)?;
                keys.push(Key {
                    kind: KeyKind::Primary,
                    name: None,
                    parts,
                    line,
                });
            }
            "UNIQUE" => {
                self.at += 1;
                if self.word_is("KEY") || self.word_is("INDEX") {
                    self.at += 1;
                }
                let name = if self.punct_is('(') {
                    None
                } else {
                    Some(self.name(&context)?)
                };
                let parts = self.key_parts(&context)?;
                keys.push(Key {
                    kind: KeyKind::Unique,
                    name,
                    parts,
                    line,
                });
            }
            "KEY" | "INDEX" => {
                self.at += 1;
                let name = if self.punct_is('(') {
                    None
                } else {
                    Some(self.name(&context)?)
                };
                let parts = self.key_parts(&context)?;
                keys.push(Key {
                    kind: KeyKind::Index,
                    name,
                    parts,
                    line,
                });
            }
            "CONSTRAINT" | "FOREIGN" | "FULLTEXT" | "SPATIAL" | "CHECK" => {
                return self.fail(&context, &format!("{keyword} is not mapped (SC2)"));
            }
            _ => columns.push(self.column(table, line)?),
        }
        if self.word_is("USING") {
            return self.fail(&context, "USING is not mapped (SC2)");
        }
        Ok(())
    }

    fn key_parts(&mut self, context: &str) -> Result<Vec<KeyPart>, Error> {
        self.expect_punct('(', context)?;
        let mut parts = Vec::new();
        loop {
            let column = self.name(context)?;
            let prefix = if self.punct_is('(') {
                self.at += 1;
                let n = self.number(context)?;
                self.expect_punct(')', context)?;
                Some(n)
            } else {
                None
            };
            if self.word_is("ASC") || self.word_is("DESC") {
                return self.fail(context, "ASC and DESC in a key are not mapped (SC2)");
            }
            parts.push(KeyPart { column, prefix });
            if self.punct_is(',') {
                self.at += 1;
            } else {
                self.expect_punct(')', context)?;
                return Ok(parts);
            }
        }
    }

    fn column(&mut self, table: &str, line: usize) -> Result<Column, Error> {
        let name = self.name(&format!("table {table}"))?;
        let context = format!("{table}.{name}");
        let ty_name = match self.next() {
            Some(Tok::Word(word)) => word.to_ascii_lowercase(),
            other => {
                let other = other.cloned();
                return self.fail(&context, &format!("expected a type, found {other:?}"));
            }
        };
        let mut args = Vec::new();
        if self.punct_is('(') {
            self.at += 1;
            loop {
                match self.peek(0) {
                    Some(Tok::Num(_)) => args.push(TypeArg::Num(self.number(&context)?)),
                    Some(Tok::Str(_)) => args.push(TypeArg::Str(self.string(&context)?)),
                    other => {
                        let other = other.cloned();
                        return self.fail(&context, &format!("unexpected type argument {other:?}"));
                    }
                }
                if self.punct_is(',') {
                    self.at += 1;
                } else {
                    self.expect_punct(')', &context)?;
                    break;
                }
            }
        }
        let mut column = Column {
            name,
            ty: SqlType {
                name: ty_name,
                args,
                unsigned: false,
            },
            not_null: false,
            default: None,
            auto_increment: false,
            comment: None,
            on_update_now: false,
            unique: false,
            primary: false,
            binary_collation: false,
            line,
        };
        loop {
            if self.punct_is(',') || self.punct_is(')') {
                return Ok(column);
            }
            let attribute = match self.next() {
                Some(Tok::Word(word)) => word.to_ascii_uppercase(),
                other => {
                    let other = other.cloned();
                    return self.fail(&context, &format!("unexpected {other:?}"));
                }
            };
            match attribute.as_str() {
                // MySQL makes a zero-filled column unsigned.
                "UNSIGNED" | "ZEROFILL" => column.ty.unsigned = true,
                "BINARY" => column.binary_collation = true,
                // An explicit SIGNED or NULL changes nothing here.
                "SIGNED" | "NULL" => {}
                "NOT" => {
                    self.expect_word("NULL", &context)?;
                    column.not_null = true;
                }
                "DEFAULT" => column.default = Some(self.default_value(&context)?),
                "AUTO_INCREMENT" => column.auto_increment = true,
                "COMMENT" => column.comment = Some(self.string(&context)?),
                "ON" => {
                    self.expect_word("UPDATE", &context)?;
                    match self.default_value(&context)? {
                        DefaultValue::CurrentTimestamp(_) => column.on_update_now = true,
                        other => {
                            return self.fail(
                                &context,
                                &format!("ON UPDATE {other:?} is not mapped (SC2)"),
                            );
                        }
                    }
                }
                "UNIQUE" => {
                    if self.word_is("KEY") {
                        self.at += 1;
                    }
                    column.unique = true;
                }
                "PRIMARY" => {
                    self.expect_word("KEY", &context)?;
                    column.primary = true;
                }
                other => {
                    return self.fail(
                        &context,
                        &format!("column attribute {other} is not mapped (SC2)"),
                    );
                }
            }
        }
    }

    fn default_value(&mut self, context: &str) -> Result<DefaultValue, Error> {
        match self.next().cloned() {
            Some(Tok::Str(text)) => Ok(DefaultValue::Str(text)),
            Some(Tok::Num(text)) => Ok(DefaultValue::Num(text)),
            Some(Tok::Punct('-')) => match self.next().cloned() {
                Some(Tok::Num(text)) => Ok(DefaultValue::Num(format!("-{text}"))),
                other => self.fail(
                    context,
                    &format!("expected a number after '-', found {other:?}"),
                ),
            },
            Some(Tok::Word(word)) => match word.to_ascii_uppercase().as_str() {
                "NULL" => Ok(DefaultValue::Null),
                "TRUE" => Ok(DefaultValue::Bool(true)),
                "FALSE" => Ok(DefaultValue::Bool(false)),
                "CURRENT_TIMESTAMP" => {
                    let mut precision = None;
                    if self.punct_is('(') {
                        self.at += 1;
                        if !self.punct_is(')') {
                            precision = Some(self.number(context)?);
                        }
                        self.expect_punct(')', context)?;
                    }
                    Ok(DefaultValue::CurrentTimestamp(precision))
                }
                other => self.fail(context, &format!("default {other} is not mapped (SC2)")),
            },
            other => self.fail(context, &format!("unexpected default {other:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_with_columns_keys_and_options_parses() {
        let tables = parse_tables(
            "DROP TABLE IF EXISTS `t`;\nCREATE TABLE IF NOT EXISTS `t` (\n  `id` int(11) unsigned NOT NULL auto_increment COMMENT 'x',\n  name varchar(10) default 'a',\n  `at` datetime NOT NULL DEFAULT current_timestamp() ON UPDATE\n current_timestamp(),\n  PRIMARY KEY (`id`),\n  UNIQUE KEY `n` (`name`(4), `id`),\n  KEY (`at`)\n) ENGINE = InnoDB AUTO_INCREMENT=4 COMMENT='T';\nINSERT INTO t VALUES (';');",
        )
        .unwrap();
        assert_eq!(tables.len(), 1);
        let t = &tables[0];
        assert_eq!(t.name, "t");
        assert_eq!(t.comment.as_deref(), Some("T"));
        assert_eq!(t.columns.len(), 3);
        assert!(t.columns[0].ty.unsigned && t.columns[0].not_null && t.columns[0].auto_increment);
        assert_eq!(t.columns[1].default, Some(DefaultValue::Str("a".into())));
        assert!(t.columns[2].on_update_now);
        assert_eq!(
            t.columns[2].default,
            Some(DefaultValue::CurrentTimestamp(None))
        );
        assert_eq!(t.keys.len(), 3);
        assert_eq!(
            t.keys[1].parts[0],
            KeyPart {
                column: "name".into(),
                prefix: Some(4)
            }
        );
        assert_eq!(t.keys[2].name, None);
    }

    #[test]
    fn unmapped_constructs_are_refused_by_name() {
        for (sql, expected) in [
            (
                "CREATE TABLE t (a int, FOREIGN KEY (a) REFERENCES u (b));",
                "FOREIGN",
            ),
            ("CREATE TABLE t (a int) DEFAULT CHARSET=utf8;", "DEFAULT"),
            ("CREATE TABLE t (a int CHARACTER SET utf8);", "CHARACTER"),
            ("CREATE TABLE t (a int DEFAULT now());", "NOW"),
            ("CREATE TABLE t (a int, KEY k (a) USING BTREE);", "USING"),
        ] {
            let error = parse_tables(sql).unwrap_err();
            assert!(error.message.contains(expected), "{sql}: {error}");
        }
    }

    #[test]
    fn a_table_created_twice_is_refused() {
        let error = parse_tables("CREATE TABLE t (a int);\nCREATE TABLE T (a int);").unwrap_err();
        assert!(error.message.contains("twice"), "{error}");
    }
}
