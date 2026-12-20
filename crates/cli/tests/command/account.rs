use crate::common::serve_in_background;
use kiri_auth::microsoft::{Endpoints, MicrosoftAuth};
use kiri_cli::{
    command::account::{BORROWED_CLIENT_ID, client_id, sign_in_prompt, sign_in_prompt_styled},
    theme::palettes,
};
use kiri_net::http;

#[test]
fn client_id_falls_back_to_the_borrowed_one_when_unset_or_blank() {
    assert_eq!(client_id(None), BORROWED_CLIENT_ID);
    assert_eq!(client_id(Some("   ")), BORROWED_CLIENT_ID);
}

#[test]
fn client_id_prefers_the_configured_one_trimmed() {
    assert_eq!(client_id(Some(" my-client ")), "my-client");
}

#[tokio::test]
async fn sign_in_prompt_includes_the_clickable_link_and_the_code() {
    let url = serve_in_background(|_| {
        vec![
            (
                "/devicecode".to_owned(),
                r#"{"device_code":"dev","user_code":"ABCD-EFGH","verification_uri":"https://example.invalid/link","expires_in":900,"interval":0}"#.to_owned(),
            ),
            (
                "/token".to_owned(),
                r#"{"access_token":"msa-access","refresh_token":"msa-refresh","expires_in":3600}"#.to_owned(),
            ),
            (
                "/xbox".to_owned(),
                r#"{"Token":"xbl-token","DisplayClaims":{"xui":[{"uhs":"user-hash"}]}}"#.to_owned(),
            ),
            (
                "/xsts".to_owned(),
                r#"{"Token":"xsts-token","DisplayClaims":{"xui":[{"uhs":"user-hash"}]}}"#.to_owned(),
            ),
            (
                "/login".to_owned(),
                r#"{"access_token":"mc-access","expires_in":86400}"#.to_owned(),
            ),
            (
                "/profile".to_owned(),
                r#"{"id":"0123456789abcdef0123456789abcdef","name":"Alex"}"#.to_owned(),
            ),
        ]
    });
    let client = http::client().unwrap();
    let endpoints = Endpoints::under(&url);
    let mut prompt = None;
    let mut styled = None;
    let mocha = palettes::find("catppuccin-mocha").unwrap();

    MicrosoftAuth::new(&client, &endpoints)
        .sign_in("my-client", |code| {
            prompt = Some(sign_in_prompt(code));
            styled = Some(sign_in_prompt_styled(code, &mocha, true));
        })
        .await
        .unwrap();

    assert_eq!(
        prompt.as_deref(),
        Some(
            "open https://example.invalid/link?otc=ABCD-EFGH\ncode: ABCD-EFGH\nwaiting for you to sign in, Ctrl-C cancels"
        )
    );
    let styled = styled.unwrap();
    assert!(
        styled.contains(
            &mocha
                .accent
                .wrap("https://example.invalid/link?otc=ABCD-EFGH")
        ),
        "{styled:?}"
    );
    assert!(
        styled.contains(&mocha.prompt.wrap("ABCD-EFGH")),
        "{styled:?}"
    );
    assert!(
        styled.contains(
            &mocha
                .muted
                .wrap("waiting for you to sign in, Ctrl-C cancels")
        ),
        "{styled:?}"
    );
}

#[cfg(target_os = "linux")]
mod cli {
    use std::fs;

    use crate::common::*;

    #[test]
    fn accounts_are_listed_alphabetically_in_aligned_columns() {
        let data_home = data_home_with_installable_version("cli-account-list");
        add_offline_account(&data_home, "Steve");
        add_offline_account(&data_home, "alexander");
        add_microsoft_account(&data_home, "Bob", "token");

        let listed = stdout(&kiri_in(&data_home, &["account", "list"]));

        let kinds: Vec<_> = listed
            .lines()
            .map(|line| line.split_whitespace().take(2).collect::<Vec<_>>())
            .collect();
        assert_eq!(
            kinds,
            [
                ["alexander", "offline"],
                ["Bob", "microsoft"],
                ["Steve", "offline"]
            ]
        );
        assert!(
            listed
                .lines()
                .all(|line| line.len() == listed.lines().next().unwrap().len())
        );
    }

    #[test]
    fn listing_without_accounts_prints_nothing() {
        let data_home = data_home_with_installable_version("cli-account-list-empty");

        let listed = kiri_in(&data_home, &["account", "list"]);

        assert!(listed.status.success());
        assert_eq!(stdout(&listed), "");
    }

    #[test]
    fn the_accounts_file_is_hidden_binary_and_shows_no_name_or_token() {
        let data_home = data_home_with_installable_version("cli-account-file");
        add_offline_account(&data_home, "Steve");
        add_microsoft_account(&data_home, "Alexandra", "access-token-value");

        let stored = fs::read(data_home.join("kiri/.accounts")).unwrap();

        assert!(stored.starts_with(b"KIRI"));
        [
            &b"Steve"[..],
            b"Alexandra",
            b"access-token-value",
            b"refresh-token-value",
        ]
        .iter()
        .for_each(|text| assert!(!stored.windows(text.len()).any(|window| window == *text)));
        assert!(!data_home.join("kiri/accounts.json").exists());
    }

    #[test]
    fn adding_rejects_a_name_or_microsoft_flag() {
        let data_home = data_home_with_installable_version("cli-account-add-args");

        let with_name = kiri_in(&data_home, &["account", "add", "Steve"]);
        let with_flag = kiri_in(&data_home, &["account", "add", "--microsoft"]);

        assert!(!with_name.status.success());
        assert!(!with_flag.status.success());
    }

    #[test]
    fn removing_needs_no_confirmation_and_forgets_the_account() {
        let data_home = data_home_with_installable_version("cli-account-remove");
        add_offline_account(&data_home, "Steve");
        add_offline_account(&data_home, "Alex");

        let removed = kiri_in(&data_home, &["account", "remove", "steve"]);

        assert!(removed.status.success(), "{}", stderr(&removed));
        assert_eq!(stdout(&removed), "removed account Steve\n");
        assert!(stdout(&kiri_in(&data_home, &["account", "list"])).starts_with("Alex"));
    }

    #[test]
    fn removing_an_unknown_account_suggests_similar_ones() {
        let data_home = data_home_with_installable_version("cli-account-remove-unknown");
        add_offline_account(&data_home, "Steve");

        let removed = kiri_in(&data_home, &["account", "remove", "Stev"]);

        assert!(!removed.status.success());
        assert!(stderr(&removed).contains("account not found: Stev"));
        assert!(stderr(&removed).contains("similar accounts:\n  Steve  offline"));
    }

    #[test]
    fn clearing_needs_yes_without_a_terminal_and_then_removes_everything() {
        let data_home = data_home_with_installable_version("cli-account-clear");
        add_offline_account(&data_home, "Steve");
        add_offline_account(&data_home, "Alex");

        let refused = kiri_in(&data_home, &["account", "clear"]);
        let cleared = kiri_in(&data_home, &["account", "clear", "--yes"]);

        assert!(!refused.status.success());
        assert!(stderr(&refused).contains("Pass --yes"));
        assert_eq!(stdout(&cleared), "removed 2 account(s)\n");
        assert_eq!(stdout(&kiri_in(&data_home, &["account", "list"])), "");
    }

    #[test]
    fn a_file_from_another_machine_is_reported_and_left_alone() {
        let data_home = data_home_with_installable_version("cli-account-foreign-file");
        fs::write(data_home.join("kiri/.accounts"), b"KIRI\x01not sealed here").unwrap();

        let listed = kiri_in(&data_home, &["account", "list"]);

        assert!(!listed.status.success());
        assert!(stderr(&listed).contains("damaged or was saved on another machine"));
        assert_eq!(
            fs::read(data_home.join("kiri/.accounts")).unwrap(),
            b"KIRI\x01not sealed here"
        );
    }

    #[test]
    fn refreshing_without_microsoft_accounts_says_so() {
        let data_home = data_home_with_installable_version("cli-account-refresh-none");
        add_offline_account(&data_home, "Steve");

        let refreshed = kiri_in(&data_home, &["account", "refresh"]);

        assert!(refreshed.status.success(), "{}", stderr(&refreshed));
        assert_eq!(
            stdout(&refreshed),
            "there are no Microsoft accounts to refresh\n"
        );
    }

    #[test]
    fn refreshing_an_offline_account_by_name_is_an_error() {
        let data_home = data_home_with_installable_version("cli-account-refresh-offline");
        add_offline_account(&data_home, "Steve");

        let refreshed = kiri_in(&data_home, &["account", "refresh", "Steve"]);

        assert!(!refreshed.status.success());
        assert!(stderr(&refreshed).contains("Steve is an offline account"));
    }

    #[test]
    fn refreshing_an_unknown_account_suggests_similar_ones() {
        let data_home = data_home_with_installable_version("cli-account-refresh-unknown");
        add_offline_account(&data_home, "Steve");

        let refreshed = kiri_in(&data_home, &["account", "refresh", "ste"]);

        assert!(!refreshed.status.success());
        assert!(stderr(&refreshed).contains("similar accounts:"));
    }
}
