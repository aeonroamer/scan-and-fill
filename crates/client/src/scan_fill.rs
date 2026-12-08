use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::{
    account::{self, AuthError},
    database::{self, DbError, SavedAccount, Settings},
    screens::{DashboardScreen, SplashEvent, SplashScreen},
    state::{Account, AppSettings, Database, Io, Screen},
};
use gpui_kit::component::TitleBar;
use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, SharedString, Styled, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, px, size,
};

const APP_NAME: &str = "Scan&Fill";

const SPLASH_MIN: Duration = Duration::from_secs(3);
const BOOT_FAILED: &str = "Something went wrong. Try again.";

pub struct ScanFill {
    screen: Screen,
    cancel: Option<Arc<AtomicBool>>,
}

const WINDOW_SCALE: f32 = 0.75;
const MIN_W: f32 = 960.;
const MIN_H: f32 = 600.;

impl ScanFill {
    fn screen(app: &App) -> (f32, f32) {
        app.primary_display()
            .map(|display| {
                let screen = display.bounds().size;
                (f32::from(screen.width), f32::from(screen.height))
            })
            .unwrap_or((1280., 800.))
    }

    fn min_size((screen_w, screen_h): (f32, f32)) -> (f32, f32) {
        (MIN_W.min(screen_w * 0.8), MIN_H.min(screen_h * 0.7))
    }

    pub fn bounds(app: &mut App) -> WindowBounds {
        let screen = Self::screen(app);
        let (min_w, min_h) = Self::min_size(screen);
        let fit = |screen: f32, min: f32| (screen * WINDOW_SCALE).max(min).min(screen * 0.9);
        let window = size(px(fit(screen.0, min_w)), px(fit(screen.1, min_h)));
        WindowBounds::Windowed(Bounds::centered(None, window, app))
    }

    pub fn window_options(app: &mut App) -> WindowOptions {
        let win_size = Self::bounds(app);
        let (min_w, min_h) = Self::min_size(Self::screen(app));
        WindowOptions {
            window_bounds: Some(win_size),
            window_min_size: Some(size(px(min_w), px(min_h))),
            titlebar: Some(TitlebarOptions {
                title: Some(SharedString::new(APP_NAME)),
                ..TitleBar::title_bar_options()
            }),
            app_owns_titlebar_drag: true,
            ..Default::default()
        }
    }

    pub fn show_dashboard(&mut self, window: &mut Window, cx_self: &mut Context<Self>) {
        self.screen = Screen::Dashboard(DashboardScreen::build_view(window, cx_self));
        cx_self.notify();
    }

    fn show_sign_in(&mut self, error: Option<SharedString>, window: &mut Window, cx_self: &mut Context<Self>) {
        let splash = match self.screen.clone() {
            Screen::Splash(splash) => splash,
            Screen::Dashboard(_) => {
                let splash = Self::splash(window, cx_self);
                self.screen = Screen::Splash(splash.clone());
                splash
            }
        };
        splash.update(cx_self, |splash, cx_self| {
            splash.show_sign_in(error);
            cx_self.notify();
        });
        cx_self.notify();
    }

    fn splash(window: &mut Window, cx_self: &mut Context<Self>) -> Entity<SplashScreen> {
        let splash = SplashScreen::build_view(cx_self);
        cx_self
            .subscribe_in(&splash, window, |this: &mut ScanFill, _, event, window, cx_self| match event {
                SplashEvent::Retry => this.boot(window, cx_self),
                SplashEvent::Reset => {
                    match database::reset() {
                        Ok(Some(backup)) => {
                            tracing::warn!(backup = %backup.display(), "database reset")
                        }
                        Ok(None) => tracing::warn!("database reset: nothing to move"),
                        Err(e) => tracing::error!("database reset failed: {e}"),
                    }
                    this.boot(window, cx_self);
                }
                SplashEvent::SignIn => this.sign_in(window, cx_self),
                SplashEvent::Cancel => {
                    if let Some(cancel) = &this.cancel {
                        cancel.store(true, Ordering::Relaxed);
                    }
                }
            })
            .detach();
        splash
    }

    pub fn boot(&mut self, window: &mut Window, cx_self: &mut Context<Self>) {
        let Screen::Splash(splash) = self.screen.clone() else {
            return;
        };

        let job = Io::spawn(cx_self, async move {
            let db = database::open().await?;
            let settings = database::load_settings(&db).await.unwrap_or_else(|e| {
                tracing::error!("loading settings failed: {e}");
                Settings::default()
            });
            let saved = database::load_account(&db).await.unwrap_or_else(|e| {
                tracing::error!("loading the account failed: {e}");
                None
            });
            Ok::<_, DbError>((db, settings, saved))
        });

        cx_self
            .spawn_in(window, async move |this, cx| {
                let timer = cx.background_executor().timer(SPLASH_MIN);
                let result = job.await;

                let detail = match result {
                    Ok(Ok((db, settings, saved))) => {
                        timer.await;
                        let _ = this.update_in(cx, |this, window, cx_self| {
                            cx_self.set_global(Database::new(db));
                            AppSettings::provide(settings, cx_self);
                            let token = saved.as_ref().map(|saved| saved.token.clone());
                            Account::provide(saved, cx_self);
                            match token {
                                Some(token) => {
                                    this.show_dashboard(window, cx_self);
                                    Self::check_account(token, window, cx_self);
                                }
                                None => this.show_sign_in(None, window, cx_self),
                            }
                        });
                        return;
                    }
                    Ok(Err(e)) => {
                        tracing::error!("database open failed: {e}");
                        e.to_string()
                    }
                    Err(e) => {
                        tracing::error!("boot task failed: {e}");
                        e.to_string()
                    }
                };

                let _ = splash.update(cx, |splash, cx_self| {
                    splash.fail(BOOT_FAILED, detail);
                    cx_self.notify();
                });
            })
            .detach();
    }

    fn sign_in(&mut self, window: &mut Window, cx_self: &mut Context<Self>) {
        let Screen::Splash(splash) = self.screen.clone() else {
            return;
        };
        if self.cancel.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        splash.update(cx_self, |splash, cx_self| {
            splash.show_waiting();
            cx_self.notify();
        });

        let job = Io::spawn(cx_self, account::sign_in(cancel));

        cx_self
            .spawn_in(window, async move |this, cx| {
                let result = job.await.unwrap_or(Err(AuthError::Setup));
                let _ = this.update_in(cx, |this, window, cx_self| {
                    this.cancel = None;
                    match result {
                        Ok(signed) => {
                            tracing::info!(lid = %signed.profile.sub, "signed in");
                            Account::sign_in(
                                SavedAccount {
                                    profile: signed.profile,
                                    token: signed.token,
                                },
                                cx_self,
                            );
                            window.activate_window();
                            this.show_dashboard(window, cx_self);
                        }
                        Err(AuthError::Cancelled) => this.show_sign_in(None, window, cx_self),
                        Err(e) => {
                            tracing::warn!("sign-in failed: {e}");
                            this.show_sign_in(Some(e.to_string().into()), window, cx_self);
                        }
                    }
                });
            })
            .detach();
    }

    fn check_account(token: String, window: &mut Window, cx_self: &mut Context<Self>) {
        let job = Io::spawn(cx_self, async move { account::user_info(&token).await });
        cx_self
            .spawn_in(window, async move |this, cx| {
                let Ok(result) = job.await else {
                    return;
                };
                let _ = this.update(cx, |_, cx_self| match result {
                    Ok(profile) => Account::update_profile(profile, cx_self),
                    Err(AuthError::Refused) => {
                        tracing::warn!("logics refused the saved sign-in");
                        Account::sign_out(cx_self);
                    }
                    Err(e) => tracing::info!("account check skipped, using the saved account: {e}"),
                });
            })
            .detach();
    }

    pub fn build_view(window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx_self| {
            let splash = Self::splash(window, cx_self);
            let mut app = ScanFill {
                screen: Screen::Splash(splash),
                cancel: None,
            };

            cx_self
                .observe_global_in::<Account>(window, |this, window, cx_self| {
                    let signed_out = !Account::is_signed_in(cx_self);
                    if signed_out && matches!(this.screen, Screen::Dashboard(_)) {
                        this.show_sign_in(None, window, cx_self);
                    }
                })
                .detach();

            app.boot(window, cx_self);
            app
        })
    }
}

impl Render for ScanFill {
    fn render(&mut self, _window: &mut Window, _cx_self: &mut Context<Self>) -> impl IntoElement {
        let title = TitleBar::new().child(
            div()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .child(APP_NAME)
                .on_mouse_down(MouseButton::Left, |event, window, cx| {
                    cx.stop_propagation();
                    if event.click_count >= 2 {
                        window.zoom_window();
                    } else {
                        win_ops::drag_window();
                    }
                }),
        );

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(title)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(self.screen.element()),
            )
    }
}
