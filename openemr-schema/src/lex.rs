//! MySQL tokens, enough for `database.sql`.

use crate::Error;

/// One token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tok {
    /// A backtick-quoted identifier.
    Ident(String),
    /// A bare word: a keyword or an unquoted identifier.
    Word(String),
    /// A string literal, unescaped.
    Str(String),
    /// A number, as written.
    Num(String),
    /// Any other single character.
    Punct(char),
}

/// A token and the line it starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub tok: Tok,
    pub line: usize,
}

pub fn lex(source: &str) -> Result<Vec<Token>, Error> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    let mut line = 1;
    while i < chars.len() {
        let c = chars[i];
        let start_line = line;
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '#'
            || (c == '-'
                && chars.get(i + 1) == Some(&'-')
                && chars.get(i + 2).is_none_or(|next| next.is_whitespace()))
        {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            loop {
                match chars.get(i) {
                    None => return Err(error(start_line, "unterminated /* comment")),
                    Some('*') if chars.get(i + 1) == Some(&'/') => {
                        i += 2;
                        break;
                    }
                    Some(ch) => {
                        if *ch == '\n' {
                            line += 1;
                        }
                        i += 1;
                    }
                }
            }
        } else if c == '`' {
            let mut text = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err(error(start_line, "unterminated ` identifier")),
                    Some('`') if chars.get(i + 1) == Some(&'`') => {
                        text.push('`');
                        i += 2;
                    }
                    Some('`') => {
                        i += 1;
                        break;
                    }
                    Some(ch) => {
                        if *ch == '\n' {
                            line += 1;
                        }
                        text.push(*ch);
                        i += 1;
                    }
                }
            }
            tokens.push(Token {
                tok: Tok::Ident(text),
                line: start_line,
            });
        } else if c == '\'' || c == '"' {
            let mut text = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err(error(start_line, "unterminated string")),
                    Some(&q) if q == c && chars.get(i + 1) == Some(&c) => {
                        text.push(c);
                        i += 2;
                    }
                    Some(&q) if q == c => {
                        i += 1;
                        break;
                    }
                    Some('\\') => {
                        let escaped = chars
                            .get(i + 1)
                            .ok_or_else(|| error(line, "unterminated string"))?;
                        match escaped {
                            '0' => text.push('\0'),
                            'b' => text.push('\u{8}'),
                            'n' => text.push('\n'),
                            'r' => text.push('\r'),
                            't' => text.push('\t'),
                            'Z' => text.push('\u{1a}'),
                            // MySQL keeps the backslash before % and _.
                            '%' | '_' => {
                                text.push('\\');
                                text.push(*escaped);
                            }
                            other => {
                                if *other == '\n' {
                                    line += 1;
                                }
                                text.push(*other);
                            }
                        }
                        i += 2;
                    }
                    Some(ch) => {
                        if *ch == '\n' {
                            line += 1;
                        }
                        text.push(*ch);
                        i += 1;
                    }
                }
            }
            tokens.push(Token {
                tok: Tok::Str(text),
                line: start_line,
            });
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect();
            let tok = if text.chars().all(|ch| ch.is_ascii_digit() || ch == '.') {
                Tok::Num(text)
            } else {
                Tok::Word(text)
            };
            tokens.push(Token {
                tok,
                line: start_line,
            });
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                i += 1;
            }
            tokens.push(Token {
                tok: Tok::Word(chars[start..i].iter().collect()),
                line: start_line,
            });
        } else {
            tokens.push(Token {
                tok: Tok::Punct(c),
                line: start_line,
            });
            i += 1;
        }
    }
    Ok(tokens)
}

fn error(line: usize, message: &str) -> Error {
    Error {
        line,
        message: message.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(source: &str) -> Vec<Tok> {
        lex(source)
            .unwrap()
            .into_iter()
            .map(|token| token.tok)
            .collect()
    }

    #[test]
    fn comments_are_skipped_and_lines_counted() {
        let tokens = lex("-- one\n# two\n/* three\n */ x").unwrap();
        assert_eq!(
            tokens,
            vec![Token {
                tok: Tok::Word("x".into()),
                line: 4
            }]
        );
    }

    #[test]
    fn double_dash_without_a_space_is_not_a_comment() {
        assert_eq!(
            toks("1--2"),
            vec![
                Tok::Num("1".into()),
                Tok::Punct('-'),
                Tok::Punct('-'),
                Tok::Num("2".into())
            ]
        );
    }

    #[test]
    fn strings_unescape_as_mysql_does() {
        assert_eq!(
            toks(r"'it''s \'a\' \\ \n \%'"),
            vec![Tok::Str("it's 'a' \\ \n \\%".into())]
        );
        assert_eq!(toks(r#""say ""hi""""#), vec![Tok::Str("say \"hi\"".into())]);
    }

    #[test]
    fn identifiers_numbers_and_words() {
        assert_eq!(
            toks("`a``b` int(11) -9 0.00"),
            vec![
                Tok::Ident("a`b".into()),
                Tok::Word("int".into()),
                Tok::Punct('('),
                Tok::Num("11".into()),
                Tok::Punct(')'),
                Tok::Punct('-'),
                Tok::Num("9".into()),
                Tok::Num("0.00".into()),
            ]
        );
    }

    #[test]
    fn unterminated_input_is_refused() {
        assert!(lex("'open").is_err());
        assert!(lex("`open").is_err());
        assert!(lex("/* open").is_err());
    }
}
