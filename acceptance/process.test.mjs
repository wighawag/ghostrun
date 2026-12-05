// The process tree and signals (Unix): grun becomes the command (same pid, nothing
// of ghostrun or pnpm left), stays only as a parent while a post script waits,
// relays signals then, and ends with the command's own status or signal.

import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {after, before, describe, test as nodeTest} from 'node:test';
import {alive, argsOf, baseEnv, commOf, fixture, grunBin, pnpmBin, readDumps, root, run, start, waitFor} from './lib.mjs';

const unix = process.platform !== 'win32';

// a signal ghostrun failed to relay would leave the run waiting forever: fail instead
function test(name, ...rest) {
	const fn = rest.pop();
	return nodeTest(name, {timeout: 20_000, ...(rest[0] ?? {})}, fn);
}

function trapInfo(file) {
	try {
		return readFileSync(file, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l));
	} catch {
		return null;
	}
}

describe('the process tree and signals', {skip: !unix && 'Unix only'}, () => {
	let fx;
	let env;
	const children = [];
	before(() => {
		fx = fixture();
		env = baseEnv({DUMP_TO: fx.dumpFile, TRAP_TO: fx.trapFile});
	});
	after(() => {
		// a failed assertion must not leave a command running
		for (const pid of children) if (alive(pid)) process.kill(pid, 'SIGKILL');
		for (const t of trapInfo(fx.trapFile) ?? []) if (t.pid && alive(t.pid)) process.kill(t.pid, 'SIGKILL');
		fx.cleanup();
	});

	async function started(cmd, args, cwd) {
		const {rmSync} = await import('node:fs');
		rmSync(fx.trapFile, {force: true});
		rmSync(fx.dumpFile, {force: true});
		const s = start(cmd, args, {cwd: join(fx.dir, cwd), env});
		children.push(s.child.pid);
		const [info] = await waitFor(() => trapInfo(fx.trapFile));
		children.push(info.pid);
		return {...s, info};
	}

	for (const [title, args, cwd] of [
		['a plain script', ['sleep'], 'packages/a'],
		['a root script calling grun (grun, sh, grun, the command: one pid)', ['g:a:sleep'], '.'],
		['a shell that does not exec by itself', ['sleep'], 'packages/n'],
		['a && chain, with a shell that does not exec by itself', ['chain'], 'packages/n'],
		['a binary, no script of that name (D10)', ['trapbin'], 'packages/a'],
	]) {
		test(`grun becomes the command: ${title}`, async () => {
			const {child, done, info} = await started(grunBin, args, cwd);
			try {
				assert.equal(info.pid, child.pid, 'the command runs in grun\'s own process');
				assert.match(argsOf(child.pid), /node \.\.\/\.\.\/trap\.mjs$/);
			} finally {
				process.kill(child.pid, 'SIGTERM');
			}
			const r = await done;
			assert.equal(r.status, 7);
			assert.deepEqual(trapInfo(fx.trapFile).slice(1), [{signal: 'SIGTERM'}]);
			assert.equal(alive(info.pid), false);
		});
	}

	// (a `VAR=x cmd` line is not given an exec either, src/shell.rs's unit tests; whether
	// the shell then execs on its own is the shell's business: macOS bash 3.2 does even
	// with packages/n's trap)
	for (const [script, cwd] of [['sleepor', 'packages/a'], ['or', 'packages/n']]) test(`the shell stays when the line needs it (${script}, ${cwd})`, async () => {
		const {child, done, info} = await started(grunBin, [script], cwd);
		try {
			assert.notEqual(info.pid, child.pid, 'grun did not write an exec for this line');
			assert.equal(info.ppid, child.pid, 'the command is a child of the shell grun became');
			assert.match(commOf(child.pid), /^(sh|bash|dash|zsh)$/);
		} finally {
			process.kill(info.pid, 'SIGTERM');
		}
		const r = await done;
		assert.equal(r.status, 0, '|| true');
	});

	test('the command\'s death by signal is grun\'s', async () => {
		const {child, done, info} = await started(grunBin, ['sleep'], 'packages/a');
		assert.equal(info.pid, child.pid);
		process.kill(child.pid, 'SIGKILL');
		const r = await done;
		assert.equal(r.signal, 'SIGKILL');
	});

	// SigIgn / SigBlk of /proc/self/status, as bit sets
	const masks = (stdout) => Object.fromEntries(stdout.split('\n').filter((l) => /^Sig(Ign|Blk):/.test(l)).map((l) => [l.slice(0, 6), BigInt('0x' + l.split(':')[1].trim())]));
	const bit = (sig) => 1n << BigInt(sig - 1);

	test('the signal mask and dispositions reach the command as with pnpm (Linux)', {skip: process.platform !== 'linux'}, () => {
		const g = run(grunBin, ['sigmask'], {cwd: join(fx.dir, 'packages/a'), env});
		const p = run(pnpmBin, ['run', 'sigmask'], {cwd: join(fx.dir, 'packages/a'), env});
		assert.equal(g.status, 0);
		assert.deepEqual(Object.keys(masks(g.stdout)), ['SigBlk', 'SigIgn']);
		assert.deepEqual(masks(g.stdout), masks(p.stdout));
	});

	test('a signal ignored when grun starts stays ignored, through a pre stage too (Linux; pnpm resets it)', {skip: process.platform !== 'linux'}, () => {
		const r = run('sh', ['-c', 'trap "" HUP INT; exec "$0" sigmask', grunBin], {cwd: join(fx.dir, 'packages/a'), env});
		assert.equal(r.status, 0, r.stderr);
		const ign = masks(r.stdout).SigIgn;
		assert.equal(ign & bit(1), bit(1), 'SIGHUP ignored');
		assert.equal(ign & bit(2), bit(2), 'SIGINT ignored');
		assert.equal(ign & bit(15), 0n, 'SIGTERM not ignored');
	});

	test('a child stage killed by a signal ends grun with that signal', () => {
		const r = run(grunBin, ['killer'], {cwd: join(fx.dir, 'packages/a'), env, dumpFile: fx.dumpFile});
		assert.equal(r.signal, 'SIGKILL');
		assert.deepEqual(r.dumps, [], 'the main stage did not run');
	});

	test('a shell killing itself', () => {
		const r = run(grunBin, ['selfkill'], {cwd: join(fx.dir, 'packages/a'), env});
		assert.equal(r.signal, 'SIGKILL');
	});

	for (const sig of ['SIGTERM', 'SIGINT', 'SIGHUP', 'SIGQUIT']) {
		test(`with a post script grun waits as a parent and relays ${sig}`, async () => {
			const {child, done, info} = await started(grunBin, ['withpost'], 'packages/a');
			assert.equal(info.ppid, child.pid, 'the command is grun\'s child');
			assert.match(commOf(child.pid), /^(grun|ghostrun)$/);
			process.kill(child.pid, sig);
			const r = await done;
			assert.equal(r.status, 7);
			assert.deepEqual(trapInfo(fx.trapFile).slice(1), [{signal: sig}]);
			assert.deepEqual(readDumps(fx.dumpFile), [], 'post does not run after a failure');
			assert.equal(alive(info.pid), false);
		});
	}

	test('a nested pnpm call is pnpm\'s: it stays as the command\'s parent', async () => {
		const {child, done, info} = await started(grunBin, ['a:sleep'], '.');
		try {
			assert.notEqual(info.pid, child.pid);
			// from the command's parent up to grun's pid (which became sh, then pnpm): pnpm
			const chain = [];
			for (let pid = info.ppid; pid && chain.length < 8; ) {
				chain.push(argsOf(pid) ?? '');
				if (pid === child.pid) break;
				pid = Number(spawnSync('ps', ['-o', 'ppid=', '-p', String(pid)], {encoding: 'utf8'}).stdout.trim());
			}
			assert.ok(chain.some((a) => /pnpm/.test(a)), chain.join(' <- '));
		} finally {
			process.kill(info.pid, 'SIGTERM');
		}
		await done;
	});

	test('pre and main run as children, the last stage (post) is exec\'d', async () => {
		const {rmSync} = await import('node:fs');
		rmSync(fx.dumpFile, {force: true});
		const {child, done} = start(grunBin, ['withpre'], {cwd: join(fx.dir, 'packages/a'), env});
		const r = await done;
		assert.equal(r.status, 0);
		const [pre, main, post] = readDumps(fx.dumpFile);
		assert.deepEqual([pre.argv, main.argv, post.argv], [['pre'], ['main'], ['post']]);
		assert.equal(pre.ppid, child.pid);
		assert.equal(main.ppid, child.pid);
		assert.equal(post.pid, child.pid);
	});

	test('the npm launcher (bin/grun.cjs) execs the binary too', async () => {
		const prev = env.GHOSTRUN_BINARY;
		env.GHOSTRUN_BINARY = grunBin;
		try {
			const {child, done, info} = await started(process.execPath, [join(root, 'bin', 'grun.cjs'), 'sleep'], 'packages/a');
			const nodeHasExecve = typeof process.execve === 'function';
			if (nodeHasExecve) assert.equal(info.pid, child.pid, 'node, then grun, then the command: one pid');
			process.kill(info.pid, 'SIGTERM');
			const r = await done;
			assert.equal(r.status, 7);
		} finally {
			if (prev === undefined) delete env.GHOSTRUN_BINARY;
			else env.GHOSTRUN_BINARY = prev;
		}
	});
});
