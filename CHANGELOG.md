# Changelog

## 0.1.0 (2026-12-03)

First version: `grun` / `ghostrun` run a `package.json` script as `pnpm run` does (PATH, `npm_*` variables, `INIT_CWD`, pre/post scripts, pnpm's argument quoting, `sh -c`), resolve plain nested `pnpm` calls themselves, and replace themselves with the command. Writes `exec` before the last command of a plain line or `&&` chain, so even a shell that does not exec on its own (Debian's dash) is replaced. Measured against pnpm 10.28.1, 11.25.0 and 11.29.0 (spec/ghostrun.md).
