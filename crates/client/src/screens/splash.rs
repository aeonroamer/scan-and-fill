use std::time::Duration;

use crate::state::Theme;
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{
    Animation, AnimationExt, App, AppContext, ClickEvent, Context, Div, Entity, EventEmitter, FontWeight,
    IntoElement, Rgba, ParentElement, Render, SharedString, Styled, Window, div, ease_in_out, px,
};

const APP_NAME: &str = "Scan&Fill";
const TAGLINE: &str = "Scan the barcode. The form fills itself.";
const STATUS: &str = "Getting your workspace ready…";
const COMPANY: &str = "Aeon Logics";
const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
const RESET_HINT: &str = "Reset starts fresh. Your old data is kept as a backup.";
const SIGN_IN_HINT: &str = "Your browser opens to sign in. Internet is only needed this once.";
const WAITING: &str = "Finish signing in in your browser…";

const TITLE_SIZE: f32 = 56.0;
const SLOT_H: f32 = 120.0;
const FADE_MS: u64 = 700;

const TRACK_W: f32 = 160.0;
const BEAM_W: f32 = 48.0;
const BEAM_MS: u64 = 1400;

#[derive(Clone, Copy)]
pub enum SplashEvent {
    Retry,
    Reset,
    SignIn,
    Cancel,
}

enum Mode {
    Loading,
    Failed {
        error: SharedString,
        detail: Option<SharedString>,
    },
    SignIn {
        error: Option<SharedString>,
    },
    Waiting,
}

pub struct SplashScreen {
    mode: Mode,
}
impl EventEmitter<SplashEvent> for SplashScreen {}

impl SplashScreen {
    pub fn new() -> Self {
        Self {
            mode: Mode::Loading,
        }
    }

    pub fn build_view(cx: &mut App) -> Entity<Self> {
        cx.new(|_| Self::new())
    }

    pub fn fail(&mut self, error: impl Into<SharedString>, detail: impl Into<SharedString>) {
        self.mode = Mode::Failed {
            error: error.into(),
            detail: Some(detail.into()),
        };
    }

    pub fn show_sign_in(&mut self, error: Option<SharedString>) {
        self.mode = Mode::SignIn { error };
    }

    pub fn show_waiting(&mut self) {
        self.mode = Mode::Waiting;
    }

    fn emit(
        event: SplashEvent,
    ) -> impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static {
        move |this, _, _, cx_self| {
            if matches!(event, SplashEvent::Retry | SplashEvent::Reset) {
                this.mode = Mode::Loading;
            }
            cx_self.emit(event);
            cx_self.notify();
        }
    }
}

fn beam(theme: &Theme) -> Div {
    div()
        .relative()
        .w(px(TRACK_W))
        .h(px(2.))
        .rounded_full()
        .overflow_hidden()
        .bg(theme.border)
        .child(
            div()
                .absolute()
                .top_0()
                .h_full()
                .w(px(BEAM_W))
                .rounded_full()
                .bg(theme.accent)
                .with_animation(
                    "splash-beam",
                    Animation::new(Duration::from_millis(BEAM_MS))
                        .repeat()
                        .with_easing(ease_in_out),
                    |el, delta| el.left(px(-BEAM_W + delta * (TRACK_W + BEAM_W))),
                ),
        )
}

fn note(text: impl Into<SharedString>, color: Rgba) -> Div {
    div()
        .max_w(px(420.))
        .text_center()
        .text_size(px(13.))
        .text_color(color)
        .child(text.into())
}

impl Render for SplashScreen {
    fn render(&mut self, _window: &mut Window, cx_self: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx_self.global::<Theme>();

        let column = || div().flex().flex_col().items_center().gap(px(16.));

        let slot = match &self.mode {
            Mode::Loading => column()
                .child(beam(&theme))
                .child(note(STATUS, theme.text_muted))
                .into_any_element(),
            Mode::Waiting => column()
                .child(beam(&theme))
                .child(note(WAITING, theme.text_muted))
                .child(
                    Button::new("splash-cancel")
                        .label("Cancel")
                        .ghost()
                        .small()
                        .on_click(cx_self.listener(Self::emit(SplashEvent::Cancel))),
                )
                .into_any_element(),
            Mode::SignIn { error } => column()
                .children(error.clone().map(|error| note(error, theme.error)))
                .child(
                    Button::new("splash-sign-in")
                        .label("Sign in with Logics")
                        .primary()
                        .on_click(cx_self.listener(Self::emit(SplashEvent::SignIn))),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme.text_muted)
                        .child(SIGN_IN_HINT),
                )
                .with_animation(
                    "splash-sign-in-in",
                    Animation::new(Duration::from_millis(300)).with_easing(ease_in_out),
                    |el, delta| el.opacity(delta),
                )
                .into_any_element(),
            Mode::Failed { error, detail } => column()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.))
                        .child(note(error.clone(), theme.error))
                        .children(detail.clone().map(|detail| {
                            div()
                                .max_w(px(420.))
                                .text_center()
                                .text_size(px(12.))
                                .text_color(theme.text_muted)
                                .child(detail)
                        })),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            Button::new("splash-retry")
                                .label("Try again")
                                .outline()
                                .small()
                                .on_click(cx_self.listener(Self::emit(SplashEvent::Retry))),
                        )
                        .child(
                            Button::new("splash-reset")
                                .label("Reset data")
                                .ghost()
                                .small()
                                .on_click(cx_self.listener(Self::emit(SplashEvent::Reset))),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme.text_muted)
                        .child(RESET_HINT),
                )
                .with_animation(
                    "splash-error",
                    Animation::new(Duration::from_millis(300)).with_easing(ease_in_out),
                    |el, delta| el.opacity(delta),
                )
                .into_any_element(),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .bg(theme.bg_app)
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(TITLE_SIZE))
                            .font_weight(FontWeight::LIGHT)
                            .text_color(theme.text_main)
                            .child(APP_NAME),
                    )
                    .child(
                        div()
                            .mt(px(12.))
                            .text_size(px(15.))
                            .text_color(theme.text_muted)
                            .child(TAGLINE),
                    )
                    .child(
                        div()
                            .mt(px(48.))
                            .h(px(SLOT_H))
                            .flex()
                            .items_start()
                            .justify_center()
                            .child(slot),
                    )
                    .with_animation(
                        "splash-in",
                        Animation::new(Duration::from_millis(FADE_MS)).with_easing(ease_in_out),
                        |el, delta| el.opacity(delta),
                    ),
            )
            .child(
                div()
                    .pb(px(32.))
                    .flex()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(theme.text_muted)
                    .child(COMPANY)
                    .child("·")
                    .child(VERSION),
            )
    }
}
