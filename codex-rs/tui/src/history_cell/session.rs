//! Session headers, onboarding guidance, and transcript cards.

use super::*;

pub(crate) const SESSION_HEADER_MAX_INNER_WIDTH: usize = 56; // Just an eyeballed value

pub(crate) fn card_inner_width(width: u16, max_inner_width: usize) -> Option<usize> {
    if width < 4 {
        return None;
    }
    let inner_width = std::cmp::min(width.saturating_sub(4) as usize, max_inner_width);
    Some(inner_width)
}

/// Render `lines` inside a border whose inner width is at least `inner_width`.
///
/// This is useful when callers have already clamped their content to a
/// specific width and want the border math centralized here instead of
/// duplicating padding logic in the TUI widgets themselves.
pub(crate) fn with_border_with_inner_width(
    lines: Vec<Line<'static>>,
    inner_width: usize,
) -> Vec<Line<'static>> {
    with_border_internal(lines, Some(inner_width))
}

fn with_border_internal(
    lines: Vec<Line<'static>>,
    forced_inner_width: Option<usize>,
) -> Vec<Line<'static>> {
    let max_line_width = lines
        .iter()
        .map(|line| {
            line.iter()
                .map(|span| UnicodeWidthStr::width(span.content.as_ref()))
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0);
    let content_width = forced_inner_width
        .unwrap_or(max_line_width)
        .max(max_line_width);

    let mut out = Vec::with_capacity(lines.len() + 2);
    let border_inner_width = content_width + 2;
    out.push(vec![format!("╭{}╮", "─".repeat(border_inner_width)).dim()].into());

    for line in lines.into_iter() {
        let used_width: usize = line
            .iter()
            .map(|span| UnicodeWidthStr::width(span.content.as_ref()))
            .sum();
        let span_count = line.spans.len();
        let mut spans: Vec<Span<'static>> = Vec::with_capacity(span_count + 4);
        spans.push(Span::from("│ ").dim());
        spans.extend(line);
        if used_width < content_width {
            spans.push(Span::from(" ".repeat(content_width - used_width)).dim());
        }
        spans.push(Span::from(" │").dim());
        out.push(Line::from(spans));
    }

    out.push(vec![format!("╰{}╯", "─".repeat(border_inner_width)).dim()].into());

    out
}

/// Return the emoji followed by a hair space (U+200A).
/// Using only the hair space avoids excessive padding after the emoji while
/// still providing a small visual gap across terminals.
pub(crate) fn padded_emoji(emoji: &str) -> String {
    format!("{emoji}\u{200A}")
}

#[derive(Debug)]
struct TooltipHistoryCell {
    tip: String,
    cwd: PathBuf,
}

impl TooltipHistoryCell {
    fn new(tip: String, cwd: &Path) -> Self {
        Self {
            tip,
            cwd: cwd.to_path_buf(),
        }
    }
}

impl HistoryCell for TooltipHistoryCell {
    fn display_lines(&self, width: u16) -> Vec<Line<'static>> {
        let indent = "  ";
        let indent_width = UnicodeWidthStr::width(indent);
        let wrap_width = usize::from(width.max(1))
            .saturating_sub(indent_width)
            .max(1);
        let mut lines: Vec<Line<'static>> = Vec::new();
        append_markdown(
            &format!("**Tip:** {}", self.tip),
            Some(wrap_width),
            Some(self.cwd.as_path()),
            &mut lines,
        );

        prefix_lines(lines, indent.into(), indent.into())
    }

    fn raw_lines(&self) -> Vec<Line<'static>> {
        vec![Line::from(format!("Tip: {}", self.tip))]
    }
}

#[derive(Debug)]
pub struct SessionInfoCell(CompositeHistoryCell);

impl HistoryCell for SessionInfoCell {
    fn display_lines(&self, width: u16) -> Vec<Line<'static>> {
        self.0.display_lines(width)
    }

    fn desired_height(&self, width: u16) -> u16 {
        self.0.desired_height(width)
    }

    fn transcript_lines(&self, width: u16) -> Vec<Line<'static>> {
        self.0.transcript_lines(width)
    }

    fn raw_lines(&self) -> Vec<Line<'static>> {
        self.0.raw_lines()
    }
}

// This is a rendering constructor whose parameters are independent display
// flags; grouping them into a struct would not improve call-site clarity.
#[allow(clippy::too_many_arguments)]
pub(crate) fn new_session_info(
    config: &Config,
    requested_model: &str,
    session: &ThreadSessionState,
    is_first_event: bool,
    tooltip_override: Option<String>,
    auth_plan: Option<PlanType>,
    show_fast_status: bool,
    model_provider_configured: bool,
) -> SessionInfoCell {
    // Header box rendered as history (so it appears at the very top)
    let header = SessionHeaderHistoryCell::new(
        session.model.clone(),
        session.reasoning_effort.clone(),
        show_fast_status,
        config.cwd.to_path_buf(),
        CODEX_CLI_VERSION,
    )
    .with_model_provider_configured(model_provider_configured)
    .with_yolo_mode(has_yolo_permissions(
        session.approval_policy,
        &session.permission_profile,
    ));
    // Surface the active backend in the header when it is not the default
    // OpenAI provider, so a user who switched to a third-party/custom provider
    // can see at a glance which one is serving the current model.
    let header = match session_provider_label(config) {
        Some(provider) => header.with_model_provider(provider),
        None => header,
    };
    let mut parts: Vec<Box<dyn HistoryCell>> = vec![Box::new(header)];

    // When no provider/model has been configured yet, guide the user to /auth
    // before anything else. This replaces the usual getting-started tips.
    if !model_provider_configured {
        parts.push(Box::new(TooltipHistoryCell::new(
            "use /auth to add a model provider to continue.".to_string(),
            &config.cwd,
        )));
        return SessionInfoCell(CompositeHistoryCell { parts });
    }

    if is_first_event {
        // Help lines below the header (new copy and list)
        let help_lines: Vec<Line<'static>> = vec![
            "  To get started, describe a task or try one of these commands:"
                .dim()
                .into(),
            Line::from(""),
            Line::from(vec![
                "  ".into(),
                "/init".into(),
                " - create an AGENTS.md file with instructions for Codex".dim(),
            ]),
            Line::from(vec![
                "  ".into(),
                "/status".into(),
                " - show current session configuration".dim(),
            ]),
            Line::from(vec![
                "  ".into(),
                "/permissions".into(),
                " - choose what Codex is allowed to do".dim(),
            ]),
            Line::from(vec![
                "  ".into(),
                "/model".into(),
                " - choose what model and reasoning effort to use".dim(),
            ]),
            Line::from(vec![
                "  ".into(),
                "/review".into(),
                " - review any changes and find issues".dim(),
            ]),
        ];

        parts.push(Box::new(PlainHistoryCell { lines: help_lines }));
    } else {
        if config.show_tooltips
            && let Some(tooltips) = tooltip_override
                .or_else(|| tooltips::get_tooltip(auth_plan, show_fast_status))
                .map(|tip| TooltipHistoryCell::new(tip, &config.cwd))
        {
            parts.push(Box::new(tooltips));
        }
        if requested_model != session.model.as_str() {
            let lines = vec![
                "model changed:".magenta().bold().into(),
                format!("requested: {requested_model}").into(),
                format!("used: {}", session.model).into(),
            ];
            parts.push(Box::new(PlainHistoryCell { lines }));
        }
    }

    SessionInfoCell(CompositeHistoryCell { parts })
}

/// The label to show on the header's `provider:` line, or `None` when the
/// active provider is the default OpenAI one (whose backend is implied and so
/// would be redundant noise in the header).
///
/// Prefers the provider's human-readable `name`, falling back to its id.
fn session_provider_label(config: &Config) -> Option<String> {
    if config.model_provider.is_openai() {
        return None;
    }
    let name = config.model_provider.name.trim();
    if name.is_empty() {
        Some(config.model_provider_id.clone())
    } else {
        Some(name.to_string())
    }
}

pub(crate) fn is_yolo_mode(config: &Config) -> bool {
    has_yolo_permissions(
        AskForApproval::from(config.permissions.approval_policy.value()),
        &config.permissions.effective_permission_profile(),
    )
}

pub(crate) fn has_yolo_permissions(
    approval_policy: AskForApproval,
    permission_profile: &PermissionProfile,
) -> bool {
    approval_policy == AskForApproval::Never
        && matches!(
            permission_profile,
            PermissionProfile::Disabled
                | PermissionProfile::Managed {
                    file_system: ManagedFileSystemPermissions::Unrestricted,
                    network: NetworkSandboxPolicy::Enabled,
                }
        )
}
#[derive(Debug)]
pub(crate) struct SessionHeaderHistoryCell {
    version: &'static str,
    model: String,
    model_style: Style,
    reasoning_effort: Option<ReasoningEffortConfig>,
    show_fast_status: bool,
    directory: PathBuf,
    yolo_mode: bool,
    model_provider: Option<String>,
    model_provider_configured: bool,
}

impl SessionHeaderHistoryCell {
    pub(crate) fn new(
        model: String,
        reasoning_effort: Option<ReasoningEffortConfig>,
        show_fast_status: bool,
        directory: PathBuf,
        version: &'static str,
    ) -> Self {
        Self::new_with_style(
            model,
            Style::default(),
            reasoning_effort,
            show_fast_status,
            directory,
            version,
        )
    }

    pub(crate) fn new_with_style(
        model: String,
        model_style: Style,
        reasoning_effort: Option<ReasoningEffortConfig>,
        show_fast_status: bool,
        directory: PathBuf,
        version: &'static str,
    ) -> Self {
        Self {
            version,
            model,
            model_style,
            reasoning_effort,
            show_fast_status,
            directory,
            yolo_mode: false,
            model_provider: None,
            model_provider_configured: true,
        }
    }

    /// Show which provider is serving the current model (for example
    /// `Anthropic` or `OpenAI`) so the header makes the active backend obvious.
    pub(crate) fn with_model_provider(mut self, provider: String) -> Self {
        self.model_provider = Some(provider);
        self
    }

    pub(crate) fn with_model_provider_configured(mut self, configured: bool) -> Self {
        self.model_provider_configured = configured;
        self
    }

    pub(crate) fn with_yolo_mode(mut self, yolo_mode: bool) -> Self {
        self.yolo_mode = yolo_mode;
        self
    }

    fn format_directory(&self, max_width: Option<usize>) -> String {
        Self::format_directory_inner(&self.directory, max_width)
    }

    pub(crate) fn format_directory_inner(directory: &Path, max_width: Option<usize>) -> String {
        let formatted = if let Some(rel) = relativize_to_home(directory) {
            if rel.as_os_str().is_empty() {
                "~".to_string()
            } else {
                format!("~{}{}", std::path::MAIN_SEPARATOR, rel.display())
            }
        } else {
            directory.display().to_string()
        };

        if let Some(max_width) = max_width {
            if max_width == 0 {
                return String::new();
            }
            if UnicodeWidthStr::width(formatted.as_str()) > max_width {
                return crate::text_formatting::center_truncate_path(&formatted, max_width);
            }
        }

        formatted
    }

    fn reasoning_label(&self) -> Option<&str> {
        self.reasoning_effort
            .as_ref()
            .map(ReasoningEffortConfig::as_str)
    }
}

impl HistoryCell for SessionHeaderHistoryCell {
    fn display_lines(&self, width: u16) -> Vec<Line<'static>> {
        let Some(inner_width) = card_inner_width(width, SESSION_HEADER_MAX_INNER_WIDTH) else {
            return Vec::new();
        };

        // Center a string across the full render width so the banner sits in
        // the middle of the terminal. The width is capped so tests that render
        // at `u16::MAX` don't produce absurd padding.
        let center_width = (width as usize).min(120);
        let center_line = |content: &str, style: Style| -> Line<'static> {
            let used = UnicodeWidthStr::width(content);
            let pad = center_width.saturating_sub(used) / 2;
            Line::from(vec![
                Span::from(" ".repeat(pad)),
                Span::styled(content.to_string(), style),
            ])
        };

        let wordmark = format!(">_ {}", crate::version::APP_NAME);
        let version = format!("v{}", self.version);
        let title_width = UnicodeWidthStr::width(wordmark.as_str()) + 3 + version.len();
        let mut title_lines = if title_width <= center_width {
            vec![Line::from(vec![
                " ".repeat(center_width.saturating_sub(title_width) / 2)
                    .into(),
                wordmark.cyan().bold(),
                "   ".into(),
                version.dim(),
            ])]
        } else {
            vec![
                center_line(&wordmark, Style::default().cyan().bold()),
                center_line(&version, Style::default().dim()),
            ]
        };
        const TAGLINE: &str = "Your terminal. Your models.";
        if center_width >= UnicodeWidthStr::width(TAGLINE) {
            title_lines.push(center_line(TAGLINE, Style::default().dim()));
        }

        const CHANGE_MODEL_HINT_COMMAND: &str = "/model";
        const CHANGE_MODEL_HINT_EXPLANATION: &str = " to change";
        const DIR_LABEL: &str = "directory:";
        const PROVIDER_LABEL: &str = "provider:";
        const PERMISSIONS_LABEL: &str = "permissions:";
        let mut label_width = DIR_LABEL.len();
        if self.yolo_mode {
            label_width = label_width.max(PERMISSIONS_LABEL.len());
        }
        if self.model_provider.is_some() {
            label_width = label_width.max(PROVIDER_LABEL.len());
        }

        let model_label = format!(
            "{model_label:<label_width$}",
            model_label = "model:",
            label_width = label_width
        );
        let reasoning_label = self.reasoning_label();
        let model_spans: Vec<Span<'static>> = if !self.model_provider_configured {
            // No provider/model yet: don't show a model the user can't use.
            vec![
                Span::from(format!("{model_label} ")).dim(),
                Span::from("no model added").dim(),
            ]
        } else {
            let mut spans = vec![
                Span::from(format!("{model_label} ")).dim(),
                Span::styled(self.model.clone(), self.model_style),
            ];
            if let Some(reasoning) = reasoning_label {
                spans.push(Span::from(" "));
                spans.push(Span::from(reasoning.to_owned()));
            }
            if self.show_fast_status {
                spans.push("   ".into());
                spans.push(Span::styled("fast", self.model_style.magenta()));
            }
            spans.push("   ".dim());
            spans.push(CHANGE_MODEL_HINT_COMMAND.cyan());
            spans.push(CHANGE_MODEL_HINT_EXPLANATION.dim());
            spans
        };

        let provider_spans: Option<Vec<Span<'static>>> =
            self.model_provider.as_ref().map(|provider| {
                let provider_label = format!("{PROVIDER_LABEL:<label_width$}");
                vec![
                    Span::from(format!("{provider_label} ")).dim(),
                    Span::from(provider.clone()),
                ]
            });

        let dir_label = format!("{DIR_LABEL:<label_width$}");
        let dir_prefix = format!("{dir_label} ");
        let dir_prefix_width = UnicodeWidthStr::width(dir_prefix.as_str());
        let dir_max_width = inner_width.saturating_sub(dir_prefix_width);
        let dir = self.format_directory(Some(dir_max_width));
        let dir_spans = vec![Span::from(dir_prefix).dim(), Span::from(dir)];

        let mut detail_rows = vec![model_spans];
        if let Some(provider_spans) = provider_spans {
            detail_rows.push(provider_spans);
        }
        detail_rows.push(dir_spans);

        if self.yolo_mode {
            let permissions_label = format!("{PERMISSIONS_LABEL:<label_width$}");
            detail_rows.push(vec![
                Span::from(format!("{permissions_label} ")).dim(),
                "YOLO mode".magenta().bold(),
            ]);
        }

        // Center the detail block under the banner as a unit: every row shares
        // the indent computed from the widest row so the labels stay aligned
        // with each other instead of each row centering independently.
        let widest_row = detail_rows
            .iter()
            .map(|spans| {
                spans
                    .iter()
                    .map(|span| UnicodeWidthStr::width(span.content.as_ref()))
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        let detail_indent = center_width.saturating_sub(widest_row) / 2;

        let mut lines = title_lines;
        lines.push(Line::from(""));
        lines.extend(detail_rows.into_iter().map(|spans| {
            let mut row = vec![Span::from(" ".repeat(detail_indent))];
            row.extend(spans);
            Line::from(row)
        }));

        lines
    }

    fn raw_lines(&self) -> Vec<Line<'static>> {
        let mut lines = vec![
            Line::from(format!("{} (v{})", crate::version::APP_NAME, self.version)),
            Line::from(format!(
                "model: {}{}",
                self.model,
                self.reasoning_label()
                    .map(|reasoning| format!(" {reasoning}"))
                    .unwrap_or_default()
            )),
        ];
        if let Some(provider) = self.model_provider.as_ref() {
            lines.push(Line::from(format!("provider: {provider}")));
        }
        lines.push(Line::from(format!(
            "directory: {}",
            self.format_directory(/*max_width*/ None)
        )));
        if self.yolo_mode {
            lines.push(Line::from("permissions: YOLO mode"));
        }
        lines
    }
}
