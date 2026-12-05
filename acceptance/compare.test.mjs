// grun against pnpm: the same fixture script run through `pnpm run` and through
// `grun` must see the same argv, cwd and environment (minus spec 3.3's documented
// differences) and end with the same exit status.

import assert from 'node:assert/strict';
import {after, before, describe, test} from 'node:test';
import {mkdirSync, readFileSync} from 'node:fs';
import {join} from 'node:path';
import {baseEnv, fixture, grunBin, normalize, pnpmArgs, pnpmBin, run, withFiles} from './lib.mjs';

const comparators = [['pnpm', pnpmBin]];
if (process.env.PNPM10_CMD) comparators.push(['pnpm 10', process.env.PNPM10_CMD]);

const tricky = ['a b', '$HOME', "it's", '', '*', 'a"b', 'x\ny', '--flag=1', '-x', 'é', '\\', '!', '#c', '~', 'a=b', "''", "a'"];

// [title, cwd (relative to the fixture), grun arguments, inherited variables, inner]
// inner: 'pnpm' when the script's nested `pnpm` call must really run pnpm under grun (then
// its stages see npm_execpath or npm_config_user_agent, which only pnpm sets: D6; pnpm
// 11.25's exec sets only the second), 'grun' when no pnpm runs under grun
const cases = [
	['a script in the cwd', 'packages/a', ['dump']],
	['arguments, quoted as pnpm does', 'packages/a', ['dump', ...tricky]],
	['-- is an argument', 'packages/a', ['dump', '--', 'x', '--y']],
	['arguments after fixed ones', 'packages/a', ['fixed', 'extra', 'two words']],
	['shell syntax', 'packages/a', ['andthen', 'z']],
	['pre and post scripts', 'packages/a', ['withpre', 'arg']],
	['pre skipped when the line names it', 'packages/a', ['skippre']],
	['a failing pre script stops the run', 'packages/a', ['prefail']],
	['the exit status', 'packages/a', ['exit3']],
	['a missing script', 'packages/a', ['nosuchscript']],
	['npx only-allow pnpm is skipped', 'packages/a', ['onlyallow']],
	['-C from the root', '.', ['-C', 'packages/a', 'dump', 'x']],
	['--dir= from the root', '.', ['--dir=packages/a', 'dump']],
	['--filter from the root', '.', ['--filter', './packages/a', 'dump']],
	['-C relative to the cwd', 'packages', ['-C', 'a', 'dump']],
	['a shell that does not exec', 'packages/n', ['dump', 'x']],
	['a string bin', 'packages/b', ['dump']],
	['start without a start script runs server.js', 'packages/b', ['start']],
	['a workspace project inside another', 'packages/a/sub', ['dump']],
	['the root package', '.', ['dump', 'r']],
	// a nested pnpm call is pnpm's (D7 reversed in 0.3.0): grun runs the line through sh
	['nested pnpm: pnpm --filter <path> <script>', '.', ['a:dump', 'x y', '--z'], {}, 'pnpm'],
	['nested pnpm: pnpm run --filter <path> <script>', '.', ['a:dump:run'], {}, 'pnpm'],
	['nested pnpm: pnpm -C <path> <script> fixed args', '.', ['a:dump:C', 'z'], {}, 'pnpm'],
	['nested pnpm: pnpm <script> in the same package', '.', ['self'], {}, 'pnpm'],
	['nested pnpm: with pre and post', '.', ['a:withpre', 'q'], {}, 'pnpm'],
	['nested pnpm twice', '.', ['a:nested', 'deep'], {}, 'pnpm'],
	['nested pnpm: exit status', '.', ['a:exit3']],
	['nested pnpm: the inner script is missing', '.', ['a:missing']],
	['nested pnpm: pnpm <bin>', 'packages/a', ['callbin', 'extra', 'two words'], {}, 'pnpm'],
	['nested pnpm: pnpm <bin> of the workspace root', '.', ['nestedroot'], {}, 'pnpm'],
	['nested pnpm: pnpm run <bin> fails', 'packages/a', ['callbinrun']],
	// what a project writes instead: grun in its scripts
	['nested grun: grun --filter <path> <script>', '.', ['g:a:dump', 'x'], {}, 'grun'],
	[
		'inherited variables',
		'packages/a',
		['dump'],
		{
			INIT_CWD: '/somewhere/else',
			npm_package_stale: 'x',
			npm_package_name: 'stale',
			npm_lifecycle_event: 'stale',
			npm_config__auth: 'secret',
			'npm_config_@scope:registry': 'r',
			'npm_config_//host/:_authToken': 't',
			npm_config_registry: 'https://example.invalid/',
			npm_config_user_agent: 'pnpm/9.9.9 npm/? node/v0 linux x64',
			npm_execpath: '/opt/pnpm/bin/pnpm.cjs',
			NODE: '/opt/custom/node',
			Path: 'lowercase-variant',
		},
	],
];

// D10: `grun <name>` against `pnpm <name>` (pnpm's implicit exec) when no script has the
// name. grun's environment is the script one without npm_lifecycle_* (D10.3): a superset
// of pnpm's exec environment, every variable pnpm sets having the same value.
const binOnlyGrun = /^(npm_package_|INIT_CWD$|PNPM_SCRIPT_SRC_DIR$|NODE$|npm_node_execpath$)/;
const binCases = [
	['a binary of the package', 'packages/a', ['abin', 'p', 'q'], 'abin'],
	['arguments verbatim, no shell', 'packages/a', ['abin', 'a b', '$HOME', "it's", '', '*', 'a"b', 'x\ny', 'é', '\\', '!', '#c', '~', 'a=b', "''"], 'abin'],
	['the workspace root binary at the root', '.', ['abin'], 'root-abin'],
	['the workspace root binary from a package', 'packages/a', ['rootbin', 'r'], 'rootbin'],
	['no pre or post for a binary (D10.5)', 'packages/a', ['zz'], 'zz'],
	['--dir= selects the package', '.', ['--dir=packages/a', 'abin'], 'abin'],
];

describe('the bin fallback: grun <bin> and pnpm <bin> (D10)', {skip: process.platform === 'win32' && 'the fixture binaries are Unix scripts'}, () => {
	let fx;
	before(() => (fx = fixture()));
	after(() => fx.cleanup());
	const opts = (cwd) => ({cwd: `${fx.dir}/${cwd}`, env: baseEnv({DUMP_TO: fx.dumpFile}), dumpFile: fx.dumpFile});

	for (const [title, cwd, args, tag] of binCases) {
		for (const [name, pnpm] of comparators) {
			test(`${title} (${name})`, () => {
				const p = run(pnpm, args, opts(cwd));
				const g = run(grunBin, args, opts(cwd));
				assert.equal(p.status, 0, p.stderr.slice(0, 500));
				assert.equal(g.status, 0, g.stderr.slice(0, 500));
				assert.equal(p.dumps.length, 1);
				assert.equal(g.dumps.length, 1);
				const [P, G] = [normalize(p.dumps[0]), normalize(g.dumps[0])];
				assert.equal(G.argv[0], tag);
				assert.deepEqual(G.argv, P.argv);
				assert.equal(G.cwd, P.cwd);
				for (const [k, v] of Object.entries(P.env)) assert.equal(G.env[k], v, k);
				for (const k of Object.keys(G.env)) if (!(k in P.env)) assert.match(k, binOnlyGrun);
				assert.ok(G.env.npm_package_name, 'the package variables are set');
				assert.equal(G.env.npm_lifecycle_event, undefined, 'no script runs');
				assert.equal(G.env.npm_lifecycle_script, undefined, 'no script runs');
				assert.equal(G.env.PNPM_PACKAGE_NAME, G.env.npm_package_name);
			});
		}
	}

	for (const [name, pnpm] of comparators) {
		test(`a script wins over a binary of the same name (${name})`, () => {
			const p = run(pnpm, ['both'], opts('packages/a'));
			const g = run(grunBin, ['both'], opts('packages/a'));
			assert.equal(g.status, 0);
			assert.equal(g.dumps.length, 1);
			assert.deepEqual(g.dumps[0].argv, ['from-script']);
			assert.deepEqual(normalize(g.dumps[0]), normalize(p.dumps[0]));
		});

		test(`neither a script nor a binary: status 1 (D10.7) (${name})`, () => {
			const p = run(pnpm, ['nosuchbin'], opts('packages/a'));
			const g = run(grunBin, ['nosuchbin'], opts('packages/a'));
			assert.ok([1, 254].includes(p.status), `pnpm 11: 1, pnpm 10: 254 (got ${p.status})`);
			assert.equal(g.status, 1);
			assert.match(g.stderr, /no script or binary "nosuchbin"/);
			assert.equal(g.dumps.length, 0);
		});
	}
});

describe('grun and pnpm see the same', () => {
	let fx;
	before(() => (fx = fixture()));
	after(() => fx.cleanup());

	for (const [title, cwd, args, inherited = {}, inner] of cases) {
		if (process.platform === 'win32' && 'Path' in inherited) continue;
		for (const [name, pnpm] of comparators) {
			test(`${title} (${name})`, () => {
				const opts = {cwd: `${fx.dir}/${cwd}`, env: baseEnv({...inherited, DUMP_TO: fx.dumpFile}), dumpFile: fx.dumpFile};
				const p = run(pnpm, pnpmArgs(args), opts);
				const g = run(grunBin, args, opts);
				assert.equal(g.status, p.status, `status (pnpm stderr: ${p.stderr.slice(0, 500)}; grun stderr: ${g.stderr.slice(0, 500)})`);
				assert.equal(g.dumps.length, p.dumps.length, 'number of stages that ran');
				if (inner !== undefined) {
					assert.ok(g.dumps.length > 0);
					for (const d of g.dumps) assert.equal(d.env.npm_execpath !== undefined || d.env.npm_config_user_agent !== undefined, inner === 'pnpm', inner === 'pnpm' ? 'pnpm was not started' : 'pnpm was started');
				}
				for (let i = 0; i < p.dumps.length; i++) {
					assert.deepEqual(normalize(g.dumps[i], inherited), normalize(p.dumps[i], inherited), `stage ${i + 1}`);
				}
			});
		}
	}
});

// D12: the settings ghostrun honours, set in each place pnpm reads them, against pnpm.
// Each comparator runs with `packageManager` set to its own version (so it does not switch
// to another pnpm), which is also how ghostrun knows which places count: pnpm 10 reads
// `.npmrc` files and `npm_config_*`, pnpm 11 neither. HOME and XDG_CONFIG_HOME point to a
// scratch directory, for the user and global configs.
describe('pnpm settings: grun and pnpm see the same (D12)', {skip: process.platform === 'win32' && 'the fixture shells are Unix scripts'}, () => {
	let fx;
	let home;
	before(() => {
		fx = fixture();
		home = join(fx.dir, 'home');
		mkdirSync(join(home, '.config'), {recursive: true});
	});
	after(() => fx.cleanup());

	const ws = 'packages:\n  - packages/*\n  - packages/a/sub\n';
	const logsh = () => join(fx.dir, 'shells/logsh');
	const bash = () => join(fx.dir, 'shells/bash');
	const NO = '--max-old-space-size=200';
	// [title, files (relative to the fixture; ~/ is the scratch home), variables, grun arguments]
	const cases = [
		['nodeOptions in pnpm-workspace.yaml', () => ({'pnpm-workspace.yaml': ws + `nodeOptions: ${NO}\n`}), {NODE_OPTIONS: '--no-warnings'}, ['withpre', 'x']],
		['enablePrePostScripts: false in pnpm-workspace.yaml', () => ({'pnpm-workspace.yaml': ws + 'enablePrePostScripts: false\n'}), {}, ['withpre']],
		['scriptShell in pnpm-workspace.yaml', () => ({'pnpm-workspace.yaml': ws + `scriptShell: ${logsh()}\n`}), {}, ['withpre', 'a b', "it's"]],
		['scriptShell, a Bourne shell', () => ({'pnpm-workspace.yaml': ws + `scriptShell: ${bash()}\n`}), {}, ['dump', 'x'], ['SHELL_LINE']],
		['node-options in the workspace .npmrc', () => ({'.npmrc': `node-options=${NO}\n`}), {}, ['dump']],
		['enable-pre-post-scripts=false in the workspace .npmrc', () => ({'.npmrc': 'enable-pre-post-scripts=false\n'}), {}, ['withpre']],
		['script-shell in the workspace .npmrc', () => ({'.npmrc': `script-shell=${logsh()}\n`}), {}, ['withpre']],
		['enable-pre-post-scripts=false in the package .npmrc', () => ({'packages/a/.npmrc': 'enable-pre-post-scripts=false\n'}), {}, ['withpre']],
		['node-options in ~/.npmrc', () => ({'~/.npmrc': `node-options=${NO}\n`}), {}, ['dump']],
		['node-options in the global rc', () => ({'~/.config/pnpm/rc': `node-options=${NO}\n`}), {}, ['dump']],
		['nodeOptions in the global config.yaml', () => ({'~/.config/pnpm/config.yaml': `nodeOptions: ${NO}\n`}), {}, ['dump']],
		['enablePrePostScripts in the global config.yaml', () => ({'~/.config/pnpm/config.yaml': 'enablePrePostScripts: false\n'}), {}, ['withpre']],
		['npm_config_node_options', () => ({}), {npm_config_node_options: NO}, ['dump']],
		['npm_config_enable_pre_post_scripts', () => ({}), {npm_config_enable_pre_post_scripts: 'false'}, ['withpre']],
		['pnpm_config_node_options', () => ({}), {pnpm_config_node_options: NO}, ['dump']],
		['pnpm_config_script_shell', () => ({}), () => ({pnpm_config_script_shell: logsh()}), ['dump']],
		['the environment against pnpm-workspace.yaml', () => ({'pnpm-workspace.yaml': ws + 'nodeOptions: --max-old-space-size=300\n'}), {npm_config_node_options: NO, pnpm_config_node_options: NO}, ['dump']],
		['unsafe-perm in the workspace .npmrc', () => ({'.npmrc': 'unsafe-perm=false\n'}), {}, ['dump']],
	];

	const versions = new Map();
	const versionOf = (pnpm) => {
		if (!versions.has(pnpm)) versions.set(pnpm, run(pnpm, ['--version'], {cwd: fx.dir, env: baseEnv()}).stdout.trim());
		return versions.get(pnpm);
	};

	for (const [title, files, vars, args, differ = []] of cases) {
		for (const [name, pnpm] of comparators) {
			test(`${title} (${name})`, async () => {
				const version = versionOf(pnpm);
				assert.match(version, /^\d+\.\d+\.\d+/);
				const rootPkg = JSON.parse(readFileSync(join(fx.dir, 'package.json'), 'utf8'));
				const all = {'package.json': JSON.stringify({...rootPkg, packageManager: `pnpm@${version}`}, null, '\t')};
				for (const [k, v] of Object.entries(files())) all[k.startsWith('~/') ? `home/${k.slice(2)}` : k] = v;
				await withFiles(fx.dir, all, () => {
					const inherited = {...(typeof vars === 'function' ? vars() : vars), HOME: home, XDG_CONFIG_HOME: join(home, '.config')};
					const opts = {cwd: `${fx.dir}/packages/a`, env: baseEnv({...inherited, DUMP_TO: fx.dumpFile}), dumpFile: fx.dumpFile};
					const p = run(pnpm, pnpmArgs(args), opts);
					const g = run(grunBin, args, opts);
					assert.equal(g.status, p.status, `status (pnpm stderr: ${p.stderr.slice(0, 500)}; grun stderr: ${g.stderr.slice(0, 500)})`);
					assert.ok(p.dumps.length > 0);
					assert.equal(g.dumps.length, p.dumps.length, 'number of stages that ran');
					for (let i = 0; i < p.dumps.length; i++) {
						const [P, G] = [normalize(p.dumps[i], inherited), normalize(g.dumps[i], inherited)];
						for (const k of differ) delete P.env[k], delete G.env[k];
						// pnpm 10 overwrites an inherited npm_config_<setting> with its resolved
						// value (its config dump, spec 3.3: not copied)
						for (const k of Object.keys(P.env)) if (/^npm_config_(node_options|enable_pre_post_scripts|script_shell)$/.test(k)) delete P.env[k], delete G.env[k];
						assert.deepEqual(G, P, `stage ${i + 1}`);
					}
				});
			});
		}
	}

	for (const [name, pnpm] of comparators) {
		test(`nodeOptions applies to a binary too (${name})`, async () => {
			await withFiles(fx.dir, {'pnpm-workspace.yaml': ws + `nodeOptions: ${NO}\n`}, () => {
				const opts = {cwd: `${fx.dir}/packages/a`, env: baseEnv({NODE_OPTIONS: '--no-warnings', DUMP_TO: fx.dumpFile}), dumpFile: fx.dumpFile};
				const p = run(pnpm, ['abin'], opts);
				const g = run(grunBin, ['abin'], opts);
				assert.equal(p.dumps[0].env.NODE_OPTIONS, NO);
				assert.equal(g.dumps[0].env.NODE_OPTIONS, NO);
			});
		});
	}
});
