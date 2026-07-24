//! Mid-session authentication flow triggered by the `/auth` slash command.
//!
//! Login is never forced at startup; the app opens straight into the terminal.
//! When the user runs `/auth`, this module takes over the TUI to host the
//! onboarding login step (ChatGPT sign-in or API key entry), then refreshes the
//! in-memory account state and config so the running session reflects the new
//! credentials without a restart.

use codex_app_server_protocol::Account as AppServerAccount;

use super::App;
use super::AppServerSession;
use crate::LoginStatus;
use crate::onboarding::onboarding_screen::OnboardingScreenArgs;
use crate::onboarding::onboarding_screen::run_onboarding_app;
use crate::status::StatusAccountDisplay;
use crate::status::plan_type_display_name;
use codex_protocol::auth::AuthMode;

impl App {
    /// Run the login flow in response to `/auth`, then refresh session state.
    pub(super) async fn handle_show_auth(
        &mut self,
        tui: &mut crate::tui::Tui,
        app_server: &mut AppServerSession,
    ) {
        let login_status = match app_server.read_account().await {
            Ok(account) => login_status_from_account(account.account.as_ref()),
            Err(err) => {
                tracing::warn!(error = %err, "failed to read account before /auth flow");
                LoginStatus::NotAuthenticated
            }
        };

        let args = OnboardingScreenArgs {
            show_login_screen: true,
            show_trust_screen: false,
            login_status,
            app_server_request_handle: Some(app_server.request_handle()),
            config: self.config.clone(),
        };

        let onboarding_result = match run_onboarding_app(args, Some(app_server), tui).await {
            Ok(result) => result,
            Err(err) => {
                tracing::error!(error = %err, "auth flow failed");
                self.chat_widget
                    .add_error_message(format!("Sign-in flow failed: {err}"));
                self.restore_after_auth(tui);
                return;
            }
        };

        // The onboarding screen owns the alternate viewport; force a full
        // repaint of the chat UI when we return to it.
        self.restore_after_auth(tui);

        if onboarding_result.should_exit {
            // The user backed out of the login menu without signing in. Leave
            // the existing session untouched.
            return;
        }

        self.refresh_account_after_auth(app_server).await;
        self.refresh_in_memory_config_from_disk_best_effort("auth flow")
            .await;
        self.chat_widget
            .add_info_message("Sign-in updated.".to_string(), /*hint*/ None);
    }

    fn restore_after_auth(&mut self, tui: &mut crate::tui::Tui) {
        let _ = tui.terminal.clear();
        self.backtrack_render_pending = true;
        tui.frame_requester().schedule_frame();
    }

    /// Re-read the account after login and push the new identity into the chat
    /// widget so the status line and account-scoped surfaces update in place.
    async fn refresh_account_after_auth(&mut self, app_server: &mut AppServerSession) {
        let account = match app_server.read_account().await {
            Ok(account) => account.account,
            Err(err) => {
                tracing::warn!(error = %err, "failed to read account after /auth flow");
                return;
            }
        };

        let (status_account_display, plan_type, has_chatgpt_account, has_codex_backend_auth) =
            match account {
                Some(AppServerAccount::ApiKey {}) => {
                    (Some(StatusAccountDisplay::ApiKey), None, false, false)
                }
                Some(AppServerAccount::Chatgpt { email, plan_type }) => (
                    Some(StatusAccountDisplay::ChatGpt {
                        email,
                        plan: Some(plan_type_display_name(plan_type)),
                    }),
                    Some(plan_type),
                    /*has_chatgpt_account*/ true,
                    /*has_codex_backend_auth*/ true,
                ),
                Some(AppServerAccount::AmazonBedrock { .. }) | None => (None, None, false, false),
            };

        self.chat_widget.update_account_state(
            status_account_display,
            plan_type,
            has_chatgpt_account,
            has_codex_backend_auth,
        );
    }
}

fn login_status_from_account(account: Option<&AppServerAccount>) -> LoginStatus {
    match account {
        Some(AppServerAccount::ApiKey {}) => LoginStatus::AuthMode(AuthMode::ApiKey),
        Some(AppServerAccount::Chatgpt { .. }) => LoginStatus::AuthMode(AuthMode::Chatgpt),
        Some(AppServerAccount::AmazonBedrock { .. }) | None => LoginStatus::NotAuthenticated,
    }
}
