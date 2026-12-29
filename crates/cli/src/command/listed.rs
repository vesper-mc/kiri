use kiri_auth::account::{Account, Credentials};
use kiri_core::instance::Instance;
use kiri_meta::{loader::Loader, side::Side};
use kiri_registry::nameable::Nameable;

pub trait Listed: Nameable {
    const WHAT: &'static str;

    fn columns(&self) -> Vec<String>;
}

pub fn loader_name(loader: Option<&Loader>) -> String {
    loader.map_or_else(|| "vanilla".to_owned(), ToString::to_string)
}

pub fn platform_name(instance: &Instance) -> String {
    let loader = loader_name(instance.loader.as_ref());
    match instance.side {
        Side::Client => loader,
        Side::Server => format!("{loader} server"),
    }
}

pub fn kind_of(account: &Account) -> &'static str {
    match account.credentials {
        Credentials::Offline => "offline",
        Credentials::Microsoft(_) => "microsoft",
    }
}

impl Listed for Instance {
    const WHAT: &'static str = "instance";

    fn columns(&self) -> Vec<String> {
        vec![self.name.clone(), self.version.clone(), platform_name(self)]
    }
}

impl Listed for Account {
    const WHAT: &'static str = "account";

    fn columns(&self) -> Vec<String> {
        vec![
            self.name.clone(),
            kind_of(self).to_owned(),
            self.uuid.clone(),
        ]
    }
}
