use anyhow::Result;
use kiri_auth::{
    account::{Account, Session},
    login::LoginManager,
    microsoft::{Endpoints, MicrosoftAuth},
    registry::AccountRegistry,
};
use kiri_command::Command;
use serde::Serialize;

use crate::{
    command::{
        Node, account_names,
        action::{Action, LoginAction},
        listed::kind_of,
        registry::with_hint,
        string,
    },
    context::Context,
    theme::Style,
    ui::json,
};

const HIDDEN_ACCESS_TOKEN: &str = "<hidden>";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LoginStatusJson<'a> {
    logged_in: bool,
    name: &'a str,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    uuid: Option<&'a str>,
}

pub fn execute(context: &Context, action: LoginAction) -> Result<()> {
    let mut manager = LoginManager::load(context.paths().login_file())?;
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    match action {
        LoginAction::Offline => {
            manager.logout()?;
            let offline_username = context.config().offline_username();
            if context.is_json() {
                return json::print(&LoginStatusJson {
                    logged_in: false,
                    name: offline_username,
                    kind: "offline",
                    uuid: None,
                });
            }

            println!(
                "{} {}",
                style.warning("logged out; playing offline as"),
                style.accent(offline_username),
            );
            Ok(())
        }
        LoginAction::Account(name) => {
            let accounts = AccountRegistry::load(context.paths().accounts_file())?;
            let account = manager
                .login(&accounts, &name)
                .map_err(|error| with_hint(&accounts, error, &name))?;
            if context.is_json() {
                return json::print(&LoginStatusJson {
                    logged_in: true,
                    name: &account.name,
                    kind: kind_of(account),
                    uuid: Some(&account.uuid),
                });
            }

            println!(
                "{} {}",
                style.info("logged in as"),
                style.accent(&account.name)
            );
            Ok(())
        }
        LoginAction::Show => show(context, &manager, &style),
    }
}

fn show(context: &Context, manager: &LoginManager, style: &Style<'_>) -> Result<()> {
    let offline_username = context.config().offline_username();
    let Some(name) = manager.current_name() else {
        if context.is_json() {
            return json::print(&LoginStatusJson {
                logged_in: false,
                name: offline_username,
                kind: "offline",
                uuid: None,
            });
        }

        println!(
            "{}{}{}",
            style.muted("not logged in (playing offline as "),
            style.accent(offline_username),
            style.muted(")"),
        );
        return Ok(());
    };

    let accounts = AccountRegistry::load(context.paths().accounts_file())?;
    match manager.current(&accounts) {
        Ok(Some(account)) => {
            if context.is_json() {
                return json::print(&LoginStatusJson {
                    logged_in: true,
                    name: &account.name,
                    kind: kind_of(account),
                    uuid: Some(&account.uuid),
                });
            }

            println!(
                "{} {} {}",
                style.info("logged in as"),
                style.accent(&account.name),
                style.muted(&format!("({})", kind_of(account))),
            );
            Ok(())
        }
        Ok(None) => {
            if context.is_json() {
                return json::print(&LoginStatusJson {
                    logged_in: false,
                    name: offline_username,
                    kind: "offline",
                    uuid: None,
                });
            }

            println!(
                "{}{}{}",
                style.muted("not logged in (playing offline as "),
                style.accent(offline_username),
                style.muted(")"),
            );
            Ok(())
        }
        Err(error) => Err(with_hint(&accounts, error, name)),
    }
}

/// Dry run skips refresh and hides the access token; offline returns an offline session.
pub async fn session(context: &Context, dry_run: bool, offline: bool) -> Result<Session> {
    let mut manager = LoginManager::load(context.paths().login_file())?;
    let offline_username = context.config().offline_username();
    let Some(name) = manager.current_name().map(str::to_owned) else {
        return Ok(Account::offline(offline_username)?.session());
    };

    let mut accounts = AccountRegistry::load(context.paths().accounts_file())?;
    if offline {
        return match manager
            .current(&accounts)
            .map_err(|error| with_hint(&accounts, error, &name))?
        {
            Some(account) => Ok(Account::offline(&account.name)?.session()),
            None => Ok(Account::offline(offline_username)?.session()),
        };
    }

    if dry_run {
        return match manager
            .current(&accounts)
            .map_err(|error| with_hint(&accounts, error, &name))?
        {
            Some(account) => Ok(Session {
                access_token: HIDDEN_ACCESS_TOKEN.to_owned(),
                ..account.session()
            }),
            None => Ok(Account::offline(offline_username)?.session()),
        };
    }

    let endpoints = Endpoints::production();
    let auth = MicrosoftAuth::new(context.client()?, &endpoints);
    match manager.session(&mut accounts, &auth).await {
        Ok(session) => Ok(session),
        Err(error @ kiri_auth::Error::Http { .. }) => {
            tracing::warn!(%error, "could not refresh account {name}; playing offline");
            Ok(Account::offline(&name)?.session())
        }
        Err(error) => Err(with_hint(&accounts, error, &name)),
    }
}

pub(crate) fn command() -> Node {
    Command::literal("login")
        .help("Show or switch the account used to launch instances")
        .executes(|_| Ok(Action::Login(LoginAction::Show)))
        .then(
            Command::literal("offline")
                .help("Play offline as Player instead of as a saved account")
                .executes(|_| Ok(Action::Login(LoginAction::Offline))),
        )
        .then(
            Command::arg("account", account_names())
                .help("Account to log in as")
                .executes(|ctx| Ok(Action::Login(LoginAction::Account(string(ctx, "account"))))),
        )
}
