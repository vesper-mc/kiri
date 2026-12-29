use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    Client,
    Server,
}

impl Side {
    pub fn is_client(&self) -> bool {
        *self == Self::Client
    }

    pub fn is_server(&self) -> bool {
        *self == Self::Server
    }
}
