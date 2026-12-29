# openClipar security maintenance review

Review date: 2026-12-29. Scope: Rust dependency advisories, upstream's published
Codex security advisory, and fork reporting/update practices. This is not a full
application audit, penetration test, or certification.

## Preserve the fork

Apply this as a dependency-only security stage, separately from the pending CI,
updater, and 0.1.5 release work. Do not merge all of upstream or replace our entire
lockfile. The provider catalog, Anthropic integration, saved provider settings,
and disabled-endpoint fallbacks remain unchanged by this stage.

Before release, run affected crate tests, the fork-specific provider/fallback
regressions, and Linux/macOS/Windows CI. Do not weaken approvals, sandboxing, TLS
verification, or dependency advisory gates to make the build pass. Publish all
platform binaries together with the npm wrapper; users of 0.1.4 receive none of
these fixes until a new release is published.

## First remediation stage

Compatible updates selected using published RustSec recommendations and upstream
Codex's current lockfile as a reference, not as a replacement:

| Dependency                       | Previous          | Selected         |
| -------------------------------- | ----------------- | ---------------- |
| serde_json                       | 1.0.149           | 1.0.157          |
| url                              | 2.5.8             | 2.5.9            |
| webbrowser                       | 1.0.6             | 1.2.4            |
| h2                               | 0.4.13            | 0.4.19           |
| cookie                           | 0.18.1            | 0.18.3           |
| rustls                           | 0.23.36           | 0.23.46          |
| rustls-webpki                    | 0.103.13          | 0.103.16         |
| webpki-roots / webpki-root-certs | 1.0.5             | 1.0.10           |
| openssl                          | 0.10.75           | 0.10.82          |
| openssl-sys                      | 0.9.111           | 0.9.118          |
| zstd                             | 0.13.3            | 0.13.4           |
| zstd-safe                        | 7.2.4             | 7.4.0            |
| zstd-sys                         | 2.0.16+zstd.1.5.7 | 2.2.0+zstd.1.6.0 |

The rustls updates also require aws-lc-rs 1.18.1 / aws-lc-sys 0.45.0.
URL parsing requires form_urlencoded 1.2.3. These are supporting dependency
updates, not new application features. Workspace minimum versions were raised
for the directly managed patched dependencies.

A local `cargo deny check advisories` scan using cargo-deny 0.19.0 and RustSec
snapshot `a55cc7fefab101e5223852f9110e3f61692a139b` no longer reports 26 advisory
IDs present in the earlier failing CI scan. The database changed between scans:
two additional tiny_http advisories are now reported. The scan still fails with
36 blocking findings. No advisory exceptions were added or relaxed. Counts are
snapshot-specific, not a promise about future scans or runtime reachability.

The dependency audit now also runs daily and can be started manually in Actions,
so new advisories can be detected without waiting for a code change. Maintainers
must monitor failing scheduled runs; no automatic dependency merges are enabled.

## Remaining work: small, separately tested migrations

| Area                | Findings / dependency                                                                | Required follow-up                                                                                                                                                                                                                                     |
| ------------------- | ------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| MCP HTTP transport  | rmcp 1.8.0; RUSTSEC-2026-0462                                                        | Migrate to a patched release (>=3.9.0), reviewing major-version API changes and response-size limits. Test large responses, SSE, authentication, reconnects, and tool calls.                                                                           |
| DNS proxy           | hickory-proto/resolver 0.25.2 via rama                                               | Review enabled features and update the parent stack to a patched supported version. Test domain allow/deny rules, resolution, HTTP CONNECT, SOCKS, and certificate handling. Some findings have no patch in the old release line.                      |
| Plugin archives     | zip 2.4.2                                                                            | Review migration to a patched >=9.0.5 release. Test traversal rejection, symlink handling, permission masking, and extraction limits. Do not assume every advisory applies to our extraction path or that upgrading alone enables optional validation. |
| Persistent state    | libsqlite3-sys 0.37.0                                                                | Update through the owning SQLx dependency to a patched SQLite binding (>=0.39.0). Test existing database migration, history, and session resume before release.                                                                                        |
| AWS JSON            | aws-smithy-json 0.61.9                                                               | Update the parent AWS SDK stack to use >=0.62.7; check Rust toolchain compatibility and Bedrock authentication/streaming.                                                                                                                              |
| Local callback HTTP | tiny_http 0.12.0; RUSTSEC-2026-0729/0730                                             | Review patched release availability and owning login/test paths. Test OAuth callbacks and HTTP framing without exposing the listener beyond its intended boundary.                                                                                     |
| Secret storage      | crypto-bigint / curve25519-dalek                                                     | Upgrade the owning age/secrecy stack using established upstream releases. Verify old encrypted storage remains readable and new writes round-trip. Do not implement custom cryptography.                                                               |
| Linux D-Bus         | zbus 4.4.0                                                                           | Update the owning desktop/keyring dependency to a patched supported line; test Linux secret-service access.                                                                                                                                            |
| Maintenance debt    | basic-toml, chrono, pin-utils, unsafe-libyaml, zbus_names, zvariant, zvariant_derive | Trace parent dependencies and migrate separately. Unmaintained does not by itself demonstrate an exploitable runtime vulnerability.                                                                                                                    |

Existing `deny.toml` / `.cargo/audit.toml` exceptions are inherited and need their
own exposure review; keeping them unchanged is not a fresh endorsement.

## JavaScript tooling and SDK workspace

The root npm lockfile also contained a high-severity advisory in the repository's
Claude Code tooling dependency (GHSA-5xjx-9qx6-jcrv). Its minimum patched version
is 2.1.251. The root manifest and both npm/pnpm lockfiles now select exactly that
version to avoid an unrelated upgrade to the newest release. Root npm installation
was resolved with lifecycle scripts disabled; `npm audit` reports zero findings
for that lockfile. This does not update an already installed local/global copy.

### Second remediation stage: critical JavaScript findings

The pnpm workspace initially reported 108 findings (4 critical, 40 high,
55 moderate, 9 low). Targeted, same-major updates now select:

| Dependency                | Previous | Selected | Purpose                                                                                               |
| ------------------------- | -------- | -------- | ----------------------------------------------------------------------------------------------------- |
| handlebars                | 4.7.9    | 4.7.10   | Fix both critical template compilation advisories.                                                    |
| proxy-addr                | 2.0.7    | 2.0.8    | Fix IPv4-mapped IPv6 trust-subnet handling.                                                           |
| cross-spawn               | 7.0.6    | 7.1.1    | Fix critical and high Windows argument/command injection advisories.                                  |
| @modelcontextprotocol/sdk | 1.26.0   | 1.32.0   | Fix reported HTTP limits, task-session binding, OAuth, and redirect advisories in the JavaScript SDK. |

The cross-spawn and proxy-addr overrides are scoped to their existing major
versions. The TypeScript SDK's MCP minimum was also raised to ^1.32.0 so the old
minimum cannot be selected outside the workspace override. Lockfile resolution
also consolidates Express's qs dependency onto the existing 6.15.1 version.
The SDK currently references MCP content types; this update does **not** update
the native CLI's separate Rust MCP transport.

**The broader pnpm workspace is still not clean.** A repeat audit reports
90 findings (0 critical, 34 high, 48 moderate, 8 low), with 15 advisory IDs no
longer reported and no new IDs compared with the initial pnpm snapshot. Finding
counts can include multiple affected versions/paths, so the count reduction is
not identical to the number of removed IDs. Repo checks now run the full pnpm
audit with a critical-severity failure threshold to prevent reintroducing this
stage's critical findings. Lower-severity findings remain printed, not ignored;
the existing Rust audit gate is unchanged and still fails.

Outstanding forced resolutions include older Hono and fast-uri versions. Review
these and the remaining JavaScript findings in subsequent, separately tested
groups, distinguishing shipped paths from development-only dependencies. A clean
root npm audit must not be used to claim the entire repository is secure.
Major-version-only fixes require explicit compatibility work. Do not run
`audit fix --force` or silently replace package managers/lockfiles. Python
lockfiles and first-party application code beyond the upstream advisory have not
received a complete security audit in these stages.

## Native MCP migration: separate stage, not marked fixed

An inspection of rmcp 3.9.0 confirms that a manifest-only upgrade is insufficient
for our fork. We implement a custom transport in
`codex-rs/rmcp-client/src/http_client_adapter.rs`: `collect_body` currently collects
without a byte limit, and `sse_stream_from_body` passes raw bytes to the SSE parser
without an event-size limit. The new upstream bounded reqwest implementation is
not automatically used by this adapter.

The upstream 3.9.0 transport explicitly requires custom clients to enforce their
own non-streaming body limits and override `post_message_with_max_sse_event_size`
and `get_stream_with_max_sse_event_size`. Its `get_stream` session parameter also
changes from `Arc<str>` to `Option<Arc<str>>`. RMCP references span 91 Rust files
across rmcp-client, codex-mcp, mcp-server, core, app-server, protocol, state, tools,
exec, and TUI; their exhaustive matches and model conversions need compilation
and regression coverage. No native MCP version or transport behavior was changed
in the JavaScript stage.

The smallest coherent next native stage is:

1. Add bounded JSON/error-body collection and per-event SSE framing in a private
   rmcp-client module, rejecting oversized input before parsing. Preserve ordinary
   large-but-within-limit tool results and long-lived SSE connections.
2. Adopt rmcp >=3.9.0, update custom-adapter trait implementations, propagate its
   configured event limit on POST and GET, and refresh Cargo/Bazel locks together.
3. Cover fragmented frames, CRLF boundaries, oversized JSON/error bodies/events,
   success/error responses, OAuth, reconnect/session expiry, and normal tool calls
   using existing rmcp-client transport integration helpers. Run rmcp-client,
   codex-mcp, and mcp-server tests plus affected core/app-server regressions before
   release. Check config loading, protocol serialization, and session resume.

The local disk had only about 2.7 GiB free after the existing scoped Rust rebuild;
a second broad native rebuild was not started. This is an unresolved security
item, not a claim that the current adapter is safe.

## Validation completed before final formatting

- `CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 just test --locked -p codex-http-client -p codex-api`:
  **205 passed**, including TLS/custom CA, proxy, compression, and API coverage.
- `pnpm --filter openclipar-sdk test --runInBand --testTimeout=30000`:
  **37 passed across 4 suites**. An initial run with Jest's default five-second
  timeout had 9 timeouts while Rust was compiling. The longer timeout was a local
  invocation only; no test was skipped and no repository timeout was changed.
- SDK build and declaration generation passed using the same pinned esbuild
  0.28.1 release's WebAssembly executable via `ESBUILD_BINARY_PATH`. The native
  binary fails to load `_SecTrustCopyCertificateChain` on this older macOS host.
  No dependency downgrade or permanent wasm dependency was added. The temporary
  executable was unpacked from `npm pack esbuild-wasm@0.28.1` outside the checkout.
- After the build, type-checking passed with
  `pnpm --filter openclipar-sdk exec tsc --noEmit --rootDir . --allowImportingTsExtensions`.
  The explicit options accommodate the existing sample imports/project layout.
- `pnpm audit --audit-level critical` exits successfully but still reports the
  90 lower-severity findings above; root `npm audit` reports zero findings.
- A fresh offline Rust advisory scan still fails: **29 vulnerability findings and
  7 unmaintained-dependency findings**, with the existing exceptions unchanged.
- Bazel lock refresh completed. Full Rust suite and Linux/Windows execution
  coverage have not been run locally; do not publish based on scoped tests alone.

## Upstream application advisory

[GHSA-w5fx-fh39-j5rw](https://github.com/openai/codex/security/advisories/GHSA-w5fx-fh39-j5rw)
concerns using a model-controlled working directory as a sandbox writable root.
Upstream fixed it in Codex 0.39.0. Our 0.1.x numbering cannot be compared with that
version range. This checkout has separate process/sandbox working directories and
an existing `unified_exec_uses_the_trusted_sandbox_cwd` regression test in
`codex-rs/core/src/tools/runtimes/unified_exec.rs`. That is relevant evidence, not
complete verification of every execution path. Retain and run this coverage and
the shell/remote-exec sandbox tests when backporting execution changes.

## Reporting

`SECURITY.md` now distinguishes fork reports from OpenAI's upstream program.
The repository owner still needs to verify that GitHub private vulnerability
reporting is enabled; repository settings were not changed by this review.
