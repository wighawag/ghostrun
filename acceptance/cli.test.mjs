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

	describe('D10: the bin fallback', {skip: process.platform === 'win32' && 'the fixture binaries are Unix scripts'}, () => {
		test('grun has no commands: a pnpm command name runs the binary of that name', () => {
			const r = run(grunBin, ['list', 'x'], at('packages/a'));
			assert.equal(r.status, 0, r.stderr);
			assert.deepEqual(r.dumps[0].argv, ['list-bin', 'x']);
		});

		test('only node_modules/.bin: no script and no binary `test` is not coreutils test (D10.1)', () => {
			const r = run(grunBin, ['test', '-n', 'x'], at('packages/b'));
			assert.equal(r.status, 1);
			assert.match(r.stderr, /no script or binary "test"/);
		});

		for (const name of ['./node_modules/.bin/abin', 'node_modules/.bin/abin', '/bin/true']) {
			test(`a path is not a binary name: ${name}`, () => {
				const r = run(grunBin, [name], at('packages/a'));
				assert.equal(r.status, 1);
				assert.equal(r.dumps.length, 0);
			});
		}

		test('a file of .bin that is not executable is not a binary', () => {
			const r = run(grunBin, ['noexec'], at('packages/a'));
			assert.equal(r.status, 1);
			assert.equal(r.dumps.length, 0);
		});

		test('-C and --filter select the package of a binary (D10.8)', () => {
			for (const args of [['-C', 'packages/a', 'abin'], ['--filter', './packages/a', 'abin']]) {
				const r = run(grunBin, args, at('.'));
				assert.equal(r.status, 0, r.stderr);
				assert.deepEqual(r.dumps[0].argv, ['abin']);
				assert.equal(r.dumps[0].cwd, join(fx.dir, 'packages/a'));
				assert.equal(r.dumps[0].env.INIT_CWD, fx.dir);
			}
		});

		test('the environment: the script one, without npm_lifecycle_*, with PNPM_PACKAGE_NAME (D10.3)', () => {
			const r = run(grunBin, ['abin'], at('packages/a'));
			const e = r.dumps[0].env;
			assert.equal(e.npm_package_name, '@x/a');
			assert.equal(e.npm_package_config_port, '8000');
			assert.equal(e.npm_package_json, join(fx.dir, 'packages/a/package.json'));
			assert.equal(e.PNPM_PACKAGE_NAME, '@x/a');
			assert.equal(e.PNPM_SCRIPT_SRC_DIR, join(fx.dir, 'packages/a'));
			assert.equal(e.npm_command, 'run-script');
			assert.equal(e.pnpm_config_verify_deps_before_run, 'false');
			assert.equal(e.npm_lifecycle_event, undefined);
			assert.equal(e.npm_lifecycle_script, undefined);
			assert.equal(e.PATH.split(':')[0], join(fx.dir, 'packages/a/node_modules/.bin'), 'absolute (D10.6)');
			const inherited = run(grunBin, ['abin'], {...at('packages/a'), env: {...env, npm_lifecycle_event: 'outer', npm_package_name: 'stale'}});
			assert.equal(inherited.dumps[0].env.npm_lifecycle_event, 'outer', 'kept, as pnpm keeps it');
			assert.equal(inherited.dumps[0].env.npm_package_name, '@x/a');
		});

		test('the D8 refusal applies to a binary too', async () => {
			const {rmSync} = await import('node:fs');
			const p = join(fx.dir, '.npmrc');
			writeFileSync(p, 'script-shell=/bin/bash\n');
			try {
				const r = run(grunBin, ['abin'], at('packages/a'));
				assert.equal(r.status, 2);
				assert.equal(r.dumps.length, 0);
			} finally {
				rmSync(p);
			}
		});

		test('the listing shows scripts only (D10.10)', () => {
			const r = run(grunBin, [], at('packages/a'));
			assert.doesNotMatch(r.stdout, /^ {2}abin$/m);
		});
	});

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
