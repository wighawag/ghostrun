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
// npm_execpath, which only pnpm sets: D6), false when it must leave it to pnpm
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
					for (const d of g.dumps) assert.equal(d.env.npm_execpath === undefined, elided, elided ? 'pnpm was started' : 'pnpm was not started');
				}
				for (let i = 0; i < p.dumps.length; i++) {
					assert.deepEqual(normalize(g.dumps[i], inherited), normalize(p.dumps[i], inherited), `stage ${i + 1}`);
				}
			});
		}
	}
});
