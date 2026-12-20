use std::time::Duration;

use reqwest::{Client, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    account::{Account, Credentials, MicrosoftCredentials},
    error::{Error, Result},
    unix_seconds,
};

const APPLICATION_SCOPE: &str = "XboxLive.signin offline_access";
const TITLE_SCOPE: &str = "service::user.auth.xboxlive.com::MBI_SSL";
const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const SLOW_DOWN_SECONDS: u64 = 5;
const DEFAULT_POLL_SECONDS: u64 = 5;
const AUTHORIZATION_PENDING: &str = "authorization_pending";
const SLOW_DOWN: &str = "slow_down";

const STEP_DEVICE_CODE: &str = "device code";
const STEP_TOKEN: &str = "Microsoft token";
const STEP_XBOX: &str = "Xbox Live";
const STEP_XSTS: &str = "Xbox security token";
const STEP_MINECRAFT: &str = "Minecraft login";
const STEP_PROFILE: &str = "Minecraft profile";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    pub device_code: String,
    pub token: String,
    pub title_device_code: String,
    pub title_token: String,
    pub xbox_user: String,
    pub xsts: String,
    pub minecraft_login: String,
    pub profile: String,
}

impl Endpoints {
    pub fn production() -> Self {
        Self {
            device_code: "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode"
                .to_owned(),
            token: "https://login.microsoftonline.com/consumers/oauth2/v2.0/token".to_owned(),
            title_device_code: "https://login.live.com/oauth20_connect.srf".to_owned(),
            title_token: "https://login.live.com/oauth20_token.srf".to_owned(),
            xbox_user: "https://user.auth.xboxlive.com/user/authenticate".to_owned(),
            xsts: "https://xsts.auth.xboxlive.com/xsts/authorize".to_owned(),
            minecraft_login: "https://api.minecraftservices.com/authentication/login_with_xbox"
                .to_owned(),
            profile: "https://api.minecraftservices.com/minecraft/profile".to_owned(),
        }
    }

    pub fn under(base_url: &str) -> Self {
        let at = |path: &str| format!("{base_url}/{path}");
        Self {
            device_code: at("devicecode"),
            token: at("token"),
            title_device_code: at("titledevicecode"),
            title_token: at("titletoken"),
            xbox_user: at("xbox"),
            xsts: at("xsts"),
            minecraft_login: at("login"),
            profile: at("profile"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    device_code: String,
    expires_in: Duration,
    interval: Duration,
}

struct Flow<'a> {
    scope: &'static str,
    rps_prefix: &'static str,
    device_code_url: &'a str,
    token_url: &'a str,
}

pub struct MicrosoftAuth<'a> {
    client: &'a Client,
    endpoints: &'a Endpoints,
}

#[derive(Deserialize)]
struct DeviceCodeAnswer {
    device_code: String,
    user_code: String,
    verification_uri: String,
    verification_uri_complete: Option<String>,
    expires_in: u64,
    interval: Option<u64>,
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct XboxAnswer {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    display_claims: DisplayClaims,
}

#[derive(Deserialize)]
struct DisplayClaims {
    xui: Vec<UserClaim>,
}

#[derive(Deserialize)]
struct UserClaim {
    uhs: String,
}

#[derive(Deserialize)]
struct MinecraftAnswer {
    access_token: String,
    expires_in: u64,
}

#[derive(Deserialize)]
struct ProfileAnswer {
    id: String,
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct XboxRequest<P> {
    properties: P,
    relying_party: &'static str,
    token_type: &'static str,
}

impl<'a> MicrosoftAuth<'a> {
    pub fn new(client: &'a Client, endpoints: &'a Endpoints) -> Self {
        Self { client, endpoints }
    }

    pub async fn sign_in(
        &self,
        client_id: &str,
        on_code: impl FnOnce(&DeviceCode),
    ) -> Result<Account> {
        let flow = self.flow(client_id);
        let code = self.request_device_code(&flow, client_id).await?;
        on_code(&code);
        let tokens = self.await_approval(&flow, client_id, &code).await?;
        self.account_for(&flow, client_id, tokens).await
    }

    pub async fn refresh(&self, account: &Account) -> Result<Account> {
        let Credentials::Microsoft(microsoft) = &account.credentials else {
            return Err(Error::NotMicrosoftAccount {
                name: account.name.clone(),
            });
        };

        let flow = self.flow(&microsoft.client_id);
        let request = self.client.post(flow.token_url).form(&[
            ("client_id", microsoft.client_id.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", microsoft.refresh_token.as_str()),
            ("scope", flow.scope),
        ]);
        let mut tokens: TokenAnswer = self.send(STEP_TOKEN, request).await?;
        tokens
            .refresh_token
            .get_or_insert_with(|| microsoft.refresh_token.clone());
        self.account_for(&flow, &microsoft.client_id, tokens).await
    }

    fn flow(&self, client_id: &str) -> Flow<'a> {
        if is_title_id(client_id) {
            Flow {
                scope: TITLE_SCOPE,
                rps_prefix: "t=",
                device_code_url: &self.endpoints.title_device_code,
                token_url: &self.endpoints.title_token,
            }
        } else {
            Flow {
                scope: APPLICATION_SCOPE,
                rps_prefix: "d=",
                device_code_url: &self.endpoints.device_code,
                token_url: &self.endpoints.token,
            }
        }
    }

    async fn request_device_code(&self, flow: &Flow<'_>, client_id: &str) -> Result<DeviceCode> {
        let request = self.client.post(flow.device_code_url).form(&[
            ("client_id", client_id),
            ("scope", flow.scope),
            ("response_type", "device_code"),
        ]);
        let answer: DeviceCodeAnswer = self.send(STEP_DEVICE_CODE, request).await?;
        let verification_uri_complete = answer
            .verification_uri_complete
            .filter(|uri| !uri.is_empty())
            .unwrap_or_else(|| {
                complete_verification_uri(&answer.verification_uri, &answer.user_code)
            });
        Ok(DeviceCode {
            user_code: answer.user_code,
            verification_uri: answer.verification_uri,
            verification_uri_complete,
            device_code: answer.device_code,
            expires_in: Duration::from_secs(answer.expires_in),
            interval: Duration::from_secs(answer.interval.unwrap_or(DEFAULT_POLL_SECONDS)),
        })
    }

    async fn await_approval(
        &self,
        flow: &Flow<'_>,
        client_id: &str,
        code: &DeviceCode,
    ) -> Result<TokenAnswer> {
        let mut interval = code.interval;
        let mut waited = Duration::ZERO;
        while waited < code.expires_in {
            tokio::time::sleep(interval).await;
            waited += interval;
            let request = self.client.post(flow.token_url).form(&[
                ("client_id", client_id),
                ("grant_type", DEVICE_CODE_GRANT),
                ("device_code", code.device_code.as_str()),
            ]);
            let (status, body) = self.exchange(STEP_TOKEN, request).await?;
            if status.is_success() {
                return parse(STEP_TOKEN, &body);
            }

            match error_code(&body).as_deref() {
                Some(AUTHORIZATION_PENDING) => {}
                Some(SLOW_DOWN) => interval += Duration::from_secs(SLOW_DOWN_SECONDS),
                _ => return Err(failure(STEP_TOKEN, status, &body)),
            }
        }

        Err(Error::SignIn {
            step: STEP_TOKEN,
            detail: "the code expired before it was entered".to_owned(),
        })
    }

    async fn account_for(
        &self,
        flow: &Flow<'_>,
        client_id: &str,
        tokens: TokenAnswer,
    ) -> Result<Account> {
        let user = self
            .xbox_user_token(flow.rps_prefix, &tokens.access_token)
            .await?;
        let security = self.xsts_token(&user.token).await?;
        let identity = format!("XBL3.0 x={};{}", security.user_hash()?, security.token);
        let minecraft = self.minecraft_login(&identity).await?;
        let profile = self.profile(&minecraft.access_token).await?;
        Ok(Account {
            name: profile.name,
            uuid: profile.id,
            credentials: Credentials::Microsoft(MicrosoftCredentials {
                client_id: client_id.to_owned(),
                refresh_token: tokens.refresh_token.unwrap_or_default(),
                access_token: minecraft.access_token,
                access_token_expires_at: unix_seconds() + minecraft.expires_in,
            }),
        })
    }

    async fn xbox_user_token(
        &self,
        rps_prefix: &str,
        microsoft_access_token: &str,
    ) -> Result<XboxAnswer> {
        let body = XboxRequest {
            properties: json!({
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("{rps_prefix}{microsoft_access_token}"),
            }),
            relying_party: "http://auth.xboxlive.com",
            token_type: "JWT",
        };
        self.send(
            STEP_XBOX,
            self.client.post(&self.endpoints.xbox_user).json(&body),
        )
        .await
    }

    async fn xsts_token(&self, user_token: &str) -> Result<XboxAnswer> {
        let body = XboxRequest {
            properties: json!({ "SandboxId": "RETAIL", "UserTokens": [user_token] }),
            relying_party: "rp://api.minecraftservices.com/",
            token_type: "JWT",
        };
        self.send(
            STEP_XSTS,
            self.client.post(&self.endpoints.xsts).json(&body),
        )
        .await
    }

    async fn minecraft_login(&self, identity_token: &str) -> Result<MinecraftAnswer> {
        let request = self
            .client
            .post(&self.endpoints.minecraft_login)
            .json(&json!({ "identityToken": identity_token }));
        self.send(STEP_MINECRAFT, request).await
    }

    async fn profile(&self, minecraft_access_token: &str) -> Result<ProfileAnswer> {
        let request = self
            .client
            .get(&self.endpoints.profile)
            .bearer_auth(minecraft_access_token);
        let (status, body) = self.exchange(STEP_PROFILE, request).await?;
        match status {
            StatusCode::NOT_FOUND => Err(Error::SignIn {
                step: STEP_PROFILE,
                detail: "this Microsoft account does not own Minecraft: Java Edition".to_owned(),
            }),
            status if status.is_success() => parse(STEP_PROFILE, &body),
            status => Err(failure(STEP_PROFILE, status, &body)),
        }
    }

    async fn send<T: DeserializeOwned>(
        &self,
        step: &'static str,
        request: RequestBuilder,
    ) -> Result<T> {
        let (status, body) = self.exchange(step, request).await?;
        if !status.is_success() {
            return Err(failure(step, status, &body));
        }

        parse(step, &body)
    }

    async fn exchange(
        &self,
        step: &'static str,
        request: RequestBuilder,
    ) -> Result<(StatusCode, Vec<u8>)> {
        let request = request
            .build()
            .map_err(|source| Error::http(step, source))?;
        let url = request.url().to_string();
        let response = self
            .client
            .execute(request)
            .await
            .map_err(|source| Error::http(&url, source))?;
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|source| Error::http(&url, source))?;
        Ok((status, body.to_vec()))
    }
}

impl XboxAnswer {
    fn user_hash(&self) -> Result<&str> {
        self.display_claims
            .xui
            .first()
            .map(|claim| claim.uhs.as_str())
            .ok_or_else(|| Error::SignIn {
                step: STEP_XSTS,
                detail: "the answer has no user hash".to_owned(),
            })
    }
}

fn is_title_id(client_id: &str) -> bool {
    !client_id.contains('-')
}

fn complete_verification_uri(verification_uri: &str, user_code: &str) -> String {
    match reqwest::Url::parse(verification_uri) {
        Ok(mut url) => {
            url.query_pairs_mut().append_pair("otc", user_code);
            url.into()
        }
        Err(_) => {
            let separator = if verification_uri.contains('?') {
                '&'
            } else {
                '?'
            };
            format!("{verification_uri}{separator}otc={user_code}")
        }
    }
}

fn parse<T: DeserializeOwned>(step: &'static str, body: &[u8]) -> Result<T> {
    serde_json::from_slice(body).map_err(|error| Error::SignIn {
        step,
        detail: format!("unexpected answer: {error}"),
    })
}

fn error_code(body: &[u8]) -> Option<String> {
    let answer: Value = serde_json::from_slice(body).ok()?;
    answer.get("error")?.as_str().map(str::to_owned)
}

fn failure(step: &'static str, status: StatusCode, body: &[u8]) -> Error {
    let answer: Value = serde_json::from_slice(body).unwrap_or_default();
    let detail = if let Some(code) = answer.get("XErr").and_then(Value::as_u64) {
        xbox_error(code)
    } else if let Some(description) = answer.get("error_description").and_then(Value::as_str) {
        description.lines().next().unwrap_or(description).to_owned()
    } else if let Some(error) = answer.get("error").and_then(Value::as_str) {
        error.to_owned()
    } else {
        format!("HTTP {status}")
    };
    Error::SignIn { step, detail }
}

fn xbox_error(code: u64) -> String {
    match code {
        2_148_916_233 => {
            "the account has no Xbox profile; sign in once at xbox.com to create one".to_owned()
        }
        2_148_916_235 => "Xbox Live is not available in your country".to_owned(),
        2_148_916_238 => {
            "the account belongs to a child and must be added to a family by an adult".to_owned()
        }
        other => format!("Xbox error {other}"),
    }
}
