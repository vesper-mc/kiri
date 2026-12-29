use kiri_auth::account::{Account, Credentials, MicrosoftCredentials};
use kiri_cli::command::listed::{Listed, kind_of, loader_name, platform_name};
use kiri_core::instance::Instance;

#[test]
fn an_instance_lists_its_name_version_and_loader() {
    let vanilla = Instance::new("main", "1.20.1");
    let fabric = Instance {
        loader: Some(kiri_meta::loader::Loader::fabric("0.16.9")),
        ..vanilla.clone()
    };

    assert_eq!(vanilla.columns(), ["main", "1.20.1", "vanilla"]);
    assert_eq!(fabric.columns(), ["main", "1.20.1", "fabric 0.16.9"]);
    assert_eq!(Instance::WHAT, "instance");
}

#[test]
fn an_offline_account_lists_its_name_kind_and_uuid() {
    let account = Account::offline("Steve").unwrap();

    assert_eq!(account.columns(), ["Steve", "offline", &account.uuid]);
    assert_eq!(Account::WHAT, "account");
}

#[test]
fn a_microsoft_account_lists_no_token() {
    let account = Account {
        name: "Alex".to_owned(),
        uuid: "ab".repeat(16),
        credentials: Credentials::Microsoft(MicrosoftCredentials {
            client_id: "client".to_owned(),
            refresh_token: "refresh-secret".to_owned(),
            access_token: "access-secret".to_owned(),
            access_token_expires_at: 1,
        }),
    };

    let columns = account.columns();

    assert_eq!(columns[1], "microsoft");
    assert!(columns.iter().all(|column| !column.contains("secret")));
}

#[test]
fn the_loader_of_an_instance_is_named_or_vanilla() {
    let vanilla = Instance::new("main", "1.20.1");
    let forge = Instance {
        loader: Some(kiri_meta::loader::Loader::forge("47.2.0")),
        ..Instance::new("main", "1.20.1")
    };

    assert_eq!(loader_name(vanilla.loader.as_ref()), "vanilla");
    assert_eq!(loader_name(forge.loader.as_ref()), "forge 47.2.0");
}

#[test]
fn an_account_is_offline_or_microsoft() {
    let offline = Account::offline("Steve").unwrap();
    let microsoft = Account {
        credentials: Credentials::Microsoft(MicrosoftCredentials {
            client_id: String::new(),
            refresh_token: String::new(),
            access_token: String::new(),
            access_token_expires_at: 0,
        }),
        ..offline.clone()
    };

    assert_eq!(kind_of(&offline), "offline");
    assert_eq!(kind_of(&microsoft), "microsoft");
}

#[test]
fn a_server_is_listed_as_one() {
    let server = Instance {
        side: kiri_meta::side::Side::Server,
        loader: Some(kiri_meta::loader::Loader::fabric("0.16.9")),
        ..Instance::new("local", "1.20.1")
    };

    assert_eq!(platform_name(&server), "fabric 0.16.9 server");
    assert_eq!(
        server.columns(),
        ["local", "1.20.1", "fabric 0.16.9 server"]
    );
}
