use std::path::PathBuf;

use gpui_kit::{App, Global};

use super::{Database, Io};
use crate::account::{self, Profile};
use crate::database::{self, SavedAccount};

#[derive(Clone, Default)]
pub struct Account {
    saved: Option<SavedAccount>,
    picture: Option<PathBuf>,
}

impl Global for Account {}

impl Account {
    pub fn provide(saved: Option<SavedAccount>, cx: &mut App) {
        Self::set(saved, cx);
    }

    pub fn profile(cx: &App) -> Option<&Profile> {
        cx.try_global::<Self>()?.saved.as_ref().map(|saved| &saved.profile)
    }

    pub fn picture(cx: &App) -> Option<PathBuf> {
        cx.try_global::<Self>()?.picture.clone()
    }

    pub fn is_signed_in(cx: &App) -> bool {
        Self::profile(cx).is_some()
    }

    pub fn sign_in(saved: SavedAccount, cx: &mut App) {
        Self::set(Some(saved.clone()), cx);
        Self::save(saved, cx);
    }

    pub fn update_profile(profile: Profile, cx: &mut App) {
        let Some(mut saved) = cx.global::<Self>().saved.clone() else {
            return;
        };
        if saved.profile == profile {
            return;
        }
        saved.profile = profile;
        Self::set(Some(saved.clone()), cx);
        Self::save(saved, cx);
    }

    pub fn sign_out(cx: &mut App) {
        cx.set_global(Self::default());
        let db = Database::get(cx);
        Io::spawn(cx, async move {
            if let Err(e) = database::forget_account(&db).await {
                tracing::error!("forgetting the account failed: {e}");
            }
        });
    }

    fn set(saved: Option<SavedAccount>, cx: &mut App) {
        let url = saved.as_ref().and_then(|saved| saved.profile.picture.clone());
        let picture = url.as_deref().and_then(account::cached_picture);
        let missing = url.is_some() && picture.is_none();
        cx.set_global(Self { saved, picture });
        if let Some(url) = url.filter(|_| missing) {
            Self::fetch_picture(url, cx);
        }
    }

    fn fetch_picture(url: String, cx: &mut App) {
        let job = Io::spawn(cx, account::fetch_picture(url.clone()));
        cx.spawn(async move |cx| {
            let Ok(Some(path)) = job.await else {
                return;
            };
            let _ = cx.update(|cx| {
                let mut account = cx.global::<Self>().clone();
                let current = account.saved.as_ref().and_then(|saved| saved.profile.picture.as_deref());
                if current == Some(url.as_str()) {
                    account.picture = Some(path);
                    cx.set_global(account);
                }
            });
        })
        .detach();
    }

    fn save(saved: SavedAccount, cx: &mut App) {
        let db = Database::get(cx);
        Io::spawn(cx, async move {
            if let Err(e) = database::save_account(&db, saved).await {
                tracing::error!("saving the account failed: {e}");
            }
        });
    }
}
