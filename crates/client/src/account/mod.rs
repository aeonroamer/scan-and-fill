mod error;
mod oauth;
mod picture;
mod text;

pub use error::*;
pub use oauth::*;
pub use picture::*;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub sub: String,
    pub name: String,
    pub picture: Option<String>,
    pub role: String,
    pub email: Option<String>,
}

impl From<logics_sso::SsoUser> for Profile {
    fn from(user: logics_sso::SsoUser) -> Self {
        Self {
            sub: user.lid,
            name: user.name,
            picture: user.picture,
            role: user.role,
            email: user.email,
        }
    }
}
