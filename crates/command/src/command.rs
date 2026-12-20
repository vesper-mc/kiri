use std::any::Any;
use std::rc::Rc;

use crate::CommandManager;
use crate::argument::{AnyArgument, Argument, Erased};

pub(crate) type Args = Vec<(&'static str, Rc<dyn Any>)>;

type Handler<S, O> = Box<dyn Fn(&Context<S, O>) -> Result<O, String>>;

pub struct Command<S, O> {
    pub(crate) node_type: NodeType<S, O>,
    pub(crate) help: Option<String>,
    pub(crate) examples: Vec<String>,
    pub(crate) children: Vec<Command<S, O>>,
    pub(crate) handler: Option<Handler<S, O>>,
}

pub(crate) enum NodeType<S, O> {
    Literal(String),
    Argument {
        name: &'static str,
        argument: Box<dyn AnyArgument<S, O>>,
    },
}

impl<S, O> Command<S, O> {
    pub fn literal(name: impl Into<String>) -> Self {
        Self::of_type(NodeType::Literal(name.into()))
    }

    pub fn arg(name: &'static str, argument: impl Argument<S, O>) -> Self {
        Self::of_type(NodeType::Argument {
            name,
            argument: Box::new(Erased(argument)),
        })
    }

    fn of_type(node_type: NodeType<S, O>) -> Self {
        Self {
            node_type,
            help: None,
            examples: Vec::new(),
            children: Vec::new(),
            handler: None,
        }
    }

    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn example(mut self, example: impl Into<String>) -> Self {
        self.examples.push(example.into());
        self
    }

    pub fn then(mut self, child: Command<S, O>) -> Self {
        self.children.push(child);
        self
    }

    pub fn executes(
        mut self,
        handler: impl Fn(&Context<S, O>) -> Result<O, String> + 'static,
    ) -> Self {
        self.handler = Some(Box::new(handler));
        self
    }

    pub(crate) fn usage_text(&self) -> String {
        match &self.node_type {
            NodeType::Literal(name) => name.clone(),
            NodeType::Argument { name, .. } => format!("<{name}>"),
        }
    }
}

pub struct Context<'a, S, O> {
    pub(crate) commands: &'a CommandManager<S, O>,
    pub(crate) args: Args,
    pub source: &'a S,
}

impl<'a, S, O> Context<'a, S, O> {
    pub fn get<T: 'static>(&self, name: &str) -> &T {
        self.args
            .iter()
            .find(|(arg, _)| *arg == name)
            .and_then(|(_, value)| value.downcast_ref())
            .unwrap_or_else(|| panic!("no argument `{name}` of this type"))
    }

    pub fn commands(&self) -> &'a CommandManager<S, O> {
        self.commands
    }
}
