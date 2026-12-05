# Changelog

## 0.2.0 (unreleased)

Bin fallback (spec D10): when the package has no script of that name, `grun <name>` runs the binary `<name>` from `node_modules/.bin` (the package's, enclosing levels', the workspace root's), as `pnpm <name>` does, and becomes it (`execve`, no shell, arguments verbatim), with the script environment minus `npm_lifecycle_*` plus `PNPM_PACKAGE_NAME`. Unlike pnpm, the whole PATH is not searched. A script line that is exactly `pnpm <binary> [plain args]` is resolved the same way, without starting pnpm. The missing-name message is now "no script or binary".

## 0.1.0 (2026-12-03)

First version: `grun` / `ghostrun` run a `package.json` script as `pnpm run` does (PATH, `npm_*` variables, `INIT_CWD`, pre/post scripts, pnpm's argument quoting, `sh -c`), resolve plain nested `pnpm` calls themselves, and replace themselves with the command. Writes `exec` before the last command of a plain line or `&&` chain, so even a shell that does not exec on its own (Debian's dash) is replaced. Measured against pnpm 10.28.1, 11.25.0 and 11.29.0 (spec/ghostrun.md).
