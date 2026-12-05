// grun against pnpm: the same fixture script run through `pnpm run` and through
// `grun` must see the same argv, cwd and environment (minus spec 3.3's documented
// differences) and end with the same exit status.

import assert from 'node:assert/strict';
import {after, before, describe, test} from 'node:test';
import {baseEnv, fixture, grunBin, normalize, pnpmArgs, pnpmBin, run} from './lib.mjs';

const comparators = [['pnpm', pnpmBin]];
if (process.env.PNPM10_CMD) comparators.push(['pnpm 10', process.env.PNPM10_CMD]);

const tricky = ['a b', '$HOME', "it's", '', '*', 'a"b', 'x\ny', '--flag=1', '-x', 'é', '\\', '!', '#c', '~', 'a=b', "''", "a'"];

// [title, cwd (relative to the fixture), grun arguments, inherited variables, elided]
// elided: true when grun must resolve the nested pnpm call itself (then no stage has
// npm_execpath or npm_config_user_agent, which only pnpm sets: D6; pnpm 11.25's exec sets
// only the second), false when it must leave it to pnpm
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
	['elided: pnpm --filter <path> <script>', '.', ['a:dump', 'x y', '--z'], {}, true],
	['elided: pnpm run --filter <path> <script>', '.', ['a:dump:run'], {}, true],
	['elided: pnpm --filter <path> run <script>', '.', ['a:dump:run2', 'q'], {}, true],
	['elided: pnpm -C <path> <script> fixed args', '.', ['a:dump:C', 'z'], {}, true],
	['elided: pnpm --dir=<path> <script>', '.', ['a:dump:dir'], {}, true],
	['elided: pnpm <script> in the same package', '.', ['self'], {}, true],
	['elided: pnpm run <script> fixed', '.', ['self:run', 'x'], {}, true],
	['elided: with pre and post', '.', ['a:withpre', 'q'], {}, true],
	['elided twice', '.', ['a:nested', 'deep'], {}, true],
	['elided: exit status', '.', ['a:exit3']],
	['not elided: quoted token', '.', ['a:quoted'], {}, false],
	['not elided: another option', '.', ['a:silent'], {}, false],
	['not elided: the inner script is missing', '.', ['a:missing']],
	['not elided: --filter outside the workspace root (where pnpm versions differ)', 'packages/a', ['fsub']],
	['elided: pnpm <bin> fixed args (D10.9)', 'packages/a', ['callbin', 'extra', 'two words'], {}, true],
	['elided: pnpm <bin> of the workspace root (D10.9)', '.', ['nestedroot'], {}, true],
	['not elided: pnpm run <bin> fails (D10.9)', 'packages/a', ['callbinrun']],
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

	for (const [title, cwd, args, inherited = {}, elided] of cases) {
		if (process.platform === 'win32' && 'Path' in inherited) continue;
		for (const [name, pnpm] of comparators) {
			test(`${title} (${name})`, () => {
				const opts = {cwd: `${fx.dir}/${cwd}`, env: baseEnv({...inherited, DUMP_TO: fx.dumpFile}), dumpFile: fx.dumpFile};
				const p = run(pnpm, pnpmArgs(args), opts);
				const g = run(grunBin, args, opts);
				assert.equal(g.status, p.status, `status (pnpm stderr: ${p.stderr.slice(0, 500)}; grun stderr: ${g.stderr.slice(0, 500)})`);
				assert.equal(g.dumps.length, p.dumps.length, 'number of stages that ran');
				if (elided !== undefined) {
					assert.ok(g.dumps.length > 0);
					for (const d of g.dumps) assert.equal(d.env.npm_execpath === undefined && d.env.npm_config_user_agent === undefined, elided, elided ? 'pnpm was started' : 'pnpm was not started');
				}
				for (let i = 0; i < p.dumps.length; i++) {
					assert.deepEqual(normalize(g.dumps[i], inherited), normalize(p.dumps[i], inherited), `stage ${i + 1}`);
				}
			});
		}
	}
});
