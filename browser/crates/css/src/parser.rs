//! Reading values from tokens.
use crate::tokens::{Spanned, Token};
use std::sync::Arc;

/// A piece of the tokens: a whole value, or what is inside a function or a block. Going back is copying it.
#[derive(Clone, Copy)]
pub(crate) struct Parser<'i> {
    pub text: &'i str,
    pub tokens: &'i [Spanned<'i>],
    pub at: usize,
    pub end: usize,
    pub options: Options<'i>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Options<'i> {
    /// The property accepts `10` as `10px` and `#` can be missing in colors, as in documents without `<!DOCTYPE>`.
    pub quirks: bool,
    /// An attribute of a drawing: lengths can go without unit.
    pub svg: bool,
    /// It was called `-webkit-…`: some accept there what they do not without it.
    pub prefixed: bool,
    /// Address of the sheet.
    pub base: Option<&'i Arc<str>>,
    /// If there is an element already, for the `calc()` of numbers that need to know its font.
    pub context: Option<&'i crate::context::Context<'i>>,
    /// What `r`, `l`, `alpha`… are worth inside `rgb(from …)`.
    pub channels: Option<[(&'static str, f32); 4]>,
    /// Somebody needed `context` and did not have it.
    pub wanted: Option<&'i std::cell::Cell<bool>>,
}

impl<'i> Parser<'i> {
    pub fn new(text: &'i str, tokens: &'i [Spanned<'i>], options: Options<'i>) -> Self {
        Self {
            text,
            tokens,
            at: 0,
            end: tokens.len(),
            options,
        }
    }

    /// With the spaces.
    pub fn raw(&mut self) -> Option<&'i Token<'i>> {
        if self.at >= self.end {
            return None;
        }
        self.at += 1;
        Some(&self.tokens[self.at - 1].token)
    }
    pub fn peek_raw(&self) -> Option<&'i Token<'i>> {
        (self.at < self.end).then(|| &self.tokens[self.at].token)
    }

    pub fn skip_spaces(&mut self) {
        while self.at < self.end && self.tokens[self.at].token == Token::Space {
            self.at += 1;
        }
    }
    pub fn next(&mut self) -> Option<&'i Token<'i>> {
        self.skip_spaces();
        self.raw()
    }
    pub fn peek(&self) -> Option<&'i Token<'i>> {
        let mut p = *self;
        p.next()
    }
    pub fn at_end(&self) -> bool {
        self.peek().is_none()
    }

    /// What `f` reads, or nothing at all.
    pub fn attempt<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let back = *self;
        let r = f(self);
        if r.is_none() {
            *self = back;
        }
        r
    }

    /// `f`, and then there can be nothing left.
    pub fn whole<T>(mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let r = f(&mut self)?;
        self.at_end().then_some(r)
    }

    pub fn any_ident(&mut self) -> Option<&'i str> {
        self.attempt(|p| match p.next()? {
            Token::Ident(s) => Some(&**s),
            _ => None,
        })
    }
    pub fn string(&mut self) -> Option<&'i str> {
        self.attempt(|p| match p.next()? {
            Token::String(s) => Some(&**s),
            _ => None,
        })
    }
    /// If the word that comes is this one.
    pub fn ident(&mut self, name: &str) -> bool {
        self.attempt(|p| p.any_ident()?.eq_ignore_ascii_case(name).then_some(()))
            .is_some()
    }
    /// The first one of the list that comes, by its position.
    pub fn one_of(&mut self, names: &[&str]) -> Option<usize> {
        self.attempt(|p| {
            let i = p.any_ident()?;
            names.iter().position(|n| i.eq_ignore_ascii_case(n))
        })
    }
    pub fn keyword<T>(&mut self, from: fn(&str) -> Option<T>) -> Option<T> {
        self.attempt(|p| {
            let i = p.any_ident()?;
            if i.bytes().any(|b| b.is_ascii_uppercase()) {
                from(&i.to_ascii_lowercase())
            } else {
                from(i)
            }
        })
    }

    pub fn delim(&mut self, c: char) -> bool {
        self.attempt(|p| (*p.next()? == Token::Delim(c)).then_some(()))
            .is_some()
    }
    pub fn comma(&mut self) -> bool {
        self.token(&Token::Comma)
    }
    pub fn token(&mut self, t: &Token) -> bool {
        self.attempt(|p| (p.next()? == t).then_some(())).is_some()
    }

    /// The inside of the block or function that has just been read, and goes after it.
    pub fn inside(&mut self) -> Self {
        let close = self.tokens[self.at - 1].close as usize;
        let inner = Self {
            end: close.min(self.end),
            ..*self
        };
        self.at = (close + 1).min(self.end);
        inner
    }
    /// The name of the function that comes, and what it has inside.
    pub fn any_function(&mut self) -> Option<(&'i str, Self)> {
        self.attempt(|p| match p.next()? {
            Token::Function(name) => {
                let inner = p.inside();
                Some((&**name, inner))
            }
            _ => None,
        })
    }
    pub fn function(&mut self, name: &str) -> Option<Self> {
        self.attempt(|p| {
            let (n, inner) = p.any_function()?;
            n.eq_ignore_ascii_case(name).then_some(inner)
        })
    }
    pub fn parens(&mut self) -> Option<Self> {
        self.block(&Token::Paren)
    }
    pub fn block(&mut self, open: &Token) -> Option<Self> {
        self.attempt(|p| (p.next()? == open).then(|| p.inside()))
    }

    /// At least one, separated by commas.
    pub fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let mut out = vec![f(self)?];
        while self.comma() {
            out.push(f(self)?);
        }
        Some(out)
    }
    /// At least one, one after the other. It stops where `f` does not understand.
    pub fn many<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let mut out = vec![];
        while let Some(v) = self.attempt(&mut f) {
            out.push(v);
        }
        (!out.is_empty()).then_some(out)
    }

    /// Skips one token, or the whole block that it opens.
    pub fn skip(&mut self) -> Option<&'i Token<'i>> {
        let t = self.raw()?;
        if matches!(
            t,
            Token::Function(_) | Token::Paren | Token::Bracket | Token::Brace
        ) {
            self.inside();
        }
        Some(t)
    }

    fn offset(&self, token: usize) -> usize {
        self.tokens
            .get(token)
            .map_or(self.text.len(), |t| t.start as usize)
    }
    /// All the text, wherever this is.
    pub fn rest_from_start(&self) -> &'i str {
        self.slice(0, self.tokens.len())
    }
    /// The text from here to the end, without the spaces around it.
    pub fn rest(&self) -> &'i str {
        self.slice(self.at, self.end)
    }
    pub fn slice(&self, from: usize, to: usize) -> &'i str {
        self.slice_of(self.text, from, to)
    }
    /// For whom keeps the text longer than the tokens.
    pub fn slice_of<'a>(&self, text: &'a str, from: usize, to: usize) -> &'a str {
        if from >= to {
            return "";
        }
        text[self.offset(from)..self.offset(to)].trim_matches([' ', '\n', '\t'])
    }
}
