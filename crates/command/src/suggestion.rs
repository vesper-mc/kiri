#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub text: String,
    pub description: Option<String>,
}

impl Suggestion {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            description: None,
        }
    }

    pub fn described(text: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            description: Some(description.into()),
        }
    }

    pub fn starts_with_ignore_case(&self, prefix: &str) -> bool {
        self.text
            .get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectedArg {
    pub label: String,
    pub description: Option<String>,
}

/// `start` is the byte offset where accepting an item replaces the input, at the opening quote when one is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub start: usize,
    pub items: Vec<Suggestion>,
    pub expected: Vec<ExpectedArg>,
}
