<p align="center"><strong>openClipar</strong> is a coding agent that runs locally on your computer.</p>

---

## Quickstart

### Installing and running openClipar

Install openClipar via npm:

```shell
npm install -g openclipar
```

Then simply run `openclipar` to get started.

> **Note:** The `-g` flag is required. `npm i openclipar` (without `-g`) installs the package locally into `./node_modules` and does **not** put the `openclipar` command on your PATH, which results in `command not found`.

<details>
<summary>Build from source</summary>

You can also build openClipar from source. See [Installing & building](./docs/install.md) for the full toolchain setup, then:

```shell
git clone https://github.com/anguzuDaniel/openClipar.git
cd openClipar/codex-rs
cargo build
cargo run --bin codex -- "explain this codebase to me"
```

The compiled binary is named `codex` internally; the published npm package exposes it as the `openclipar` command.

</details>

### Updating openClipar

Update to the latest release with the same package manager you installed with:

```shell
npm install -g openclipar@latest
# or
bun install -g openclipar@latest
# or
pnpm add -g openclipar@latest
```

For npm installations, `openclipar update` checks the published version before
installing and verifies both the installed package and native binary afterward.
An update cannot install a version that has only been bumped locally: the release
must be published to npm first. Check what is available with
`npm view openclipar version`.

#### Automatic updates (npm)

After installing a release containing the updater, run:

```shell
openclipar-auto-update --watch
```

This checks immediately, then every 24 hours, and installs newer stable releases
without prompting. Keep this process running; stop it with Ctrl-C. It does not
install a background service or modify your shell configuration. Running
`openclipar-auto-update` without `--watch` performs a single verified update,
which can also be invoked by your own scheduler. Restart existing openClipar
sessions after an update. Updates use the npm installation belonging to the Node
executable running the script, so use the same Node installation as your CLI.
Bun, pnpm, and source installations should continue using their own update path.

From a checkout, you can run the script immediately without waiting for a release:

```shell
node codex-cli/bin/update.js
# Or keep checking daily:
node codex-cli/bin/update.js --watch
```

You can check your current version and whether an update is available with:

```shell
openclipar --version
openclipar doctor
```

If you built from source, pull the latest changes and rebuild instead:

```shell
cd openClipar
git pull
cd codex-rs
cargo build --release
```

### Configuration

openClipar reads its configuration from `~/.codex` for compatibility with existing Codex setups. See the [configuration docs](./docs/config.md) for available options.

## Troubleshooting

**`command not found: openclipar` after installing**

1. Make sure you installed globally with `npm install -g openclipar` (a plain `npm i openclipar` only installs locally and won't add the command to your PATH).
2. Confirm npm's global bin directory is on your PATH:

   ```shell
   npm prefix -g        # global install prefix
   which openclipar     # should print a path once installed globally
   ```

   The `openclipar` symlink is placed in `<prefix>/bin`. On an Intel Mac with Homebrew node this is typically `/usr/local/bin`; on Apple Silicon it's `/opt/homebrew/bin`. If that directory isn't on your PATH, add it to your shell profile (e.g. `~/.zshrc`).

If you instead see a `Missing optional dependency openclipar-<platform>` error, reinstall with `npm install -g openclipar@latest` so the native binary for your platform is fetched.

## Docs

- [**Contributing**](./docs/contributing.md)
- [**Installing & building**](./docs/install.md)

## Relationship to OpenAI Codex

openClipar is a community-maintained fork and is not affiliated with, endorsed by, or supported by OpenAI. It tracks the upstream [openai/codex](https://github.com/openai/codex) project while adapting user-facing branding, packaging, and release infrastructure for independent distribution.

This repository is licensed under the [Apache-2.0 License](LICENSE).
