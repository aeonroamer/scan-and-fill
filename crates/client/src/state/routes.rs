use crate::screens::{DashboardScreen, SplashScreen};
use crate::assets::SMARTPHONE;
use gpui_kit::{
    AnyElement, Entity, IntoElement,
    component::{Icon, IconName},
};

#[derive(Debug, Clone)]
pub enum Screen {
    Splash(Entity<SplashScreen>),
    Dashboard(Entity<DashboardScreen>),
}

impl Screen {
    pub fn element(&self) -> AnyElement {
        match self {
            Self::Splash(s) => s.clone().into_any_element(),
            Self::Dashboard(s) => s.clone().into_any_element(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    SingleBill,
    BulkBill,
    PhoneScans,
    Settings,
}

impl Route {
    pub fn id(self) -> &'static str {
        match self {
            Self::SingleBill => "nav-single-bill",
            Self::BulkBill => "nav-bulk-bills",
            Self::PhoneScans => "nav-phone-scans",
            Self::Settings => "nav-settings",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::SingleBill => "Single bill",
            Self::BulkBill => "Bulk bills",
            Self::PhoneScans => "Phone scans",
            Self::Settings => "Settings",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::SingleBill => Icon::new(IconName::FileText),
            Self::BulkBill => Icon::new(IconName::Copy),
            Self::PhoneScans => Icon::empty().path(SMARTPHONE),
            Self::Settings => Icon::new(IconName::Settings),
        }
    }
}
