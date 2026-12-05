# Changelog

## 0.4.0 (2026-12-05)

pnpm's run settings (spec D12, replacing D8's refusals). `unsafe-perm` is no longer refused: `pnpm run` ignores it (it passes `unsafePerm: true` whatever the config), so bleeps-style `.npmrc` files run. `script-shell`, `node-options` and `enable-pre-post-scripts=false` are honoured instead of refused, read where the pnpm named by `packageManager` reads them: pnpm 10 (`pnpm-workspace.yaml`, `npm_config_*`, the package's and the workspace's `.npmrc`, `~/.npmrc`, the global `rc`) or pnpm 11 and later, or no `packageManager` (`pnpm_config_*`, `pnpm-workspace.yaml`, the global `config.yaml`; an `.npmrc` setting is ignored with a note on stderr). `shell-emulator=true` is still refused; its default `false` and `enable-pre-post-scripts=true` are accepted. With `script-shell`, the explicit `exec` is written only for a Bourne shell.

## 0.3.0 (2026-12-05)

Breaking: script lines are no longer rewritten (spec D11). A nested `pnpm` call in a script (`pnpm --filter ./contracts node:local`, `pnpm run build`, `pnpm hardhat compile`) now runs real pnpm through `sh`, exactly as under pnpm, instead of being resolved by ghostrun (D7 of 0.1.0, D10.9 of 0.2.0). To keep pnpm out of the process tree, write `grun` in the scripts (`grun --filter ./contracts node:local`) and call binaries directly (`hardhat compile`). The bin fallback on grun's command line (`grun hardhat node`) stays.

## 0.2.0 (2026-12-05)

Bin fallback (spec D10): when the package has no script of that name, `grun <name>` runs the binary `<name>` from `node_modules/.bin` (the package's, enclosing levels', the workspace root's), as `pnpm <name>` does, and becomes it (`execve`, no shell, arguments verbatim), with the script environment minus `npm_lifecycle_*` plus `PNPM_PACKAGE_NAME`. Unlike pnpm, the whole PATH is not searched. A script line that is exactly `pnpm <binary> [plain args]` is resolved the same way, without starting pnpm. The missing-name message is now "no script or binary".

## 0.1.0 (2026-12-03)

First version: `grun` / `ghostrun` run a `package.json` script as `pnpm run` does (PATH, `npm_*` variables, `INIT_CWD`, pre/post scripts, pnpm's argument quoting, `sh -c`), resolve plain nested `pnpm` calls themselves, and replace themselves with the command. Writes `exec` before the last command of a plain line or `&&` chain, so even a shell that does not exec on its own (Debian's dash) is replaced. Measured against pnpm 10.28.1, 11.25.0 and 11.29.0 (spec/ghostrun.md).
