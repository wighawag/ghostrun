# ghostrun: specification

ghostrun runs a `package.json` script the way `pnpm run` does, then replaces itself with the command (`execve`), so no package-manager process stays alive. One binary, two command names: `grun` and `ghostrun` (the second for shells where `grun` is ANTLR's alias).

Status: implemented in 0.1.0; the bin fallback (D10) in 0.2.0; the nested pnpm elision (D7, D10.9) removed in 0.3.0 (D11): a project calls `grun` in its scripts; pnpm's run settings honoured where pnpm reads them (D12, replacing D8's refusals) after 0.3.0. Section 2 is measured; section 3 is the behaviour ghostrun implements; section 4 records the human's decisions.

## 1. Why

A zellij pane of the template tree's dev stack runs `pnpm contracts:node:local`, whose script is `pnpm run --filter ./contracts node:local`: two pnpm processes (about 145 MB RSS each, measured below) stay alive for the life of the pane, idle. jolly-roger's stack has 34 pnpm processes, about 4.4 GB RSS / 2.5 GB PSS (jolly-roger `docs/plans/local-dev.md`, LD16 "Idle memory"). ldenv 0.8 already execs into its command; ghostrun removes the pnpm layers in front of it: the pane runs `grun contracts:node:local` and the root script is written `grun --filter ./contracts node:local` (D11).

Measured with ghostrun 0.1.0 (2026-12-03) on one jolly-roger checkout (`main` 5ba94150, a throwaway worktree with its own localup port block 36213 to 36216, removed after), each pane's root script started on its own in a new session, idle after 25 to 30 s, RSS and PSS summed over the session from `/proc/<pid>/smaps_rollup`:

| Pane (root script) | with `pnpm` | with `grun` |
| --- | --- | --- |
| `contracts:node:local` (hardhat node through ldenv) | 5 processes, 849 MB RSS / 581 MB PSS | 1 process (hardhat, in grun's pid), 295 / 239 |
| `web:check:watch` (svelte-check) | 5 processes, 1882 / 1602 | 1 process, 1271 / 1203 |
| `contracts:compile:watch` (as-soon) | 6 processes, 636 / 375 | 2 (as-soon and a zombie `sh` of its own), 88 / 38 |

(Measured with 0.1.0, which still resolved the root script's `pnpm run --filter` itself (D7, removed in 0.3.0); with the root script written as a `grun` call the result is the same: grun, `sh`, grun and the command share one pid.) The pnpm layers are 4 processes per pane, not 2: the checkout pins `packageManager: pnpm@10.28.1`, so each `pnpm` (11.25.0 here) starts a pnpm 10.28.1 child and waits for it. About 550 to 610 MB RSS / 340 to 400 MB PSS per pane, which over the stack's 8 panes matches the 4.4 GB RSS of LD16. After `kill` of the session, nothing was left in either case.

## 2. What pnpm and npm do (measured 2026-12-03)

Versions: pnpm 10.28.1, pnpm 11.25.0 (and 11.29.0 where noted, found by CI after the first push), npm 11.17.0, Node 24.19.0, Linux x64 (NixOS, `/bin/sh` is bash 5.3). Fixture: a workspace (`pnpm-workspace.yaml`, root `ws-root`) with `packages/a` (`@x/a`), a script that dumps its argv, cwd and full environment, diffed against the same dump run without a package manager. pnpm's code was read in pnpm 11.25.0's `dist/pnpm.mjs` (`@pnpm/npm-lifecycle` 1100.1.0, `shlex` 3.0.0) to confirm each rule.

### 2.1 Which package, which script

- `pnpm run <script>` uses the `package.json` in the current directory; it does NOT search parent directories (pnpm 11: `ERR_PNPM_NO_IMPORTER_MANIFEST_FOUND`). `-C <dir>` / `--dir <dir>` and `--filter <path>` select another package; the script's cwd is that package's directory. `-C` is relative to the cwd. `--filter ./x` is relative to the cwd in pnpm 10.28.1 and 11.25.0, and to the workspace root in 11.29.0 (from `packages/`, `--filter ./a` runs `packages/a` in the first two, nothing in the third).
- `--filter ./x` selects exactly the workspace project in `x` (pnpm 10 and 11): not the projects under it (a workspace project at `packages/a/sub` is not run by `--filter ./packages/a`), and nothing at all, status 0 ("No projects matched"), when `x` is not a project (`--filter ./packages`). `--filter .` from the root selects the root project only.
- A missing script: exit status 1 (`ERR_PNPM_NO_SCRIPT`), all three.
- `start` without a `start` script runs `node server.js` when `server.js` exists in pnpm's own cwd (pnpm).
- A stage whose text is exactly `npx only-allow pnpm` is skipped, whatever its name (pnpm 11 `runLifecycleHook`: `if (m.scripts[stage] === "npx only-allow pnpm" || !m.scripts[stage]) return false`).

### 2.2 Arguments

- Everything after the script name is appended to the script line, each argument quoted by `shlex.quote` and joined by spaces: unchanged if it matches `^[A-Za-z0-9_@%+=:,./-]+$`, `''` if empty, otherwise single-quoted with each run of `'` written as `'"'''"'` style (`'it'"'"'s'`), then a leading or trailing `''` removed. Measured: `'a b' '$HOME' 'it'"'"'s' '' '*' 'a"b' 'x<newline>y' --flag=1 -x 'é' '\' '!' '#c' '~' a=b`, and the command received exactly the original strings.
- `--` is passed through as an argument (pnpm 10 and 11: `pnpm run dump -- x` gives argv `["--","x"]`). npm strips it, and npm also swallows unknown `--flag=` arguments as its own config (`--flag=1` arrived as `1`, `-x` vanished).
- On Windows pnpm quotes each argument with `JSON.stringify` instead (read, not measured).

### 2.3 The shell

- The line runs as `sh -c <line>` on Unix, `sh` looked up in PATH (pnpm `@pnpm/npm-lifecycle`: `sh`, `-c`; `script-shell` overrides it; `shell-emulator` uses `@yarnpkg/shell` instead). On Windows: `%ComSpec%` or `cmd`, flags `/d /s /c`, verbatim arguments.
- The shell itself often execs the last command: measured with bash 5.3 and dash 0.5.13.3, `sh -c` leaves only the command for `cmd`, `a && cmd`, `VAR=x cmd`, `cd d && cmd`; the shell stays as a parent for `cmd || x` and `cmd; x`. So under pnpm the tree of `pnpm a:sleep` (root script `pnpm --filter ./packages/a sleep`, inner `sleep 300`) is `node pnpm` (146 MB RSS), `node pnpm` (143 MB), `sleep`: no `sh` in it.
- Not every `sh` does: Debian's and Ubuntu's dash keep running as the parent of even a plain command (GitHub's ubuntu runner, ImageOS ubuntu26: the command's pid was the shell's plus one). macOS's `/bin/sh` (bash 3.2) execs a single simple command.
- pnpm 11.29.0 runs `sh -c "trap '...' INT; <line>"`: an INT trap that re-raises SIGINT when the script ends with status 130, so pnpm's parent sees a death by SIGINT. With the trap set the shell never execs, so under 11.29 an `sh` always stays between pnpm and the command.

### 2.4 The environment

Set by pnpm 10 and 11 (and npm, except where noted), for the script `dump` of `@x/a`:

| Variable | Value |
| --- | --- |
| `PATH` | `<pkg>/node_modules/.bin`, pnpm's `dist/node-gyp-bin`, `<workspace root>/node_modules/.bin` (only in a workspace, only the root: not `packages/node_modules/.bin`), then the original PATH (pnpm 11.29.0: without the original entries it has just added, so nested runs do not repeat them; earlier versions repeat them). A package inside `node_modules` adds the `.bin` of each enclosing `node_modules` level. npm instead adds every ancestor's `node_modules/.bin` up to `/`, then its own `node-gyp-bin`. |
| `npm_package_name`, `npm_package_version` | from `package.json` |
| `npm_package_config_*`, `npm_package_engines_*`, `npm_package_bin_*` | flattened from those objects (nested keys joined by `_`, every non-alphanumeric character of the key made `_`); every other field (description, dependencies, repository, ...) is NOT exported, in pnpm and npm alike. A value containing a newline is JSON-encoded; booleans and numbers become strings. |
| `npm_package_json` | absolute path of the package's `package.json` |
| `npm_lifecycle_event` | the script name |
| `npm_lifecycle_script` | the script line with the appended arguments (pnpm; npm: without them) |
| `npm_command` | `run-script` |
| `INIT_CWD` | the directory pnpm was started in (always overwritten: an inherited `INIT_CWD=/foo` is replaced). With `--filter ./packages/a` or `-C packages/a` from the root it is the root. In a nested `pnpm` call inside a script it is that inner pnpm's cwd. |
| `PNPM_SCRIPT_SRC_DIR` | the package directory (pnpm only) |
| `NODE`, `npm_node_execpath` | an inherited `NODE`, else the Node running pnpm |
| `npm_execpath` | pnpm's own entry (pnpm 10: `.../pnpm/bin/pnpm.cjs`; pnpm 11 from nix: `/run/current-system/sw/bin/pnpm`) |
| `npm_config_user_agent` | `pnpm/11.25.0 npm/? node/v24.19.0 linux x64` |
| `npm_config_node_gyp` | pnpm's bundled node-gyp |
| `pnpm_config_verify_deps_before_run` | `false` (so nested pnpm calls skip the dependency check) |
| other `npm_config_*` | pnpm 10 exports some of its resolved config (`registry`, `prefix`, `globalconfig`, `frozen_lockfile`, `_jsr_registry`, `reporter` with `--silent`, ...); pnpm 11 does not. npm exports many more. |

Removed from the inherited environment by pnpm before setting the above: every `npm_package_*`, and `npm_config_*` / `pnpm_config_*` whose name continues with `/`, `@`, `_` or contains `:_`. `NODE_OPTIONS` comes from the `node-options` setting (2.8). `pnpm run` never sets `TMPDIR`: the `node_modules/.tmp` rule of `@pnpm/npm-lifecycle` applies only when `unsafe-perm` is off, and `pnpm run` passes `unsafePerm: true` (2.8).

Who reads these, in wighawag's repos (grep of the repos under `~/dev/github/wighawag`, excluding `node_modules`, `dist`, `.git`, build output): `$npm_package_name` in 285 `package.json` script lines (the zellij session name: `zellij-launcher a $npm_package_name`, `zellij kill-session $npm_package_name`, `expand-vars ...`); `npm_config_user_agent` and `npm_execpath` in `incur` (package-manager detection); nothing in ldenv, localup or purgatory. Well-known readers elsewhere: `npm-run-all` / `run-p` re-run scripts through `npm_execpath`; `only-allow` and `which-pm-runs` read `npm_config_user_agent`.

### 2.5 pre and post scripts

Both pnpm 10 and 11 run `pre<script>` and `post<script>` by default (`enable-pre-post-scripts`), unless the main script's text contains the string `pre<script>` (respectively `post<script>`). pnpm 10 prints a banner `> @x/a@0.1.0 dump /path` then `> <line>` before each; pnpm 11 prints `$ <line>` dimmed on stderr.

### 2.6 Exit status and signals

- A script exiting 3 makes pnpm exit 3 (all three).
- A command killed by a signal: pnpm's status is 128+n (`wait` in bash saw 137 for SIGKILL).
- SIGTERM or SIGINT sent to pnpm alone: pnpm relays it to the command and exits with the command's status. SIGHUP sent to pnpm alone kills pnpm (129) and leaves the command running, orphaned (pnpm and npm). pnpm 11 also kills its tracked child process trees when it is itself terminated.

### 2.7 `pnpm <name>`: the implicit exec (measured 2026-12-05)

pnpm 10.28.1, 11.25.0, 11.29.0. Fixture: shell binaries in `packages/a/node_modules/.bin` (`abin`, `both`, `test`, `list`, `install`, `bin`, `zz`) and in the root `node_modules/.bin` (`abin`, `rootbin`).

- `pnpm <name>` without `run`, when the package has no script `<name>` and `<name>` is not a pnpm command, runs `<name>` as `pnpm exec` would. `pnpm run <name>` never does: status 1, `ERR_PNPM_NO_SCRIPT`.
- A script wins over a binary of the same name (`pnpm both` ran the script). A pnpm command wins over a binary (`pnpm list`, `pnpm bin`, `pnpm install` ran pnpm's own). `pnpm test` without a `test` script runs a `test` binary.
- The lookup is the whole PATH, not only the `.bin` dirs: `pnpm uname -s` printed `Linux`, and at the root (no `test` script, no `test` binary in a `.bin`) `pnpm test` silently ran coreutils `test` and exited 1.
- PATH: `./node_modules/.bin` (relative), `<workspace root>/node_modules/.bin`, then the inherited PATH: in `packages/a` `abin` is the package's, at the root the root's.
- No shell: the command is pnpm's direct child, its arguments passed verbatim (`'a b' '$HOME' "it's" '' '*'` arrived unchanged). No `pre<name>` / `post<name>`.
- Environment: the inherited one plus that PATH, `PNPM_PACKAGE_NAME` (the package name; `pnpm run` does not set it), `npm_command=run-script` (`exec` for an explicit `pnpm exec`), `npm_config_user_agent`, `pnpm_config_verify_deps_before_run=false` (pnpm 10 also `npm_config_verify_deps_before_run`); pnpm 11.29 adds `INIT_CWD` (its cwd), `NODE`, `npm_node_execpath`, `npm_execpath`. No `npm_package_*`, `npm_package_json`, `npm_lifecycle_*` or `PNPM_SCRIPT_SRC_DIR`.
- Neither a script nor a command: status 254 (pnpm 10), 1 (pnpm 11), `ERR_PNPM_RECURSIVE_EXEC_FIRST_FAIL Command "x" not found`.
- Selectors: `pnpm --dir=packages/a abin` works; `pnpm -C packages/a abin` and `pnpm --dir packages/a abin` fail in all three (`Command "packages/a" not found`: the directory is taken for the command); `pnpm --filter ./packages/a abin` fails in 10.28.1 and 11.25.0 (`ERR_PNPM_RECURSIVE_RUN_NO_SCRIPT`) and runs the binary in 11.29.0.
- In a script (`"callbin": "pnpm abin inner q"`), the binary gets the outer script's environment unchanged (its `npm_package_*`, `npm_lifecycle_event=callbin`, `npm_lifecycle_script`, `INIT_CWD`) with `./node_modules/.bin` and the root `.bin` put in front of its PATH and `PNPM_PACKAGE_NAME` set (pnpm 11.29 also sets `INIT_CWD` to its cwd); the line's pnpm stays alive as its parent. A line such as `expand-vars pnpm hardhat ...` or `FOO=1 pnpm hardhat` starts pnpm from another program or with an assignment, which ghostrun cannot see into: only removing `pnpm` from the line removes that process (the script PATH already has the `.bin` dirs, so `expand-vars hardhat ...` works the same under pnpm).

### 2.8 Settings that change the above (measured 2026-12-05)

pnpm 10.28.1 and 11.29.0, each setting put in one place at a time, `HOME` and `XDG_CONFIG_HOME` pointed at a scratch directory; the bundles read to confirm (`@pnpm/npm-lifecycle`'s `selectShell`, `runCmd`, the `run` command's lifecycle options).

- `script-shell`: each stage runs as `<value> -c <line>` instead of `sh -c <line>` (pre, main and post; the appended arguments included). The value is spawned as Node's `spawn` does (a name through the script PATH). pnpm 11.29's INT trap preamble (2.3) is only added when the shell's basename is a Bourne shell (`sh dash bash ash zsh ksh mksh`). Windows: a `cmd` / `cmd.exe` value keeps `/d /s /c` and verbatim arguments, any other value gets `-c`.
- `shell-emulator=true`, without `script-shell` (pnpm ignores it when `script-shell` is set): the line is interpreted by `@yarnpkg/shell` inside pnpm's own Node process (`BASH_VERSION` unset). In YAML only a boolean `true` counts (`shellEmulator === true`).
- `enable-pre-post-scripts=false`: no `pre<name>` / `post<name>`. In YAML only a boolean `false` counts (a quoted `"false"` still runs them).
- `node-options=X`: `NODE_OPTIONS=X` for every stage, replacing an inherited `NODE_OPTIONS` (an inherited `--no-warnings` was gone); `pnpm <bin>` / `pnpm exec` set it too.
- `unsafe-perm`: nothing. `pnpm run` (and `pnpm <name>`, `exec`, `-r`) passes `unsafePerm: true` to the lifecycle runner whatever the config ("when running scripts explicitly, assume that they're trusted"); the setting only matters for dependencies' install scripts. Measured with `unsafe-perm=false` as a normal user and `true` as uid 0 (`unshare -r`), in every place below: no `TMPDIR`, no `node_modules/.tmp`. pnpm 10 exports it as `npm_config_unsafe_perm` with the rest of its config dump (3.3: not copied).
- `scripts-prepend-node-path`, `verify-deps-before-run`: not read by ghostrun (3.6).

Where they are read (YES: the setting changed `pnpm run` in `packages/a`):

| Place | pnpm 10.28.1 | pnpm 11.29.0 |
| --- | --- | --- |
| `.npmrc` of the directory pnpm runs in (the cwd, or `-C`) | YES | no |
| the package's `.npmrc` with `--filter ./packages/a` from the root | no | no |
| the workspace root's `.npmrc` | YES | no |
| `~/.npmrc` | YES | no |
| `<config dir>/rc` | YES | no |
| `<config dir>/config.yaml` (camelCase) | no | YES, except `enablePrePostScripts` |
| the root's `pnpm-workspace.yaml` (camelCase) | YES | YES |
| a `pnpm-workspace.yaml` that is not the root's | no | no |
| `npm_config_<snake>` (the prefix in any case) | YES | no |
| `pnpm_config_<snake>` (the prefix in any case) | no | YES |
| `--config.<kebab>=<v>` | YES | YES |

`<config dir>` is pnpm's `getConfigDir`: `$XDG_CONFIG_HOME/pnpm`, else `~/Library/Preferences/pnpm` (macOS), `%LOCALAPPDATA%/pnpm/config` (Windows), `~/.config/pnpm`. pnpm 11 ignores these keys in every `.npmrc` silently. Precedence, measured with `node-options` set everywhere at once: pnpm 10: CLI, `pnpm-workspace.yaml`, `npm_config_`, the package's `.npmrc`, the root's `.npmrc`, `~/.npmrc`, the global `rc`; pnpm 11: CLI, `pnpm_config_`, `pnpm-workspace.yaml`, the global `config.yaml`.

Which column applies is the root `package.json`'s `packageManager`: with `"packageManager": "pnpm@10.28.1"` the pnpm 11.29 binary switched to 10.28.1 (pnpm 10's banner) and honoured an `.npmrc` `enable-pre-post-scripts=false`.

Who sets them, in the repos under `~/dev/github/wighawag` (depth 4, 119 `.npmrc` and `pnpm-workspace.yaml` files): bleeps' root `.npmrc` (`unsafe-perm = true`), nothing else; nothing in the user-level configs or the environment.

## 3. What ghostrun does

Marked [D<n>] where it depends on decision n of section 4.

### 3.1 Command line [D2]

```
grun [-C <dir> | --dir <dir> | --filter <path>] <script | binary> [args...]
grun [-C <dir>]            # lists the package's scripts
grun --help | --version
```

Options come before the script name; everything after the script name is an argument of the script, `--` included (as pnpm). `ghostrun` is the same binary.

### 3.2 Resolution [D10]

1. The package directory: `-C` / `--dir` / `--filter` resolved against the cwd, else the cwd. Its `package.json` must exist; no search upward.
2. The workspace root: the nearest directory at or above the package directory holding `pnpm-workspace.yaml`.
3. The script: `scripts[<name>]`; `start` falls back to `node server.js` when `server.js` exists.
4. Else the binary `<name>` (D10): the first executable file `<name>` (Windows: `<name>.cmd`, then `<name>.exe`) in the bin dirs of the script PATH, in their order (`<pkg>/node_modules/.bin`, each enclosing `node_modules` level's `.bin`, `<workspace root>/node_modules/.bin`); `<name>` must be a plain name (no `/` or `\`). grun has no commands, so a pnpm command name (`list`, `install`) is a binary like any other.
5. Neither: exit status 1 with a message listing the scripts.

### 3.3 The environment (copied from pnpm)

Starting from the inherited environment: remove every `npm_package_*` (and the `npm_config_` / `pnpm_config_` names pnpm removes), then set `PATH` (`<pkg>/node_modules/.bin`, then for a package inside `node_modules` each enclosing level's `.bin`, then `<workspace root>/node_modules/.bin` when a workspace root exists, then the original PATH), the `npm_package_*` set of 2.4 with pnpm's flattening rules, `npm_package_json`, `npm_lifecycle_event`, `npm_lifecycle_script`, `npm_command=run-script`, `INIT_CWD` (the cwd ghostrun was started in), `PNPM_SCRIPT_SRC_DIR`, `pnpm_config_verify_deps_before_run=false`, and `NODE` / `npm_node_execpath` (an inherited `NODE`, else `node` looked up in the new PATH, else unset).

A binary (D10.3) gets the same environment without `npm_lifecycle_event` / `npm_lifecycle_script` (no script runs; inherited ones are kept, as pnpm keeps them), plus `PNPM_PACKAGE_NAME` (the package name, as pnpm's exec sets it): a superset of what `pnpm <name>` gives it.

With `node-options` set (D12), `NODE_OPTIONS` is its value, for scripts and binaries.

Deliberately NOT copied: pnpm's `node-gyp-bin` PATH entry and `npm_config_node_gyp` (pnpm internals: ghostrun does not install packages); pnpm 10's `npm_config_*` dump of its own config (pnpm 11 dropped it too); npm's every-ancestor PATH. `npm_execpath` and `npm_config_user_agent`: [D6].

### 3.4 Execution [D4] [D3] [D5] [D10] [D11] [D12]

0. The settings (D12): read as the pnpm named by the root's `packageManager` reads them (2.8). `shell-emulator=true` without `script-shell` is refused (status 2, naming the file or variable); `unsafe-perm` is ignored; an `.npmrc` setting under pnpm 11 rules is ignored with a note on stderr.
1. The stages: `pre<name>`, `<name>`, `post<name>` (2.5 rule; only `<name>` with `enable-pre-post-scripts=false`), each with its own `npm_lifecycle_event` / `npm_lifecycle_script`; only the main stage gets the arguments. A script whose text is exactly `npx only-allow pnpm` is skipped.
2. No script line is rewritten into anything but itself (D11): a nested `pnpm` call in a line runs real pnpm through `sh`, as under pnpm. A line calling `grun` (`grun --filter ./contracts node:local`) keeps no process of its own: grun execs `sh`, which execs the inner grun (step 4), which execs the command.
3. Every stage but the last runs as a child `sh -c <line>` in its package directory; a failing stage ends ghostrun with its status (or the same signal). While a child runs, SIGINT, SIGTERM, SIGHUP and SIGQUIT are relayed to it (Windows: Ctrl+C is ignored by ghostrun and left to the console).
4. On Unix every stage's line is first given an explicit `exec` before its last command when that is safe (`src/shell.rs`): a simple command (`cmd args` becomes `exec cmd args`) or a chain of simple commands joined by `&&` (`a && b` becomes `a && exec b`), whose last command names a program (not a builtin, a reserved word or a `VAR=x` assignment), with no other operator, redirection, subshell, command substitution or comment outside quotes. It means the same to every POSIX shell and makes the shells that do not exec on their own (Debian's dash) do it. Anything else is left to the shell as written.
5. A binary (D10) is one stage, without pre or post stages: `chdir` to the package directory, then `execve(<its absolute path>, [<name>, args...], env)`, no shell, the arguments verbatim. Windows: `%ComSpec% /d /s /c` with the quoted path of the `.cmd` (or `.exe`) and the arguments quoted as for a script, the whole wrapped in the quotes `/s` removes, waited for.
6. The last stage is `execve(sh, ["sh", "-c", line], env)` (Unix) with `sh` found in the stage's PATH, after `chdir` to its package directory. With `script-shell` (D12) the shell is that value (a name found in the stage's PATH, a path relative to the package directory), its `argv[0]` the value, and the explicit `exec` of step 4 is written only for a Bourne shell (2.8's list); Windows: a `cmd` value as `%ComSpec%`, any other `<shell> -c <line>`. ghostrun is gone; the shell execs the last command in the common forms (2.3); what stays is exactly what `sh -c` keeps, never a package manager. Windows: spawned and waited for, its status passed on.

### 3.5 Exit status

ghostrun's own failures: 2 for a usage error or a refused setting (D12), 1 for a missing `package.json` or script (pnpm's status), 127 when the shell cannot be executed. After the exec the status is the command's own, including death by signal (better than pnpm's 128+n, which a parent cannot tell from an exit).

### 3.6 Not done

No dependency check before running (`verify-deps-before-run`), no recursive or multi-package runs (`-r`, `--filter` patterns that select several packages or by name), no `pnpm exec` of a program outside the `node_modules/.bin` dirs, no banner, no `.hooks/` directory.

### 3.7 Deliberate differences from pnpm

- pnpm 11.29.0's INT trap preamble (2.3) is not copied: it would keep the shell alive. After the exec, Ctrl+C reaches the command itself and its death by SIGINT is the caller's to see, which is what the preamble emulates.
- `--filter ./x` on grun's command line is relative to the cwd (pnpm 10, 11.25), like `-C` (pnpm 11.29: relative to the workspace root).
- `--filter <path>` / `-C` to a directory with a `package.json` that the workspace globs do not list runs its script; pnpm's `--filter` would match nothing and exit 0. A directory without `package.json` is status 1 (pnpm `--filter`: nothing run, status 0).
- `start` falls back to `server.js` in the package directory, not in the caller's cwd.
- A signal ignored when ghostrun starts (`nohup`, a background job) stays ignored for every stage, as POSIX `exec` keeps it; pnpm's Node (libuv) resets the dispositions of what it spawns.
- After the exec, death by a signal is the caller's to see; pnpm turns it into status 128+n.
- The bin fallback (D10) looks only in the `node_modules/.bin` dirs, not the whole PATH as `pnpm <name>` does: `grun test` without a `test` script or binary is status 1, not coreutils `test`. grun has no commands, so `grun list` runs a `list` binary where `pnpm list` is pnpm's. `-C`, `--dir` and `--filter ./x` select the package of a binary as of a script (pnpm handles only `--dir=x`, and `--filter` only from 11.29). The bin dirs in PATH are absolute (pnpm's exec: `./node_modules/.bin`). The environment adds the script variables (2.7, 3.3). Neither a script nor a binary: status 1 (pnpm 10: 254).
- Status 127 when the shell cannot be executed (`sh` neither in the stage's PATH nor at `/bin/sh`): not covered by the acceptance suite, which cannot remove `/bin/sh`.

## 4. Open decisions (asked of the human)

Proposed 2026-12-03 by `ghostrun/build`; DECIDED by the human the same day (inbox h_CICgcnDX: "go", all nine as recommended).

- **D1, license**: AGPL-3.0-only. Rejected: MIT like ldenv.
- **D2, command line**: `grun [-C <dir> | --dir <dir> | --filter <path>] <script> [args...]`, options before the script name, everything after it (even `--`) goes to the script; `grun` alone lists the scripts; no banner. Rejected: K7's positional `grun <dir> <script>` (ambiguous with `grun <script> <arg>`).
- **D3, pre/post**: as pnpm (on, skipped when the main line contains `pre<name>` / `post<name>`). Every stage but the last runs as a child, the last is exec'd: with a `post<name>`, ghostrun stays as a small parent while the main command runs (relaying signals), then execs the post script. Rejected: ignoring pre/post, refusing them.
- **D4, execution**: always `sh -c "<script> <quoted args>"`, pnpm's quoting; the shell's own last-command exec does the rest. Rejected: parsing simple lines and exec'ing the tool directly. Amended after the first CI run (Ubuntu's dash does not exec on its own, 2.3): still always through `sh -c`, with an explicit `exec` written before the last command of a simple line or `&&` chain (3.4, step 4); confirmed by the human (inbox h_uu1nq8PS).
- **D5, Windows**: spawn and wait (`%ComSpec% /d /s /c`, pnpm's JSON quoting, Ctrl+C left to the console, the exit status passed on), smoke-tested in CI. Rejected: Unix only.
- **D6, `npm_execpath` and `npm_config_user_agent`**: inherited values kept, otherwise unset. Rejected: pointing them at ghostrun; deriving them from `packageManager`.
- **D7, nested pnpm elision** (a `--filter` form only at the workspace root, see 3.7): a script line that is exactly `pnpm [run] [(--filter|-F) <./path> | (-C|--dir) <path>] [run] <script> [plain args]` (plain shlex-safe tokens only, the selector a path, no other option, the script present in the target package, and without `run` a name that is not a pnpm command) is resolved by ghostrun itself, with the environment the inner pnpm would set (`INIT_CWD` the outer package's directory, the inner PATH in front of the outer one). The panes can then keep the root scripts and only change `pnpm` to `grun`. Anything else runs through `sh` (real pnpm). Rejected: no elision. REVERSED in 0.3.0 by D11.
- **D8, settings**: if the package's or the workspace root's `.npmrc` sets `script-shell`, `shell-emulator`, `enable-pre-post-scripts`, `node-options` or `unsafe-perm`, or the root's `pnpm-workspace.yaml` sets their camelCase forms, ghostrun refuses (status 2) naming the setting and the file. Rejected: honouring them; ignoring them. REPLACED by D12.
- **D9, packaging**: like ldenv: cargo-dist 0.34 (five targets, shell and PowerShell installers), per-platform npm packages `@ghostrun/linux-x64`, `linux-arm64`, `darwin-x64`, `darwin-arm64`, `windows-x64`, and the `ghostrun` package whose `grun` and `ghostrun` commands are a Node launcher that execve's the binary; npm trusted publishing. Name reservations, tags and publishes are the human's, asked each time. Rejected: one npm package carrying every binary.

- **D10, bin fallback** (0.2.0): proposed 2026-12-05 by `ghostrun/bin-fallback` on the human's request (inbox h_bTWw202i, relayed by `relay/local-dev/ld19`: "add bin fallback"), DECIDED by the human the same day (inbox h_ftlkaAp3: "Implicit fallback, all ten as recommended"; asked whether it is worth it for a "pnpm run", given the alternative of an explicit `grun -x <bin>`).
  1. Lookup only in the `node_modules/.bin` dirs grun puts in the script PATH. Rejected: the whole PATH as pnpm (`grun test` would run coreutils `test`, a typo a system command).
  2. Precedence: script, then `start` / `server.js`, then binary; no commands, so `grun list` runs a `list` binary. Rejected: refusing binaries named like pnpm commands.
  3. Environment: the script one without `npm_lifecycle_*`, plus `PNPM_PACKAGE_NAME`. Rejected: lifecycle variables set to the binary's name (a binary is not a script); pnpm's minimal exec environment.
  4. Execution: `execve` of the binary's absolute path, no shell (Windows: the `.cmd` through `%ComSpec%`, waited for). Rejected: `sh -c "exec <bin> <quoted args>"`.
  5. No pre/post for a binary, as pnpm. Rejected: running `pre<name>` / `post<name>` around it.
  6. Absolute bin dirs in PATH, as for scripts. Rejected: pnpm's relative `./node_modules/.bin`.
  7. Neither script nor binary: status 1 (pnpm 11). Rejected: pnpm 10's 254.
  8. `-C`, `--dir`, `--filter ./x` select the package of a binary too. Rejected: refusing a selector with a binary.
  9. Elision of a nested `pnpm <name> [plain args]` (no selector, no `run`) when the binary is in the bin dirs, with the outer environment plus `PNPM_PACKAGE_NAME`. Rejected: no elision; eliding the selector forms (pnpm fails on them or differs by version). REVERSED in 0.3.0 by D11.
  10. `grun` alone still lists the scripts only. Rejected: listing the binaries too.
- **D11, no rewriting of script lines** (0.3.0): DECIDED by the human 2026-12-05 (in `ghostrun/bin-fallback`: "I want to remove that behavior. Project should simply use grun in their scripts"; inbox h_3p5q6eA5: "(a) Remove all rewriting (D7 and D10.9)"). ghostrun no longer recognises nested `pnpm` calls in a script line: every line runs through `sh` as written, so a `pnpm ...` in a script is real pnpm, exactly as under pnpm. A project that wants no pnpm process writes `grun` in its scripts (`grun --filter ./contracts node:local`, `grun -C web dev`, or the binary itself: `hardhat compile`). This removes the parser of pnpm's command line, its list of pnpm command names, and the version-dependent `--filter` reading inside scripts. Rejected: keeping D7 for scripts and removing only D10.9.
- **D12, pnpm's run settings** (replacing D8): proposed 2026-12-05 by `ghostrun/npmrc-analysis` (bleeps' `unsafe-perm = true` made grun refuse every pane), DECIDED by the human the same day (inbox h_Elm7Y_iy: "Steps A and B, all as recommended"). Measured in 2.8.
  1. `unsafe-perm` is not a setting of `pnpm run`: never refused, never read. Rejected: accepting it only when not root, or only the value `true`.
  2. A default value is not a setting: `enable-pre-post-scripts=true`, `shell-emulator=false` are accepted. Rejected: refusing on the key alone.
  3. `enable-pre-post-scripts=false` is honoured: no pre/post stages. Rejected: refusing it.
  4. `node-options` is honoured: `NODE_OPTIONS` replaced, for scripts and binaries. Rejected: refusing it.
  5. `script-shell` is honoured: `<shell> -c <line>`, the explicit `exec` only for a Bourne shell. Rejected: refusing it.
  6. `shell-emulator=true` (without `script-shell`) stays refused: it interprets the line in a Node process that would stay alive. Rejected: running the line through `sh` anyway; embedding a shell interpreter.
  7. The settings are read where the pnpm named by the root's `packageManager` reads them: `pnpm@10` or older: `pnpm-workspace.yaml`, `npm_config_*`, the package's `.npmrc` (even under `--filter`, where pnpm 10 reads only the cwd's), the root's `.npmrc`, `~/.npmrc`, the global `rc`; pnpm 11, later or no `packageManager`: `pnpm_config_*`, `pnpm-workspace.yaml`, the global `config.yaml` (not `enablePrePostScripts`), and an `.npmrc` setting is ignored with a note on stderr. Rejected: the union of both (honours what pnpm 11 ignores); the package and root files only (misses the environment and the user and global configs); refusing `.npmrc` settings when there is no `packageManager`.
  8. Shipped as one change (the human chose both steps of the proposal). Rejected: recs 1 and 2 alone.

## 5. Tests

An out-of-process acceptance suite (Node, `node:test`, `acceptance/`): every comparison case runs the same fixture through `pnpm run` (pnpm 11 via `PNPM_CMD` or PATH, measured green with 11.25.0 and 11.29.0, and pnpm 10 with `PNPM10_CMD`) and through `grun`, and compares argv, cwd, every stage's environment (minus the documented differences of 3.3) and the exit status; the cases with a nested `pnpm` call assert that pnpm really ran under grun (a stage saw `npm_execpath` or `npm_config_user_agent`), the case with a nested `grun` call that it did not. The process cases check that `grun`'s pid becomes the command (directly, through a root script calling `grun` (the fixture's root `node_modules/.bin/grun` is the grun under test), through the npm launcher, and with an `sh` that never execs on its own, as Debian's dash, for a plain line and an `&&` chain), that the shell stays only when the line needs it, that with a post script grun relays SIGINT, SIGTERM, SIGHUP and SIGQUIT and the post stage is exec'd, the signal mask and ignored signals (Linux `/proc/self/status`), and death by signal. The bin fallback (D10) is compared with `pnpm <name>` (grun's environment a superset of pnpm's exec one: every variable pnpm sets has the same value, the others are the script variables, no `npm_lifecycle_*`), a script winning over a binary, and the missing status; the process cases check that grun becomes the binary, and that a nested `pnpm` call stays as pnpm. The settings (D12) are compared with pnpm in each place it reads them (the workspace and package `.npmrc`, `~/.npmrc`, the global `rc` and `config.yaml`, `pnpm-workspace.yaml`, `npm_config_*`, `pnpm_config_*`), each comparator run with `packageManager` set to its own version, and `HOME` / `XDG_CONFIG_HOME` in a scratch directory; pnpm 10's dump of a setting into `npm_config_<setting>` is left out of the comparison (3.3). CLI cases cover listing, usage errors, D6, the D12 refusals, notes and the Bourne-shell `exec`, and for D10 the `node_modules/.bin`-only lookup, command names, path names, non-executable files, selectors and the environment. CI (`.github/workflows/test.yml`): the whole suite on Linux (glibc and the released musl binary) and macOS, the npm packaging on Linux, and a smoke test on Windows (D5).
