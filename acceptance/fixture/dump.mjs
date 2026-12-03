// Appends one JSON line {argv, cwd, env, pid, ppid} to $DUMP_TO (or prints it).
import fs from 'node:fs';
const out = JSON.stringify({argv: process.argv.slice(2), cwd: process.cwd(), env: process.env, pid: process.pid, ppid: process.ppid});
if (process.env.DUMP_TO) fs.appendFileSync(process.env.DUMP_TO, out + '\n');
else console.log(out);
