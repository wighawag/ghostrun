# ghostrun

Run a `package.json` script the way `pnpm run` does, then become the command: no package manager process stays alive.

```sh
grun dev                    # like `pnpm run dev`
grun -C contracts node:local --port 8546
grun --filter ./web dev     # pnpm's spelling, path selectors only
grun                        # list the scripts
```

`grun` and `ghostrun` are the same command (`ghostrun` is there for shells where `grun` is ANTLR's alias).

## Why

`pnpm run` keeps a Node process (about 145 MB RSS) alive for as long as the script runs, and a root script such as `pnpm run --filter ./contracts node:local` keeps two. A development stack with a dozen long-running panes ends up with dozens of idle pnpm processes: 34 of them, about 4.4 GB RSS, in one measured stack.

ghostrun sets up what pnpm would (the PATH with `node_modules/.bin`, the `npm_package_*` and `npm_lifecycle_*` variables, `INIT_CWD`, pre and post scripts), then replaces itself (`execve`) with `sh -c "<script> <args>"`, having written `exec` before the line's last command when the line is a plain command or a `&&` chain of them (`a && b` runs as `a && exec b`), so that even a shell that would not do it on its own (Debian's dash) replaces itself with it. What is left running is the tool itself, under the pid ghostrun started with: signals reach it directly and its exit status (or death by signal) is the caller's.

A script line that only calls another script through pnpm (`pnpm --filter ./contracts node:local`, `pnpm -C web dev`, `pnpm run build`) is resolved by ghostrun itself, so a root script delegating to a package does not start pnpm either. Anything else in a script (`&&`, quotes, other pnpm options, `pnpm exec`, ...) runs through `sh` exactly as with pnpm.

## Install

```sh
pnpm add -D ghostrun        # or npm, yarn: the grun and ghostrun commands
```

The npm package carries no binary itself: it depends on the one platform package npm installs for your OS and CPU (`@ghostrun/linux-x64`, `linux-arm64`, `darwin-x64`, `darwin-arm64`, `windows-x64`), and its `grun` command is a small Node launcher that replaces itself with the native binary (Node >= 22.15 on Linux and macOS; older Node and Windows run it as a child). Standalone installers (`ghostrun-installer.sh`, `ghostrun-installer.ps1`) are attached to each GitHub release, or build it with `cargo install --path .`.

### Installed globally: in place of `pnpm run`

```sh
npm i -g ghostrun           # or the standalone installer, or cargo install
```

A global `grun` replaces `pnpm run` in any project, without the pnpm process that `pnpm run` keeps alive for as long as the script runs:

- `grun start` starts a dev stack with nothing of pnpm left under your terminal. With the zellij layout below, no pnpm process is left in the whole stack, unless a script itself starts one.
- grun has no commands of its own, so every name is a script: `grun deploy`, `grun install`, `grun test`, `grun publish` run the scripts of those names, where `pnpm deploy` (or `install`, `publish`, ...) would run pnpm's own command and you have to remember `pnpm run deploy`.

The global copy is for what you type. A project's scripts and layouts still use the project's own pinned `ghostrun` (its `node_modules/.bin`, first in the PATH grun gives a script, as pnpm does), so everyone runs the same version.

## Usage

```
grun [-C <dir> | --dir <dir> | --filter <path>] <script> [args...]
```

- The package is the one in the current directory (no search upward, as pnpm), or in `<dir>`.
- Options come before the script name. Everything after it, `--` included, is appended to the script line, quoted the way pnpm quotes it.
- `pre<script>` and `post<script>` run as with pnpm. With a post script, ghostrun stays as a small parent while the main command runs (relaying SIGINT, SIGTERM, SIGHUP, SIGQUIT), then becomes the post script.
- Exit status: the command's own. ghostrun's own failures: 1 when there is no `package.json` or no such script (pnpm's status), 2 for a usage error or a refused setting, 127 when the shell cannot be started.
- Windows: the script runs through `%ComSpec% /d /s /c` as with pnpm, and ghostrun waits for it (Windows has no `exec`).

### What it does not do

ghostrun runs one script of one package. It does not install, check that dependencies are up to date (`verify-deps-before-run`), run scripts recursively or in several packages (`-r`, name or dependency `--filter` selectors), fall back to a binary when no script has the name, or print a banner. `npm_execpath` and `npm_config_user_agent` are passed through when inherited and otherwise left unset, since ghostrun is not a package manager.

If the package's or the workspace's `.npmrc` sets `script-shell`, `shell-emulator`, `enable-pre-post-scripts`, `node-options` or `unsafe-perm` (or `pnpm-workspace.yaml` their camelCase forms), ghostrun refuses to run rather than silently behave differently from pnpm.

The full behaviour, measured against pnpm 10 and 11, is in [spec/ghostrun.md](spec/ghostrun.md).

## In a zellij layout

```kdl
pane name="local node" command="grun" {
	args "contracts:node:local"
}
```

instead of `command="pnpm"`: the root script `pnpm run --filter ./contracts node:local` is resolved by ghostrun, and the pane is left running only the node itself.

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
