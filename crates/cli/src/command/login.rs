use anyhow::Result;
use kiri_app::Error as AppError;
use kiri_auth::{
    Error as AuthError, account::Session, login::LoginManager, registry::AccountRegistry,
};
use kiri_command::Command;
use kiri_core::Error as CoreError;
use serde::Serialize;

use crate::{
    app::unwrap_layer,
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
    let paths = context.paths();
    let offline_username = context.config().offline_username();
    let found = if offline {
        kiri_app::login::offline_session(paths, offline_username)
    } else if dry_run {
        let is_logged_in = LoginManager::load(paths.login_file())?
            .current_name()
            .is_some();
        kiri_app::login::current_account(paths, offline_username).map(|account| {
            let session = account.session();
            if is_logged_in {
                Session {
                    access_token: HIDDEN_ACCESS_TOKEN.to_owned(),
                    ..session
                }
            } else {
                session
            }
        })
    } else {
        kiri_app::login::session(context.client()?, paths, offline_username).await
    };
    match found {
        Ok(session) => Ok(session),
        Err(AppError::Core(CoreError::Auth(error @ AuthError::NotFound { .. }))) => {
            let accounts = AccountRegistry::load(paths.accounts_file())?;
            let manager = LoginManager::load(paths.login_file())?;
            let name = manager.current_name().unwrap_or(offline_username);
            Err(with_hint(&accounts, error, name))
        }
        Err(error) => Err(unwrap_layer(error)),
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
