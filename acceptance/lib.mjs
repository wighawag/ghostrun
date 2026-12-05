// Shared helpers of the acceptance suite: a fresh copy of the fixture workspace,
// running a command (pnpm or grun) against it, and comparing what the script saw.

import {spawn, spawnSync} from 'node:child_process';
import {chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

export const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const exe = process.platform === 'win32' ? '.exe' : '';

// the binary under test: $GRUN_CMD, else target/release/grun, else target/debug/grun
export const grunBin = (() => {
	if (process.env.GRUN_CMD) return resolve(process.env.GRUN_CMD);
	for (const p of ['target/release', 'target/debug']) {
		const f = join(root, p, `grun${exe}`);
		if (existsSync(f)) return f;
	}
	throw new Error('no grun binary: run cargo build first, or set GRUN_CMD');
})();
export const pnpmBin = process.env.PNPM_CMD || 'pnpm';

// the environment every run starts from: ours without any package-manager variable
// (the suite itself may run under pnpm)
export function baseEnv(extra = {}) {
	const env = {};
	for (const [k, v] of Object.entries(process.env)) {
		if (/^(npm_|pnpm_|INIT_CWD$|PNPM_SCRIPT_SRC_DIR$|NODE$)/i.test(k)) continue;
		env[k] = v;
	}
	return {...env, ...extra};
}

// a fresh copy of acceptance/fixture in a temporary directory (realpath: macOS /var -> /private/var)
export function fixture() {
	const dir = realpathSync(mkdtempSync(join(tmpdir(), 'ghostrun-fx-')));
	cpSync(join(root, 'acceptance', 'fixture'), dir, {recursive: true});
	// an `npx` that leaves a dump, so a skipped `npx only-allow pnpm` is told from a run one
	if (process.platform !== 'win32') {
		const bin = join(dir, 'packages', 'a', 'node_modules', '.bin');
		mkdirSync(bin, {recursive: true});
		writeFileSync(join(bin, 'npx'), '#!/bin/sh\nexec node ../../dump.mjs npx "$@"\n');
		chmodSync(join(bin, 'npx'), 0o755);
		// packages/n gets an `sh` (found through PATH, as pnpm finds it) that never
		// replaces itself with the last command, as Debian's and Ubuntu's dash
		const nbin = join(dir, 'packages', 'n', 'node_modules', '.bin');
		mkdirSync(nbin, {recursive: true});
		writeFileSync(join(nbin, 'sh'), '#!/usr/bin/env bash\n[ "$1" = "-c" ] || exec /bin/sh "$@"\nexec bash -c "trap : USR2\n$2"\n');
		chmodSync(join(nbin, 'sh'), 0o755);
		// binaries for the bin fallback (D10): each dumps with its tag as the first argument
		const rbin = join(dir, 'node_modules', '.bin');
		mkdirSync(rbin, {recursive: true});
		const dumpBin = (d, name, tag) => {
			writeFileSync(join(d, name), `#!/bin/sh\nexec node '${join(dir, 'dump.mjs')}' ${tag} "$@"\n`);
			chmodSync(join(d, name), 0o755);
		};
		dumpBin(bin, 'abin', 'abin');
		dumpBin(bin, 'both', 'both-bin');
		dumpBin(bin, 'zz', 'zz');
		dumpBin(bin, 'list', 'list-bin');
		dumpBin(rbin, 'abin', 'root-abin');
		dumpBin(rbin, 'rootbin', 'rootbin');
		// the grun under test, as a project with ghostrun in its devDependencies has it (a
		// script, not a symlink: pnpm 11.29's implicit install removes a symlink it did not make)
		writeFileSync(join(rbin, 'grun'), `#!/bin/sh\nexec '${grunBin}' "$@"\n`);
		chmodSync(join(rbin, 'grun'), 0o755);
		// not executable: not a binary
		writeFileSync(join(bin, 'noexec'), `#!/bin/sh\nexec node '${join(dir, 'dump.mjs')}' noexec\n`);
		chmodSync(join(bin, 'noexec'), 0o644);
		// a long-running binary, relative to the package directory it runs in
		for (const d of [bin, nbin]) {
			writeFileSync(join(d, 'trapbin'), '#!/bin/sh\nexec node ../../trap.mjs "$@"\n');
			chmodSync(join(d, 'trapbin'), 0o755);
		}
		// shells for the script-shell setting (D12): each records its flag and the line it
		// was given in the environment of the command, then runs the line with /bin/sh.
		// `logsh` is not a Bourne shell to pnpm or ghostrun (the line is passed as it is),
		// `bash` is (ghostrun writes its explicit exec, pnpm 11.29 its INT trap)
		const shells = join(dir, 'shells');
		mkdirSync(shells, {recursive: true});
		for (const name of ['logsh', 'bash']) {
			writeFileSync(join(shells, name), `#!/bin/sh\nexport SHELL_NAME="$0" SHELL_FLAG="$1" SHELL_LINE="$2"\nexec /bin/sh "$@"\n`);
			chmodSync(join(shells, name), 0o755);
		}
	}
	return {
		dir,
		dumpFile: join(dir, 'dump.jsonl'),
		trapFile: join(dir, 'trap.jsonl'),
		cleanup: () => rmSync(dir, {recursive: true, force: true}),
	};
}

// write files (relative to `dir`; null removes) for the time of `fn`, then put back
// what was there
export async function withFiles(dir, files, fn) {
	const saved = [];
	for (const [rel, content] of Object.entries(files)) {
		const p = join(dir, rel);
		saved.push([p, existsSync(p) ? readFileSync(p, 'utf8') : null]);
		if (content === null) rmSync(p, {force: true});
		else {
			mkdirSync(dirname(p), {recursive: true});
			writeFileSync(p, content);
		}
	}
	try {
		return await fn();
	} finally {
		for (const [p, content] of saved.reverse()) {
			if (content === null) rmSync(p, {force: true});
			else writeFileSync(p, content);
		}
	}
}

// run synchronously; returns {status, signal, stdout, stderr, dumps}
export function run(cmd, args, {cwd, env, dumpFile}) {
	if (dumpFile) rmSync(dumpFile, {force: true});
	const r = spawnSync(cmd, args, {cwd, env, encoding: 'utf8', timeout: 60_000});
	if (r.error) throw r.error;
	return {status: r.status, signal: r.signal, stdout: r.stdout, stderr: r.stderr, dumps: dumpFile ? readDumps(dumpFile) : []};
}

export function readDumps(file) {
	if (!existsSync(file)) return [];
	return readFileSync(file, 'utf8')
		.split('\n')
		.filter(Boolean)
		.map((l) => JSON.parse(l));
}

// pnpm's "run" form of a ghostrun command line: [opts..., script, args...] -> [opts..., 'run', script, args...]
export function pnpmArgs(grunArgs) {
	const out = [];
	let i = 0;
	while (i < grunArgs.length && grunArgs[i].startsWith('-')) {
		out.push(grunArgs[i]);
		if (!grunArgs[i].includes('=')) out.push(grunArgs[i + 1]), i++;
		i++;
	}
	return [...out, 'run', ...grunArgs.slice(i)];
}

// what a script saw, minus the documented differences (spec 3.3): pnpm's node-gyp-bin
// PATH entry and npm_config_node_gyp, pnpm's own user agent and execpath (D6: ghostrun
// keeps the inherited ones, which cli.test.mjs checks), pnpm
// 10's dump of its config (npm_config_* not inherited), and NODE through symlinks
export function normalize(dump, inherited = {}) {
	const env = {...dump.env};
	delete env.npm_config_node_gyp;
	// pnpm >= 11.26 or so wraps the line in an INT trap (`sh -c "trap ... INT; <line>"`), so
	// its shell stays as a parent and SHLVL differs; ghostrun execs and does not copy it
	delete env.SHLVL;
	// `_` is the shell's (bash sets it to the program it runs, not when told to `exec` it)
	delete env._;
	// set by the npm shim that installs pnpm (pnpm/action-setup), not by pnpm
	if (!('NODE_PATH' in inherited)) delete env.NODE_PATH;
	delete env.npm_config_user_agent;
	delete env.npm_execpath;
	for (const k of Object.keys(env)) {
		if (/^npm_config_/.test(k) && !(k in inherited)) delete env[k];
	}
	// PATH: without pnpm's node-gyp-bin, and each entry once (pnpm 11.29 drops the
	// original entries it adds again, earlier versions repeat them)
	const sep = process.platform === 'win32' ? ';' : ':';
	const pathKey = Object.keys(env).find((k) => k.toUpperCase() === 'PATH');
	// relative entries resolved against the cwd (pnpm's exec puts `./node_modules/.bin` first)
	env[pathKey] = [...new Set(env[pathKey].split(sep).filter((p) => !/node-gyp-bin/.test(p)).map((p) => (p.startsWith('.') ? resolve(dump.cwd, p) : p)))].join(sep);
	for (const k of ['NODE', 'npm_node_execpath']) {
		if (env[k]) {
			try {
				env[k] = realpathSync(env[k]);
			} catch {}
		}
	}
	return {argv: dump.argv, cwd: dump.cwd, env};
}

// spawn without waiting (for process-tree and signal cases)
export function start(cmd, args, {cwd, env}) {
	const child = spawn(cmd, args, {cwd, env, stdio: ['ignore', 'pipe', 'pipe']});
	let stdout = '';
	let stderr = '';
	child.stdout.on('data', (d) => (stdout += d));
	child.stderr.on('data', (d) => (stderr += d));
	const done = new Promise((res) => child.on('exit', (status, signal) => res({status, signal, stdout, stderr})));
	return {child, done};
}

export async function waitFor(fn, ms = 15_000) {
	const end = Date.now() + ms;
	for (;;) {
		const v = fn();
		if (v) return v;
		if (Date.now() > end) throw new Error('timed out waiting');
		await new Promise((r) => setTimeout(r, 50));
	}
}

// the command name of a live pid (ps works on Linux and macOS)
export function commOf(pid) {
	const r = spawnSync('ps', ['-o', 'comm=', '-p', String(pid)], {encoding: 'utf8'});
	return r.status === 0 ? r.stdout.trim().split('/').pop() : null;
}

// the full command line of a live pid
export function argsOf(pid) {
	const r = spawnSync('ps', ['-o', 'args=', '-p', String(pid)], {encoding: 'utf8'});
	return r.status === 0 ? r.stdout.trim() : null;
}

export function alive(pid) {
	try {
		process.kill(pid, 0);
		return true;
	} catch {
		return false;
	}
}
