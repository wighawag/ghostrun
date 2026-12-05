// ghostrun's own behaviour, where there is no pnpm to compare with: listing, usage
// errors, pnpm settings (D12), the inherited user agent and execpath (D6), and
// the `ghostrun` name of the same binary.

import assert from 'node:assert/strict';
import {existsSync} from 'node:fs';
import {basename, dirname, join} from 'node:path';
import {after, before, describe, test} from 'node:test';
import {baseEnv, fixture, grunBin, run, withFiles} from './lib.mjs';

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

		test('the listing shows scripts only (D10.10)', () => {
			const r = run(grunBin, [], at('packages/a'));
			assert.doesNotMatch(r.stdout, /^ {2}abin$/m);
		});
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

	describe('D12: pnpm settings (compare.test.mjs checks the honoured ones against pnpm)', () => {
		const ws = 'packages:\n  - packages/*\n  - packages/a/sub\n';
		// the fixture's root package.json, pinned to pnpm 10 (read when the suite runs, the
		// fixture is copied in `before`)
		let pm10;
		const PM10 = 'PM10';
		const f = (files) => Object.fromEntries(Object.entries(files).map(([k, v]) => [k, v === PM10 ? pm10 : v]));
		before(async () => {
			const {readFileSync} = await import('node:fs');
			pm10 = JSON.stringify({...JSON.parse(readFileSync(join(fx.dir, 'package.json'), 'utf8')), packageManager: 'pnpm@10.28.1'});
		});
		const refused = [
			['pnpm-workspace.yaml', {'pnpm-workspace.yaml': ws + 'shellEmulator: true\n'}],
			['a pnpm 10 workspace .npmrc', {'.npmrc': '; comment\nshell-emulator = true\n', 'package.json': PM10}],
			['a pnpm 10 package .npmrc', {'packages/a/.npmrc': 'shell-emulator\n', 'package.json': PM10}],
			['the environment of pnpm 11', {}, {pnpm_config_shell_emulator: 'true'}],
		];
		for (const [where, files, vars = {}] of refused) {
			test(`shell-emulator=true is refused: ${where}`, async () => {
				const {readFileSync} = await import('node:fs');
				const root = readFileSync(join(fx.dir, 'package.json'), 'utf8');
				await withFiles(fx.dir, f({'package.json': root, ...files}), () => {
					const r = run(grunBin, ['dump'], {...at('packages/a'), env: {...env, ...vars}});
					assert.equal(r.status, 2);
					assert.match(r.stderr, /shell-emulator/);
					assert.equal(r.dumps.length, 0);
				});
			});
		}

		test('shell-emulator=false, enable-pre-post-scripts=true: the defaults, accepted', async () => {
			await withFiles(fx.dir, {'pnpm-workspace.yaml': ws + 'shellEmulator: false\nenablePrePostScripts: true\n'}, () => {
				const r = run(grunBin, ['withpre'], at('packages/a'));
				assert.equal(r.status, 0, r.stderr);
				assert.equal(r.dumps.length, 3);
			});
		});

		test('shell-emulator is ignored when script-shell is set (as pnpm)', {skip: process.platform === 'win32'}, async () => {
			await withFiles(fx.dir, {'pnpm-workspace.yaml': ws + `shellEmulator: true\nscriptShell: ${join(fx.dir, 'shells/logsh')}\n`}, () => {
				const r = run(grunBin, ['dump'], at('packages/a'));
				assert.equal(r.status, 0, r.stderr);
				assert.equal(r.dumps[0].env.SHELL_FLAG, '-c');
			});
		});

		test('the refusal applies to a binary too', {skip: process.platform === 'win32'}, async () => {
			await withFiles(fx.dir, {'pnpm-workspace.yaml': ws + 'shellEmulator: true\n'}, () => {
				const r = run(grunBin, ['abin'], at('packages/a'));
				assert.equal(r.status, 2);
				assert.equal(r.dumps.length, 0);
			});
		});

		test('in the package of a nested grun call (the inner grun refuses)', async () => {
			await withFiles(fx.dir, f({'packages/a/.npmrc': 'shell-emulator=true\n', 'package.json': PM10}), () => {
				const r = run(grunBin, ['g:a:dump'], at('.'));
				assert.equal(r.status, 2);
				assert.match(r.stderr, /packages\/a\/\.npmrc sets shell-emulator/);
			});
		});

		test('a commented setting is not one', async () => {
			await withFiles(fx.dir, f({'.npmrc': '# shell-emulator=true\n;shell-emulator=true\nregistry=https://example.invalid/\n', 'package.json': PM10}), () => {
				const r = run(grunBin, ['dump'], at('packages/a'));
				assert.equal(r.status, 0, r.stderr);
			});
		});

		for (const [where, files] of [
			['.npmrc', {'.npmrc': 'unsafe-perm = true\n'}],
			['a pnpm 10 .npmrc', {'.npmrc': 'unsafe-perm=false\n', 'package.json': PM10}],
			['pnpm-workspace.yaml', {'pnpm-workspace.yaml': ws + 'unsafePerm: true\n'}],
		]) {
			test(`unsafe-perm is not a setting of pnpm run: ${where}`, async () => {
				const {readFileSync} = await import('node:fs');
				const root = readFileSync(join(fx.dir, 'package.json'), 'utf8');
				const plain = run(grunBin, ['dump'], at('packages/a'));
				await withFiles(fx.dir, f({'package.json': root, ...files}), () => {
					const r = run(grunBin, ['dump'], at('packages/a'));
					assert.equal(r.status, 0, r.stderr);
					assert.equal(r.stderr, '');
					assert.deepEqual(r.dumps[0].env, plain.dumps[0].env);
				});
			});
		}

		test('pnpm 11 (no packageManager): an .npmrc setting is ignored, with a note', async () => {
			await withFiles(fx.dir, {'.npmrc': 'enable-pre-post-scripts=false\nnode-options=--max-old-space-size=200\n'}, () => {
				const r = run(grunBin, ['withpre'], at('packages/a'));
				assert.equal(r.status, 0, r.stderr);
				assert.equal(r.dumps.length, 3);
				assert.equal(r.dumps[1].env.NODE_OPTIONS, env.NODE_OPTIONS);
				assert.match(r.stderr, /\.npmrc sets enable-pre-post-scripts, which pnpm 11 ignores/);
				assert.match(r.stderr, /\.npmrc sets node-options, which pnpm 11 ignores/);
			});
		});

		describe('script-shell: the explicit exec only for a Bourne shell', {skip: process.platform === 'win32' && 'the fixture shells are Unix scripts'}, () => {
			for (const [shell, line] of [
				['logsh', 'node ../../dump.mjs'],
				['bash', 'exec node ../../dump.mjs'],
			]) {
				test(shell, async () => {
					await withFiles(fx.dir, {'pnpm-workspace.yaml': ws + `scriptShell: ${join(fx.dir, 'shells', shell)}\n`}, () => {
						const r = run(grunBin, ['dump'], at('packages/a'));
						assert.equal(r.status, 0, r.stderr);
						assert.equal(r.dumps[0].env.SHELL_FLAG, '-c');
						assert.equal(r.dumps[0].env.SHELL_LINE, line);
					});
				});
			}
			test('a name is looked up in the script PATH', async () => {
				await withFiles(fx.dir, {'pnpm-workspace.yaml': ws + 'scriptShell: logsh\n'}, () => {
					const r = run(grunBin, ['dump'], {...at('packages/a'), env: {...env, PATH: `${join(fx.dir, 'shells')}:${env.PATH}`}});
					assert.equal(r.status, 0, r.stderr);
					assert.equal(r.dumps[0].env.SHELL_LINE, 'node ../../dump.mjs');
				});
			});
			test('a shell that does not exist: status 127', async () => {
				await withFiles(fx.dir, {'pnpm-workspace.yaml': ws + 'scriptShell: /nonexistent/shell\n'}, () => {
					const r = run(grunBin, ['dump'], at('packages/a'));
					assert.equal(r.status, 127);
					assert.equal(r.dumps.length, 0);
				});
			});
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
