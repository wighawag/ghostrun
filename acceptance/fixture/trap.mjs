// Records its pid in $TRAP_TO, then waits; a SIGINT, SIGTERM, SIGHUP or SIGQUIT is recorded and ends it with status 7.
import fs from 'node:fs';
const file = process.env.TRAP_TO;
fs.writeFileSync(file, JSON.stringify({pid: process.pid, ppid: process.ppid}) + '\n');
for (const s of ['SIGINT', 'SIGTERM', 'SIGHUP', 'SIGQUIT']) {
	process.on(s, () => {
		fs.appendFileSync(file, JSON.stringify({signal: s}) + '\n');
		process.exit(7);
	});
}
setInterval(() => {}, 1000);
