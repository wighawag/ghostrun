#!/usr/bin/env node
// Assemble the npm packages from cargo-dist's release archives:
//
//   - one package per platform (`@ghostrun/linux-x64`, ...): the native `grun` and
//     `ghostrun` binaries, with `os`/`cpu` (and `libc`) so npm installs only the right one;
//   - the `ghostrun` package: the `grun` / `ghostrun` commands (bin/), small
//     launchers that find the platform binary and replace themselves with it,
//     depending on every platform package as an optional dependency pinned to the
//     same version.
//
// usage: node scripts/npm-packages.mjs --version 0.1.0 --artifacts <dir> --out <dir>
//        [--targets x86_64-unknown-linux-gnu,...]  (default: every target found)
//        [--require-all]  (fail unless every platform of npm/platforms.json is there)
//
// Each package goes in its own
// directory of --out, named after the package without the scope `@` and `/`
// (`@ghostrun/linux-x64` -> `ghostrun-linux-x64`, `ghostrun` -> `ghostrun`). Prints the package directories in
// publish order (platform packages first), one per line. Publishing is the caller's
// job (.github/workflows/publish-npm.yml).

import {execFileSync} from 'node:child_process';
import {
	chmodSync,
	copyFileSync,
	cpSync,
	existsSync,
	mkdirSync,
	mkdtempSync,
	readFileSync,
	readdirSync,
	rmSync,
	statSync,
	writeFileSync,
} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');

function arg(name, fallback) {
	const i = process.argv.indexOf(`--${name}`);
	if (i === -1) {
		if (fallback !== undefined) return fallback;
		console.error(`missing --${name}`);
		process.exit(2);
	}
	return process.argv[i + 1];
}

const version = arg('version');
const artifacts = resolve(arg('artifacts'));
const out = resolve(arg('out'));
const only = arg('targets', '').split(',').filter(Boolean);
const requireAll = process.argv.includes('--require-all');

const platforms = JSON.parse(readFileSync(join(root, 'npm/platforms.json'), 'utf8')).filter(
	(p) => p.npm !== false && (only.length === 0 || only.includes(p.target)),
);
const rootPackage = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
const common = {
	version,
	license: rootPackage.license,
	repository: rootPackage.repository,
	homepage: rootPackage.homepage,
};

function findFile(dir, name) {
	for (const entry of readdirSync(dir)) {
		const path = join(dir, entry);
		if (statSync(path).isDirectory()) {
			const found = findFile(path, name);
			if (found) return found;
		} else if (entry === name) {
			return path;
		}
	}
	return undefined;
}

function extract(archive, into) {
	if (archive.endsWith('.zip')) {
		try {
			execFileSync('unzip', ['-q', archive, '-d', into]);
		} catch (error) {
			if (error.code !== 'ENOENT') throw error;
			execFileSync('python3', ['-m', 'zipfile', '-e', archive, into]);
		}
	} else {
		execFileSync('tar', ['-xJf', archive, '-C', into]);
	}
}

function dirName(pkg) {
	return pkg.replace(/^@/, '').replace('/', '-');
}

rmSync(out, {recursive: true, force: true});
mkdirSync(out, {recursive: true});

const order = [];
const optionalDependencies = {};
const packages = {};

for (const p of platforms) {
	const archive = join(artifacts, p.archive);
	if (!existsSync(archive)) {
		if (only.length > 0 || requireAll) {
			console.error(`missing ${archive}`);
			process.exit(1);
		}
		continue;
	}
	const scratch = mkdtempSync(join(tmpdir(), 'ghostrun-npm-'));
	try {
		extract(archive, scratch);
		const dir = join(out, dirName(p.package));
		mkdirSync(join(dir, 'bin'), {recursive: true});
		for (const name of ['grun', 'ghostrun']) {
			const file = `${name}${p.exe}`;
			const binary = findFile(scratch, file);
			if (!binary) throw new Error(`${file} not found in ${archive}`);
			copyFileSync(binary, join(dir, 'bin', file));
			chmodSync(join(dir, 'bin', file), 0o755);
		}
		const pkg = {
			name: p.package,
			...common,
			description: `The grun and ghostrun binaries for ${p.os} ${p.cpu} (installed by the ghostrun package)`,
			os: [p.os],
			cpu: [p.cpu],
			...(p.libc ? {libc: [p.libc]} : {}),
			files: ['bin'],
			preferUnplugged: true,
		};
		writeFileSync(join(dir, 'package.json'), JSON.stringify(pkg, null, 2) + '\n');
		writeFileSync(
			join(dir, 'README.md'),
			`# ${p.package}\n\nThe native [ghostrun](https://github.com/wighawag/ghostrun) binaries for ${p.os} ${p.cpu}. Install \`ghostrun\` instead: it depends on this package.\n`,
		);
		copyFileSync(join(root, 'LICENSE'), join(dir, 'LICENSE'));
		optionalDependencies[p.package] = version;
		packages[`${p.os} ${p.cpu}`] = p.package;
		order.push(dir);
	} finally {
		rmSync(scratch, {recursive: true, force: true});
	}
}

if (order.length === 0) {
	console.error(`no release archive found in ${artifacts}`);
	process.exit(1);
}

const main = join(out, 'ghostrun');
mkdirSync(main, {recursive: true});
cpSync(join(root, 'bin'), join(main, 'bin'), {recursive: true});
const {devDependencies, scripts, ...published} = rootPackage;
writeFileSync(
	join(main, 'package.json'),
	JSON.stringify({...published, version, optionalDependencies}, null, 2) + '\n',
);
for (const f of ['grun.cjs', 'ghostrun.cjs']) chmodSync(join(main, 'bin', f), 0o755);
writeFileSync(join(main, 'bin/packages.json'), JSON.stringify(packages, null, 2) + '\n');
for (const f of ['README.md', 'LICENSE', 'CHANGELOG.md'])
	copyFileSync(join(root, f), join(main, f));
order.push(main);

console.log(order.join('\n'));
