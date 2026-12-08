use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString, assets::Assets};

gpui_kit::assets::icon_assets!(ExtraIcons, [Smartphone, Wifi, QrCode, Download, Upload]);

pub const SMARTPHONE: &str = "icons/smartphone.svg";
pub const WIFI: &str = "icons/wifi.svg";
pub const QR_CODE: &str = "icons/qr-code.svg";
pub const DOWNLOAD: &str = "icons/download.svg";
pub const UPLOAD: &str = "icons/upload.svg";

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}
