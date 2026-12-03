// ghostrun's own behaviour, where there is no pnpm to compare with: listing, usage
// errors, refused settings (D8), the inherited user agent and execpath (D6), the
// nesting limit, and the `ghostrun` name of the same binary.

import assert from 'node:assert/strict';
import {existsSync, writeFileSync} from 'node:fs';
import {basename, dirname, join} from 'node:path';
import {after, before, describe, test} from 'node:test';
import {baseEnv, fixture, grunBin, run} from './lib.mjs';

describe('ghostrun on its own', () => {
	let fx;
	let env;
	before(() => {
		fx = fixture();
		env = baseEnv({DUMP_TO: fx.dumpFile});
	});
	after(() => fx.cleanup());

	const at = (cwd) => ({cwd: join(fx.dir, cwd), env, dumpFile: fx.dumpFile});

	test('no script: lists the scripts', () => {
		const r = run(grunBin, [], at('packages/a'));
		assert.equal(r.status, 0);
		assert.match(r.stdout, /^ {2}withpre\n {4}node \.\.\/\.\.\/dump\.mjs main$/m);
		assert.match(r.stdout, /^ {2}dump$/m);
	});

	test('-C <dir> with no script lists that package', () => {
		const r = run(grunBin, ['-C', 'packages/b'], at('.'));
		assert.equal(r.status, 0);
		assert.match(r.stdout, /^ {2}dump$/m);
		assert.doesNotMatch(r.stdout, /a:dump/);
	});

	test('--version and --help', () => {
		const v = run(grunBin, ['--version'], at('.'));
		assert.equal(v.status, 0);
		assert.match(v.stdout, /^ghostrun \d+\.\d+\.\d+/);
		const h = run(grunBin, ['--help'], at('.'));
		assert.equal(h.status, 0);
		assert.match(h.stdout, /-C <dir>/);
	});

	test('a missing script names the available ones, status 1', () => {
		const r = run(grunBin, ['nosuch'], at('packages/a'));
		assert.equal(r.status, 1);
		assert.match(r.stderr, /nosuch/);
		assert.match(r.stderr, /withpre/);
	});

	test('no package.json: status 1, no search upward', () => {
		const r = run(grunBin, ['dump'], at('packages'));
		assert.equal(r.status, 1);
		assert.match(r.stderr, /package\.json/);
	});

	for (const args of [['--filter', '@x/a', 'dump'], ['--filter', './packages/a...', 'dump'], ['-C'], ['--bogus', 'dump']]) {
		test(`usage error: ${args.join(' ')}`, () => {
			const r = run(grunBin, args, at('.'));
			assert.equal(r.status, 2);
			assert.equal(r.dumps.length, 0);
		});
	}

	test('an unbounded nesting is refused', () => {
		const r = run(grunBin, ['loop'], at('.'));
		assert.equal(r.status, 1);
		assert.match(r.stderr, /nest/);
	});

	describe('D6: npm_execpath and npm_config_user_agent', () => {
		test('unset when not inherited', () => {
			const r = run(grunBin, ['dump'], at('packages/a'));
			assert.equal(r.dumps[0].env.npm_execpath, undefined);
			assert.equal(r.dumps[0].env.npm_config_user_agent, undefined);
		});
		test('kept when inherited', () => {
			const r = run(grunBin, ['dump'], {...at('packages/a'), env: {...env, npm_execpath: '/x/pnpm.cjs', npm_config_user_agent: 'pnpm/11.0.0 npm/? node/v24.0.0 linux x64'}});
			assert.equal(r.dumps[0].env.npm_execpath, '/x/pnpm.cjs');
			assert.equal(r.dumps[0].env.npm_config_user_agent, 'pnpm/11.0.0 npm/? node/v24.0.0 linux x64');
		});
	});

	describe('D8: settings that would change what pnpm does are refused', () => {
		const files = [
			['.npmrc', 'script-shell=/bin/bash\n', 'script-shell'],
			['.npmrc', '; comment\nshell-emulator = true\n', 'shell-emulator'],
			['packages/a/.npmrc', 'enable-pre-post-scripts=false\n', 'enable-pre-post-scripts'],
			['.npmrc', 'node-options=--max-old-space-size=100\n', 'node-options'],
			['.npmrc', 'unsafe-perm=true\n', 'unsafe-perm'],
			['pnpm-workspace.yaml', 'packages:\n  - packages/*\nscriptShell: /bin/bash\n', 'scriptShell'],
			['pnpm-workspace.yaml', 'packages:\n  - packages/*\nenablePrePostScripts: false\n', 'enablePrePostScripts'],
		];
		for (const [file, content, key] of files) {
			test(`${key} in ${file}`, async () => {
				const {readFileSync, rmSync} = await import('node:fs');
				const p = join(fx.dir, file);
				const before = existsSync(p) ? readFileSync(p, 'utf8') : null;
				writeFileSync(p, content);
				try {
					const r = run(grunBin, ['dump'], at('packages/a'));
					assert.equal(r.status, 2);
					assert.match(r.stderr, new RegExp(key));
					assert.equal(r.dumps.length, 0);
				} finally {
					if (before === null) rmSync(p);
					else writeFileSync(p, before);
				}
			});
		}
		test('in the package a nested pnpm call names (elided)', async () => {
			const {rmSync} = await import('node:fs');
			const p = join(fx.dir, 'packages/a/.npmrc');
			writeFileSync(p, 'script-shell=/bin/bash\n');
			try {
				const r = run(grunBin, ['a:dump'], at('.'));
				assert.equal(r.status, 2);
				assert.match(r.stderr, /packages\/a\/\.npmrc sets script-shell/);
			} finally {
				rmSync(p);
			}
		});
		test('a commented setting is not one', async () => {
			const {rmSync} = await import('node:fs');
			const p = join(fx.dir, '.npmrc');
			writeFileSync(p, '# script-shell=/bin/bash\n;unsafe-perm=true\nregistry=https://example.invalid/\n');
			try {
				const r = run(grunBin, ['dump'], at('packages/a'));
				assert.equal(r.status, 0);
			} finally {
				rmSync(p);
			}
		});
	});

	test('the ghostrun name is the same command', () => {
		const other = join(dirname(grunBin), basename(grunBin).replace(/^grun/, 'ghostrun'));
		assert.ok(existsSync(other), `${other} exists`);
		const r = run(other, ['dump', 'x'], at('packages/a'));
		assert.equal(r.status, 0);
		assert.deepEqual(r.dumps[0].argv, ['x']);
	});
});
