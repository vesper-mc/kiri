use std::any::Any;
use std::convert::Infallible;
use std::fmt::Display;
use std::rc::Rc;

use crate::reader::{Reader, UnterminatedQuote, partial_token};
use crate::{Context, Suggestion};

pub(crate) const TRAILING: &str =
    "Expected whitespace to end one argument, but found trailing data";

pub trait Argument<S, O>: 'static {
    type Value: 'static;
    type Error: Display;

    fn parse(
        &self,
        reader: &mut Reader,
        ctx: &Context<'_, S, O>,
    ) -> Result<Self::Value, Self::Error>;

    fn suggest(&self, _typed: &str, _ctx: &Context<'_, S, O>, _out: &mut Vec<Suggestion>) {}

    fn is_greedy(&self) -> bool {
        false
    }

    fn preserve_order(&self) -> bool {
        false
    }
}

pub(crate) trait AnyArgument<S, O> {
    fn parse(&self, reader: &mut Reader, ctx: &Context<'_, S, O>) -> Result<Rc<dyn Any>, String>;

    fn suggest(&self, typed: &str, ctx: &Context<'_, S, O>, out: &mut Vec<Suggestion>);

    fn is_greedy(&self) -> bool;

    fn preserve_order(&self) -> bool;
}

pub(crate) struct Erased<A>(pub A);

impl<S, O, A: Argument<S, O>> AnyArgument<S, O> for Erased<A> {
    fn parse(&self, reader: &mut Reader, ctx: &Context<'_, S, O>) -> Result<Rc<dyn Any>, String> {
        self.0
            .parse(reader, ctx)
            .map(|value| Rc::new(value) as Rc<dyn Any>)
            .map_err(|error| error.to_string())
    }

    fn suggest(&self, typed: &str, ctx: &Context<'_, S, O>, out: &mut Vec<Suggestion>) {
        self.0.suggest(typed, ctx, out);
    }

    fn is_greedy(&self) -> bool {
        self.0.is_greedy()
    }

    fn preserve_order(&self) -> bool {
        self.0.preserve_order()
    }
}

type Suggestions<S, O> = dyn Fn(&Context<'_, S, O>) -> Vec<Suggestion>;

pub struct Word<S, O> {
    suggestions: Option<Box<Suggestions<S, O>>>,
    preserve_order: bool,
}

impl<S, O> Word<S, O> {
    pub fn new() -> Self {
        Self {
            suggestions: None,
            preserve_order: false,
        }
    }

    pub fn suggests(
        mut self,
        suggestions: impl Fn(&Context<'_, S, O>) -> Vec<Suggestion> + 'static,
    ) -> Self {
        self.suggestions = Some(Box::new(suggestions));
        self
    }

    pub fn preserve_order(mut self) -> Self {
        self.preserve_order = true;
        self
    }
}

impl<S, O> Default for Word<S, O> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: 'static, O: 'static> Argument<S, O> for Word<S, O> {
    type Value = String;
    type Error = UnterminatedQuote;

    fn parse(
        &self,
        reader: &mut Reader,
        _: &Context<'_, S, O>,
    ) -> Result<String, UnterminatedQuote> {
        reader.read_token()
    }

    fn suggest(&self, _: &str, ctx: &Context<'_, S, O>, out: &mut Vec<Suggestion>) {
        if let Some(suggestions) = &self.suggestions {
            out.extend(suggestions(ctx));
        }
    }

    fn preserve_order(&self) -> bool {
        self.preserve_order
    }
}

pub struct Greedy;

impl<S: 'static, O: 'static> Argument<S, O> for Greedy {
    type Value = String;
    type Error = Infallible;

    fn parse(&self, reader: &mut Reader, _: &Context<'_, S, O>) -> Result<String, Infallible> {
        Ok(reader.read_rest().to_string())
    }

    fn is_greedy(&self) -> bool {
        true
    }
}

pub struct U32;

impl<S: 'static, O: 'static> Argument<S, O> for U32 {
    type Value = u32;
    type Error = String;

    fn parse(&self, reader: &mut Reader, _: &Context<'_, S, O>) -> Result<u32, String> {
        let word = reader.read_word();
        word.parse()
            .map_err(|_| format!("Expected a number, found '{word}'"))
    }
}

pub struct Many<A>(A);

impl<A> Many<A> {
    pub fn new(argument: A) -> Self {
        Self(argument)
    }
}

impl<S, O, A: Argument<S, O>> Argument<S, O> for Many<A> {
    type Value = Vec<A::Value>;
    type Error = String;

    fn parse(&self, reader: &mut Reader, ctx: &Context<'_, S, O>) -> Result<Self::Value, String> {
        let mut values = Vec::new();
        reader.skip_whitespace();
        while !reader.is_at_end() {
            values.push(
                self.0
                    .parse(reader, ctx)
                    .map_err(|error| error.to_string())?,
            );
            if !reader.is_at_separator() {
                return Err(TRAILING.to_string());
            }

            reader.skip_whitespace();
        }

        Ok(values)
    }

    fn suggest(&self, typed: &str, ctx: &Context<'_, S, O>, out: &mut Vec<Suggestion>) {
        self.0.suggest(&partial_token(typed).text, ctx, out);
    }

    fn is_greedy(&self) -> bool {
        true
    }

    fn preserve_order(&self) -> bool {
        self.0.preserve_order()
    }
}
