#!/usr/bin/env bash
# Check the npm packaging end to end on this machine (Linux x86_64 only): pack
# target/release/{grun,ghostrun} as a cargo-dist archive would, assemble the packages
# with scripts/npm-packages.mjs, install them into a temp project with npm, and check
# that `grun` runs a script's command IN PLACE of Node (the command has the
# launcher's pid: no Node, no ghostrun left).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
if [ "$(uname -s) $(uname -m)" != "Linux x86_64" ]; then
  echo "skipped: only checked on Linux x86_64"
  exit 0
fi
bin="${GHOSTRUN_TARGET_DIR:-$root/target/release}"
for b in grun ghostrun; do
  [ -x "$bin/$b" ] || { echo "no $bin/$b (run: cargo build --release)" >&2; exit 1; }
done

work="$(mktemp -d)"
pid=""
cleanup() {
  [ -n "$pid" ] && kill "$pid" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

version="$("$bin/grun" --version | awk '{print $2}')"
a="$work/artifacts/ghostrun-x86_64-unknown-linux-musl"
mkdir -p "$a"
cp "$bin/grun" "$bin/ghostrun" "$a/"
tar -cJf "$work/artifacts/ghostrun-x86_64-unknown-linux-musl.tar.xz" -C "$work/artifacts" ghostrun-x86_64-unknown-linux-musl

node "$root/scripts/npm-packages.mjs" --version "$version" --artifacts "$work/artifacts" --out "$work/out" --targets x86_64-unknown-linux-musl >/dev/null
for dir in "$work/out"/*; do (cd "$dir" && npm pack --silent --pack-destination "$work" >/dev/null); done

mkdir "$work/project"
cd "$work/project"
npm init -y >/dev/null
# npm pack names the tarball of the scoped @ghostrun/linux-x64 `ghostrun-linux-x64-<version>.tgz`
npm install --silent --no-audit --no-fund "$work/ghostrun-linux-x64-$version.tgz" "$work/ghostrun-$version.tgz"
[ -x node_modules/@ghostrun/linux-x64/bin/grun ] || { echo "@ghostrun/linux-x64 is not installed" >&2; exit 1; }
[ "$(node -p 'require("ghostrun/package.json").optionalDependencies["@ghostrun/linux-x64"]')" = "$version" ] || { echo "ghostrun does not depend on @ghostrun/linux-x64@$version" >&2; exit 1; }

[ "$(./node_modules/.bin/grun --version)" = "ghostrun $version" ] || { echo "unexpected grun --version" >&2; exit 1; }
[ "$(./node_modules/.bin/ghostrun --version)" = "ghostrun $version" ] || { echo "unexpected ghostrun --version" >&2; exit 1; }

node -e 'const p=require("./package.json"); p.scripts={hello:"echo $npm_package_name", nap:"sleep 30"}; require("fs").writeFileSync("package.json", JSON.stringify(p))'
[ "$(./node_modules/.bin/grun hello)" = "project" ] || { echo "grun hello did not print the package name" >&2; exit 1; }

./node_modules/.bin/grun nap &
pid=$!
sleep 1
comm="$(cat "/proc/$pid/comm")"
[ "$comm" = "sleep" ] || { echo "the launcher's pid runs '$comm', not the command" >&2; exit 1; }
children="$( (pgrep -P "$pid" || true) | wc -l)"
[ "$children" = "0" ] || { echo "unexpected child processes" >&2; exit 1; }
kill -TERM "$pid"
pid=""
echo "npm packages OK: \`grun nap\` becomes sleep itself (no Node, no ghostrun left); ghostrun --version works"
