use std::{
    env,
    io::{self, IsTerminal},
};

use anyhow::{Result, bail};
use kiri_auth::{
    account::{Account, Credentials},
    login::LoginManager,
    microsoft::{DeviceCode, Endpoints, MicrosoftAuth},
    registry::AccountRegistry,
};
use kiri_command::Command;
use kiri_registry::{PersistedRegistry, nameable::Nameable};
use serde::Serialize;

use crate::{
    command::{
        Node, account_names,
        action::{AccountAction, Action, RegistryAction},
        listed::kind_of,
        registry::{self, find},
        string,
    },
    context::Context,
    theme::{Style, Theme},
    ui::{format, json},
};

#[derive(Serialize)]
struct AccountJson {
    name: String,
    kind: &'static str,
    uuid: String,
}

impl AccountJson {
    fn from_account(account: &Account) -> Self {
        Self {
            name: account.name.clone(),
            kind: kind_of(account),
            uuid: account.uuid.clone(),
        }
    }
}

#[derive(Serialize)]
struct RefreshedAccountsJson {
    refreshed: Vec<AccountJson>,
}

pub const CLIENT_ID_VARIABLE: &str = "KIRI_MICROSOFT_CLIENT_ID";
pub const BORROWED_CLIENT_ID: &str = "00000000402b5328";

pub async fn execute(context: &Context, action: AccountAction) -> Result<()> {
    let mut registry = AccountRegistry::load(context.paths().accounts_file())?;
    let theme = context.theme().current();
    match action {
        AccountAction::Registry(action) => {
            let may_have_removed = matches!(
                action,
                RegistryAction::Remove { .. } | RegistryAction::Clear { .. }
            );
            registry::execute(
                &mut registry,
                action,
                false,
                context.is_json(),
                &theme,
                AccountJson::from_account,
                async |registry, ()| add(context, registry).await,
            )
            .await?;
            if may_have_removed {
                let mut login = LoginManager::load(context.paths().login_file())?;
                if login
                    .current_name()
                    .is_some_and(|name| registry.entries().get(name).is_none())
                {
                    login.logout()?;
                }
            }

            Ok(())
        }
        AccountAction::Refresh(name) => refresh(context, &mut registry, name.as_deref()).await,
    }
}

async fn add(context: &Context, registry: &mut AccountRegistry) -> Result<()> {
    let account = sign_in(context).await?;
    let json_entry = AccountJson::from_account(&account);
    registry.add(account)?;
    if context.is_json() {
        return json::print(&json_entry);
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    println!(
        "{} {}",
        style.info("added account"),
        style.accent(&json_entry.name)
    );
    Ok(())
}

async fn sign_in(context: &Context) -> Result<Account> {
    let configured = env::var(CLIENT_ID_VARIABLE).ok();
    let client_id = client_id(configured.as_deref());
    let theme = context.theme().current();

    let endpoints = Endpoints::production();
    let account = MicrosoftAuth::new(context.client()?, &endpoints)
        .sign_in(client_id, |code| {
            eprintln!(
                "{}",
                sign_in_prompt_styled(code, &theme, io::stderr().is_terminal())
            );
        })
        .await?;
    Ok(account)
}

pub fn client_id(configured: Option<&str>) -> &str {
    configured
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .unwrap_or(BORROWED_CLIENT_ID)
}

pub fn sign_in_prompt(code: &DeviceCode) -> String {
    sign_in_prompt_styled(code, &Theme::default(), false)
}

pub fn sign_in_prompt_styled(code: &DeviceCode, theme: &Theme, colored: bool) -> String {
    let style = theme.style(colored);
    format!(
        "{} {}\n{} {}\n{}",
        style.text("open"),
        style.accent(&code.verification_uri_complete),
        style.text("code:"),
        style.prompt(&code.user_code),
        style.muted("waiting for you to sign in, Ctrl-C cancels"),
    )
}

async fn refresh(
    context: &Context,
    registry: &mut AccountRegistry,
    name: Option<&str>,
) -> Result<()> {
    let theme = context.theme().current();
    let out_style = Style::stdout(&theme);
    let names: Vec<String> = match name {
        Some(name) => vec![find(registry, name)?.name.clone()],
        None => registry
            .entries()
            .iter()
            .filter(|account| matches!(account.credentials, Credentials::Microsoft(_)))
            .map(|account| account.name().to_owned())
            .collect(),
    };
    let is_json = context.is_json();
    if names.is_empty() {
        if is_json {
            return json::print(&RefreshedAccountsJson {
                refreshed: Vec::new(),
            });
        }

        println!(
            "{}",
            out_style.muted("there are no Microsoft accounts to refresh")
        );
        return Ok(());
    }

    let endpoints = Endpoints::production();
    let auth = MicrosoftAuth::new(context.client()?, &endpoints);
    let mut login = LoginManager::load(context.paths().login_file())?;
    let mut failed = 0;
    let mut refreshed = Vec::new();
    for name in &names {
        match registry.refresh(&auth, name).await {
            Ok(account) => {
                let refreshed_name = account.name.clone();
                if is_json {
                    refreshed.push(AccountJson::from_account(account));
                } else {
                    println!(
                        "{} {}",
                        out_style.info("refreshed"),
                        out_style.accent(&refreshed_name)
                    );
                }
                if login
                    .current_name()
                    .is_some_and(|current| current.eq_ignore_ascii_case(name))
                    && login.current_name() != Some(refreshed_name.as_str())
                {
                    login.login(registry, &refreshed_name)?;
                }
            }
            Err(error) if names.len() == 1 => return Err(error.into()),
            Err(error) => {
                failed += 1;
                eprintln!(
                    "{}",
                    format::error_line(
                        &format!("could not refresh {name}: {error}"),
                        &theme,
                        io::stderr().is_terminal()
                    )
                );
            }
        }
    }

    if failed > 0 {
        bail!(
            "{failed} of {} accounts could not be refreshed",
            names.len()
        );
    }

    if is_json {
        return json::print(&RefreshedAccountsJson { refreshed });
    }

    Ok(())
}

fn registry_action(action: RegistryAction<()>) -> Action {
    Action::Account(AccountAction::Registry(action))
}

pub(crate) fn command() -> Node {
    Command::literal("account")
        .alias("acc")
        .help("Manage accounts")
        .executes(|_| Ok(registry_action(RegistryAction::List)))
        .then(registry::list("List the accounts", registry_action))
        .then(
            Command::literal("add")
                .alias("new")
                .help("Sign in with a Microsoft account; KIRI_MICROSOFT_CLIENT_ID overrides the client id")
                .executes(|_| Ok(registry_action(RegistryAction::Add(())))),
        )
        .then(registry::remove("account", account_names(), registry_action))
        .then(registry::clear("Remove every account", registry_action))
        .then(
            Command::literal("refresh")
                .help("Sign in again with the saved Microsoft login; every Microsoft account when none is given")
                .executes(|_| Ok(Action::Account(AccountAction::Refresh(None))))
                .then(
                    Command::arg("account", account_names())
                        .help("Account to refresh")
                        .executes(|ctx| {
                            Ok(Action::Account(AccountAction::Refresh(Some(string(
                                ctx, "account",
                            )))))
                        }),
                ),
        )
}
