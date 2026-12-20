use kiri_core::{
    account::{Account, Credentials},
    instance::Instance,
    nameable::Nameable,
};

/// What a registry's commands need to know about its entries.
pub trait Listed: Nameable {
    const WHAT: &'static str;

    fn columns(&self) -> Vec<String>;
}

pub fn loader_name(instance: &Instance) -> String {
    instance
        .loader
        .as_ref()
        .map_or_else(|| "vanilla".to_owned(), ToString::to_string)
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
        vec![self.name.clone(), self.version.clone(), loader_name(self)]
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
