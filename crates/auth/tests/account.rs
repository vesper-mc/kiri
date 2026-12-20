use kiri_auth::account::offline_uuid;

#[test]
fn matches_the_uuid_java_derives_for_an_offline_player() {
    assert_eq!(offline_uuid("Notch"), "b50ad385829d3141a2167e7d7539ba7f");
    assert_eq!(offline_uuid("Player"), "a01e3843e5213998958af459800e4d11");
}

#[test]
fn is_version_3_with_the_rfc_variant() {
    let uuid = offline_uuid("Steve");

    assert_eq!(uuid.len(), 32);
    assert_eq!(&uuid[12..13], "3");
    assert!(matches!(&uuid[16..17], "8" | "9" | "a" | "b"));
}

#[test]
fn differs_per_name_and_is_case_sensitive() {
    assert_ne!(offline_uuid("Steve"), offline_uuid("Alex"));
    assert_ne!(offline_uuid("Steve"), offline_uuid("steve"));
}

mod accounts {
    use kiri_auth::{
        Error,
        account::{Account, Credentials, MicrosoftCredentials, is_valid_player_name},
    };

    fn microsoft_credentials() -> MicrosoftCredentials {
        MicrosoftCredentials {
            client_id: "client".to_owned(),
            refresh_token: "refresh-secret".to_owned(),
            access_token: "access-secret".to_owned(),
            access_token_expires_at: 1_000,
        }
    }

    #[test]
    fn player_names_are_one_to_sixteen_letters_digits_or_underscores() {
        ["a", "Steve", "Steve_1", "0123456789abcdef"]
            .iter()
            .for_each(|name| assert!(is_valid_player_name(name), "{name}"));
        ["", "0123456789abcdefg", "Ste ve", "Steve!", "ü", "a-b"]
            .iter()
            .for_each(|name| assert!(!is_valid_player_name(name), "{name}"));
    }

    #[test]
    fn an_offline_account_has_the_offline_uuid_and_no_credentials() {
        let account = Account::offline("Steve").unwrap();

        assert_eq!(account.name, "Steve");
        assert_eq!(account.uuid, super::offline_uuid("Steve"));
        assert_eq!(account.credentials, Credentials::Offline);
    }

    #[test]
    fn an_offline_account_rejects_an_invalid_name() {
        assert!(matches!(
            Account::offline("not valid"),
            Err(Error::InvalidAccountName { name }) if name == "not valid"
        ));
    }

    #[test]
    fn an_offline_session_uses_the_legacy_user_type_and_token_zero() {
        let session = Account::offline("Steve").unwrap().session();

        assert_eq!(session.name, "Steve");
        assert_eq!(session.uuid, super::offline_uuid("Steve"));
        assert_eq!(session.access_token, "0");
        assert_eq!(session.user_type, "legacy");
    }

    #[test]
    fn a_microsoft_session_carries_the_access_token_and_the_msa_user_type() {
        let account = Account {
            name: "Alex".to_owned(),
            uuid: "ab".repeat(16),
            credentials: Credentials::Microsoft(microsoft_credentials()),
        };

        let session = account.session();

        assert_eq!(session.access_token, "access-secret");
        assert_eq!(session.user_type, "msa");
        assert_eq!(session.uuid, "ab".repeat(16));
    }

    #[test]
    fn debug_output_never_contains_the_tokens() {
        let printed = format!("{:?}", microsoft_credentials());

        assert!(!printed.contains("refresh-secret"));
        assert!(!printed.contains("access-secret"));
        assert!(printed.contains("client"));
    }

    #[test]
    fn an_access_token_is_stale_within_a_minute_of_expiring() {
        let credentials = microsoft_credentials();

        assert!(credentials.has_fresh_access_token(900));
        assert!(!credentials.has_fresh_access_token(940));
        assert!(!credentials.has_fresh_access_token(1_000));
        assert!(!credentials.has_fresh_access_token(5_000));
    }
}
