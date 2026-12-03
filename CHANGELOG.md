# Changelog

## 0.1.0 (unreleased)

First version: `grun` / `ghostrun` run a `package.json` script as `pnpm run` does (PATH, `npm_*` variables, `INIT_CWD`, pre/post scripts, pnpm's argument quoting, `sh -c`), resolve plain nested `pnpm` calls themselves, and replace themselves with the command. Measured against pnpm 10.28.1 and 11.25.0 (spec/ghostrun.md).
