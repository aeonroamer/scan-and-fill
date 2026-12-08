use redb::TableDefinition;
use serde::{Deserialize, Serialize};

use super::store::{self, Table};
use super::{Db, DbError};
use crate::account::{self, Profile};

const TABLE: Table = TableDefinition::new("account");
const KEY: &str = "me";

#[derive(Clone, Debug)]
pub struct SavedAccount {
    pub profile: Profile,
    pub token: String,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    profile: Profile,
    token: String,
}

pub async fn load_account(db: &Db) -> Result<Option<SavedAccount>, DbError> {
    let Some(json) = store::get(db, TABLE, KEY)? else {
        return Ok(None);
    };
    let stored: Stored = serde_json::from_str(&json)?;
    let Some(token) = account::unseal(&stored.token) else {
        tracing::warn!("saved sign-in can't be opened on this computer");
        return Ok(None);
    };
    Ok(Some(SavedAccount {
        profile: stored.profile,
        token,
    }))
}

pub async fn save_account(db: &Db, saved: SavedAccount) -> Result<(), DbError> {
    let token = account::seal(&saved.token).ok_or(DbError::Seal)?;
    let stored = Stored {
        profile: saved.profile,
        token,
    };
    store::put(db, TABLE, KEY, &serde_json::to_string(&stored)?)?;
    Ok(())
}

pub async fn forget_account(db: &Db) -> Result<(), DbError> {
    store::remove(db, TABLE, KEY)?;
    Ok(())
}
