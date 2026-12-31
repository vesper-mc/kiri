use anyhow::Result;
use kiri_cli::{
    command::action::RegistryAction,
    command::listed::Listed,
    command::registry::{execute, find, with_hint},
    theme::Theme,
};
use kiri_core::Error;
use kiri_registry::{PersistedRegistry, Registry, nameable::Nameable};

#[derive(Debug, PartialEq, Eq)]
struct Thing(String);

impl Nameable for Thing {
    fn name(&self) -> &str {
        &self.0
    }
}

impl Listed for Thing {
    const WHAT: &'static str = "thing";

    fn columns(&self) -> Vec<String> {
        vec![self.0.clone()]
    }
}

#[derive(Default)]
struct Things {
    entries: Registry<Thing>,
}

impl PersistedRegistry for Things {
    type Entry = Thing;
    type Error = Error;

    fn entries(&self) -> &Registry<Thing> {
        &self.entries
    }

    fn add(&mut self, entry: Thing) -> kiri_core::Result<()> {
        self.entries
            .register(entry)
            .map_err(|taken| Error::AlreadyExists {
                what: "thing",
                name: taken.0,
            })
    }

    fn remove(&mut self, name: &str) -> kiri_core::Result<Thing> {
        self.entries
            .unregister(name)
            .ok_or_else(|| Error::NotFound {
                what: "thing",
                name: name.to_owned(),
            })
    }

    fn clear(&mut self) -> kiri_core::Result<usize> {
        let count = self.entries.iter().count();
        self.entries.clear();
        Ok(count)
    }
}

fn things(names: &[&str]) -> Things {
    let mut things = Things::default();
    names
        .iter()
        .for_each(|name| things.add(Thing((*name).to_owned())).unwrap());
    things
}

fn names(things: &Things) -> Vec<&str> {
    things.entries().iter().map(Nameable::name).collect()
}

async fn run(
    things: &mut Things,
    command: RegistryAction<String>,
    needs_confirmation: bool,
) -> Result<()> {
    execute(
        things,
        command,
        needs_confirmation,
        false,
        &Theme::default(),
        |thing| thing.0.clone(),
        async |things, name| {
            things.add(Thing(name))?;
            Ok(())
        },
    )
    .await
}

#[tokio::test]
async fn add_is_left_to_the_caller() {
    let mut things = Things::default();

    run(&mut things, RegistryAction::Add("one".to_owned()), false)
        .await
        .unwrap();

    assert_eq!(names(&things), ["one"]);
}

#[tokio::test]
async fn an_error_of_the_caller_is_passed_on() {
    let mut things = things(&["one"]);

    let error = run(&mut things, RegistryAction::Add("ONE".to_owned()), false)
        .await
        .unwrap_err();

    assert_eq!(error.to_string(), "thing already exists: ONE");
}

#[tokio::test]
async fn remove_with_yes_skips_the_confirmation() {
    let mut things = things(&["one", "two"]);

    run(
        &mut things,
        RegistryAction::Remove {
            name: "one".to_owned(),
            yes: true,
        },
        true,
    )
    .await
    .unwrap();

    assert_eq!(names(&things), ["two"]);
}

#[tokio::test]
async fn remove_needs_no_confirmation_when_the_registry_does_not_ask_for_one() {
    let mut things = things(&["one"]);

    run(
        &mut things,
        RegistryAction::Remove {
            name: "one".to_owned(),
            yes: false,
        },
        false,
    )
    .await
    .unwrap();

    assert!(names(&things).is_empty());
}

#[tokio::test]
async fn removing_an_unknown_name_lists_similar_ones() {
    let mut things = things(&["alpha", "beta"]);

    let error = run(
        &mut things,
        RegistryAction::Remove {
            name: "alp".to_owned(),
            yes: true,
        },
        true,
    )
    .await
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        "thing not found: alp\n\nsimilar things:\n  alpha\n"
    );
}

#[tokio::test]
async fn clear_with_yes_removes_everything() {
    let mut things = things(&["one", "two"]);

    run(&mut things, RegistryAction::Clear { yes: true }, false)
        .await
        .unwrap();

    assert!(names(&things).is_empty());
}

#[tokio::test]
async fn list_leaves_the_registry_alone() {
    let mut things = things(&["one", "two"]);

    run(&mut things, RegistryAction::List, false).await.unwrap();

    assert_eq!(names(&things), ["one", "two"]);
}

#[test]
fn find_returns_the_entry_ignoring_case() {
    let things = things(&["Alpha"]);

    assert_eq!(find(&things, "alpha").unwrap().0, "Alpha");
}

#[test]
fn find_of_an_unknown_name_explains_what_exists() {
    let things = things(&["alpha"]);

    let error = find(&things, "zzz").unwrap_err();

    assert_eq!(
        error.to_string(),
        "thing not found: zzz\n\nexisting things:\n  alpha\n"
    );
}

#[test]
fn find_in_an_empty_registry_says_how_to_add_one() {
    let error = find(&Things::default(), "zzz").unwrap_err();

    assert!(
        error
            .to_string()
            .ends_with("there are no things yet; add one with `thing add`")
    );
}

#[test]
fn only_a_not_found_error_gets_a_hint() {
    let things = things(&["alpha"]);

    let other = with_hint(&things, Error::JavaNotFound, "alpha");

    assert_eq!(other.to_string(), Error::JavaNotFound.to_string());
}
