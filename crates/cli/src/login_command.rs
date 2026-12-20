use anyhow::Result;
use kiri_core::{
    account::{Account, Session},
    account_registry::AccountRegistry,
    login::LoginManager,
    microsoft::{Endpoints, MicrosoftAuth},
};

use crate::{
    action::LoginAction, context::Context, listed::kind_of, registry_command::with_hint,
    theme::Style,
};

const HIDDEN_ACCESS_TOKEN: &str = "<hidden>";

pub fn execute(context: &Context, action: LoginAction) -> Result<()> {
    let mut manager = LoginManager::load(context.paths())?;
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    match action {
        LoginAction::Offline => {
            manager.logout()?;
            println!(
                "{} {}",
                style.warning("logged out; playing offline as"),
                style.accent(context.config().offline_username()),
            );
            Ok(())
        }
        LoginAction::Account(name) => {
            let accounts = AccountRegistry::load(context.paths())?;
            let account = manager
                .login(&accounts, &name)
                .map_err(|error| with_hint(&accounts, error, &name))?;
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
        println!(
            "{}{}{}",
            style.muted("not logged in (playing offline as "),
            style.accent(offline_username),
            style.muted(")"),
        );
        return Ok(());
    };

    let accounts = AccountRegistry::load(context.paths())?;
    match manager.current(&accounts) {
        Ok(Some(account)) => {
            println!(
                "{} {} {}",
                style.info("logged in as"),
                style.accent(&account.name),
                style.muted(&format!("({})", kind_of(account))),
            );
            Ok(())
        }
        Ok(None) => {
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

/// Returns the active session; a dry run never refreshes and hides the access token.
pub async fn session(context: &Context, dry_run: bool) -> Result<Session> {
    let mut manager = LoginManager::load(context.paths())?;
    let offline_username = context.config().offline_username();
    let Some(name) = manager.current_name().map(str::to_owned) else {
        return Ok(Account::offline(offline_username)?.session());
    };

    let mut accounts = AccountRegistry::load(context.paths())?;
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
    manager
        .session(&mut accounts, &auth)
        .await
        .map_err(|error| with_hint(&accounts, error, &name))
}
