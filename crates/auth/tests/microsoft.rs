mod common;

use common::Server;
use kiri_auth::{
    Error,
    account::{Account, Credentials, MicrosoftCredentials},
    microsoft::{DeviceCode, Endpoints, MicrosoftAuth},
};

const DEVICE: &str = r#"{"device_code":"dev","user_code":"ABCD-EFGH","verification_uri":"https://example.invalid/link","expires_in":900,"interval":1}"#;
const SHORT_LIVED_DEVICE: &str = r#"{"device_code":"dev","user_code":"ABCD-EFGH","verification_uri":"https://example.invalid/link","expires_in":3,"interval":1}"#;
const PENDING: (u16, &str) = (400, r#"{"error":"authorization_pending"}"#);
const SLOW_DOWN: (u16, &str) = (400, r#"{"error":"slow_down"}"#);
const TOKENS: (u16, &str) = (
    200,
    r#"{"access_token":"msa-access","refresh_token":"msa-refresh","expires_in":3600}"#,
);
const TOKENS_WITHOUT_REFRESH: (u16, &str) =
    (200, r#"{"access_token":"msa-access-2","expires_in":3600}"#);
const XBOX: &str = r#"{"Token":"xbl-token","DisplayClaims":{"xui":[{"uhs":"user-hash"}]}}"#;
const XSTS: (u16, &str) = (
    200,
    r#"{"Token":"xsts-token","DisplayClaims":{"xui":[{"uhs":"user-hash"}]}}"#,
);
const LOGIN: &str = r#"{"access_token":"mc-access","expires_in":86400}"#;
const PROFILE: (u16, &str) = (
    200,
    r#"{"id":"0123456789abcdef0123456789abcdef","name":"Alex"}"#,
);

struct Answers {
    device: &'static str,
    token: Vec<(u16, &'static str)>,
    xsts: (u16, &'static str),
    profile: (u16, &'static str),
}

impl Default for Answers {
    fn default() -> Self {
        Self {
            device: DEVICE,
            token: vec![PENDING, TOKENS],
            xsts: XSTS,
            profile: PROFILE,
        }
    }
}

async fn serve(answers: Answers) -> Server {
    let mut token_requests = 0;
    Server::serve(move |path| {
        let (status, body) = match path {
            "/devicecode" | "/titledevicecode" => (200, answers.device),
            "/token" | "/titletoken" => {
                let answer = answers.token[token_requests.min(answers.token.len() - 1)];
                token_requests += 1;
                answer
            }
            "/xbox" => (200, XBOX),
            "/xsts" => answers.xsts,
            "/login" => (200, LOGIN),
            "/profile" => answers.profile,
            _ => (404, ""),
        };
        (status, body.as_bytes().to_vec())
    })
    .await
}

fn microsoft_account(name: &str) -> Account {
    Account {
        name: name.to_owned(),
        uuid: "0123456789abcdef0123456789abcdef".to_owned(),
        credentials: Credentials::Microsoft(MicrosoftCredentials {
            client_id: "my-client".to_owned(),
            refresh_token: "old-refresh".to_owned(),
            access_token: "old-access".to_owned(),
            access_token_expires_at: 1,
        }),
    }
}

async fn sign_in(server: &Server) -> kiri_auth::Result<(Account, Vec<DeviceCode>)> {
    let client = reqwest::Client::new();
    let endpoints = Endpoints::under(&server.url);
    let mut codes = Vec::new();
    let account = MicrosoftAuth::new(&client, &endpoints)
        .sign_in("my-client", |code| codes.push(code.clone()))
        .await?;
    Ok((account, codes))
}

#[tokio::test(start_paused = true)]
async fn signing_in_gives_the_minecraft_profile_with_its_credentials() {
    let server = serve(Answers::default()).await;
    let before = common::unix_seconds();

    let (account, _) = sign_in(&server).await.unwrap();

    assert_eq!(account.name, "Alex");
    assert_eq!(account.uuid, "0123456789abcdef0123456789abcdef");
    let Credentials::Microsoft(microsoft) = account.credentials else {
        panic!("not a Microsoft account");
    };
    assert_eq!(microsoft.client_id, "my-client");
    assert_eq!(microsoft.refresh_token, "msa-refresh");
    assert_eq!(microsoft.access_token, "mc-access");
    assert!(microsoft.access_token_expires_at >= before + 86_400);
    assert!(microsoft.access_token_expires_at <= common::unix_seconds() + 86_400);
}

#[tokio::test(start_paused = true)]
async fn the_user_is_told_the_code_before_the_waiting_starts() {
    let server = serve(Answers::default()).await;

    let (_, codes) = sign_in(&server).await.unwrap();

    assert_eq!(codes.len(), 1);
    assert_eq!(codes[0].user_code, "ABCD-EFGH");
    assert_eq!(codes[0].verification_uri, "https://example.invalid/link");
    assert_eq!(
        codes[0].verification_uri_complete,
        "https://example.invalid/link?otc=ABCD-EFGH"
    );
}

#[tokio::test(start_paused = true)]
async fn uses_verification_uri_complete_when_the_service_provides_it() {
    let server = serve(Answers {
        device: r#"{"device_code":"dev","user_code":"ABCD-EFGH","verification_uri":"https://example.invalid/link","verification_uri_complete":"https://example.invalid/custom?code=ABCD-EFGH","expires_in":900,"interval":1}"#,
        ..Answers::default()
    })
    .await;

    let (_, codes) = sign_in(&server).await.unwrap();

    assert_eq!(
        codes[0].verification_uri_complete,
        "https://example.invalid/custom?code=ABCD-EFGH"
    );
}

#[tokio::test(start_paused = true)]
async fn appends_otc_with_ampersand_when_verification_uri_already_has_a_query() {
    let server = serve(Answers {
        device: r#"{"device_code":"dev","user_code":"ABCD-EFGH","verification_uri":"https://example.invalid/link?lang=en","expires_in":900,"interval":1}"#,
        ..Answers::default()
    })
    .await;

    let (_, codes) = sign_in(&server).await.unwrap();

    assert_eq!(
        codes[0].verification_uri_complete,
        "https://example.invalid/link?lang=en&otc=ABCD-EFGH"
    );
}

#[tokio::test(start_paused = true)]
async fn the_steps_run_in_order_and_pass_each_token_on() {
    let server = serve(Answers::default()).await;

    sign_in(&server).await.unwrap();

    assert_eq!(
        server.requested_paths(),
        [
            "/devicecode",
            "/token",
            "/token",
            "/xbox",
            "/xsts",
            "/login",
            "/profile"
        ]
    );
    let requests = server.requests();
    assert!(requests[0].contains("client_id=my-client"));
    assert!(requests[0].contains("scope=XboxLive.signin+offline_access"));
    assert!(requests[1].contains("device_code=dev"));
    assert!(
        requests[1].contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code")
    );
    assert!(requests[3].contains(r#""RpsTicket":"d=msa-access""#));
    assert!(requests[4].contains(r#""UserTokens":["xbl-token"]"#));
    assert!(requests[4].contains(r#""RelyingParty":"rp://api.minecraftservices.com/""#));
    assert!(requests[5].contains(r#""identityToken":"XBL3.0 x=user-hash;xsts-token""#));
    assert!(
        requests[6]
            .to_ascii_lowercase()
            .contains("authorization: bearer mc-access")
    );
}

#[tokio::test(start_paused = true)]
async fn slow_down_and_pending_answers_keep_waiting() {
    let server = serve(Answers {
        token: vec![PENDING, SLOW_DOWN, PENDING, TOKENS],
        ..Answers::default()
    })
    .await;

    let (account, _) = sign_in(&server).await.unwrap();

    assert_eq!(account.name, "Alex");
}

#[tokio::test(start_paused = true)]
async fn a_declined_sign_in_fails_with_the_reason() {
    let server = serve(Answers {
        token: vec![(
            400,
            r#"{"error":"authorization_declined","error_description":"The user declined.\r\nTrace ID: 1"}"#,
        )],
        ..Answers::default()
    })
    .await;

    let error = sign_in(&server).await.unwrap_err();

    assert!(matches!(
        &error,
        Error::SignIn { step: "Microsoft token", detail } if detail == "The user declined."
    ));
}

#[tokio::test(start_paused = true)]
async fn a_code_that_is_never_entered_expires() {
    let server = serve(Answers {
        device: SHORT_LIVED_DEVICE,
        token: vec![PENDING],
        ..Answers::default()
    })
    .await;

    let error = sign_in(&server).await.unwrap_err();

    assert!(matches!(&error, Error::SignIn { detail, .. } if detail.contains("expired")));
}

#[tokio::test(start_paused = true)]
async fn an_account_without_an_xbox_profile_is_explained() {
    let server = serve(Answers {
        xsts: (401, r#"{"XErr":2148916233}"#),
        ..Answers::default()
    })
    .await;

    let error = sign_in(&server).await.unwrap_err();

    assert!(matches!(
        &error,
        Error::SignIn { step: "Xbox security token", detail } if detail.contains("no Xbox profile")
    ));
}

#[tokio::test(start_paused = true)]
async fn an_unknown_xbox_error_shows_its_number() {
    let server = serve(Answers {
        xsts: (401, r#"{"XErr":42}"#),
        ..Answers::default()
    })
    .await;

    let error = sign_in(&server).await.unwrap_err();

    assert!(matches!(&error, Error::SignIn { detail, .. } if detail == "Xbox error 42"));
}

#[tokio::test(start_paused = true)]
async fn an_account_that_does_not_own_minecraft_is_explained() {
    let server = serve(Answers {
        profile: (404, r#"{"path":"/minecraft/profile"}"#),
        ..Answers::default()
    })
    .await;

    let error = sign_in(&server).await.unwrap_err();

    assert!(matches!(
        &error,
        Error::SignIn { step: "Minecraft profile", detail } if detail.contains("does not own Minecraft")
    ));
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_is_not_what_the_service_promised_fails_clearly() {
    let server = serve(Answers {
        profile: (200, r#"{"unexpected":true}"#),
        ..Answers::default()
    })
    .await;

    let error = sign_in(&server).await.unwrap_err();

    assert!(matches!(
        &error,
        Error::SignIn { step: "Minecraft profile", detail } if detail.starts_with("unexpected answer")
    ));
}

#[tokio::test]
async fn an_unreachable_service_is_an_http_error() {
    let endpoints = Endpoints::under("http://127.0.0.1:1");
    let client = reqwest::Client::new();

    let error = MicrosoftAuth::new(&client, &endpoints)
        .sign_in("my-client", |_| {})
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Http { .. }));
}

#[tokio::test(start_paused = true)]
async fn refreshing_uses_the_stored_token_and_client_and_follows_the_profile() {
    let server = serve(Answers {
        token: vec![TOKENS],
        profile: (
            200,
            r#"{"id":"0123456789abcdef0123456789abcdef","name":"Renamed"}"#,
        ),
        ..Answers::default()
    })
    .await;
    let client = reqwest::Client::new();
    let endpoints = Endpoints::under(&server.url);

    let refreshed = MicrosoftAuth::new(&client, &endpoints)
        .refresh(&microsoft_account("Alex"))
        .await
        .unwrap();

    assert_eq!(refreshed.name, "Renamed");
    let Credentials::Microsoft(microsoft) = refreshed.credentials else {
        panic!("not a Microsoft account");
    };
    assert_eq!(microsoft.refresh_token, "msa-refresh");
    assert_eq!(microsoft.access_token, "mc-access");
    let request = &server.requests()[0];
    assert!(request.contains("grant_type=refresh_token"));
    assert!(request.contains("refresh_token=old-refresh"));
    assert!(request.contains("client_id=my-client"));
}

#[tokio::test(start_paused = true)]
async fn refreshing_keeps_the_old_refresh_token_when_none_comes_back() {
    let server = serve(Answers {
        token: vec![TOKENS_WITHOUT_REFRESH],
        ..Answers::default()
    })
    .await;
    let client = reqwest::Client::new();
    let endpoints = Endpoints::under(&server.url);

    let refreshed = MicrosoftAuth::new(&client, &endpoints)
        .refresh(&microsoft_account("Alex"))
        .await
        .unwrap();

    let Credentials::Microsoft(microsoft) = refreshed.credentials else {
        panic!("not a Microsoft account");
    };
    assert_eq!(microsoft.refresh_token, "old-refresh");
    assert!(server.requests()[1].contains(r#""RpsTicket":"d=msa-access-2""#));
}

#[tokio::test]
async fn a_revoked_refresh_token_fails_with_the_reason() {
    let server = serve(Answers {
        token: vec![(
            400,
            r#"{"error":"invalid_grant","error_description":"The refresh token has expired."}"#,
        )],
        ..Answers::default()
    })
    .await;
    let client = reqwest::Client::new();
    let endpoints = Endpoints::under(&server.url);

    let error = MicrosoftAuth::new(&client, &endpoints)
        .refresh(&microsoft_account("Alex"))
        .await
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "Microsoft sign-in failed at Microsoft token: The refresh token has expired."
    );
}

#[tokio::test]
async fn an_offline_account_cannot_be_refreshed() {
    let client = reqwest::Client::new();
    let endpoints = Endpoints::under("http://127.0.0.1:1");

    let error = MicrosoftAuth::new(&client, &endpoints)
        .refresh(&Account::offline("Steve").unwrap())
        .await
        .unwrap_err();

    assert!(matches!(error, Error::NotMicrosoftAccount { name } if name == "Steve"));
}

#[tokio::test(start_paused = true)]
async fn a_title_client_id_signs_in_through_the_live_endpoints_with_a_title_ticket() {
    let server = serve(Answers::default()).await;
    let client = reqwest::Client::new();
    let endpoints = Endpoints::under(&server.url);

    MicrosoftAuth::new(&client, &endpoints)
        .sign_in("00000000402b5328", |_| {})
        .await
        .unwrap();

    let requests = server.requests();
    assert_eq!(
        server.requested_paths()[..3],
        ["/titledevicecode", "/titletoken", "/titletoken"]
    );
    assert!(requests[0].contains("client_id=00000000402b5328"));
    assert!(requests[0].contains("scope=service%3A%3Auser.auth.xboxlive.com%3A%3AMBI_SSL"));
    assert!(requests[0].contains("response_type=device_code"));
    assert!(requests[3].contains(r#""RpsTicket":"t=msa-access""#));
}

#[tokio::test(start_paused = true)]
async fn refreshing_a_title_account_uses_the_title_token_endpoint_and_scope() {
    let server = serve(Answers {
        token: vec![TOKENS],
        ..Answers::default()
    })
    .await;
    let client = reqwest::Client::new();
    let endpoints = Endpoints::under(&server.url);
    let mut account = microsoft_account("Alex");
    let Credentials::Microsoft(microsoft) = &mut account.credentials else {
        panic!("not a Microsoft account");
    };
    microsoft.client_id = "00000000402b5328".to_owned();

    MicrosoftAuth::new(&client, &endpoints)
        .refresh(&account)
        .await
        .unwrap();

    assert_eq!(server.requested_paths()[0], "/titletoken");
    assert!(server.requests()[0].contains("scope=service%3A%3Auser.auth.xboxlive.com"));
    assert!(server.requests()[1].contains(r#""RpsTicket":"t=msa-access""#));
}

#[test]
fn the_production_title_endpoints_are_the_live_login_service() {
    let endpoints = Endpoints::production();

    assert!(
        endpoints
            .title_device_code
            .starts_with("https://login.live.com/")
    );
    assert!(endpoints.title_token.starts_with("https://login.live.com/"));
}

#[test]
fn the_production_endpoints_are_the_microsoft_xbox_and_minecraft_services() {
    let endpoints = Endpoints::production();

    assert!(
        endpoints
            .device_code
            .starts_with("https://login.microsoftonline.com/consumers/")
    );
    assert!(
        endpoints
            .token
            .starts_with("https://login.microsoftonline.com/consumers/")
    );
    assert!(
        endpoints
            .xbox_user
            .starts_with("https://user.auth.xboxlive.com/")
    );
    assert!(
        endpoints
            .xsts
            .starts_with("https://xsts.auth.xboxlive.com/")
    );
    assert!(
        endpoints
            .minecraft_login
            .starts_with("https://api.minecraftservices.com/")
    );
    assert!(
        endpoints
            .profile
            .starts_with("https://api.minecraftservices.com/")
    );
}
