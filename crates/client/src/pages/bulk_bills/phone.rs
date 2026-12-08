use std::collections::HashSet;

use gpui_kit::rgb;
use qrcode::{Color, QrCode};

use super::*;
use crate::assets::{QR_CODE, SMARTPHONE, WIFI};
use crate::state::{PhoneStatus, Reply};

const NOT_A_BILL: &str = "Your phone sent a barcode that isn't a bill Scan&Fill knows.";
const REJECTED: &str = "Scan&Fill doesn't know this barcode.";
const APP_URL: &str = "https://aeonlogics.dev/apps/remote-scan-fill";
const APP_LINK: &str = "aeonlogics.dev/apps/remote-scan-fill";
const QR_SIZE: f32 = 168.0;
const QR_SIZE_NARROW: f32 = 132.0;
const QR_QUIET: usize = 2;
const QR_INK: u32 = 0x16141d;
const QR_PAPER: u32 = 0xffffff;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Feed {
    Scanner,
    Phone,
}

impl Feed {
    pub fn is_phone(self) -> bool {
        self == Self::Phone
    }
}

impl BulkBillsPage {
    pub(super) fn take_phone_scan(&mut self, id: u64, raw: &str, cx_self: &mut Context<Self>) {
        let reply = match Bill::parse(raw.trim(), Local::now().date_naive()) {
            Some(bill) => {
                let company = bill.company.clone().unwrap_or_else(|| bill.label.clone());
                let amount = bill.amount;
                let reference = bill.reference.clone();
                match self.insert(Entry::scanned(bill), cx_self) {
                    PushOutcome::Added => Reply::Added {
                        company,
                        amount,
                        reference,
                    },
                    PushOutcome::Duplicate(_) => Reply::Duplicate,
                }
            }
            None => {
                self.duplicate = None;
                self.error = Some(NOT_A_BILL.into());
                cx_self.notify();
                Reply::Rejected(REJECTED.into())
            }
        };
        if let Some(phone) = &self.phone {
            phone.update(cx_self, |phone, _| phone.reply(id, reply));
        }
    }

    pub(super) fn take_phone_reference(&mut self, id: u64, raw: &str, cx_self: &mut Context<Self>) {
        let reply = match clean_reference(raw) {
            Some(reference) => {
                let reference: SharedString = reference.into();
                match self.insert(Entry::manual(reference.clone()), cx_self) {
                    PushOutcome::Added => Reply::Added {
                        company: SharedString::default(),
                        amount: 0,
                        reference,
                    },
                    PushOutcome::Duplicate(_) => Reply::Duplicate,
                }
            }
            None => {
                self.duplicate = None;
                self.error = Some(BAD_REFERENCE.into());
                cx_self.notify();
                Reply::Rejected(BAD_REFERENCE.into())
            }
        };
        if let Some(phone) = &self.phone {
            phone.update(cx_self, |phone, _| phone.reply(id, reply));
        }
    }

    pub(super) fn drop_phone_bill(&mut self, reference: &SharedString, cx_self: &mut Context<Self>) {
        let Some(bills) = self.current_bills() else {
            return;
        };
        let index = bills
            .read(cx_self)
            .entries()
            .iter()
            .position(|entry| &entry.reference == reference && !entry.paid);
        if let Some(index) = index {
            self.remove(index, cx_self);
        }
    }

    pub(super) fn tell_paid(&self, cx_self: &mut Context<Self>) {
        let (Some(phone), Some(bills)) = (&self.phone, self.current_bills()) else {
            return;
        };
        let paid: HashSet<SharedString> = bills
            .read(cx_self)
            .entries()
            .iter()
            .filter(|entry| entry.paid)
            .map(|entry| entry.reference.clone())
            .collect();
        phone.update(cx_self, |phone, _| phone.sync_paid(&paid));
    }

    pub(super) fn phone_bar(
        &self,
        phone: &Entity<PhoneLink>,
        narrow: bool,
        theme: &Theme,
        mono: &SharedString,
        cx_self: &mut Context<Self>,
    ) -> Div {
        let link = phone.read(cx_self);
        let status = link.status().clone();
        let address = link.address();
        let connected = link.is_connected();

        let (title, detail, label, ink, wash): (SharedString, SharedString, &str, Rgba, Rgba) =
            match &status {
                PhoneStatus::Connected(name) => (
                    name.clone(),
                    "Bills you scan on the phone land in this list.".into(),
                    "Connected",
                    theme.success,
                    theme.success_subtle,
                ),
                PhoneStatus::Waiting => (
                    "Waiting for your phone".into(),
                    "Open Remote Scan&Fill on a phone on the same Wi-Fi or network.".into(),
                    "Waiting",
                    theme.warning,
                    theme.warning_subtle,
                ),
                PhoneStatus::Starting => (
                    "Starting the phone link…".into(),
                    "This takes a moment.".into(),
                    "Starting",
                    theme.text_muted,
                    theme.bg_sunken,
                ),
                PhoneStatus::Failed(reason) => (
                    "The phone link couldn't start".into(),
                    reason.clone(),
                    "Off",
                    theme.error,
                    theme.error_subtle,
                ),
            };

        let toggle = cx_self.listener(|this, _: &ClickEvent, _, cx_self| {
            this.show_code = !this.show_code;
            cx_self.notify();
        });

        div()
            .h(px(COMPOSER_H))
            .pl(px(16.))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(14.))
            .rounded(px(8.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.bg_surface)
            .child(
                Icon::empty()
                    .path(SMARTPHONE)
                    .text_color(if connected { theme.accent } else { theme.text_muted }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_main)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.text_muted)
                            .truncate()
                            .child(detail),
                    ),
            )
            .when_some(address.filter(|_| !narrow), |el, address| {
                el.child(
                    div()
                        .font_family(mono.clone())
                        .text_size(px(12.))
                        .text_color(theme.text_muted)
                        .child(address),
                )
            })
            .child(status_pill(label, ink, wash))
            .when(connected, |el| {
                el.child(
                    Button::new("phone-code")
                        .label(if self.show_code { "Hide code" } else { "Pairing code" })
                        .icon(Icon::empty().path(QR_CODE))
                        .ghost()
                        .on_click(toggle),
                )
            })
    }

    pub(super) fn pairing_card(
        &self,
        phone: &Entity<PhoneLink>,
        narrow: bool,
        theme: &Theme,
        mono: &SharedString,
        cx_self: &mut Context<Self>,
    ) -> Option<Div> {
        let link = phone.read(cx_self);
        if link.is_connected() && !self.show_code {
            return None;
        }
        let code = link.pairing_code()?;
        let pc = link.pc();
        let address = link.address().unwrap_or_default();

        let renew = cx_self.listener(|this, _: &ClickEvent, _, cx_self| {
            if let Some(phone) = this.phone.clone() {
                phone.update(cx_self, |phone, cx_self| phone.new_pairing_code(cx_self));
            }
        });

        let get_app = cx_self.listener(|_, _: &ClickEvent, _, _| {
            if !win_ops::open_url(APP_URL) {
                tracing::warn!("couldn't open the Remote Scan&Fill page");
            }
        });

        let perk = |text: &'static str| {
            div()
                .px(px(8.))
                .py(px(3.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded_full()
                .bg(theme.bg_sunken)
                .text_size(px(12.))
                .text_color(theme.text_muted)
                .child(Icon::new(IconName::Check).xsmall().text_color(theme.success))
                .child(text)
        };

        let get_app = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                Button::new("phone-get-app")
                    .label("Get the app")
                    .icon(IconName::ExternalLink)
                    .outline()
                    .on_click(get_app),
            )
            .child(
                div()
                    .font_family(mono.clone())
                    .text_size(px(11.))
                    .text_color(theme.text_disabled)
                    .child(APP_LINK),
            );
        let (beside, below) = if narrow {
            (None, Some(div().mt(px(4.)).child(get_app)))
        } else {
            (Some(get_app), None)
        };

        let intro = div()
            .flex()
            .items_start()
            .gap(px(16.))
            .child(
                div()
                    .size(px(40.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.))
                    .bg(theme.accent_subtle)
                    .child(Icon::empty().path(SMARTPHONE).text_color(theme.accent)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_main)
                                    .child("No scanner? Your phone is one"),
                            )
                            .children(beside),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme.text_muted)
                            .child(
                                "Scanner broken, or you never had one? Remote Scan&Fill turns your Android phone's camera into a bill scanner. Scan on the phone and every bill lands in this list, ready to pay.",
                            ),
                    )
                    .child(
                        div()
                            .mt(px(2.))
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(perk("No scanner to buy"))
                            .child(perk("Reads long and crumpled barcodes"))
                            .child(perk("Works over your own Wi-Fi")),
                    )
                    .children(below),
            );

        let step = |number: &'static str, text: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(13.))
                .text_color(theme.text_main)
                .child(
                    div()
                        .size(px(20.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(theme.accent_subtle)
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.accent)
                        .child(number),
                )
                .child(div().flex_1().min_w_0().child(text))
        };

        let fact = |label: &'static str, value: SharedString| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(12.)).text_color(theme.text_muted).child(label))
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_size(px(13.))
                        .text_color(theme.text_main)
                        .child(value),
                )
        };

        let pairing = div()
            .flex()
            .gap(px(if narrow { 18. } else { 24. }))
            .items_center()
            .children(qr(&code, if narrow { QR_SIZE_NARROW } else { QR_SIZE }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_main)
                                .child("Pair your phone"),
                        )
                        .child(step("1", "Get Remote Scan&Fill on your Android phone and open it."))
                        .child(step("2", "Go to Connection and tap Scan pairing code."))
                        .child(step("3", "Point the camera at this code."))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(28.))
                                .child(fact("This PC", pc))
                                .child(fact("Address", address.into())),
                        )
                        .child(
                            div()
                                .px(px(12.))
                                .py(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .rounded(px(8.))
                                .bg(theme.bg_sunken)
                                .text_size(px(12.))
                                .text_color(theme.text_muted)
                                .child(
                                    Icon::empty()
                                        .path(WIFI)
                                        .small()
                                        .flex_none()
                                        .text_color(theme.text_muted),
                                )
                                .child(div().flex_1().min_w_0().child(
                                    "Your phone and this PC must be on the same Wi-Fi or network. If Windows asks, allow Scan&Fill.",
                                )),
                        )
                        .child(
                            div().flex().child(
                                Button::new("phone-new-code")
                                    .label("New pairing code")
                                    .icon(IconName::RefreshCw)
                                    .outline()
                                    .small()
                                    .on_click(renew),
                            ),
                        ),
                );

        Some(
            card(theme)
                .p(px(20.))
                .flex()
                .flex_col()
                .gap(px(18.))
                .child(intro)
                .child(div().h(px(1.)).bg(theme.border_subtle))
                .child(pairing),
        )
    }
}

fn status_pill(label: &str, ink: Rgba, wash: Rgba) -> Div {
    div()
        .flex_none()
        .px(px(8.))
        .py(px(2.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded_full()
        .bg(wash)
        .text_size(px(12.))
        .text_color(ink)
        .child(div().size(px(7.)).rounded_full().bg(ink))
        .child(label.to_string())
}

fn qr(code: &str, size: f32) -> Option<Div> {
    let qr = QrCode::new(code.as_bytes()).ok()?;
    let width = qr.width();
    let colors = qr.to_colors();
    let total = width + QR_QUIET * 2;
    let cell = (size / total as f32).floor().max(2.0);
    let dark = |x: usize, y: usize| matches!(colors[y * width + x], Color::Dark);

    let rows = (0..width).map(|y| {
        let mut row = div().h(px(cell)).flex();
        let mut x = 0;
        while x < width {
            let ink = dark(x, y);
            let start = x;
            while x < width && dark(x, y) == ink {
                x += 1;
            }
            let run = div().w(px((x - start) as f32 * cell)).h_full();
            row = row.child(if ink { run.bg(rgb(QR_INK)) } else { run });
        }
        row
    });

    Some(
        div()
            .flex_none()
            .size(px(cell * total as f32))
            .p(px(cell * QR_QUIET as f32))
            .rounded(px(10.))
            .bg(rgb(QR_PAPER))
            .flex()
            .flex_col()
            .children(rows.collect::<Vec<_>>()),
    )
}
