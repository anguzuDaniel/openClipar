# Security Policy

openClipar is an independent fork of [OpenAI Codex](https://github.com/openai/codex).
OpenAI's security program does not automatically cover this fork or its releases.

## Reporting security issues

For a vulnerability in openClipar, use GitHub's **Security → Report a vulnerability**
on [this repository](https://github.com/anguzuDaniel/openClipar/security), if private
vulnerability reporting is enabled. Do not post exploit details, credentials, or
private data in public issues.

If private reporting is unavailable, open an issue requesting a private security
contact **without describing the vulnerability**. Maintainers should enable private
vulnerability reporting before inviting detailed reports.

For an issue affecting upstream Codex, follow
[OpenAI's reporting policy](https://github.com/openai/codex/security/policy) as well.
Do not assume a report to upstream also notifies the openClipar maintainers.

## Security maintenance for the fork

- Treat the published npm package and each native platform binary as a release
  unit. A repository version bump alone does not deliver security fixes to users.
- Review published [Codex security advisories](https://github.com/openai/codex/security/advisories)
  and RustSec dependency findings. Fork version numbers do not correspond to
  upstream Codex version numbers; check the affected code and dependency versions.
- Prefer small, reviewed dependency updates and targeted upstream backports over
  replacing the fork's source or entire lockfile. Preserve provider integrations,
  configuration compatibility, and existing security boundaries.
- Keep advisory checks enabled. Do not add blanket ignores to make CI pass.
  Any necessary exception must document exposure, ownership, and a removal condition.
- Run affected crate tests and cross-platform CI before publishing. In particular,
  retain regression coverage for sandbox roots, approvals, authentication, MCP,
  archive extraction, and the fork's provider configuration and API fallbacks.

See [the security review](SECURITY_REVIEW.md) for the current remediation scope and
known follow-up work. This is not a claim that the fork is free of vulnerabilities.

## Operating safely

Use least-privilege approvals and sandbox settings. Do not run the CLI as root or
process untrusted repositories with unrestricted execution enabled. Review MCP
servers, plugins, hooks, and provider endpoints before trusting them. Never share
API keys, authentication files, or unredacted diagnostic logs in public reports.

The upstream [agent approvals and security guide](https://developers.openai.com/codex/agent-approvals-security)
provides background; fork-specific features and defaults must be reviewed separately.
