# ghostrun

Run a `package.json` script the way `pnpm run` does, then become the command: no package manager process stays alive.

```sh
grun dev                    # like `pnpm run dev`
grun -C contracts node:local --port 8546
grun --filter ./web dev     # pnpm's spelling, path selectors only
grun hardhat node           # no `hardhat` script: node_modules/.bin/hardhat, like `pnpm hardhat node`
grun                        # list the scripts
```

`grun` and `ghostrun` are the same command (`ghostrun` is there for shells where `grun` is ANTLR's alias).

## Why

`pnpm run` keeps a Node process (about 145 MB RSS) alive for as long as the script runs, and a root script such as `pnpm run --filter ./contracts node:local` keeps two. A development stack with a dozen long-running panes ends up with dozens of idle pnpm processes: 34 of them, about 4.4 GB RSS, in one measured stack.

ghostrun sets up what pnpm would (the PATH with `node_modules/.bin`, the `npm_package_*` and `npm_lifecycle_*` variables, `INIT_CWD`, pre and post scripts), then replaces itself (`execve`) with `sh -c "<script> <args>"`, having written `exec` before the line's last command when the line is a plain command or a `&&` chain of them (`a && b` runs as `a && exec b`), so that even a shell that would not do it on its own (Debian's dash) replaces itself with it. What is left running is the tool itself, under the pid ghostrun started with: signals reach it directly and its exit status (or death by signal) is the caller's.

ghostrun never rewrites a script line: a `pnpm ...` inside a script is real pnpm, as under pnpm. To have no pnpm process at all, use `grun` in the scripts too (with `ghostrun` in the project's devDependencies), and call binaries directly:

```json
{
	"scripts": {
		"contracts:node:local": "grun --filter ./contracts node:local",
		"web:dev": "grun -C web dev",
		"compile": "hardhat compile"
	}
}
```

A root script calling `grun` keeps nothing alive either: grun becomes `sh`, which becomes the inner grun, which becomes the command, all in one pid. Those scripts still work with `pnpm run`.

## Install

```sh
pnpm add -D ghostrun        # or npm, yarn: the grun and ghostrun commands
```

The npm package carries no binary itself: it depends on the one platform package npm installs for your OS and CPU (`@ghostrun/linux-x64`, `linux-arm64`, `darwin-x64`, `darwin-arm64`, `windows-x64`), and its `grun` command is a small Node launcher that replaces itself with the native binary (Node >= 22.15 on Linux and macOS; older Node and Windows run it as a child).

### Installed globally: in place of `pnpm run`

Without npm, the native binaries alone:

```bash
# Linux, macOS
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/wighawag/ghostrun/releases/latest/download/ghostrun-installer.sh | sh
```

```powershell
# Windows
powershell -ExecutionPolicy Bypass -c "irm https://github.com/wighawag/ghostrun/releases/latest/download/ghostrun-installer.ps1 | iex"
```

The installers put `grun` and `ghostrun` in `$XDG_BIN_HOME`, or `$XDG_DATA_HOME/../bin`, or `~/.local/bin` (on Windows: `%USERPROFILE%\.local\bin`), and add that folder to your PATH if needed (`GHOSTRUN_NO_MODIFY_PATH=1` to leave it alone). For a specific version, replace `latest/download` with `download/v<version>`. To update, run the installer again. The archives are also on the [GitHub releases](https://github.com/wighawag/ghostrun/releases). Or:

```sh
cargo install ghostrun      # builds the binaries from source (crates.io)
npm i -g ghostrun           # the npm package, its Node launcher replacing itself with the binary
```

A global `grun` replaces `pnpm run` in any project, without the pnpm process that `pnpm run` keeps alive for as long as the script runs:

- `grun start` starts a dev stack with nothing of pnpm left under your terminal. With the zellij layout below, no pnpm process is left in the whole stack, unless a script itself starts one.
- grun has no commands of its own, so every name is a script (or a binary): `grun deploy`, `grun install`, `grun test`, `grun publish` run the scripts of those names, where `pnpm deploy` (or `install`, `publish`, ...) would run pnpm's own command and you have to remember `pnpm run deploy`.

The global copy is for what you type. A project's scripts and layouts still use the project's own pinned `ghostrun` (its `node_modules/.bin`, first in the PATH grun gives a script, as pnpm does), so everyone runs the same version.

## Usage

```
grun [-C <dir> | --dir <dir> | --filter <path>] <script | binary> [args...]
```

- The package is the one in the current directory (no search upward, as pnpm), or in `<dir>`.
- Options come before the script name. Everything after it, `--` included, is appended to the script line, quoted the way pnpm quotes it.
- No script of that name: grun runs the binary of that name from `node_modules/.bin` (the package's, then each enclosing `node_modules` level's, then the workspace root's), as `pnpm <name>` does, with the script environment (minus `npm_lifecycle_*`, plus `PNPM_PACKAGE_NAME`), the arguments passed as they are and no shell: grun becomes the binary. A script always wins over a binary. Unlike pnpm, only those `.bin` directories are searched, not the whole PATH, so `grun test` without a `test` script never runs the system's `test`.
- `pre<script>` and `post<script>` run as with pnpm (not around a binary). With a post script, ghostrun stays as a small parent while the main command runs (relaying SIGINT, SIGTERM, SIGHUP, SIGQUIT), then becomes the post script.
- Exit status: the command's own. ghostrun's own failures: 1 when there is no `package.json` or no such script or binary (pnpm's status), 2 for a usage error or a refused setting, 127 when the shell cannot be started.
- Windows: the script runs through `%ComSpec% /d /s /c` as with pnpm, and ghostrun waits for it (Windows has no `exec`).

### What it does not do

ghostrun runs one script (or binary) of one package. It does not install, check that dependencies are up to date (`verify-deps-before-run`), run scripts recursively or in several packages (`-r`, name or dependency `--filter` selectors), run programs from outside `node_modules/.bin` (`pnpm exec` style), or print a banner. `npm_execpath` and `npm_config_user_agent` are passed through when inherited and otherwise left unset, since ghostrun is not a package manager.

pnpm's settings for running scripts are read where the project's pnpm reads them (its `packageManager` version: pnpm 10 reads `.npmrc` files and `npm_config_*`, pnpm 11 `pnpm-workspace.yaml`, `pnpm_config_*` and its global `config.yaml`): `script-shell`, `node-options` and `enable-pre-post-scripts` are honoured, `unsafe-perm` does nothing (as for `pnpm run`), and `shell-emulator` is refused, since it would interpret the script inside a Node process. Under pnpm 11 an `.npmrc` setting is ignored, as pnpm 11 ignores it, with a note on stderr.

The full behaviour, measured against pnpm 10 and 11, is in [spec/ghostrun.md](spec/ghostrun.md).

## In a zellij layout

```kdl
pane name="local node" command="grun" {
	args "contracts:node:local"
}
```

instead of `command="pnpm"`, with the root script written `grun --filter ./contracts node:local`: the pane is left running only the node itself.

## Development

```sh
cargo test                              # unit tests
cargo build --release
node --test acceptance/*.test.mjs       # grun against pnpm (PNPM10_CMD=... to add pnpm 10)
bash scripts/test-npm-packages.sh       # the npm packaging, Linux x64
```

The acceptance suite runs every fixture script through `pnpm run` and through `grun` and compares the argv, cwd, environment, exit status, signals and process tree.

## Release

Releases are built by [cargo-dist](https://github.com/axodotdev/cargo-dist) from a `v<version>` tag (`.github/workflows/release.yml`), and `publish-npm.yml` publishes the platform packages, then `ghostrun`, with npm trusted publishing (no token). One-time setup: `bash scripts/npm-bootstrap.sh` (after `npm login`) creates the `@ghostrun/*` names (the unscoped `ghostrun` name already exists: a trusted publisher can only be added to an existing package), then each of the six packages gets a trusted publisher on npmjs.com (GitHub Actions, `wighawag/ghostrun`, workflow `release.yml`).

## License

[AGPL-3.0-only](LICENSE)
