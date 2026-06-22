//! Tokenizador de baixo nível sobre `&[u8]`, ciente de CP1252 apenas no sentido
//! de que **não** interpreta bytes altos: eles são conteúdo opaco de token
//! (CLAUDE.md §6). O lexer só conhece os caracteres estruturais ASCII
//! (`{`, `}`, `=`, `"`, `#`) e o whitespace.

use crate::ast::ScalarKind;

/// Whitespace do formato: espaço, tab, CR e LF (CRLF preservado — CLAUDE.md §3.1#6).
#[inline]
pub(crate) fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

#[inline]
fn is_structural(b: u8) -> bool {
    matches!(b, b'{' | b'}' | b'=')
}

/// Cursor de bytes sobre o buffer de entrada.
pub(crate) struct Lexer<'a> {
    buf: &'a [u8],
    pub(crate) pos: usize,
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    #[inline]
    pub(crate) fn peek(&self) -> Option<u8> {
        self.buf.get(self.pos).copied()
    }

    /// Consome trivia: whitespace e comentários `#` até o fim da linha (o `\n`
    /// final é consumido na volta seguinte do laço, como whitespace). Devolve o
    /// intervalo exato consumido, para reemissão no round-trip.
    pub(crate) fn read_trivia(&mut self) -> &'a [u8] {
        let buf = self.buf;
        let start = self.pos;
        loop {
            match self.peek() {
                Some(b) if is_ws(b) => self.pos += 1,
                Some(b'#') => {
                    while let Some(b) = self.peek() {
                        if b == b'\n' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                _ => break,
            }
        }
        &buf[start..self.pos]
    }

    /// Lê **um** token (chave ou escalar). Não consome trivia. Devolve `None`
    /// (token vazio) se o cursor estiver sobre um caractere estrutural ou no EOF.
    pub(crate) fn read_token(&mut self) -> Option<&'a [u8]> {
        let buf = self.buf;
        let start = self.pos;
        match self.peek()? {
            b'"' => {
                // String entre aspas: lê até a próxima aspa (inclusiva). Sem
                // escapes no formato Clausewitz: a aspa de fechamento termina.
                self.pos += 1;
                while let Some(b) = self.peek() {
                    self.pos += 1;
                    if b == b'"' {
                        break;
                    }
                }
                Some(&buf[start..self.pos])
            }
            b if is_structural(b) => None,
            _ => {
                // Bareword/número/data: vai até whitespace, estrutural, `"` ou `#`.
                while let Some(b) = self.peek() {
                    if is_ws(b) || is_structural(b) || b == b'"' || b == b'#' {
                        break;
                    }
                    self.pos += 1;
                }
                Some(&buf[start..self.pos])
            }
        }
    }
}

/// Classifica um token. Não afeta o round-trip; só orienta conversões/domínio.
pub(crate) fn classify(raw: &[u8]) -> ScalarKind {
    if raw.first() == Some(&b'"') {
        let inner = if raw.len() >= 2 && raw[raw.len() - 1] == b'"' {
            &raw[1..raw.len() - 1]
        } else {
            &raw[1..]
        };
        if is_date(inner) {
            ScalarKind::Date
        } else {
            ScalarKind::Str
        }
    } else if is_date(raw) {
        ScalarKind::Date
    } else if is_integer(raw) {
        ScalarKind::Int
    } else if is_float(raw) {
        ScalarKind::Float
    } else {
        ScalarKind::Bareword
    }
}

#[inline]
fn strip_sign(b: &[u8]) -> &[u8] {
    if b.first() == Some(&b'-') {
        &b[1..]
    } else {
        b
    }
}

fn is_integer(b: &[u8]) -> bool {
    let s = strip_sign(b);
    !s.is_empty() && s.iter().all(u8::is_ascii_digit)
}

fn is_float(b: &[u8]) -> bool {
    let s = strip_sign(b);
    let mut dot = false;
    let mut digit = false;
    for &c in s {
        match c {
            b'.' if !dot => dot = true,
            b'.' => return false,
            c if c.is_ascii_digit() => digit = true,
            _ => return false,
        }
    }
    dot && digit
}

fn is_date(b: &[u8]) -> bool {
    let mut parts = 0usize;
    for part in b.split(|&c| c == b'.') {
        parts += 1;
        if part.is_empty() || !part.iter().all(u8::is_ascii_digit) {
            return false;
        }
    }
    parts == 3
}
